//! Marks of forgotten texts (#1911).
//!
//! A plain forget does not block writing the value again: whoever writes it on
//! purpose wins (owner decision, #1597). But the capture queue is nobody's
//! purpose: the same conversation seen again would bring the memory back. So a
//! forget leaves a mark, and extraction skips a fact that has one.
//!
//! A mark is a hash of the normalised text (as a tombstone's) and the
//! namespace, nothing else. It outlives `prune` and a hard delete. Writing the
//! text again or restoring the memory removes it.

use crate::error::Error;
use rusqlite::params;
use serde::{Deserialize, Serialize};

/// One mark, as `export --full` carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Mark {
    pub hash: String,
    pub namespace: String,
    pub forgotten_at: String,
}

impl crate::Uteke {
    /// Mark the texts of `ids` as forgotten. Call it before the rows go; an
    /// unknown id is left to the forget itself to report.
    pub(crate) fn mark_forgotten<S: AsRef<str>>(&self, ids: &[S]) -> Result<(), Error> {
        let mut marks = Vec::with_capacity(ids.len());
        let forgotten_at = chrono::Utc::now().to_rfc3339();
        for id in ids {
            if let Some(m) = self.store.get_by_id(id.as_ref())? {
                marks.push(Mark {
                    hash: crate::tombstone::tombstone_hash(&m.content),
                    namespace: m.namespace,
                    forgotten_at: forgotten_at.clone(),
                });
            }
        }
        insert_all(self.graph_store(), &marks).map(drop)
    }

    /// Whether the text was forgotten in `namespace` and not written since.
    pub(crate) fn is_forgotten(&self, content: &str, namespace: &str) -> Result<bool, Error> {
        self.graph_store()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM forgotten_values WHERE hash = ?1 AND namespace = ?2)",
                params![crate::tombstone::tombstone_hash(content), namespace],
                |r| r.get(0),
            )
            .map_err(|e| Error::db("check forgotten value", e))
    }

    /// The text is wanted again: written on purpose, or restored.
    /// Best-effort: the write itself is done and must not fail for this.
    pub(crate) fn clear_forgotten(&self, content: &str, namespace: &str) {
        if let Err(e) = clear(self.graph_store(), content, namespace) {
            tracing::warn!("Failed to clear a forgotten mark: {e}");
        }
    }

    /// Every mark, for the full export.
    pub(crate) fn forgotten_marks(&self) -> Result<Vec<Mark>, Error> {
        let mut stmt = self
            .graph_store()
            .prepare(
                "SELECT hash, namespace, forgotten_at FROM forgotten_values
                 ORDER BY forgotten_at, hash, namespace",
            )
            .map_err(|e| Error::db("prepare forgotten values", e))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Mark {
                    hash: r.get(0)?,
                    namespace: r.get(1)?,
                    forgotten_at: r.get(2)?,
                })
            })
            .map_err(|e| Error::db("list forgotten values", e))?;
        rows.collect::<Result<_, _>>()
            .map_err(|e| Error::db("read forgotten values", e))
    }
}

/// Remove the mark of a text through `conn` (an open transaction when the
/// caller has one).
pub(crate) fn clear(
    conn: &rusqlite::Connection,
    content: &str,
    namespace: &str,
) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM forgotten_values WHERE hash = ?1 AND namespace = ?2",
        params![crate::tombstone::tombstone_hash(content), namespace],
    )
    .map(drop)
    .map_err(|e| Error::db("clear forgotten value", e))
}

/// Remove the marks of texts that are live: after rows or marks arrived in
/// bulk (a full import, a namespace rename or migration).
pub(crate) fn clear_live(conn: &rusqlite::Connection) -> Result<(), Error> {
    let err = |e| Error::db("clear forgotten values", e);
    let any: bool = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM forgotten_values)", [], |r| {
            r.get(0)
        })
        .map_err(err)?;
    if !any {
        return Ok(());
    }
    let mut stmt = conn
        .prepare(
            "SELECT content, namespace FROM memories
             WHERE deprecated = 0 AND namespace IN (SELECT namespace FROM forgotten_values)",
        )
        .map_err(err)?;
    let mut rows = stmt.query([]).map_err(err)?;
    let mut live: Vec<(String, String)> = Vec::new();
    while let Some(r) = rows.next().map_err(err)? {
        live.push((r.get(0).map_err(err)?, r.get(1).map_err(err)?));
    }
    live.iter()
        .try_for_each(|(content, namespace)| clear(conn, content, namespace))
}

