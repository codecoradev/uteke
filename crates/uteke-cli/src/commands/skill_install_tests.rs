use std::sync::{Arc, Mutex};

use super::super::pull;
use super::super::tests::{cli, client, mock_cloud, pf};
use super::*;
use uteke_core::skill_package::{PackageFile, discover_skills, package_hash};

/// A Cloud whose approved version of `deploy` can move while a test runs.
struct Cloud {
    base: String,
    approved: Arc<Mutex<(i64, Vec<PackageFile>)>>,
    state: Arc<Mutex<Option<Value>>>,
}

fn files(text: &str) -> Vec<PackageFile> {
    vec![
        pf("SKILL.md", &format!("---\nname: deploy\n---\n{text}\n")),
        pf("references/a.md", text),
    ]
}

fn cloud() -> Cloud {
    let approved = Arc::new(Mutex::new((1, files("one"))));
    let state = Arc::new(Mutex::new(None));
    let (a, st) = (approved.clone(), state.clone());
    let base = mock_cloud(move |path, body| {
        let (version, files) = a.lock().unwrap().clone();
        let hash = package_hash(&files);
        match path {
            "/skill/show" => json!({
                "approved_hash": hash,
                "current": {"hash": hash, "version": version, "files": files.iter()
                    .map(|f| json!({"path": f.path})).collect::<Vec<_>>()},
            }),
            "/skill/file" => {
                let f = files
                    .iter()
                    .find(|f| body["path"] == f.path.as_str())
                    .unwrap();
                json!({"content": String::from_utf8_lossy(&f.bytes)})
            }
            "/skill/updates" => {
                if let Some(fixed) = st.lock().unwrap().clone() {
                    return json!({ "skills": [fixed] });
                }
                let asked = &body["skills"][0];
                let same = asked["hash"] == hash.as_str();
                json!({"skills": [{
                    "slug": asked["slug"], "hash": hash, "version": version,
                    "state": if same { "current" } else { "outdated" },
                }]})
            }
            other => panic!("unexpected request {other}"),
        }
    });
    Cloud {
        base,
        approved,
        state,
    }
}

impl Cloud {
    fn approve(&self, version: i64, text: &str) {
        *self.approved.lock().unwrap() = (version, files(text));
    }
    fn pull(&self, dir: &Path, force: bool) -> Result<(), String> {
        pull(&cli(), &client(), &self.base, "deploy", dir, force)
    }
    fn update(&self, dir: &Path, force: bool, dry_run: bool) -> Result<(), String> {
        let opts = UpdateOptions {
            slugs: &[],
            all: true,
            force,
            dry_run,
        };
        update(&cli(), &client(), &self.base, dir, &opts)
    }
    fn row(&self, dir: &Path) -> Row {
        let lock = Lock::load(dir).unwrap();
        check(&client(), &self.base, dir, &lock, &["deploy".to_string()])
            .unwrap()
            .remove(0)
    }
}

fn text(dir: &Path) -> String {
    fs::read_to_string(dir.join("deploy/references/a.md")).unwrap()
}

fn entry(dir: &Path) -> Entry {
    Lock::load(dir).unwrap().skills["deploy"].clone()
}

#[test]
fn pull_records_what_it_installed() {
    let (c, d) = (cloud(), tempfile::tempdir().unwrap());
    c.pull(d.path(), false).unwrap();
    let e = entry(d.path());
    assert_eq!(e.now.version, Some(1));
    assert_eq!(e.now.hash, Some(package_hash(&files("one"))));
    assert_eq!(e.previous, None);
    let r = c.row(d.path());
    assert_eq!((r.state.as_str(), r.disk), ("current", OnDisk::Clean));
}

#[test]
fn update_installs_the_new_version_and_rollback_swaps_both_ways() {
    let (c, d) = (cloud(), tempfile::tempdir().unwrap());
    c.pull(d.path(), false).unwrap();
    c.approve(2, "two");
    let r = c.row(d.path());
    assert_eq!(r.state, "outdated");
    assert!(r.line().contains("v1 -> v2"), "{}", r.line());

    c.update(d.path(), false, true).unwrap();
    assert_eq!(text(d.path()), "one", "a dry run changes nothing");
    c.update(d.path(), false, false).unwrap();
    assert_eq!(text(d.path()), "two");
    assert_eq!(entry(d.path()).previous.unwrap().version, Some(1));

    rollback(&cli(), "deploy", d.path()).unwrap();
    assert_eq!(text(d.path()), "one");
    assert_eq!(entry(d.path()).now.version, Some(1));
    assert_eq!(c.row(d.path()).disk, OnDisk::Clean);
    rollback(&cli(), "deploy", d.path()).unwrap();
    assert_eq!(text(d.path()), "two");

    // The kept version is not a skill in use, and git leaves it alone.
    let found = discover_skills(d.path()).unwrap();
    assert_eq!(found.skills, vec![d.path().join("deploy")]);
    let ignore = d.path().join(PREVIOUS_DIR).join(".gitignore");
    assert_eq!(fs::read_to_string(ignore).unwrap(), "*\n");
}

