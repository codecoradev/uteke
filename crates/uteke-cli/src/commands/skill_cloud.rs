//! `uteke skill push` and `uteke skill pull`: move a skill package between
//! this machine and Uteke Cloud (contract Amendment 5).
//!
//! Neither command opens the local store. They talk to the remote named by
//! `UTEKE_BASE_URL` and `UTEKE_CLOUD_TOKEN` (the same pair as cloud mode,
//! #1791), and `--store` makes no difference to them.
//!
//! - **push** reads every skill package under a directory, lints it with the
//!   local rules, and uploads it with `POST /skill/upload`. Cloud answers with
//!   the package hash it computed; it must equal the hash computed here, or
//!   the two sides do not agree on the bytes and the command fails. A push
//!   always creates a draft version: approval stays a decision made in Cloud.
//! - **pull** reads the approved version of one skill (`POST /skill/show`,
//!   then `POST /skill/file` for each file of its manifest), checks that the
//!   package hash of what it received equals `approved_hash`, and only then
//!   writes the directory. A hash that does not match writes nothing.
//!
//! `/skill/upload` and `/skill/file` are LAB routes served by Uteke Cloud only
//! (`kontrak-core-cloud`), so these two commands have no local counterpart.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use uteke_core::skill_package::{
    PackageFile, Severity, SkillPackage, discover_skills, is_valid, is_valid_slug, lint_skill,
    package_hash, read_package,
};

use super::{BASE_URL_ENV, TOKEN_ENV, build_client, env, parse_json_value};
use crate::cli::{Cli, SkillCommands};
use crate::output;

#[path = "skill_install.rs"]
mod install;

/// Whether the command moves skill packages and needs no local store.
pub(crate) fn handles(command: &SkillCommands) -> bool {
    matches!(
        command,
        SkillCommands::Push { .. }
            | SkillCommands::Pull { .. }
            | SkillCommands::Outdated { .. }
            | SkillCommands::Update { .. }
            | SkillCommands::Rollback { .. }
    )
}

/// The remote's base URL, trailing slash removed. Both variables are
/// required: without a remote there is nothing to do.
fn remote() -> Result<String, String> {
    let base = env(BASE_URL_ENV).ok_or_else(|| {
        format!(
            "{BASE_URL_ENV} is not set: this command talks to Uteke Cloud. \
             Set it to the API base (for Uteke Cloud, https://uteke.app/api/v2) and set \
             {TOKEN_ENV} to your key."
        )
    })?;
    if env(TOKEN_ENV).is_none() {
        return Err(format!(
            "{TOKEN_ENV} is not set: the remote would refuse the request. Set it to your key."
        ));
    }
    Ok(base.trim_end_matches('/').to_string())
}

pub(crate) fn run(cli: &Cli, command: &SkillCommands) -> Result<(), String> {
    // The only one that is local: it swaps two directories.
    if let SkillCommands::Rollback { slug, dir } = command {
        return install::rollback(cli, slug, Path::new(dir));
    }
    let base = remote()?;
    let client = build_client()?;
    match command {
        SkillCommands::Push { dir, dry_run } => push(cli, &client, &base, Path::new(dir), *dry_run),
        SkillCommands::Pull { slug, dir, force } => {
            pull(cli, &client, &base, slug, Path::new(dir), *force)
        }
        SkillCommands::Outdated { dir } => install::outdated(cli, &client, &base, Path::new(dir)),
        SkillCommands::Update {
            slugs,
            all,
            dir,
            force,
            dry_run,
        } => install::update(
            cli,
            &client,
            &base,
            Path::new(dir),
            &install::UpdateOptions {
                slugs,
                all: *all,
                force: *force,
                dry_run: *dry_run,
            },
        ),
        _ => Err("not a Cloud skill command".to_string()),
    }
}

// ── push ──────────────────────────────────────────────────────────────────