/// Store marks through `conn`, all or none; existing ones win. Returns the
/// number added. A savepoint, because a full import is already in a transaction.
pub(crate) fn insert_all(conn: &rusqlite::Connection, marks: &[Mark]) -> Result<usize, Error> {
    let err = |e| Error::db("record forgotten value", e);
    conn.execute_batch("SAVEPOINT forgotten_marks")
        .map_err(err)?;
    let added = marks.iter().try_fold(0, |n, m| {
        conn.execute(
            "INSERT OR IGNORE INTO forgotten_values (hash, namespace, forgotten_at)
             VALUES (?1, ?2, ?3)",
            params![m.hash, m.namespace, m.forgotten_at],
        )
        .map(|added| n + added)
    });
    let end = match added {
        Ok(_) => "RELEASE forgotten_marks",
        Err(_) => "ROLLBACK TO forgotten_marks; RELEASE forgotten_marks",
    };
    conn.execute_batch(end).map_err(err)?;
    added.map_err(err)
}

/// The marks of a namespace go with it when it is renamed or migrated.
pub(crate) fn move_namespace(
    conn: &rusqlite::Connection,
    from: &str,
    to: &str,
) -> Result<(), Error> {
    if from == to {
        return Ok(());
    }
    let err = |e| Error::db("move forgotten values", e);
    conn.execute(
        "INSERT OR IGNORE INTO forgotten_values (hash, namespace, forgotten_at)
         SELECT hash, ?2, forgotten_at FROM forgotten_values WHERE namespace = ?1",
        params![from, to],
    )
    .map_err(err)?;
    conn.execute(
        "DELETE FROM forgotten_values WHERE namespace = ?1",
        params![from],
    )
    .map_err(err)?;
    clear_live(conn)
}

#[cfg(test)]
mod tests {
    use crate::Uteke;
    use crate::capture::{CaptureSettings, ExtractionRunReport, FactSource, Role};
    use crate::extraction::ExtractedFact;
    use crate::test_support::open_keyword;

    const FACT: &str = "the staging host is staging-3";

    struct Same;
    impl FactSource for Same {
        fn extract(&self, _text: &str) -> Result<Vec<ExtractedFact>, crate::Error> {
            Ok(vec![ExtractedFact::flat(FACT)])
        }
    }

    /// The same source comes by again, in a session of its own.
    fn capture_again(u: &Uteke, namespace: Option<&str>) -> ExtractionRunReport {
        let session = uuid::Uuid::new_v4().to_string();
        u.capture(&session, Role::User, FACT, None, namespace)
            .unwrap();
        u.run_capture_extraction(&Same, 5, &CaptureSettings::default())
            .unwrap()
    }

    fn live(u: &Uteke, namespace: Option<&str>) -> Vec<String> {
        let all = u.list(None, 100, 0, namespace).unwrap();
        all.into_iter().map(|m| m.id).collect()
    }

    fn stored_and_refused(r: &ExtractionRunReport) -> (usize, usize) {
        (r.facts_stored, r.facts_refused)
    }

    #[test]
    fn capture_does_not_bring_a_forgotten_memory_back() {
        for (hard, reason) in [
            (false, None),
            (false, Some("outdated")),
            (true, None),
            (true, Some("outdated")),
        ] {
            let mut u = open_keyword();
            u.lifecycle_config.soft_delete_only = !hard;
            assert_eq!(stored_and_refused(&capture_again(&u, None)), (1, 0));
            u.forget_with_reason(&live(&u, None)[0], reason).unwrap();
            let r = capture_again(&u, None);
            assert_eq!(stored_and_refused(&r), (0, 1), "{hard} {reason:?}");
            assert_eq!(r.sessions_done, 1);
            assert!(live(&u, None).is_empty());
            // Another namespace never forgot it.
            assert_eq!(stored_and_refused(&capture_again(&u, Some("b"))), (1, 0));
        }
    }

    #[test]
    fn forgetting_by_tag_leaves_marks_too() {
        for hard in [false, true] {
            let mut u = open_keyword();
            u.lifecycle_config.soft_delete_only = !hard;
            capture_again(&u, None);
            u.bulk_forget_by_tag("capture", None).unwrap();
            assert_eq!(stored_and_refused(&capture_again(&u, None)), (0, 1));
        }
    }

