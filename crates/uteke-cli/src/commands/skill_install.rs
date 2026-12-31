//! What `uteke skill pull` installed in a directory, and keeping it up to date:
//! `skill outdated`, `skill update` and `skill rollback`.
//!
//! The directory holds a small lock file ([`LOCK_FILE`]): for each skill the
//! package hash that was installed. That hash answers two questions without a
//! guess: whether Cloud has a newer approved version (`POST /skill/updates`,
//! LAB, Cloud only), and whether someone edited the files here since. An edited
//! skill is never replaced without `--force`, and what a pull or an update
//! replaces is kept (one version, in [`PREVIOUS_DIR`]) for `skill rollback`.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uteke_core::skill_package::{PREVIOUS_DIR, hash_hex, is_valid_slug, read_package};

use super::{fetch_approved, post, write_package};
use crate::cli::Cli;
use crate::output;

/// The list of installed skills, next to them.
const LOCK_FILE: &str = ".uteke-skills.json";
const LOCK_VERSION: u32 = 1;
/// Most skills one `/skill/updates` request takes.
const CHECK_BATCH: usize = 200;
/// Stands for files that cannot be hashed: equal to no package.
const NO_HASH: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// A version as it was installed. `hash` is `None` for files this command did
/// not write (a skill that was there before the first pull).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Installed {
    pub hash: Option<String>,
    pub version: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Entry {
    #[serde(flatten)]
    now: Installed,
    /// The version kept for `skill rollback`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous: Option<Installed>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Lock {
    lock_version: u32,
    skills: BTreeMap<String, Entry>,
}

impl Lock {
    fn load(dir: &Path) -> Result<Self, String> {
        let path = dir.join(LOCK_FILE);
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    lock_version: LOCK_VERSION,
                    skills: BTreeMap::new(),
                });
            }
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        let lock: Self = serde_json::from_str(&text)
            .map_err(|e| format!("{} is not a valid skill list: {e}", path.display()))?;
        if lock.lock_version != LOCK_VERSION {
            return Err(format!(
                "{} has format {}, this uteke reads format {LOCK_VERSION}; update uteke",
                path.display(),
                lock.lock_version
            ));
        }
        // The names become paths, and the file may come from a repository
        // someone else wrote.
        if let Some(bad) = lock.skills.keys().find(|s| !is_valid_slug(s)) {
            return Err(format!(
                "{}: {bad:?} is not a skill slug; not using this file",
                path.display()
            ));
        }
        Ok(lock)
    }

    /// Written to a sibling file first, so a crash leaves the old list.
    fn save(&self, dir: &Path) -> Result<(), String> {
        let path = dir.join(LOCK_FILE);
        let err = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
        let mut text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        text.push('\n');
        let mut tmp = tempfile::Builder::new()
            .prefix(".uteke-skills-")
            .tempfile_in(dir)
            .map_err(err)?;
        tmp.write_all(text.as_bytes()).map_err(err)?;
        // A temporary file is private to its owner; the list is as public as
        // the skills beside it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o644)).map_err(err)?;
        }
        tmp.persist(&path).map_err(|e| err(e.error))?;
        Ok(())
    }
}

/// `<dir>/.uteke-previous/<slug>`, its parent created. A link in its place is
/// refused: files would move to wherever it points.
fn previous_path(dir: &Path, slug: &str) -> Result<PathBuf, String> {
    let root = dir.join(PREVIOUS_DIR);
    let err = |e: std::io::Error| format!("cannot create {}: {e}", root.display());
    fs::create_dir_all(&root).map_err(err)?;
    if !fs::symlink_metadata(&root).map_err(err)?.is_dir() {
        return Err(format!(
            "{} is not a directory; not using it",
            root.display()
        ));
    }
    // The kept versions are this machine's business, not the repository's.
    let ignore = root.join(".gitignore");
    if !ignore.exists() {
        fs::write(&ignore, "*\n").map_err(err)?;
    }
    Ok(root.join(slug))
}

pub(super) fn short(hash: &str) -> &str {
    output::char_prefix(hash_hex(hash), 12)
}

fn label(v: &Installed) -> String {
    match (v.version, v.hash.as_deref()) {
        (Some(n), _) => format!("v{n}"),
        (None, Some(h)) => short(h).to_string(),
        (None, None) => "local files".to_string(),
    }
}

/// How the installed files compare with what was installed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum OnDisk {
    Clean,
    Edited,
    Gone,
}

/// The state of the files, and the hash to ask Cloud about.
fn on_disk(target: &Path, entry: &Entry) -> (OnDisk, String) {
    if !target.join("SKILL.md").is_file() {
        let hash = entry.now.hash.clone().unwrap_or_else(|| NO_HASH.into());
        return (OnDisk::Gone, hash);
    }
    let disk = read_package(target).ok().map(|p| p.hash);
    match &entry.now.hash {
        Some(h) if disk.as_ref() == Some(h) => (OnDisk::Clean, h.clone()),
        Some(h) => (OnDisk::Edited, h.clone()),
        None => (OnDisk::Edited, disk.unwrap_or_else(|| NO_HASH.into())),
    }
}

