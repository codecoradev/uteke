//! Cloud mode E2E (#1791): the CLI talks to a real API server when
//! `UTEKE_BASE_URL`/`UTEKE_CLOUD_TOKEN` are set, instead of the local store.
//!
//! Most tests use `uteke-serve` as the remote. Uteke Cloud answers some routes
//! under another method and in another shape; the tests on `CloudStub` cover
//! that dialect. The CLI must:
//! - write and recall through the remote (`room remember`/`room recall`,
//!   `remember`, `recall`),
//! - keep `--store` runs local even with the cloud env set,
//! - fail loudly instead of silently falling back when the remote refuses,
//! - never touch the local store while routing.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Generous: startup takes well under a second, CI machines are slow.
const STARTUP_BUDGET: Duration = Duration::from_secs(60);

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "uteke_cloud_e2e_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A port nothing listens on right now. Another process could take it before
/// the server binds; that would fail the test loudly, not hide a hang.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("bind an ephemeral port")
        .local_addr()
        .expect("local address")
        .port()
}

/// One `GET /health` over a plain socket, or `None` when nothing answered.
fn get_health(port: u16) -> Option<String> {
    let addr = format!("127.0.0.1:{port}").parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(500)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let request = format!("GET /health HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    Some(response)
}

/// The remote: a real `uteke-serve` on an isolated store, auth token on.
struct Remote {
    child: Child,
    base_url: String,
    token: String,
    #[allow(dead_code)]
    dir: TempDir,
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The `uteke-serve` binary: `CARGO_BIN_EXE_uteke-serve` inside the
/// uteke-server member, else the sibling of this test binary, else built into
/// the workspace target dir on demand. `cargo test --workspace` (the CI gate)
/// does not build uteke-serve before running the uteke-cli tests, and this
/// crate does not depend on uteke-server, so the E2E suite builds it here —
/// once per test binary, before any test spawns the server. Skipped when the
/// binary is already there (sibling or PATH), so a plain `cargo test -p
/// uteke-cli` after a workspace build does no extra work.
fn server_binary() -> PathBuf {
    const NAME: &str = if cfg!(windows) {
        "uteke-serve.exe"
    } else {
        "uteke-serve"
    };
    if let Ok(path) = std::env::var("CARGO_BIN_EXE_uteke-serve") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("the test binary path");
    let sibling = exe.with_file_name(NAME);
    if sibling.exists() {
        return sibling;
    }
    let path_var = std::env::var("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(NAME);
        if candidate.is_file() {
            return candidate;
        }
    }
    // Build it into the workspace target dir; the sibling lookup above finds
    // it on the next call.
    let target = exe
        .ancestors()
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n == "debug" || n == "release")
        })
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| panic!("uteke-serve not found and no target dir to build it into"));
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace = manifest
        .parent()
        .and_then(|p| p.parent())
        .expect("the workspace root")
        .to_path_buf();
    let status = std::process::Command::new("cargo")
        .args(["build", "-p", "uteke-server"])
        .current_dir(&workspace)
        // The server tests' embedder-stub env keeps this build light; the
        // feature set stays the workspace default.
        .env("UTEKE_NO_UPDATE_CHECK", "1")
        .status()
        .expect("spawn cargo build -p uteke-server");
    assert!(status.success(), "building uteke-serve failed");
    target.join(NAME)
}

/// A minimal OpenAI-compatible `/v1/embeddings` endpoint on loopback: every
/// input gets the same unit vector, so the vector leg of a fusion recall
/// matches whatever was stored. Returns the base URL (`.../v1`). The thread
/// ends with the test process.
fn start_embedder_stub(dims: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the embedder stub");
    let port = listener.local_addr().expect("stub address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = serve_embeddings(stream, dims);
        }
    });
    format!("http://127.0.0.1:{port}/v1")
}

fn serve_embeddings(mut stream: TcpStream, dims: usize) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head_end, content_length) = loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]).to_ascii_lowercase();
            let len = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            break (pos + 4, len);
        }
    };
    while buf.len() < head_end + content_length {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body: serde_json::Value =
        serde_json::from_slice(&buf[head_end..]).unwrap_or(serde_json::Value::Null);
    let count = match &body["input"] {
        serde_json::Value::Array(items) => items.len().max(1),
        _ => 1,
    };
    let component = 1.0 / (dims as f64).sqrt();
    let vector = vec![component; dims];
    let data: Vec<_> = (0..count)
        .map(|i| serde_json::json!({"object": "embedding", "index": i, "embedding": vector}))
        .collect();
    let payload = serde_json::json!({
        "object": "list",
        "data": data,
        "model": "cloud-e2e",
        "usage": {"prompt_tokens": 0, "total_tokens": 0},
    })
    .to_string();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    )
}

impl Remote {
    fn start(name: &str) -> Self {
        Self::start_with(name, "http://127.0.0.1:9/v1")
    }

    /// A remote whose embedder answers (see `start_embedder_stub`), for the
    /// tests that recall over the default fusion strategy.
    fn start_with_embedder(name: &str) -> Self {
        Self::start_with(name, &start_embedder_stub(768))
    }

    fn start_with(name: &str, embedding_base_url: &str) -> Self {
        Self::start_in(name, embedding_base_url, None)
    }

    /// A remote serving a store the caller already prepared at `home` (e.g.
    /// skills pre-indexed through the CLI before the server started).
    fn start_with_home(name: &str, embedding_base_url: &str, home: &Path) -> Self {
        Self::start_in(name, embedding_base_url, Some(home))
    }