    #[test]
    fn a_deliberate_write_or_a_restore_wins_and_removes_the_mark() {
        let u = open_keyword();
        // Case and spaces do not matter, as for a tombstone.
        let id = u
            .remember("The  staging host is STAGING-3", &[], None, None)
            .unwrap();
        u.forget(&id).unwrap();
        assert!(u.is_forgotten(FACT, "default").unwrap());
        assert!(u.promote(&id).unwrap());
        assert!(!u.is_forgotten(FACT, "default").unwrap());

        u.forget(&id).unwrap();
        u.remember(FACT, &[], None, None).unwrap();
        assert!(!u.is_forgotten(FACT, "default").unwrap());
        assert_eq!(live(&u, None).len(), 1);
    }

    #[test]
    fn every_other_way_to_have_the_text_live_removes_the_mark() {
        // An edit to the forgotten text.
        let u = open_keyword();
        let forget = |u: &Uteke, ns: Option<&str>| {
            let id = u.remember(FACT, &[], None, ns).unwrap();
            u.forget(&id).unwrap();
            id
        };
        let marked = |u: &Uteke| u.is_forgotten(FACT, "default").unwrap();
        forget(&u, None);
        let other = u.remember("lunch is at noon", &[], None, None).unwrap();
        assert!(marked(&u));
        u.update_memory(&other, Some(FACT), None, None, None, None, None)
            .unwrap();
        assert!(!marked(&u), "update");

        // A move into the namespace that forgot it.
        let u = open_keyword();
        forget(&u, None);
        let id = u.remember(FACT, &[], None, Some("b")).unwrap();
        assert!(marked(&u));
        assert!(u.move_memory(&id, "default").unwrap());
        assert!(!marked(&u), "move");

        // A rename and a full import, whichever side the live text is on.
        let u = open_keyword();
        forget(&u, Some("a"));
        u.remember(FACT, &[], None, None).unwrap();
        let bundle = u.export_full().unwrap();
        u.rename_namespace("a", "default").unwrap();
        assert!(!marked(&u), "rename");
        let target = open_keyword();
        forget(&target, None);
        target.import_full(&bundle).unwrap();
        assert!(!marked(&target), "full import");

        // An undone supersession of a memory that was forgotten meanwhile.
        let u = open_keyword();
        let old = u.remember(FACT, &[], None, None).unwrap();
        let new = u.remember("lunch is at noon", &[], None, None).unwrap();
        u.supersede(&old, &new, None).unwrap();
        u.forget(&old).unwrap();
        assert!(marked(&u));
        u.undo_supersession(&old).unwrap();
        assert!(!marked(&u), "undo");
    }

    #[test]
    fn a_wrong_value_has_a_tombstone_and_no_mark() {
        let u = open_keyword();
        let id = u.remember(FACT, &[], None, None).unwrap();
        u.forget(&id).unwrap();
        u.forget_with_reason(&id, Some("wrong")).unwrap();
        assert_eq!(stored_and_refused(&capture_again(&u, None)), (0, 1));
        // Removing the tombstone allows the value again, in every way.
        u.remove_tombstone(&id).unwrap();
        assert_eq!(stored_and_refused(&capture_again(&u, None)), (1, 0));
    }

    #[test]
    fn a_full_export_carries_the_marks() {
        let u = open_keyword();
        let id = u.remember(FACT, &[], None, None).unwrap();
        u.forget(&id).unwrap();
        let bundle = u.export_full().unwrap();
        assert!(!bundle.contains("staging-3"), "a mark holds no text");
        let moved = open_keyword();
        let report = moved.import_full(&bundle).unwrap();
        assert_eq!(report["imported"]["forgotten_values"], 1, "{report}");
        assert_eq!(stored_and_refused(&capture_again(&moved, None)), (0, 1));
    }

    #[test]
    fn marks_move_with_a_renamed_namespace() {
        let u = open_keyword();
        let id = u.remember(FACT, &[], None, Some("a")).unwrap();
        u.forget(&id).unwrap();
        u.store.rename_namespace("a", "b", "2026-01-01").unwrap();
        assert_eq!(stored_and_refused(&capture_again(&u, Some("b"))), (0, 1));
        assert_eq!(stored_and_refused(&capture_again(&u, Some("a"))), (1, 0));
    }

    #[test]
    fn a_v30_store_gets_the_table() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v30.db");
        let path = path.to_str().unwrap();
        let conn = rusqlite::Connection::open(path).unwrap();
        drop(crate::memory::store::Store::open(path).unwrap());
        conn.execute_batch("DROP TABLE forgotten_values; UPDATE schema_version SET version = 30;")
            .unwrap();
        drop(crate::memory::store::Store::open(path).unwrap());
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM forgotten_values", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }
}