/// What one skill directory came to.
struct PushOutcome {
    /// A version was created (not a dry run, not unchanged, not a failure).
    uploaded: bool,
    line: String,
    ok: bool,
    detail: Value,
}

/// The `POST /skill/upload` body for a package: `SKILL.md` as `content`, every
/// other file as text in `files`. A file that is not UTF-8 cannot travel (Cloud
/// stores text only), so it is refused here with its path rather than sent
/// and refused remotely with a less helpful message.
fn upload_body(pkg: &SkillPackage) -> Result<Value, String> {
    let mut content = None;
    let mut files = Vec::new();
    for f in &pkg.files {
        let text = std::str::from_utf8(&f.bytes)
            .map_err(|_| format!("{}: not UTF-8 text; Cloud stores text files only", f.path))?;
        if f.path == "SKILL.md" {
            content = Some(text.to_string());
        } else {
            files.push(json!({"path": f.path, "content": text}));
        }
    }
    let content = content.ok_or("no SKILL.md at the package root")?;
    Ok(json!({"slug": pkg.slug, "content": content, "files": files}))
}

/// Whether Cloud already holds these exact bytes as the version in force or as
/// a version waiting for review (a read; any failure answers `false`, and the
/// upload then decides). Pushing the same package again would only add a
/// version that archives the one waiting.
fn already_there(client: &reqwest::blocking::Client, base: &str, slug: &str, hash: &str) -> bool {
    let Ok(resp) = client
        .post(format!("{base}/skill/show"))
        .json(&json!({"slug": slug}))
        .send()
    else {
        return false;
    };
    let Ok(detail) = parse_json_value(resp) else {
        return false;
    };
    let in_force = detail["current"]["hash"].as_str() == Some(hash);
    let waiting = detail["versions"].as_array().is_some_and(|v| {
        v.iter()
            .any(|x| x["hash"].as_str() == Some(hash) && x["status"].as_str() == Some("draft"))
    });
    in_force || waiting
}

fn push_one(
    client: &reqwest::blocking::Client,
    base: &str,
    dir: &Path,
    dry_run: bool,
) -> PushOutcome {
    let fail = |slug: &str, why: String| PushOutcome {
        line: format!("  failed    {slug:<28} {why}"),
        uploaded: false,
        ok: false,
        detail: json!({"slug": slug, "ok": false, "error": why}),
    };
    let slug = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("?")
        .to_string();
    let pkg = match read_package(dir) {
        Ok(p) => p,
        Err(r) => return fail(&slug, r.reason),
    };
    let skill_md = pkg
        .files
        .iter()
        .find(|f| f.path == "SKILL.md")
        .map(|f| String::from_utf8_lossy(&f.bytes).into_owned())
        .unwrap_or_default();
    let (_, issues) = lint_skill(&pkg.slug, &skill_md);
    if !is_valid(&issues) {
        let first = issues
            .iter()
            .find(|i| i.severity == Severity::Error)
            .map_or_else(|| "invalid".to_string(), |i| i.message.clone());
        return fail(&pkg.slug, format!("invalid SKILL.md: {first}"));
    }
    let body = match upload_body(&pkg) {
        Ok(b) => b,
        Err(e) => return fail(&pkg.slug, e),
    };
    let short = output::char_prefix(uteke_core::skill_package::hash_hex(&pkg.hash), 12).to_string();
    if already_there(client, base, &pkg.slug, &pkg.hash) {
        return PushOutcome {
            uploaded: false,
            line: format!("  unchanged {:<28} {short}  already in Cloud", pkg.slug),
            ok: true,
            detail: json!({"slug": pkg.slug, "ok": true, "unchanged": true, "hash": pkg.hash}),
        };
    }
    if dry_run {
        return PushOutcome {
            uploaded: false,
            line: format!(
                "  would push {:<27} {short}  {} file(s)",
                pkg.slug,
                pkg.files.len()
            ),
            ok: true,
            detail: json!({"slug": pkg.slug, "ok": true, "dry_run": true, "hash": pkg.hash}),
        };
    }
    let resp = match client
        .post(format!("{base}/skill/upload"))
        .json(&body)
        .send()
    {
        Ok(r) => r,
        Err(e) => return fail(&pkg.slug, format!("Cloud error: {e}")),
    };
    let data = match parse_json_value(resp) {
        Ok(d) => d,
        Err(e) => return fail(&pkg.slug, e),
    };
    let remote_hash = data["hash"].as_str().unwrap_or_default();
    if remote_hash != pkg.hash {
        return fail(
            &pkg.slug,
            format!(
                "Cloud computed package hash {remote_hash} but these files hash to {}; \
                 the two sides do not agree on the bytes, so the upload cannot be approved \
                 against this package",
                pkg.hash
            ),
        );
    }
    let version = data["version"].as_i64().unwrap_or(0);
    let status = data["status"].as_str().unwrap_or("pending_approval");
    PushOutcome {
        uploaded: true,
        line: format!(
            "  pushed    {:<28} v{version} {status}  {short}  {} file(s)",
            pkg.slug,
            pkg.files.len()
        ),
        ok: true,
        detail: json!({
            "slug": pkg.slug, "ok": true, "version": version, "status": status,
            "hash": pkg.hash, "skill_status": data["skill_status"], "issues": data["issues"],
        }),
    }
}