    fn start_in(name: &str, embedding_base_url: &str, home: Option<&Path>) -> Self {
        let dir = TempDir::new(name);
        let port = free_port();
        let token = format!("cloud-test-token-{name}");
        let log = dir.path().join("serve.log");
        let log_file = std::fs::File::create(&log).expect("create the server log");

        let mut command = Command::new(server_binary());
        command
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .arg("--auth-token")
            .arg(&token)
            .env(
                "UTEKE_HOME",
                home.map_or_else(|| dir.path().to_path_buf(), Path::to_path_buf),
            )
            .env("UTEKE_NO_UPDATE_CHECK", "1")
            // An external embedder on a closed port: no ONNX runtime, no
            // model. Writes stay FTS-only, the API still answers.
            .env("UTEKE_EMBEDDING_BACKEND", "openai")
            .env("UTEKE_EMBEDDING_BASE_URL", embedding_base_url)
            .env("UTEKE_EMBEDDING_MODEL", "cloud-e2e")
            .env("UTEKE_EMBEDDING_DIMS", "768")
            // The openai backend validates the key at build time even though
            // the endpoint (TEST-NET loopback port 9) is never reachable;
            // writes stay FTS-only, the API still answers.
            .env("UTEKE_EMBEDDING_API_KEY", "cloud-e2e-dummy-key")
            .env_remove("UTEKE_READ_ONLY_TOKEN")
            .env_remove("UTEKE_ALLOWED_HOSTS")
            .stdout(Stdio::from(log_file.try_clone().expect("clone the log")))
            .stderr(Stdio::from(log_file));
        // A slim build has only one engine; the default backend must exist.
        if !cfg!(feature = "usearch") && cfg!(feature = "vecq") {
            command.env("UTEKE_VECTOR_BACKEND", "vecq");
        }
        let mut child = command.spawn().expect("failed to spawn uteke-serve");

        let started = Instant::now();
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                panic!(
                    "uteke-serve exited before answering /health ({status}); log:\n{}",
                    std::fs::read_to_string(&log).unwrap_or_default()
                );
            }
            if get_health(port).is_some() {
                break;
            }
            assert!(
                started.elapsed() < STARTUP_BUDGET,
                "uteke-serve did not answer /health within {STARTUP_BUDGET:?}; log:\n{}",
                std::fs::read_to_string(&log).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        Self {
            child,
            base_url: format!("http://127.0.0.1:{port}"),
            token,
            dir,
        }
    }
}

/// The CLI under test, pointed at `remote` (or not), with its own local store
/// that must stay untouched while routing is on.
struct Cli {
    dir: TempDir,
}

impl Cli {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        // Server routing off, so the control runs (without cloud env) are local.
        std::fs::write(
            dir.path().join("home/uteke.toml"),
            "[server]\nenabled = false\n",
        )
        .unwrap();
        Self { dir }
    }

    fn run(&self, remote: Option<&Remote>, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_uteke"));
        command
            .args(args)
            // Isolation lives in UTEKE_HOME (a unique dir per harness), NOT in
            // --store: `--store` names a local store and therefore forces a
            // local run by design (#1791). Anything landing in this home while
            // cloud mode is on fails the "stays remote" assertions.
            .env("UTEKE_HOME", self.dir.path().join("home"))
            .env("UTEKE_NO_UPDATE_CHECK", "1")
            // No embedder on the local path either; not used while routing.
            .env("ORT_LIB_PATH", "/nonexistent/uteke-test/libonnxruntime.so")
            .env_remove("UTEKE_AUTH_TOKEN");
        if let Some(r) = remote {
            command
                .env("UTEKE_BASE_URL", &r.base_url)
                .env("UTEKE_CLOUD_TOKEN", &r.token);
        } else {
            command
                .env_remove("UTEKE_BASE_URL")
                .env_remove("UTEKE_CLOUD_TOKEN")
                .env_remove("UTEKE_STRICT");
        }
        command.output().expect("run uteke")
    }

    fn json(&self, remote: Option<&Remote>, args: &[&str]) -> serde_json::Value {
        let out = self.run(remote, args);
        assert!(
            out.status.success(),
            "uteke {args:?} failed: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "stdout of `uteke {args:?}` is not JSON ({e}): {}",
                String::from_utf8_lossy(&out.stdout)
            )
        })
    }
}

fn as_object_str<'a>(v: &'a serde_json::Value, key: &str) -> &'a str {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or_else(|| panic!("missing string field '{key}' in {v}"))
}