/// Download the approved version of `slug` and put it in place. `allow` says
/// whether files already there may be replaced. Answers whether files were
/// written: a directory that already holds these exact bytes is only recorded.
pub(super) fn install(
    client: &reqwest::blocking::Client,
    base: &str,
    dir: &Path,
    slug: &str,
    allow: bool,
) -> Result<(Installed, usize, bool), String> {
    // A list that cannot be read stops the command before any file moves.
    let mut lock = Lock::load(dir)?;
    let (hash, version, files) = fetch_approved(client, base, slug)?;
    let now = Installed {
        hash: Some(hash.clone()),
        version,
    };
    let target = dir.join(slug);
    let same = target.is_dir() && read_package(&target).is_ok_and(|p| p.hash == hash);
    let mut entry = lock.skills.remove(slug).unwrap_or_default();
    if !same {
        let replacing = target.exists();
        if replacing && allow {
            write_package(&target, &files, true, Some(&previous_path(dir, slug)?))?;
            entry.previous = Some(entry.now);
        } else {
            write_package(&target, &files, false, None)?;
        }
    }
    entry.now = now.clone();
    lock.skills.insert(slug.to_string(), entry);
    lock.save(dir)?;
    Ok((now, files.len(), !same))
}

/// One installed skill next to what Cloud says about it.
struct Row {
    slug: String,
    entry: Entry,
    disk: OnDisk,
    /// `current`, `outdated`, `replaced` or `missing`.
    state: String,
    latest: Installed,
    replaced_by: Option<String>,
}

impl Row {
    fn json(&self) -> Value {
        json!({
            "slug": self.slug, "state": self.state,
            "installed": self.entry.now, "latest": self.latest,
            "edited": self.disk == OnDisk::Edited, "on_disk": self.disk != OnDisk::Gone,
            "replaced_by": self.replaced_by,
        })
    }

    fn line(&self) -> String {
        let what = match self.state.as_str() {
            "outdated" => format!("{} -> {}", label(&self.entry.now), label(&self.latest)),
            "replaced" => match &self.replaced_by {
                Some(by) => format!("use {by} instead: uteke skill pull {by}"),
                None => "another skill took its place".to_string(),
            },
            "missing" => "no approved version in Cloud".to_string(),
            _ => label(&self.entry.now),
        };
        let note = match self.disk {
            OnDisk::Clean => "",
            OnDisk::Edited => "  (edited here)",
            OnDisk::Gone => "  (not on disk)",
        };
        format!("  {:<9} {:<28} {what}{note}", self.state, self.slug)
    }
}

/// Ask Cloud about `slugs`, all of them recorded in `lock`.
fn check(
    client: &reqwest::blocking::Client,
    base: &str,
    dir: &Path,
    lock: &Lock,
    slugs: &[String],
) -> Result<Vec<Row>, String> {
    let mut rows = Vec::with_capacity(slugs.len());
    for batch in slugs.chunks(CHECK_BATCH) {
        let local: Vec<(&String, &Entry, OnDisk, String)> = batch
            .iter()
            .filter_map(|s| {
                let entry = lock.skills.get(s)?;
                let (disk, hash) = on_disk(&dir.join(s), entry);
                Some((s, entry, disk, hash))
            })
            .collect();
        let ask: Vec<Value> = local
            .iter()
            .map(|(slug, _, _, hash)| json!({"slug": slug, "hash": hash}))
            .collect();
        let answer =
            post(client, base, "/skill/updates", &json!({ "skills": ask })).map_err(|e| {
                if e.starts_with("Cloud returned 404") {
                    "this Uteke Cloud has no update check yet; `uteke skill pull <slug> --force` \
                 still installs the approved version"
                        .to_string()
                } else {
                    e
                }
            })?;
        let said = answer["skills"].as_array().cloned().unwrap_or_default();
        for (slug, entry, disk, _) in local {
            let s = said
                .iter()
                .find(|s| s["slug"].as_str() == Some(slug.as_str()))
                .ok_or_else(|| format!("Cloud's answer says nothing about {slug}"))?;
            rows.push(Row {
                slug: slug.clone(),
                entry: entry.clone(),
                disk,
                state: s["state"].as_str().unwrap_or("missing").to_string(),
                latest: Installed {
                    hash: s["hash"].as_str().map(str::to_string),
                    version: s["version"].as_i64(),
                },
                // Printed as a command to run, so only a real slug passes.
                replaced_by: s["replaced_by"]
                    .as_str()
                    .filter(|b| is_valid_slug(b))
                    .map(str::to_string),
            });
        }
    }
    Ok(rows)
}

fn nothing_installed(dir: &Path) -> String {
    format!(
        "no skill in {} was installed by `uteke skill pull`; name the skills directory with \
         --dir, or pull a skill first",
        dir.display()
    )
}