fn push(
    cli: &Cli,
    client: &reqwest::blocking::Client,
    base: &str,
    dir: &Path,
    dry_run: bool,
) -> Result<(), String> {
    let found = discover_skills(dir)?;
    if found.skills.is_empty() {
        return Err(format!(
            "no skill (a directory with SKILL.md) under {}",
            dir.display()
        ));
    }
    let outcomes: Vec<PushOutcome> = found
        .skills
        .iter()
        .map(|d| push_one(client, base, d, dry_run))
        .collect();
    let failed = outcomes.iter().filter(|o| !o.ok).count();
    if cli.json {
        output::print_json(&json!({
            "dry_run": dry_run,
            "skills": outcomes.iter().map(|o| o.detail.clone()).collect::<Vec<_>>(),
            "failed": failed,
        }));
    } else {
        for o in &outcomes {
            println!("{}", o.line);
        }
        if outcomes.iter().any(|o| o.uploaded) {
            println!(
                "A push creates a draft: an admin approves it in Cloud before agents load it."
            );
        }
        for w in &found.warnings {
            eprintln!("warning: {w}");
        }
    }
    if failed > 0 {
        return Err(format!("{failed} skill(s) not pushed"));
    }
    Ok(())
}

// ── pull ──────────────────────────────────────────────────────────────────

/// A path from the remote's manifest, checked before it touches the disk:
/// relative, `/` separated, no `..`, no empty or `.` component, no backslash.
fn safe_rel_path(path: &str) -> Result<PathBuf, String> {
    // Split by hand: `Path::components` quietly normalises `a//b` and `a/./b`,
    // and the package hash covers the path string exactly as it is.
    let unsafe_path = || format!("unsafe path in the manifest: {path:?}");
    if path.is_empty() || path.contains('\\') || path.contains('\0') || path.starts_with('/') {
        return Err(unsafe_path());
    }
    let mut out = PathBuf::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(unsafe_path());
        }
        out.push(part);
    }
    Ok(out)
}

/// Check the files received against the hash the remote says is approved.
fn verify(files: &[PackageFile], approved_hash: &str) -> Result<(), String> {
    let got = package_hash(files);
    if got == approved_hash {
        Ok(())
    } else {
        Err(format!(
            "the files received hash to {got}, not to the approved {approved_hash}; \
             nothing was written"
        ))
    }
}