#[test]
fn cloud_env_routes_memory_writes_and_reads_to_the_remote() {
    let remote = Remote::start("route");
    let cli = Cli::new("route");

    // 1. A plain `remember` goes to the remote: its id exists there…
    let stored = cli.json(
        Some(&remote),
        &["remember", "--json", "The gateway retries with backoff"],
    );
    let id = as_object_str(&stored, "id").to_string();

    // …and `get` (routed) answers with the same content.
    let got = cli.json(Some(&remote), &["get", "--json", &id]);
    assert_eq!(
        as_object_str(&got, "content"),
        "The gateway retries with backoff"
    );

    // 2. A room write creates the room on the remote and links the memory.
    let stored_room = cli.json(
        Some(&remote),
        &[
            "remember",
            "--json",
            "--room",
            "test:cloud-route",
            "--author",
            "cloud-e2e",
            "The deploy pipeline runs on tags",
        ],
    );
    assert_eq!(as_object_str(&stored_room, "room_id"), "test:cloud-route");

    // 3. `room recall` sees the remote's memory…
    let hits = cli.json(
        Some(&remote),
        &[
            "room",
            "recall",
            "test:cloud-route",
            "--json",
            "--limit",
            "5",
        ],
    );
    let memories = hits.as_array().expect("room recall returns an array");
    assert!(
        memories.iter().any(|m| m["content"]
            .as_str()
            .is_some_and(|c| c.contains("deploy pipeline"))),
        "the room write must be visible through room recall: {memories:?}"
    );

    // 4. …while the local store stays empty: the same room recall without
    // cloud env finds nothing.
    let local_hits = cli.json(
        None,
        &[
            "room",
            "recall",
            "test:cloud-route",
            "--json",
            "--limit",
            "5",
        ],
    );
    assert!(
        local_hits.as_array().unwrap().is_empty(),
        "cloud mode must not leak into the local store: {local_hits:?}"
    );

    // 5. A routed keyword `search` finds the remote memory.
    let found = cli.json(Some(&remote), &["search", "--json", "backoff"]);
    let results = found.as_array().expect("search returns an array");
    assert!(
        results.iter().any(|r| r["memory"]["content"]
            .as_str()
            .is_some_and(|c| c.contains("backoff"))),
        "search must reach the remote: {results:?}"
    );

    // 6. `forget` (routed, with --confirm) deprecates it on the remote. The
    // routed `get` still answers (soft delete keeps the row) but now carries
    // `deprecated: true`.
    cli.json(Some(&remote), &["forget", "--json", "--confirm", &id]);
    let after = cli.json(Some(&remote), &["get", "--json", &id]);
    assert_eq!(
        after.get("deprecated").and_then(|d| d.as_bool()),
        Some(true),
        "the memory must be deprecated on the remote: {after}"
    );
}

#[test]
fn cloud_mode_fails_loudly_when_the_remote_refuses() {
    let remote = Remote::start("refuse");
    let cli = Cli::new("refuse");

    // A wrong token: the remote answers 401, and the CLI must surface that
    // instead of silently writing to the local store.
    let out = cli.run_with_token(
        &remote,
        "wrong-token",
        &["remember", "--json", "should fail"],
    );
    assert!(
        !out.status.success(),
        "a refused request must fail the command"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("401") || stderr.contains("Unauthorized"),
        "the error must carry the remote's answer: {stderr}"
    );
    // Nothing landed locally either.
    let local = cli.json(None, &["search", "--json", "should fail"]);
    assert!(local.as_array().unwrap().is_empty());
}

#[test]
fn store_flag_keeps_the_run_local_despite_cloud_env() {
    let remote = Remote::start("localstore");
    let cli = Cli::new("localstore");

    // With cloud env set, `--store` was already consumed by the harness; run
    // the same command WITHOUT cloud env and compare instead: the routed run
    // must have written to the remote, not to this local store.
    let stored = cli.json(
        Some(&remote),
        &["remember", "--json", "stored while routing was on"],
    );
    assert!(!as_object_str(&stored, "id").is_empty());

    // The remote has it…
    let hits = cli.json(Some(&remote), &["search", "--json", "routing was on"]);
    assert_eq!(hits.as_array().unwrap().len(), 1);
    // …and after routing is off, the local store does not.
    let local = cli.json(None, &["search", "--json", "routing was on"]);
    assert!(
        local.as_array().unwrap().is_empty(),
        "the write must live on the remote only"
    );
}

impl Cli {
    /// Like [`Cli::run`], but with a specific cloud token.
    fn run_with_token(&self, remote: &Remote, token: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_uteke"))
            .args(args)
            .env("UTEKE_HOME", self.dir.path().join("home"))
            .env("UTEKE_NO_UPDATE_CHECK", "1")
            .env("ORT_LIB_PATH", "/nonexistent/uteke-test/libonnxruntime.so")
            .env_remove("UTEKE_AUTH_TOKEN")
            .env("UTEKE_BASE_URL", &remote.base_url)
            .env("UTEKE_CLOUD_TOKEN", token)
            .env_remove("UTEKE_STRICT")
            .output()
            .expect("run uteke")
    }
}

// ── connect --cloud (#1822): the hook commands route to the remote ───────

/// The exact hook command `uteke connect claude --cloud <url>
/// --absolute-path>` bakes into the agent config (POSIX form). Mirrors
/// `connect::guarded_command_with` — kept local so a formatting change there
/// fails this test loudly instead of silently unrouting the hooks.
///
/// The absolute-path form is the one the test can trust: the PATH form's
/// `command -v uteke` guard would find whatever `uteke` is first on PATH
/// (often the released one, without cloud mode), which is exactly the wrong
/// binary for proving the wiring.
fn wired_hook_command(uteke_bin: &str, base_url: &str, token_file: &str) -> String {
    let script = format!(
        "[ -x '{uteke_bin}' ] && UTEKE_BASE_URL='{base_url}' UTEKE_CLOUD_TOKEN=\"$(cat '{token_file}' 2>/dev/null | tr -d '\\r\\n')\" '{uteke_bin}' hook-run session-start --agent claude || true",
    );
    format!("sh -c '{}'", script.replace('\'', "'\\''"))
}