pub(super) fn outdated(
    cli: &Cli,
    client: &reqwest::blocking::Client,
    base: &str,
    dir: &Path,
) -> Result<(), String> {
    let lock = Lock::load(dir)?;
    if lock.skills.is_empty() {
        return Err(nothing_installed(dir));
    }
    let slugs: Vec<String> = lock.skills.keys().cloned().collect();
    let rows = check(client, base, dir, &lock, &slugs)?;
    let behind = rows.iter().filter(|r| r.state == "outdated").count();
    if cli.json {
        output::print_json(&json!({
            "checked": rows.len(), "updates": behind,
            "skills": rows.iter().map(Row::json).collect::<Vec<_>>(),
        }));
        return Ok(());
    }
    for r in &rows {
        println!("{}", r.line());
    }
    if behind > 0 {
        println!(
            "{behind} update(s). Install them with: uteke skill update --all --dir {}",
            dir.display()
        );
    }
    Ok(())
}

pub(super) struct UpdateOptions<'a> {
    pub slugs: &'a [String],
    pub all: bool,
    pub force: bool,
    pub dry_run: bool,
}

pub(super) fn update(
    cli: &Cli,
    client: &reqwest::blocking::Client,
    base: &str,
    dir: &Path,
    opts: &UpdateOptions<'_>,
) -> Result<(), String> {
    let lock = Lock::load(dir)?;
    if lock.skills.is_empty() {
        return Err(nothing_installed(dir));
    }
    let slugs: Vec<String> = if opts.all {
        lock.skills.keys().cloned().collect()
    } else {
        let mut s = opts.slugs.to_vec();
        s.sort();
        s.dedup();
        s
    };
    if let Some(unknown) = slugs.iter().find(|s| !lock.skills.contains_key(*s)) {
        return Err(format!(
            "{unknown} was not installed by `uteke skill pull` in {}",
            dir.display()
        ));
    }
    let rows = check(client, base, dir, &lock, &slugs)?;
    let mut done = Vec::with_capacity(rows.len());
    let mut failed = 0;
    for r in &rows {
        let (result, line) = if r.state != "outdated" || r.disk == OnDisk::Gone {
            ("skipped", r.line())
        } else if r.disk == OnDisk::Edited && !opts.force {
            failed += 1;
            (
                "refused",
                format!(
                    "  refused   {:<28} edited here; --force replaces it and keeps your files \
                     for `uteke skill rollback`",
                    r.slug
                ),
            )
        } else if opts.dry_run {
            ("would_update", r.line())
        } else {
            match install(client, base, dir, &r.slug, true) {
                Ok((now, _, _)) => (
                    "updated",
                    format!(
                        "  updated   {:<28} {} -> {}",
                        r.slug,
                        label(&r.entry.now),
                        label(&now)
                    ),
                ),
                Err(e) => {
                    failed += 1;
                    ("failed", format!("  failed    {:<28} {e}", r.slug))
                }
            }
        };
        if !cli.json {
            println!("{line}");
        }
        let mut detail = r.json();
        detail["result"] = json!(result);
        if matches!(result, "failed" | "refused") {
            detail["error"] = json!(line.trim());
        }
        done.push(detail);
    }
    if cli.json {
        output::print_json(&json!({
            "dry_run": opts.dry_run, "skills": done, "failed": failed,
        }));
    }
    if failed > 0 {
        return Err(format!("{failed} skill(s) not updated"));
    }
    Ok(())
}

/// Swap the installed version with the one kept before it. Running it twice
/// comes back to where it started, so nothing is lost either way.
pub(super) fn rollback(cli: &Cli, slug: &str, dir: &Path) -> Result<(), String> {
    let mut lock = Lock::load(dir)?;
    let none = || {
        format!(
            "no earlier version of {slug} is kept in {}; an update or `skill pull --force` keeps one",
            dir.display()
        )
    };
    let entry = lock.skills.get(slug).cloned().ok_or_else(none)?;
    let back = entry.previous.clone().ok_or_else(none)?;
    let kept = previous_path(dir, slug)?;
    if !kept.join("SKILL.md").is_file() {
        return Err(none());
    }
    let target = dir.join(slug);
    let err = |e: std::io::Error| format!("cannot swap the versions of {slug}: {e}");
    let aside = dir.join(PREVIOUS_DIR).join(format!(".{slug}.swap"));
    let had = target.exists();
    if had {
        fs::rename(&target, &aside).map_err(err)?;
    }
    if let Err(e) = fs::rename(&kept, &target) {
        if had {
            let _ = fs::rename(&aside, &target);
        }
        return Err(err(e));
    }
    if had {
        fs::rename(&aside, &kept).map_err(err)?;
    }
    let from = label(&entry.now);
    lock.skills.insert(
        slug.to_string(),
        Entry {
            now: back.clone(),
            previous: had.then_some(entry.now),
        },
    );
    lock.save(dir)?;
    if cli.json {
        output::print_json(&json!({
            "slug": slug, "installed": back, "path": target.display().to_string(),
        }));
    } else {
        println!("Rolled back {slug}: {from} -> {}", label(&back));
        println!("`uteke skill update` installs the newest approved version.");
    }
    Ok(())
}

#[cfg(test)]
#[path = "skill_install_tests.rs"]
mod tests;