/// Write the package to `target`. The files go to a sibling directory first
/// and are moved into place, so a failure half way leaves no half-written
/// skill. An existing `target` is replaced only with `force`, and only when it
/// looks like a skill (it holds a `SKILL.md`) or is empty; it is kept aside until
/// the new one is in place and put back if the move fails. After that it moves
/// to `keep`, in place of what is there, or is deleted without one.
fn write_package(
    target: &Path,
    files: &[PackageFile],
    force: bool,
    keep: Option<&Path>,
) -> Result<(), String> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    let replacing = target.exists();
    if replacing {
        let empty = fs::read_dir(target)
            .map(|mut d| d.next().is_none())
            .unwrap_or(false);
        if !force {
            return Err(format!(
                "{} already exists; pass --force to replace it",
                target.display()
            ));
        }
        if !empty && !target.join("SKILL.md").is_file() {
            return Err(format!(
                "{} exists and is not a skill directory (no SKILL.md); not replacing it",
                target.display()
            ));
        }
    }
    let staging = tempfile::Builder::new()
        .prefix(".uteke-pull-")
        .tempdir_in(parent)
        .map_err(|e| format!("cannot stage in {}: {e}", parent.display()))?;
    for f in files {
        let rel = safe_rel_path(&f.path)?;
        let dest = staging.path().join(rel);
        if let Some(dir) = dest.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        fs::write(&dest, &f.bytes).map_err(|e| format!("cannot write {}: {e}", dest.display()))?;
    }
    // The old skill is moved aside, not deleted, until the new one is in place:
    // if the move fails the old one goes back, so a failed pull never loses a
    // skill the user may have edited.
    let backup = if replacing {
        let b = tempfile::Builder::new()
            .prefix(".uteke-old-")
            .tempdir_in(parent)
            .map_err(|e| format!("cannot stage in {}: {e}", parent.display()))?
            .keep();
        // Only the unique name is wanted; renaming onto an existing directory
        // fails on Windows, so the placeholder goes first.
        let _ = fs::remove_dir(&b);
        fs::rename(target, &b).map_err(|e| {
            let _ = fs::remove_dir_all(&b);
            format!("cannot replace {}: {e}", target.display())
        })?;
        Some(b)
    } else {
        None
    };
    let staged = staging.keep();
    if let Err(e) = fs::rename(&staged, target) {
        let _ = fs::remove_dir_all(&staged);
        if let Some(b) = &backup {
            let _ = fs::remove_dir(target);
            let _ = fs::rename(b, target);
        }
        return Err(format!(
            "cannot move the skill into {}: {e}",
            target.display()
        ));
    }
    match (backup, keep) {
        (Some(b), Some(keep)) => {
            let _ = fs::remove_dir_all(keep);
            fs::rename(&b, keep).map_err(|e| {
                format!(
                    "the new version is in place, but the one it replaced stayed in {}: {e}",
                    b.display()
                )
            })
        }
        (Some(b), None) => {
            let _ = fs::remove_dir_all(b);
            Ok(())
        }
        (None, _) => Ok(()),
    }
}

/// `POST {base}{path}` with a JSON body.
fn post(
    client: &reqwest::blocking::Client,
    base: &str,
    path: &str,
    body: &Value,
) -> Result<Value, String> {
    let resp = client
        .post(format!("{base}{path}"))
        .json(body)
        .send()
        .map_err(|e| format!("Cloud error: {e}"))?;
    parse_json_value(resp)
}