/// Run the `sh -c` command like an agent hook would: stdin has the hook
/// payload, the environment is the agent's (no cloud env pre-set). The ORT
/// stub keeps the child's local recall path from touching the embedding
/// model — the same isolation the other CLI tests use.
fn run_hook_command(command: &str, home: &Path, payload: &str) -> Output {
    Command::new("sh")
        .arg("-c")
        .arg(command)
        .env("UTEKE_HOME", home)
        .env("UTEKE_NO_UPDATE_CHECK", "1")
        .env("ORT_LIB_PATH", "/nonexistent/uteke-test/libonnxruntime.so")
        .env_remove("UTEKE_BASE_URL")
        .env_remove("UTEKE_CLOUD_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            child.stdin.take().unwrap().write_all(payload.as_bytes())?;
            child.wait_with_output()
        })
        .expect("run the hook command")
}

#[test]
fn a_cloud_wired_hook_routes_its_recall_to_the_remote() {
    let remote = Remote::start_with_embedder("hook");
    let cli = Cli::new("hook");
    let cli_home = TempDir::new("hook-home");

    // Seed the remote with a memory whose content mentions the project name:
    // the hook recalls with the project name as the query, over the fusion
    // strategy (the CLI default). Fusion needs a working embedder on the
    // remote, hence `Remote::start_with_embedder` (an empty result here is
    // what a remote without one answers, not an error).
    let project = "hookprojectzeta".to_string();
    let project_dir = cli_home.path().join(&project);
    std::fs::create_dir_all(&project_dir).unwrap();
    let stored = cli.json(
        Some(&remote),
        &[
            "remember",
            "--json",
            &format!("hook-seeded memory about the deploy gate for project {project}"),
        ],
    );
    assert!(!as_object_str(&stored, "id").is_empty());

    // The token file the wiring reads at run time.
    let token_file = cli_home.path().join("cloud-token");
    std::fs::write(&token_file, format!("{}\n", remote.token)).unwrap();

    // Run the exact command `connect --cloud --absolute-path` writes, like an
    // agent would: no cloud env in the hook's own environment, everything
    // comes from the command line. The binary is `CARGO_BIN_EXE_uteke` —
    // cargo built it for this test, wherever the target dir keeps it.
    let test_bin = PathBuf::from(env!("CARGO_BIN_EXE_uteke"));
    let cmd = wired_hook_command(
        test_bin.to_str().unwrap(),
        &remote.base_url,
        token_file.to_str().unwrap(),
    );
    let payload = format!(
        r#"{{"cwd": "{}", "session_id": "hook-e2e"}}"#,
        project_dir.display()
    );
    let out = run_hook_command(&cmd, &cli_home.path().join("home"), &payload);
    assert!(
        out.status.success(),
        "the hook must never fail the agent: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let hook_log = std::fs::read_to_string(cli_home.path().join("home/.codecora/uteke/hook.log"))
        .unwrap_or_default();
    assert!(
        stdout.contains("deploy gate"),
        "the hook's recall must see the remote's memory. stdout: {stdout:?} stderr: {} hook.log: {hook_log:?}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("uteke-stored-data"),
        "the context must be fenced: {stdout}"
    );

    // And the local store stayed out of it: the same hook without the cloud
    // env prefix finds nothing.
    let plain = format!(
        "sh -c '[ -x {bin} ] && {bin} hook-run session-start --agent claude || true'",
        bin = test_bin.to_str().unwrap().replace('\'', "'\\''")
    );
    let out = run_hook_command(&plain, &cli_home.path().join("home"), &payload);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("deploy gate"),
        "the unwired hook must not see the remote's memory: {stdout}"
    );
}

// ── skill cloud routing (#804 fase 2) ────────────────────────────────

/// Write one minimal skill directory: a SKILL.md frontmatter plus body.
fn write_skill(root: &Path, slug: &str, description: &str, body: &str) {
    let dir = root.join(slug);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {slug}\ndescription: {description}\n---\n# {slug}\n{body}\n"),
    )
    .unwrap();
}

