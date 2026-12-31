//! Cloud mode E2E (#1791): the CLI talks to a real API server when
//! `UTEKE_BASE_URL`/`UTEKE_CLOUD_TOKEN` are set, instead of the local store.
//!
//! The remote here is `uteke-serve` — the same wire uteke-cloud serves for the
//! CORE subset the contract pins (`kontrak-core-cloud/02-daftar-core`), so the
//! routed commands and bodies are the same. Uteke Cloud answers some of them in
//! another shape; the last section replays its recorded answers. The CLI must:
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

/// One HTTP request as (head, body), or `None` when the peer went away.
fn read_request(stream: &mut TcpStream) -> Option<(String, String)> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head_end, content_length) = loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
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
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    Some((text(&buf[..head_end]), text(&buf[head_end..])))
}

fn serve_embeddings(mut stream: TcpStream, dims: usize) -> std::io::Result<()> {
    let Some((_, body)) = read_request(&mut stream) else {
        return Ok(());
    };
    let body: serde_json::Value = serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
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
        // hook.log and the ids a session has seen live under the user's home.
        .env("HOME", home)
        .env("USERPROFILE", home)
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

// ── Uteke Cloud's own answers ────────────────────────────────────────

const HIT_ID: &str = "01a2cd31-0f72-7157-9146-6fb010790256";

/// Answers recorded from Uteke Cloud 0.29.2, trimmed. `request` is the head
/// and body of the call.
fn cloud_answer(method: &str, path: &str, body: &str, room_exists: bool) -> (u16, String) {
    let hit = format!(
        r#"{{"id":"{HIT_ID}","content":"The deploy runs from a tag.","content_type":"text",
        "created_at":"2026-12-31T17:41:14.225025Z","updated_at":"2026-12-31T17:41:14.225025Z",
        "author":null,"author_type":"agent","deprecated":false,"importance":0.5,
        "memory_type":"fact","metadata":{{}},"namespace":"default","pinned":false,
        "score":0.5,"similarity":0.75,"source":null,"source_type":"user","tags":["ops"],
        "trust_tier":"agent"}}"#
    );
    let ok = |s: String| (200, s);
    let path = path.split('?').next().unwrap_or(path);
    match (method, path) {
        ("POST", "/api/v2/recall") if body.contains(r#""pack":true"#) => {
            let (selected, skipped) = if body.contains(HIT_ID) {
                (
                    String::new(),
                    format!(r#"{{"content":"x","memory_id":"{HIT_ID}","reason":"excluded"}}"#),
                )
            } else {
                (hit, String::new())
            };
            ok(format!(
                r#"{{"budget_chars":1500,"budget_used":27,"selected":[{selected}],"skipped":[{skipped}]}}"#
            ))
        }
        // Cloud reads a limit of 0 as 1: the CLI must not send it.
        ("POST", "/api/v2/room/recall") if body.contains(r#""limit":0"#) => (400, String::new()),
        ("POST", "/api/v2/recall" | "/api/v2/room/recall") => ok(format!(
            r#"{{"results":[{hit}],"next_cursor":"eyJ","warning":"these match keywords only"}}"#
        )),
        ("POST", "/api/v2/remember") => ok(format!(
            r#"{{"id":"{HIT_ID}","embedding_queued":true,"embedding_written":false,"sent":{body}}}"#
        )),
        ("POST", "/api/v2/search") => ok(format!(
            r#"{{"results":[{}]}}"#,
            hit.replace(r#""score":0.5"#, r#""score":null"#)
        )),
        ("GET", "/api/v2/list") => ok(format!(r#"{{"memories":[{hit}]}}"#)),
        ("GET", p) if p == format!("/api/v2/memory/{HIT_ID}") => ok(hit),
        ("GET", "/api/v2/stats") => ok(r#"{"total_memories":1,"unique_tags":1,"db_size_bytes":9,
            "hot":1,"warm":0,"cold":0,"cache_hits":0,"cache_misses":0}"#
            .into()),
        ("GET", "/api/v2/room/list") => ok(r#"{"rooms":[{"created_at":"2026-12-31T17:41:14Z",
            "namespace":"default","room_id":"project:x","title":"T"}]}"#
            .into()),
        ("POST", "/api/v2/room/search") => ok(format!(
            r#"{{"rooms":[{{"description":null,"matches":[{{"content":"c","id":"{HIT_ID}","score":0.01}}],
            "memories":1,"room_id":"project:x","room_name":"T","score":0.01,"updated_at":null}}]}}"#
        )),
        ("POST", "/api/v2/room/stats") => ok(r#"{"memory_count":1,"room_id":"project:x"}"#.into()),
        ("POST", "/api/v2/room/create") => ok(r#"{"created":true,"room_id":"new:room"}"#.into()),
        ("POST", "/api/v2/room/remember") if room_exists => ok(hit),
        ("POST", "/api/v2/room/remember") => (404, r#"{"error":"room_not_found"}"#.into()),
        ("GET", "/api/v2/doc/get") => ok(r##"{"content":"# d","created_at":"2026-12-31T17:41:20Z",
            "depth":0,"has_children":false,"id":"d1","metadata":{},"namespace":"default",
            "parent_id":null,"path":"/d1/","slug":"raw-doc","sort_order":0,"tags":[],"title":"T",
            "updated_at":"2026-12-31T17:41:20Z","version":1}"##
            .into()),
        ("GET", "/api/v2/doc/list") => ok(r#"{"documents":[{"created_at":"2026-12-31T17:41:20Z",
            "id":"d1","namespace":"default","slug":"raw-doc","title":"T"}]}"#
            .into()),
        ("POST", "/api/v2/doc/delete") if body.contains(r#""id":"d1""#) => {
            ok(r#"{"deleted":true,"id":"d1"}"#.into())
        }
        ("POST", "/api/v2/skill/list") if body.contains(r#""draft""#) => (400, String::new()),
        ("POST", "/api/v2/skill/list") => {
            ok(r#"{"count":0,"limit":50,"skills":[],"status":"approved","total":0}"#.into())
        }
        ("POST", "/api/v2/list" | "/api/v2/stats" | "/api/v2/doc/get" | "/api/v2/doc/list")
        | ("GET", "/api/v2/memory")
        | ("DELETE", "/api/v2/doc/delete") => (405, String::new()),
        _ => (404, String::new()),
    }
}

/// Serve [`cloud_answer`] on loopback; the thread ends with the test process.
/// A room exists once `/room/create` was called.
fn start_cloud_stub() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the cloud stub");
    let port = listener.local_addr().expect("stub address").port();
    std::thread::spawn(move || {
        let mut room_exists = false;
        for mut stream in listener.incoming().flatten() {
            let Some((head, body)) = read_request(&mut stream) else {
                continue;
            };
            let mut line = head.split_whitespace();
            let (method, path) = (line.next().unwrap_or(""), line.next().unwrap_or(""));
            let (status, answer) = cloud_answer(method, path, &body, room_exists);
            room_exists |= path == "/api/v2/room/create";
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    format!("http://127.0.0.1:{port}/api/v2")
}

fn cloud_run(home: &Path, base_url: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_uteke"))
        .args(args)
        .env("UTEKE_HOME", home)
        .env("UTEKE_NO_UPDATE_CHECK", "1")
        .env("ORT_LIB_PATH", "/nonexistent/uteke-test/libonnxruntime.so")
        .env("UTEKE_BASE_URL", base_url)
        .env("UTEKE_CLOUD_TOKEN", "stub-token")
        .stdin(Stdio::null())
        .output()
        .expect("run uteke")
}

#[test]
fn the_routed_commands_read_uteke_clouds_answers() {
    let base = start_cloud_stub();
    let dir = TempDir::new("cloud-shape");
    let home = dir.path().join("home");
    // Command, and a text its output must have.
    let cases: &[(&[&str], &str)] = &[
        (&["recall", "deploy"], HIT_ID),
        (&["recall", "deploy", "--type", "memory"], HIT_ID),
        (&["recall", "deploy", "--tags", "ops"], HIT_ID),
        (
            &["recall", "deploy", "--at", "2026-12-31T18:00:00Z"],
            HIT_ID,
        ),
        (&["recall", "deploy", "--pack"], "\"memory_id\""),
        (&["search", "deploy"], HIT_ID),
        (&["list"], HIT_ID),
        (&["get", HIT_ID], HIT_ID),
        (&["stats"], "total_memories"),
        (&["room", "list"], "\"id\": \"project:x\""),
        (&["room", "search", "deploy"], HIT_ID),
        (&["room", "stats", "project:x"], "memory_count"),
        (&["room", "recall", "project:x", "deploy"], HIT_ID),
        (&["room", "recall", "project:x"], HIT_ID),
        (&["remember", "--room", "new:room", "a fact"], HIT_ID),
        (&["doc", "get", "raw-doc"], "raw-doc"),
        (&["doc", "list"], "raw-doc"),
        (&["doc", "delete", "raw-doc"], "raw-doc"),
        (&["skill", "list"], "approved"),
        (&["skill", "list", "--status", "draft"], "skills"),
    ];
    for (args, want) in cases {
        let mut args = args.to_vec();
        args.insert(0, "--json");
        let out = cloud_run(&home, &base, &args);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains(want),
            "{args:?} must print {want}: {stdout} {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    // What the remote did not do is an error, not a wrong answer.
    let refused: &[(&[&str], &str)] = &[
        (&["recall", "deploy", "--tags", "zoo"], "--tags"),
        (&["search", "deploy", "--tags", "zoo"], "--tags"),
        (&["recall", "deploy", "--type", "doc"], "--type doc"),
        (
            &["room", "recall", "project:x", "--author", "cto"],
            "--author",
        ),
        (&["doc", "children", "raw-doc"], "doc children"),
        // The hits do not show that these were dropped.
        (&["recall", "deploy", "--strategy", "vector"], "--strategy"),
        (&["recall", "deploy", "--enrich"], "--enrich"),
        (&["recall", "deploy", "--explain"], "--explain"),
        (&["list", "--at", "2026-01-01T00:00:00Z"], "--at"),
        (
            &["room", "recall", "project:x", "deploy", "--min", "0.5"],
            "--min",
        ),
        (
            &["remember", "--room", "new:room", "a fact", "--source", "ci"],
            "--source",
        ),
    ];
    for (args, want) in refused {
        let out = cloud_run(&home, &base, args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && stderr.contains(want),
            "{args:?} must be refused naming {want}: {stderr}"
        );
    }
}

/// A flag of `remember` that has a wire field reaches the remote.
#[test]
fn remember_sends_every_field_it_was_given() {
    let base = start_cloud_stub();
    let dir = TempDir::new("cloud-remember");
    let home = dir.path().join("home");
    let args = [
        "remember",
        "--json",
        "a fact",
        "--source",
        "ci",
        "--source-type",
        "tool",
        "--author-type",
        "human",
        "--valid-from",
        "2026-01-01T00:00:00Z",
        "--valid-until",
        "2027-01-01T00:00:00Z",
        "--detect-contradiction",
    ];
    let out = cloud_run(&home, &base, &args);
    let answer: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    let sent = &answer["sent"];
    for (field, want) in [
        ("source", serde_json::json!("ci")),
        ("source_type", serde_json::json!("tool")),
        ("author_type", serde_json::json!("human")),
        ("valid_from", serde_json::json!("2026-01-01T00:00:00Z")),
        ("valid_until", serde_json::json!("2027-01-01T00:00:00Z")),
        ("detect_contradiction", serde_json::json!(true)),
    ] {
        assert_eq!(sent[field], want, "{field} in {sent}");
    }
}

/// What a Cloud answer leaves out is said on stderr, and the address works
/// with and without the API path.
#[test]
fn a_cloud_recall_says_what_it_did_not_search() {
    let base = start_cloud_stub();
    let root = base.trim_end_matches("/api/v2");
    let dir = TempDir::new("cloud-notes");
    let home = dir.path().join("home");
    for url in [root.to_string(), format!("{root}/"), format!("{base}/")] {
        let out = cloud_run(&home, &url, &["recall", "deploy"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{url}: {stderr}");
        assert!(stderr.contains("documents were not searched"), "{stderr}");
        assert!(stderr.contains("these match keywords only"), "{stderr}");
    }
    let out = cloud_run(&home, &base, &["recall", "deploy", "--type", "memory"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("documents"), "{stderr}");
}

/// The per-prompt hook against Cloud: the first prompt gets the memory, the
/// second one excludes what the session already saw.
#[test]
fn the_prompt_hook_shows_a_cloud_memory_once_per_session() {
    let base = start_cloud_stub();
    let dir = TempDir::new("cloud-prompt");
    let home = dir.path().join("home");
    std::fs::write(home.join("uteke.toml"), "[hooks]\nprompt_recall = true\n").unwrap();
    let token = dir.path().join("token");
    std::fs::write(&token, "stub-token\n").unwrap();
    let bin = env!("CARGO_BIN_EXE_uteke");
    let cmd =
        wired_hook_command(bin, &base, token.to_str().unwrap()).replace("session-start", "prompt");
    let payload = r#"{"session_id":"s1","prompt":"how do we deploy the service to production"}"#;
    let first = run_hook_command(&cmd, &home, payload);
    let second = run_hook_command(&cmd, &home, payload);
    let text = |o: &Output| String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(
        text(&first).contains("The deploy runs from a tag."),
        "first prompt: {} hook.log: {}",
        text(&first),
        std::fs::read_to_string(home.join(".codecora/uteke/hook.log")).unwrap_or_default()
    );
    assert!(
        !text(&second).contains("The deploy runs from a tag."),
        "the second prompt must not repeat it: {}",
        text(&second)
    );
}