/// The approved version of `slug`: its package hash, its version number and
/// its files, whose hash was checked against the approved one.
fn fetch_approved(
    client: &reqwest::blocking::Client,
    base: &str,
    slug: &str,
) -> Result<(String, Option<i64>, Vec<PackageFile>), String> {
    let detail = post(client, base, "/skill/show", &json!({"slug": slug}))?;
    let approved = detail["approved_hash"].as_str().ok_or_else(|| {
        format!(
            "{slug} has no approved version: an admin approves a pushed draft in Cloud before \
             it can be pulled"
        )
    })?;
    // `approved_hash`, `current` and `/skill/file` all describe the version in
    // force. If Cloud ever names another hash for `current`, the files below
    // would not be the approved ones, so stop with a clear reason.
    if let Some(current) = detail["current"]["hash"].as_str()
        && current != approved
    {
        return Err(format!(
            "the version in force of {slug} is {current}, not the approved {approved}; \
             nothing was written"
        ));
    }
    let manifest = detail["current"]["files"]
        .as_array()
        .or_else(|| detail["files"].as_array())
        .ok_or("the answer for the skill lists no files")?;
    let mut files = Vec::with_capacity(manifest.len());
    for entry in manifest {
        let path = entry["path"]
            .as_str()
            .ok_or("a file in the manifest has no path")?;
        safe_rel_path(path)?;
        let file = post(
            client,
            base,
            "/skill/file",
            &json!({"slug": slug, "path": path}),
        )?;
        let text = file["content"]
            .as_str()
            .ok_or_else(|| format!("{path}: the answer carries no content"))?;
        files.push(PackageFile {
            path: path.to_string(),
            bytes: text.as_bytes().to_vec(),
        });
    }
    verify(&files, approved)?;
    Ok((
        approved.to_string(),
        detail["current"]["version"].as_i64(),
        files,
    ))
}