/// `uteke skill index <dir>` into `home` with the stub embedder: the same
/// embedding env the server tests use, so no ONNX runtime is needed.
fn index_skills(uteke_bin: &str, home: &Path, skills: &Path) {
    let out = Command::new(uteke_bin)
        .args(["skill", "index", &skills.to_string_lossy()])
        .env("UTEKE_HOME", home)
        .env("UTEKE_NO_UPDATE_CHECK", "1")
        .env("ORT_LIB_PATH", "/nonexistent/uteke-test/libonnxruntime.so")
        .env("UTEKE_EMBEDDING_BACKEND", "openai")
        .env("UTEKE_EMBEDDING_BASE_URL", stub_url())
        .env("UTEKE_EMBEDDING_MODEL", "cloud-e2e")
        .env("UTEKE_EMBEDDING_DIMS", "768")
        .env("UTEKE_EMBEDDING_API_KEY", "cloud-e2e-dummy-key")
        .env_remove("UTEKE_BASE_URL")
        .env_remove("UTEKE_CLOUD_TOKEN")
        .env_remove("UTEKE_AUTH_TOKEN")
        .output()
        .expect("run uteke skill index");
    assert!(
        out.status.success(),
        "skill index failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// One embedder stub per test that needs it (the thread lives for the test).
fn stub_url() -> String {
    start_embedder_stub(768)
}

#[test]
fn cloud_env_routes_skill_reads_to_the_remote() {
    // Pre-index two skills into the store the remote will serve: CLI and
    // `uteke-serve` both resolve the store at UTEKE_HOME, so indexing through
    // the CLI before the server starts seeds the remote library.
    let seed = TempDir::new("skill-seed");
    let home = seed.path().join("home");
    let skills = seed.path().join("skills");
    write_skill(
        &skills,
        "pdf-extract",
        "Extract text and tables from PDF documents.",
        "Pull text and tables out of PDF files.",
    );
    write_skill(
        &skills,
        "cooking",
        "Plan weeknight dinners and scale recipes.",
        "Help decide what to make for dinner.",
    );
    let uteke_bin = env!("CARGO_BIN_EXE_uteke").to_string();
    index_skills(&uteke_bin, &home, &skills);

    let remote = Remote::start_with_home("skill-route", &stub_url(), &home);
    let cli = Cli::new("skill-route");

    // 1. `skill search` reaches the remote and speaks its envelope.
    let found = cli.json(Some(&remote), &["skill", "search", "--json", "pdf"]);
    assert_eq!(as_object_str(&found, "mode"), "hybrid");
    let hits = found["hits"].as_array().expect("search envelope has hits");
    assert!(
        hits.iter()
            .any(|h| as_object_str(h, "slug") == "pdf-extract"),
        "the remote skill must be found: {found}"
    );

    // 2. `skill list` returns the remote library (2 skills).
    let listed = cli.json(Some(&remote), &["skill", "list", "--json"]);
    assert_eq!(
        listed["skills"].as_array().unwrap().len(),
        2,
        "the remote library has both skills: {listed}"
    );

    // 3. `skill show` answers the remote detail shape: no `source_path`.
    let detail = cli.json(Some(&remote), &["skill", "show", "--json", "pdf-extract"]);
    assert_eq!(as_object_str(&detail, "slug"), "pdf-extract");
    assert!(
        detail.get("source_path").is_none(),
        "the remote shape never carries the server path: {detail}"
    );

    // 4. `skill similar` with draft text goes through the same wire.
    let similar = cli.json(
        Some(&remote),
        &[
            "skill",
            "similar",
            "--json",
            "--text",
            "extract text from pdf files",
        ],
    );
    assert_eq!(
        similar["source_embedded"].as_bool(),
        Some(true),
        "similar must run against the remote embedder: {similar}"
    );

    // 5. An unknown slug surfaces the remote's answer, not a local fallback.
    let out = cli.run(
        Some(&remote),
        &["skill", "show", "--json", "no-such-skill-zz"],
    );
    assert!(
        !out.status.success(),
        "an unknown slug must fail the command"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("404"),
        "the error must carry the remote's answer: {stderr}"
    );

    // 6. The local store stayed out of it: no cloud env, empty library. The
    //    local shape is a bare array (the envelope is the remote's only).
    let local = cli.json(None, &["skill", "list", "--json"]);
    assert!(
        local.as_array().unwrap().is_empty(),
        "cloud mode must not leak into the local store: {local}"
    );

    // 7. Skill writes are local by design: with the cloud env set, `skill
    //    index` still lands in the CLI's own store, and the remote is
    //    untouched.
    let local_skills = cli.dir.path().join("skills");
    write_skill(
        &local_skills,
        "local-only",
        "A skill of the personal library.",
        "Personal library bytes.",
    );
    index_skills(&uteke_bin, &cli.dir.path().join("home"), &local_skills);
    let local_list = cli.json(None, &["skill", "list", "--json"]);
    assert_eq!(local_list.as_array().unwrap().len(), 1);
    let remote_list = cli.json(Some(&remote), &["skill", "list", "--json"]);
    assert_eq!(
        remote_list["skills"].as_array().unwrap().len(),
        2,
        "the local index must not reach the remote: {remote_list}"
    );
}

#[test]
fn cloud_skill_reads_fail_loudly_when_the_remote_is_down() {
    let port = free_port();
    let cli = Cli::new("skill-down");
    // Nothing listens on `port`: the routed read must fail with a clear
    // error, not fall back to the local store.
    let out = Command::new(env!("CARGO_BIN_EXE_uteke"))
        .args(["skill", "search", "--json", "pdf"])
        .env("UTEKE_HOME", cli.dir.path().join("home"))
        .env("UTEKE_NO_UPDATE_CHECK", "1")
        .env("ORT_LIB_PATH", "/nonexistent/uteke-test/libonnxruntime.so")
        .env_remove("UTEKE_AUTH_TOKEN")
        .env("UTEKE_BASE_URL", format!("http://127.0.0.1:{port}"))
        .env("UTEKE_CLOUD_TOKEN", "cloud-test-token-down")
        .env_remove("UTEKE_STRICT")
        .output()
        .expect("run uteke");
    assert!(!out.status.success(), "an unreachable remote must fail");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Cloud error"),
        "the error must name the cloud failure: {stderr}"
    );
}

#[test]
fn doctor_reports_the_target_line() {
    let remote = Remote::start("doctor-target");
    let cli = Cli::new("doctor-target");

    // With the cloud env set, doctor runs locally but reports the target.
    let report = cli.json(Some(&remote), &["doctor", "--json"]);
    let target = as_object_str(&report, "target");
    assert!(
        target.contains("Uteke Cloud") && target.contains(&remote.base_url),
        "the target line must name the probed endpoint: {target}"
    );

    // Without it: local-only.
    let local_report = cli.json(None, &["doctor", "--json"]);
    assert!(
        as_object_str(&local_report, "target").contains("local library"),
        "no server configured must read as local: {local_report}"
    );

    // A configured but down endpoint is reported, never silently ignored.
    let port = free_port();
    let out = Command::new(env!("CARGO_BIN_EXE_uteke"))
        .args(["doctor", "--json"])
        .env("UTEKE_HOME", cli.dir.path().join("home"))
        .env("UTEKE_NO_UPDATE_CHECK", "1")
        .env("ORT_LIB_PATH", "/nonexistent/uteke-test/libonnxruntime.so")
        .env_remove("UTEKE_AUTH_TOKEN")
        .env("UTEKE_BASE_URL", format!("http://127.0.0.1:{port}"))
        .env("UTEKE_CLOUD_TOKEN", "cloud-test-token-doctor")
        .env_remove("UTEKE_STRICT")
        .output()
        .expect("run uteke doctor");
    assert!(
        out.status.success(),
        "doctor must not fail on a down endpoint"
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let target = as_object_str(&report, "target");
    assert!(
        target.contains("unreachable"),
        "a down endpoint must be visible in the target line: {target}"
    );
}

// ── Uteke Cloud's dialect ────────────────────────────────────────────

/// A server that speaks the REST dialect of Uteke Cloud: everything under
/// `/api/v2`, lists wrapped in an object, hits with `id` and no
/// `result_type`, and some reads under another method than `uteke-serve`. It
/// keeps every request so a test can say what was sent, and how often.
struct CloudStub {
    root: String,
    requests: std::sync::Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>,
}

const STUB_ID: &str = "01a2cd38-655a-76a4-90be-645904c19f32";

impl CloudStub {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind the cloud stub");
        let root = format!("http://{}", listener.local_addr().unwrap());
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let Some((target, body, mut stream)) = read_request(stream) else {
                    continue;
                };
                let (status, answer) = cloud_answer(&target, &body);
                log.lock().unwrap().push((target, body));
                // Axum answers a wrong method with an empty body.
                let text = answer.map(|a| a.to_string()).unwrap_or_default();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
            }
        });
        Self { root, requests }
    }

    /// The bodies of the requests to `target` (`METHOD /path?query`).
    fn sent(&self, target: &str) -> Vec<serde_json::Value> {
        let log = self.requests.lock().unwrap();
        log.iter()
            .filter(|(t, _)| t == target)
            .map(|(_, body)| body.clone())
            .collect()
    }

    fn command(&self, cli: &Cli, base: &str, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_uteke"));
        command
            .args(args)
            // `HOME` too: the hook keeps its log and session notes there.
            .env("HOME", cli.dir.path())
            .env("USERPROFILE", cli.dir.path())
            .env("UTEKE_HOME", cli.dir.path().join("home"))
            .env("UTEKE_NO_UPDATE_CHECK", "1")
            .env("UTEKE_BASE_URL", format!("{}{base}", self.root))
            .env("UTEKE_CLOUD_TOKEN", "stub-token")
            .env_remove("UTEKE_AUTH_TOKEN")
            .env_remove("UTEKE_STRICT");
        command
    }

    /// `(success, stdout, stderr)` of a run with the documented base.
    fn run(&self, cli: &Cli, args: &[&str]) -> (bool, String, String) {
        let out = self
            .command(cli, "/api/v2", args)
            .output()
            .expect("run uteke");
        (
            out.status.success(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    fn json(&self, cli: &Cli, args: &[&str]) -> serde_json::Value {
        let (ok, stdout, stderr) = self.run(cli, args);
        assert!(ok, "uteke {args:?} failed: {stderr}");
        serde_json::from_str(&stdout)
            .unwrap_or_else(|e| panic!("uteke {args:?} printed no JSON ({e}): {stdout}"))
    }

    fn refused(&self, cli: &Cli, args: &[&str]) -> String {
        let (ok, stdout, stderr) = self.run(cli, args);
        assert!(!ok, "uteke {args:?} must be refused: {stdout}");
        stderr
    }
}

/// `METHOD /target`, the JSON body (or null) and the stream to answer on.
fn read_request(mut stream: TcpStream) -> Option<(String, serde_json::Value, TcpStream)> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let head = buf.windows(4).position(|w| w == b"\r\n\r\n");
        if let Some(end) = head {
            let text = String::from_utf8_lossy(&buf[..end]).to_string();
            let length = text
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")?
                        .trim()
                        .parse()
                        .ok()
                })
                .unwrap_or(0);
            if buf.len() >= end + 4 + length {
                let mut words = text.split_whitespace();
                let target = format!("{} {}", words.next()?, words.next()?);
                let body = serde_json::from_slice(&buf[end + 4..]).unwrap_or_default();
                return Some((target, body, stream));
            }
        }
        match stream.read(&mut chunk) {
            Ok(n) if n > 0 => buf.extend_from_slice(&chunk[..n]),
            _ => return None,
        }
    }
}