#[test]
fn edited_files_are_not_replaced_without_force_and_can_come_back() {
    let (c, d) = (cloud(), tempfile::tempdir().unwrap());
    c.pull(d.path(), false).unwrap();
    fs::write(d.path().join("deploy/references/a.md"), "mine").unwrap();
    // Edited, and there is nothing newer: an update leaves it alone.
    assert_eq!(c.row(d.path()).disk, OnDisk::Edited);
    c.update(d.path(), true, false).unwrap();
    assert_eq!(text(d.path()), "mine");

    c.approve(2, "two");
    let err = c.update(d.path(), false, false).unwrap_err();
    assert!(err.contains("1 skill(s) not updated"), "{err}");
    assert_eq!(text(d.path()), "mine");
    c.update(d.path(), true, false).unwrap();
    assert_eq!(text(d.path()), "two");
    rollback(&cli(), "deploy", d.path()).unwrap();
    assert_eq!(text(d.path()), "mine");
    // Still known as edited, so the next update asks for --force again.
    assert_eq!(c.row(d.path()).disk, OnDisk::Edited);
}

#[test]
fn a_skill_that_was_already_there_is_adopted_or_needs_force() {
    let (c, d) = (cloud(), tempfile::tempdir().unwrap());
    // The same bytes (unzipped by hand, for example): recorded, not refused.
    write_package(&d.path().join("deploy"), &files("one"), false, None).unwrap();
    c.pull(d.path(), false).unwrap();
    assert_eq!(entry(d.path()).now.version, Some(1));
    assert_eq!(entry(d.path()).previous, None);

    let other = tempfile::tempdir().unwrap();
    write_package(&other.path().join("deploy"), &files("mine"), false, None).unwrap();
    let err = c.pull(other.path(), false).unwrap_err();
    assert!(err.contains("--force"), "{err}");
    assert!(!other.path().join(LOCK_FILE).exists());
    c.pull(other.path(), true).unwrap();
    rollback(&cli(), "deploy", other.path()).unwrap();
    assert_eq!(text(other.path()), "mine");
    assert_eq!(entry(other.path()).now, Installed::default());
    assert_eq!(c.row(other.path()).disk, OnDisk::Edited);
}

#[test]
fn a_failed_download_changes_nothing() {
    let (c, d) = (cloud(), tempfile::tempdir().unwrap());
    c.pull(d.path(), false).unwrap();
    let before = entry(d.path());
    // Cloud says there is an update but serves files with an unsafe path.
    *c.approved.lock().unwrap() = (2, vec![pf("SKILL.md", "x"), pf("../evil.md", "y")]);
    assert!(c.update(d.path(), true, false).is_err());
    assert_eq!(text(d.path()), "one");
    assert_eq!(entry(d.path()), before);
    assert!(!d.path().join("evil.md").exists());
}

#[test]
fn replaced_missing_and_deleted_skills_are_reported_not_touched() {
    let (c, d) = (cloud(), tempfile::tempdir().unwrap());
    c.pull(d.path(), false).unwrap();
    let say = |v: Value| *c.state.lock().unwrap() = Some(v);
    say(json!({"slug": "deploy", "state": "replaced", "replaced_by": "ship-it"}));
    assert!(c.row(d.path()).line().contains("uteke skill pull ship-it"));
    c.update(d.path(), true, false).unwrap();
    // Not a slug: never printed as a command.
    say(json!({"slug": "deploy", "state": "replaced", "replaced_by": "x; rm -rf ~"}));
    assert!(!c.row(d.path()).line().contains("rm"));
    say(json!({"slug": "deploy", "state": "missing"}));
    c.update(d.path(), true, false).unwrap();
    assert_eq!(text(d.path()), "one");

    *c.state.lock().unwrap() = None;
    fs::remove_dir_all(d.path().join("deploy")).unwrap();
    c.approve(2, "two");
    assert_eq!(c.row(d.path()).disk, OnDisk::Gone);
    c.update(d.path(), true, false).unwrap();
    assert!(
        !d.path().join("deploy").exists(),
        "a deleted skill stays so"
    );
}

#[test]
fn the_list_is_checked_before_it_is_used() {
    let d = tempfile::tempdir().unwrap();
    let c = cloud();
    let err = outdated(&cli(), &client(), &c.base, d.path()).unwrap_err();
    assert!(err.contains("skill pull"), "{err}");
    let write = |s: &str| fs::write(d.path().join(LOCK_FILE), s).unwrap();
    write(r#"{"lock_version":1,"skills":{"../../x":{"hash":null,"version":null}}}"#);
    assert!(
        Lock::load(d.path())
            .unwrap_err()
            .contains("not a skill slug")
    );
    write(r#"{"lock_version":2,"skills":{}}"#);
    assert!(Lock::load(d.path()).unwrap_err().contains("update uteke"));
    write("not json");
    // A pull does not write over a list it cannot read.
    assert!(c.pull(d.path(), false).is_err());
    assert!(!d.path().join("deploy").exists());
}

#[test]
fn rollback_without_a_kept_version_says_so() {
    let (c, d) = (cloud(), tempfile::tempdir().unwrap());
    assert!(rollback(&cli(), "deploy", d.path()).is_err());
    c.pull(d.path(), false).unwrap();
    let err = rollback(&cli(), "deploy", d.path()).unwrap_err();
    assert!(err.contains("no earlier version"), "{err}");
    assert_eq!(text(d.path()), "one");
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_kept_versions_is_refused() {
    let (c, d) = (cloud(), tempfile::tempdir().unwrap());
    let elsewhere = tempfile::tempdir().unwrap();
    c.pull(d.path(), false).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), d.path().join(PREVIOUS_DIR)).unwrap();
    c.approve(2, "two");
    assert!(c.update(d.path(), false, false).is_err());
    assert_eq!(text(d.path()), "one");
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
}