fn pull(
    cli: &Cli,
    client: &reqwest::blocking::Client,
    base: &str,
    slug: &str,
    dir: &Path,
    force: bool,
) -> Result<(), String> {
    if !is_valid_slug(slug) {
        return Err(format!(
            "'{slug}' is not a skill slug (lower-case letters, digits and single hyphens)"
        ));
    }
    let (now, files, written) = install::install(client, base, dir, slug, force)?;
    let hash = now.hash.as_deref().unwrap_or_default();
    let target = dir.join(slug);
    if cli.json {
        output::print_json(&json!({
            "slug": slug, "hash": hash, "version": now.version, "files": files,
            "path": target.display().to_string(), "written": written,
        }));
    } else if written {
        println!(
            "Pulled {slug}@{} ({files} file(s)) into {}",
            install::short(hash),
            target.display()
        );
    } else {
        println!(
            "{slug}@{} is already in {}",
            install::short(hash),
            target.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn pf(path: &str, text: &str) -> PackageFile {
        PackageFile {
            path: path.to_string(),
            bytes: text.as_bytes().to_vec(),
        }
    }

    #[test]
    fn rejects_paths_that_could_leave_the_target() {
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../../x",
            "a//b",
            "./a",
            "a\\b",
            "a/./b",
        ] {
            assert!(safe_rel_path(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            safe_rel_path("references/api.md").unwrap(),
            PathBuf::from("references/api.md")
        );
    }

    #[test]
    fn verify_accepts_only_the_approved_hash() {
        let files = vec![pf("SKILL.md", "---\nname: a\n---\n"), pf("x.md", "x")];
        let hash = package_hash(&files);
        assert!(verify(&files, &hash).is_ok());
        let err = verify(&files, "sha256:00").unwrap_err();
        assert!(err.contains("nothing was written"), "{err}");
    }

    #[test]
    fn upload_body_splits_skill_md_from_the_other_files() {
        let pkg = SkillPackage {
            slug: "deploy".to_string(),
            dir: PathBuf::from("deploy"),
            files: vec![pf("SKILL.md", "top"), pf("references/a.md", "ref")],
            hash: String::new(),
        };
        let body = upload_body(&pkg).unwrap();
        assert_eq!(body["slug"], "deploy");
        assert_eq!(body["content"], "top");
        assert_eq!(body["files"].as_array().unwrap().len(), 1);
        assert_eq!(body["files"][0]["path"], "references/a.md");
        assert_eq!(body["files"][0]["content"], "ref");
    }

    #[test]
    fn upload_body_refuses_a_binary_file_with_its_path() {
        let pkg = SkillPackage {
            slug: "deploy".to_string(),
            dir: PathBuf::from("deploy"),
            files: vec![
                pf("SKILL.md", "top"),
                PackageFile {
                    path: "logo.png".to_string(),
                    bytes: vec![0x89, 0x50, 0xff, 0xfe],
                },
            ],
            hash: String::new(),
        };
        let err = upload_body(&pkg).unwrap_err();
        assert!(err.contains("logo.png"), "{err}");
    }

    #[test]
    fn write_package_stages_then_moves_and_keeps_the_hash() {
        let root = tempfile::tempdir().unwrap();
        let files = vec![pf("SKILL.md", "a"), pf("references/x.md", "b")];
        let target = root.path().join("deploy");
        write_package(&target, &files, false, None).unwrap();
        // The directory round trips to the same package hash.
        let back = read_package(&target).unwrap();
        assert_eq!(back.hash, package_hash(&files));
        // No staging directory is left behind.
        let left: Vec<_> = fs::read_dir(root.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(left, vec!["deploy".to_string()]);
    }

    #[test]
    fn write_package_refuses_an_existing_target_without_force() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("deploy");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("SKILL.md"), "old").unwrap();
        let err = write_package(&target, &[pf("SKILL.md", "new")], false, None).unwrap_err();
        assert!(err.contains("--force"), "{err}");
        assert_eq!(fs::read_to_string(target.join("SKILL.md")).unwrap(), "old");
        write_package(&target, &[pf("SKILL.md", "new")], true, None).unwrap();
        assert_eq!(fs::read_to_string(target.join("SKILL.md")).unwrap(), "new");
        // The old skill was kept aside only while the swap ran: nothing is left.
        let left: Vec<_> = fs::read_dir(root.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(left, vec!["deploy".to_string()]);
    }

    #[test]
    fn force_does_not_replace_a_directory_that_is_not_a_skill() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("deploy");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("notes.txt"), "mine").unwrap();
        let err = write_package(&target, &[pf("SKILL.md", "new")], true, None).unwrap_err();
        assert!(err.contains("not a skill directory"), "{err}");
        assert_eq!(
            fs::read_to_string(target.join("notes.txt")).unwrap(),
            "mine"
        );
    }

    /// A one-thread HTTP server answering each request with `answer(path,
    /// body)`; returns its base URL. Lives until the process ends.
    pub(super) fn mock_cloud(answer: impl Fn(&str, Value) -> Value + Send + 'static) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head_end, len) = loop {
                    let n = stream.read(&mut chunk).unwrap_or(0);
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        break (i + 4, len);
                    }
                    if n == 0 {
                        break (buf.len(), 0);
                    }
                };
                while buf.len() < head_end + len {
                    let n = stream.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                let body: Value = serde_json::from_slice(&buf[head_end..]).unwrap_or(Value::Null);
                let out = answer(&path, body).to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
                    out.len()
                );
            }
        });
        base
    }

    pub(super) fn client() -> reqwest::blocking::Client {
        reqwest::blocking::Client::new()
    }

    pub(super) fn cli() -> Cli {
        use clap::Parser;
        Cli::parse_from(["uteke", "--json", "skill", "list"])
    }

    /// The answers of a Cloud holding one approved skill with two files.
    fn cloud_with(files: Vec<PackageFile>, approved_hash: String) -> String {
        mock_cloud(move |path, body| match path {
            "/skill/show" => json!({
                "slug": "deploy",
                "approved_hash": approved_hash,
                "current": {"files": files.iter()
                    .map(|f| json!({"path": f.path, "bytes": f.bytes.len(), "indexed": true}))
                    .collect::<Vec<_>>()},
            }),
            "/skill/file" => {
                let want = body["path"].as_str().unwrap_or("");
                let f = files.iter().find(|f| f.path == want).unwrap();
                json!({"path": want, "content": String::from_utf8_lossy(&f.bytes)})
            }
            other => panic!("unexpected request {other}"),
        })
    }

    #[test]
    fn pull_writes_a_package_whose_hash_is_the_approved_one() {
        let files = vec![
            pf("SKILL.md", "---\nname: deploy\n---\nbody\n"),
            pf("references/a.md", "ref"),
        ];
        let base = cloud_with(files.clone(), package_hash(&files));
        let out = tempfile::tempdir().unwrap();
        pull(&cli(), &client(), &base, "deploy", out.path(), false).unwrap();
        let back = read_package(&out.path().join("deploy")).unwrap();
        assert_eq!(back.hash, package_hash(&files));
    }

    #[test]
    fn pull_writes_nothing_when_the_hash_does_not_match() {
        let files = vec![pf("SKILL.md", "---\nname: deploy\n---\nbody\n")];
        let base = cloud_with(files, "sha256:deadbeef".to_string());
        let out = tempfile::tempdir().unwrap();
        let err = pull(&cli(), &client(), &base, "deploy", out.path(), false).unwrap_err();
        assert!(err.contains("nothing was written"), "{err}");
        assert!(!out.path().join("deploy").exists());
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    }

    #[test]
    fn pull_refuses_a_manifest_path_that_leaves_the_directory() {
        let files = vec![pf("SKILL.md", "x"), pf("../evil.md", "y")];
        let base = cloud_with(files.clone(), package_hash(&files));
        let out = tempfile::tempdir().unwrap();
        let err = pull(&cli(), &client(), &base, "deploy", out.path(), false).unwrap_err();
        assert!(err.contains("unsafe path"), "{err}");
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    }

    #[test]
    fn pull_stops_when_the_version_in_force_is_not_the_approved_one() {
        let base = mock_cloud(|_, _| {
            json!({"slug": "deploy", "approved_hash": "sha256:aaa",
                   "current": {"hash": "sha256:bbb", "files": []}})
        });
        let out = tempfile::tempdir().unwrap();
        let err = pull(&cli(), &client(), &base, "deploy", out.path(), false).unwrap_err();
        assert!(err.contains("not the approved"), "{err}");
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    }

    #[test]
    fn pull_says_when_no_version_is_approved() {
        let base = mock_cloud(
            |_, _| json!({"slug": "deploy", "approved_hash": null, "current": {"files": []}}),
        );
        let out = tempfile::tempdir().unwrap();
        let err = pull(&cli(), &client(), &base, "deploy", out.path(), false).unwrap_err();
        assert!(err.contains("no approved version"), "{err}");
    }

    #[test]
    fn push_fails_when_cloud_computes_another_hash() {
        let base = mock_cloud(|path, _| match path {
            "/skill/show" => Value::Null,
            _ => json!({"hash": "sha256:other", "version": 1, "status": "pending_approval"}),
        });
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("deploy");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            "---\nname: deploy\ndescription: d\n---\nbody\n",
        )
        .unwrap();
        let out = push_one(&client(), &base, &dir, false);
        assert!(!out.ok);
        assert!(
            out.line.contains("do not agree on the bytes"),
            "{}",
            out.line
        );
    }

    #[test]
    fn push_uploads_the_package_and_accepts_the_matching_hash() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("deploy");
        fs::create_dir_all(dir.join("references")).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            "---\nname: deploy\ndescription: d\n---\nbody\n",
        )
        .unwrap();
        fs::write(dir.join("references/a.md"), "ref").unwrap();
        let want = read_package(&dir).unwrap().hash;
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Value::Null));
        let seen_in = seen.clone();
        let base = mock_cloud(move |path, body| match path {
            "/skill/show" => Value::Null,
            "/skill/upload" => {
                *seen_in.lock().unwrap() = body;
                json!({"hash": want, "version": 3, "status": "pending_approval"})
            }
            other => panic!("unexpected request {other}"),
        });
        let out = push_one(&client(), &base, &dir, false);
        assert!(out.ok && out.uploaded, "{}", out.line);
        let body = seen.lock().unwrap().clone();
        assert_eq!(body["slug"], "deploy");
        assert_eq!(body["files"][0]["path"], "references/a.md");
    }
}