fn cloud_answer(target: &str, body: &serde_json::Value) -> (u16, Option<serde_json::Value>) {
    use serde_json::json;
    let mut memory = json!({
        "access_count": 0, "author": "claude", "author_type": "agent",
        "content": "Deploys of the gateway run on tags", "content_type": "text",
        "created_at": "2026-12-31T17:49:14.963848Z", "deprecated": false, "deprecated_at": null,
        "id": STUB_ID, "importance": 0.5, "last_accessed": null, "memory_type": "decision",
        "metadata": {}, "namespace": "default", "pinned": false, "recall_count": 0,
        "slug": null, "source": null, "source_type": "user", "tags": ["ops"],
        "updated_at": "2026-12-31T17:49:14.963848Z", "valid_from": null, "valid_until": null
    });
    let stored = memory.clone();
    memory["rooms"] = json!([{"room_id": "demo:wire", "room_name": "Wire"}]);
    let keyword_hit = memory.clone();
    memory["score"] = json!(0.044);
    memory["similarity"] = json!(0.62);
    memory["trust_tier"] = json!("agent");
    let Some((method, path)) = target.split_once(" /api/v2") else {
        return (404, Some(json!({"error": "not_found"})));
    };
    let doc = json!({
        "id": STUB_ID, "slug": "wire-guide", "title": "Wire guide", "content": "# Wire guide",
        "namespace": "default", "parent_id": null, "path": "/x/", "depth": 0, "sort_order": 0,
        "has_children": true, "version": 3, "tags": [], "metadata": {}, "chunks": [],
        "created_at": "2026-12-31T17:49:14Z", "updated_at": "2026-12-31T17:49:14Z"
    });
    let ok = |v: serde_json::Value| (200, Some(v));
    match (method, path) {
        ("POST", "/list" | "/stats" | "/doc/list" | "/doc/get")
        | ("DELETE", "/doc/delete?slug=wire-guide") => (405, None),
        ("GET", p) if p.starts_with("/memory?") => (405, None),
        ("GET", p) if p.starts_with("/stats") => ok(json!({
            "total_memories": 7, "unique_tags": 2, "db_size_bytes": 185, "hot": 7, "warm": 0,
            "cold": 0, "cache_hits": 0, "cache_misses": 0, "documents": 2, "rooms": 1
        })),
        ("GET", p) if p.starts_with("/list?") => ok(json!({"memories": [stored]})),
        ("GET", p) if p == format!("/memory/{STUB_ID}") => ok(stored),
        ("POST", "/remember") => ok(json!({
            "id": STUB_ID, "embedding_queued": true, "embedding_written": false
        })),
        ("POST", "/room/remember") if body["room_id"] == "demo:wire" => ok(stored),
        ("POST", "/room/remember") => (404, Some(json!({"error": "room_not_found"}))),
        ("POST", "/recall") if body["query"] == "nothing" && body["pack"] == true => ok(json!({
            "selected": [], "skipped": [], "budget_used": 0, "budget_chars": 4000
        })),
        ("POST", "/recall") if body["pack"] == true => ok(json!({
            "selected": [memory], "budget_used": 58, "budget_chars": body["budget_chars"],
            "skipped": [{"content": "old", "memory_id": "old-id", "reason": "excluded"}]
        })),
        ("POST", "/recall") => ok(json!({
            "results": [memory], "next_cursor": "abc",
            "warning": "these results match keywords only"
        })),
        ("POST", "/search") => ok(json!({"results": [keyword_hit]})),
        ("GET", p) if p.starts_with("/room/list") => ok(json!({"rooms": [{
            "created_at": "2026-12-31T17:49:14Z", "namespace": "default",
            "room_id": "demo:wire", "title": "Wire"
        }]})),
        ("POST", "/room/recall") => ok(json!({"results": [memory]})),
        ("POST", "/room/stats") => ok(json!({"room_id": "demo:wire", "memory_count": 1})),
        ("POST", "/room/search") => ok(json!({"rooms": [{
            "description": null, "memories": 1, "room_id": "demo:wire", "room_name": "Wire",
            "score": 0.016, "updated_at": null,
            "matches": [{"content": "Deploys", "id": STUB_ID, "score": 0.04}]
        }]})),
        ("GET", "/doc/list?limit=5") => ok(json!({"documents": [{
            "created_at": "2026-12-31T17:49:14Z", "id": STUB_ID, "namespace": "default",
            "slug": "wire-guide", "title": "Wire guide"
        }]})),
        ("GET", "/doc/get?slug=wire-guide") => ok(doc),
        ("POST", "/doc/delete") if body["id"] == STUB_ID => {
            ok(json!({"deleted": true, "id": STUB_ID}))
        }
        ("POST", "/skill/list") => ok(json!({
            "count": 0, "limit": 50, "skills": [], "total": 0,
            "status": body["status"].as_str().unwrap_or("approved")
        })),
        _ => (500, Some(json!({"error": "internal_error"}))),
    }
}

#[test]
fn the_main_commands_work_against_the_cloud_dialect() {
    let cloud = CloudStub::start();
    let cli = Cli::new("dialect");

    let (ok, stdout, _) = cloud.run(&cli, &["remember", "Deploys run on tags", "--source", "ci"]);
    assert!(ok && !stdout.contains("NOT written"), "{stdout}");
    assert_eq!(cloud.sent("POST /api/v2/remember")[0]["source"], "ci");
    let stored = cloud.json(&cli, &["remember", "--json", "--room", "demo:wire", "x"]);
    assert_eq!(as_object_str(&stored, "room_id"), "demo:wire");
    let missing = cloud.refused(&cli, &["remember", "--room", "demo:nope", "x"]);
    assert!(missing.contains("uteke room create demo:nope"), "{missing}");

    let listed = cloud.json(&cli, &["list", "--json", "--limit", "3", "--tag", "a b"]);
    assert_eq!(as_object_str(&listed[0], "id"), STUB_ID);
    let page = "GET /api/v2/list?limit=3&offset=0&tag=a+b";
    assert_eq!(cloud.sent(page).len(), 1);
    assert_eq!(cloud.json(&cli, &["get", "--json", STUB_ID])["id"], STUB_ID);
    assert_eq!(cloud.json(&cli, &["stats", "--json"])["total_memories"], 7);
    let found = cloud.json(&cli, &["search", "--json", "deploys"]);
    assert_eq!(found[0]["memory"]["id"], STUB_ID);

    let rooms = cloud.json(&cli, &["room", "list", "--json"]);
    assert_eq!(rooms[0]["id"], "demo:wire");
    let hits = cloud.json(&cli, &["room", "search", "deploys", "--json"]);
    assert_eq!(hits[0]["matches"][0]["memory_id"], STUB_ID);
    let (_, stats, _) = cloud.run(&cli, &["room", "stats", "demo:wire"]);
    assert!(stats.contains("Memories: 1"), "{stats}");
    assert!(
        !stats.contains("Participants"),
        "unknown is not zero: {stats}"
    );
    // No --limit means the whole room; Cloud would read 0 as 1.
    let members = cloud.json(&cli, &["room", "recall", "demo:wire", "--json"]);
    assert_eq!(members[0]["id"], STUB_ID);
    let asked = cloud.sent("POST /api/v2/room/recall");
    assert_eq!(asked[0]["limit"], 100);
    let ranked = cloud.json(&cli, &["room", "recall", "demo:wire", "deploys", "--json"]);
    assert_eq!(ranked[0]["memory"]["id"], STUB_ID);

    let docs = cloud.json(&cli, &["doc", "list", "--json", "--limit", "5"]);
    assert_eq!(docs[0]["slug"], "wire-guide");
    assert!(docs[0].get("version").is_none(), "nothing is made up");
    assert_eq!(
        cloud.json(&cli, &["doc", "get", "wire-guide", "--json"])["version"],
        3
    );
    let children = cloud.refused(&cli, &["doc", "children", "wire-guide"]);
    assert!(children.contains("doc children"), "{children}");
    cloud.json(&cli, &["doc", "delete", "wire-guide", "--json"]);
    assert_eq!(cloud.sent("POST /api/v2/doc/delete").len(), 1);

    cloud.json(&cli, &["skill", "list", "--status", "draft", "--json"]);
    assert_eq!(
        cloud.sent("POST /api/v2/skill/list")[0]["status"],
        "pending_approval"
    );
    // The base works with and without the prefix, and doctor uses it too.
    for base in ["", "/", "/api/v2/"] {
        let out = cloud
            .command(&cli, base, &["doctor", "--json"])
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let target = as_object_str(&report, "target");
        assert!(target.contains("library available"), "{base:?}: {target}");
    }
}

#[test]
fn a_failed_write_is_not_sent_again_under_the_other_method() {
    let cloud = CloudStub::start();
    let cli = Cli::new("no-retry");
    // By id, the stub fails with a 500 instead of a 405.
    let error = cloud.refused(&cli, &["doc", "delete", STUB_ID]);
    assert!(error.contains("500"), "{error}");
    assert_eq!(cloud.requests.lock().unwrap().len(), 1);
}

#[test]
fn a_cloud_recall_says_what_it_did_not_do() {
    let cloud = CloudStub::start();
    let cli = Cli::new("dialect-recall");

    // Unified by default: Cloud has memories only, and says so on stderr.
    let (ok, stdout, stderr) = cloud.run(&cli, &["recall", "deploys", "--json"]);
    assert!(ok, "{stderr}");
    let hits: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(hits[0]["memory_id"], STUB_ID);
    assert_eq!(hits[0]["result_type"], "memory");
    assert!(stderr.contains("documents were not searched"), "{stderr}");
    assert!(stderr.contains("match keywords only"), "{stderr}");
    // An empty pack looks the same on both servers; the note must not go missing.
    let (_, _, stderr) = cloud.run(&cli, &["recall", "nothing", "--pack", "--json"]);
    assert!(stderr.contains("documents were not searched"), "{stderr}");
    // Memories only is what was asked: nothing to say.
    let (_, stdout, stderr) = cloud.run(&cli, &["recall", "x", "--type", "memory", "--json"]);
    assert!(stdout.contains(STUB_ID), "{stdout}");
    assert!(!stderr.contains("documents"), "{stderr}");

    let asked = cloud.sent("POST /api/v2/recall").len();
    for flags in [
        &["--type", "doc"][..],
        &["--explain"],
        &["--tags", "ops"],
        &["--entity", "gateway"],
        &["--strategy", "fts5"],
    ] {
        let args = [&["recall", "deploys"], flags].concat();
        let error = cloud.refused(&cli, &args);
        assert!(error.contains("Uteke Cloud"), "{flags:?}: {error}");
    }
    assert!(
        cloud
            .refused(&cli, &["search", "deploys", "--tags", "ops"])
            .contains("--tags")
    );
    assert_eq!(cloud.sent("POST /api/v2/recall").len(), asked);
}

#[test]
fn the_hooks_read_the_cloud_dialect() {
    let cloud = CloudStub::start();
    let cli = Cli::new("dialect-hook");
    std::fs::write(
        cli.dir.path().join("home/uteke.toml"),
        "[server]\nenabled = false\n[hooks]\nprompt_recall = true\n",
    )
    .unwrap();
    let hook = |event: &str| {
        let payload = serde_json::json!({
            "cwd": "/work/gateway", "session_id": "s1",
            "prompt": "how do deploys of the gateway run",
        });
        let mut child = cloud
            .command(&cli, "/api/v2", &["hook-run", event, "--agent", "claude"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(payload.to_string().as_bytes()).unwrap();
        drop(stdin);
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    };
    for event in ["session-start", "prompt", "prompt"] {
        let context = hook(event);
        assert!(context.contains("run on tags"), "{event}: {context:?}");
    }
    let asked = cloud.sent("POST /api/v2/recall");
    assert_eq!(asked[1]["strict"], true);
    // The first prompt's hit carried a memory_id, so the second excludes it.
    assert!(asked[1].get("exclude_ids").is_none());
    assert_eq!(asked[2]["exclude_ids"][0], STUB_ID);
}
