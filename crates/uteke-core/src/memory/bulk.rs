//! Bulk operations — bulk delete, deprecation, TTL pruning, similarity search.

use crate::Error;
use crate::memory::store::memory_columns;
use crate::memory::types::{DEFAULT_NAMESPACE, Memory};
use crate::timeline::TimelineEventType;
use rusqlite::params;

use super::store::row_to_memory;

impl super::Store {
    /// Bulk delete memories by tag within a namespace.
    ///
    /// Uses a single DELETE query with `RETURNING id` for efficiency.
    pub fn bulk_delete_by_tag(
        &self,
        tag: &str,
        namespace: Option<&str>,
    ) -> Result<Vec<String>, Error> {
        let ns = namespace.unwrap_or(DEFAULT_NAMESPACE);
        let mut stmt = self
            .conn
            .prepare(
                "DELETE FROM memories WHERE namespace = ?1 AND EXISTS (SELECT 1 FROM memory_tags WHERE memory_id = memories.id AND tag = ?2) RETURNING id",
            )
            .map_err(|e| Error::db("database operation", e))?;
        let ids: Vec<String> = stmt
            .query_map(params![ns, tag], |row| row.get(0))
            .map_err(|e| Error::db("database operation", e))?
            .filter_map(|r| {
                if let Err(e) = &r {
                    tracing::warn!("DB row error in bulk delete: {e}");
                }
                r.ok()
            })
            .collect();
        Ok(ids)
    }

    /// Find IDs of memories by tag (for soft-delete path, #932).
    ///
    /// Same query as `bulk_delete_by_tag` but SELECT instead of DELETE.
    pub fn find_ids_by_tag(
        &self,
        tag: &str,
        namespace: Option<&str>,
    ) -> Result<Vec<String>, Error> {
        let ns = namespace.unwrap_or(DEFAULT_NAMESPACE);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT memories.id FROM memories WHERE namespace = ?1 AND deprecated = 0 AND EXISTS (SELECT 1 FROM memory_tags WHERE memory_id = memories.id AND tag = ?2)",
            )
            .map_err(|e| Error::db("database operation", e))?;
        let ids: Vec<String> = stmt
            .query_map(params![ns, tag], |row| row.get(0))
            .map_err(|e| Error::db("database operation", e))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(ids)
    }

    /// Bulk delete all cold memories (not accessed in warm_days+ days or never accessed).
    /// Pinned memories are never cold: they "never decay" and are skipped.
    ///
    /// Uses a single DELETE query with `RETURNING id` for efficiency.
    pub fn bulk_delete_cold(
        &self,
        namespace: Option<&str>,
        warm_days: i64,
    ) -> Result<Vec<String>, Error> {
        let ns = namespace.unwrap_or(DEFAULT_NAMESPACE);
        let warm_cutoff = (chrono::Utc::now() - chrono::Duration::days(warm_days)).to_rfc3339();
        let mut stmt = self
            .conn
            .prepare(
                "DELETE FROM memories WHERE namespace = ?1 AND pinned = 0 AND (last_accessed < ?2 OR last_accessed IS NULL) RETURNING id",
            )
            .map_err(|e| Error::db("database operation", e))?;
        let ids: Vec<String> = stmt
            .query_map(params![ns, warm_cutoff], |row| row.get(0))
            .map_err(|e| Error::db("database operation", e))?
            .filter_map(|r| {
                if let Err(e) = &r {
                    tracing::warn!("DB row error in bulk delete: {e}");
                }
                r.ok()
            })
            .collect();
        Ok(ids)
    }

    /// Bulk delete all memories in a namespace.
    ///
    /// Uses a single DELETE query with `RETURNING id` for efficiency.
    pub fn bulk_delete_all(&self, namespace: Option<&str>) -> Result<Vec<String>, Error> {
        let ns = namespace.unwrap_or(DEFAULT_NAMESPACE);
        let mut stmt = self
            .conn
            .prepare("DELETE FROM memories WHERE namespace = ?1 RETURNING id")
            .map_err(|e| Error::db("database operation", e))?;
        let ids: Vec<String> = stmt
            .query_map(params![ns], |row| row.get(0))
            .map_err(|e| Error::db("database operation", e))?
            .filter_map(|r| {
                if let Err(e) = &r {
                    tracing::warn!("DB row error in bulk delete: {e}");
                }
                r.ok()
            })
            .collect();
        Ok(ids)
    }

    /// Find IDs of cold memories (for soft-delete path, #932).
    ///
    /// Same criteria as `bulk_delete_cold` but SELECT instead of DELETE.
    pub fn find_ids_cold(
        &self,
        namespace: Option<&str>,
        warm_days: i64,
    ) -> Result<Vec<String>, Error> {
        let ns = namespace.unwrap_or(DEFAULT_NAMESPACE);
        let warm_cutoff = (chrono::Utc::now() - chrono::Duration::days(warm_days)).to_rfc3339();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id FROM memories WHERE namespace = ?1 AND deprecated = 0 AND pinned = 0 AND (last_accessed < ?2 OR last_accessed IS NULL)",
            )
            .map_err(|e| Error::db("database operation", e))?;
        let ids: Vec<String> = stmt
            .query_map(params![ns, warm_cutoff], |row| row.get(0))
            .map_err(|e| Error::db("database operation", e))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(ids)
    }

    /// Find all memory IDs in a namespace (for soft-delete path, #932).
    ///
    /// Same query as `bulk_delete_all` but SELECT instead of DELETE.
    pub fn find_ids_all(&self, namespace: Option<&str>) -> Result<Vec<String>, Error> {
        let ns = namespace.unwrap_or(DEFAULT_NAMESPACE);
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM memories WHERE namespace = ?1 AND deprecated = 0")
            .map_err(|e| Error::db("database operation", e))?;
        let ids: Vec<String> = stmt
            .query_map(params![ns], |row| row.get(0))
            .map_err(|e| Error::db("database operation", e))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(ids)
    }

    /// Deprecate the live memories in `ids_json` (a JSON array) or in
    /// `namespace`, and record a `deprecated` event for each. Returns the ids
    /// it deprecated; already deprecated ones are skipped and get no event.
    ///
    /// The event is also the only record of the `valid_until` the deprecation
    /// overwrites (#1877): `valid_until_before` is what a restore brings back,
    /// `valid_until_set` ties it to the value left in the column. Both go in
    /// one transaction, and the insert comes first so the write lock is taken
    /// before anything is read.
    ///
    /// Ids are passed as ONE JSON-array parameter and expanded with
    /// json_each(): no dynamic SQL and no bound-parameter limit. The `+` in
    /// `+deprecated` is for speed, as in `live_ids_in_namespace`.
    fn deprecate_live(
        &self,
        ids_json: Option<&str>,
        namespace: Option<&str>,
        reason: Option<&str>,
    ) -> Result<Vec<String>, Error> {
        let now = chrono::Utc::now().to_rfc3339();
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("begin transaction", e))?;
        tx.execute(
            "INSERT INTO timeline_events (memory_id, event_type, event_data, created_at)
             SELECT id, ?5, json_object('reason', ?2, 'valid_until_before', valid_until, \
                 'valid_until_set', CASE WHEN valid_until < ?1 THEN valid_until ELSE ?1 END), ?1
             FROM memories
             WHERE (id IN (SELECT value FROM json_each(?3)) OR namespace = ?4) AND +deprecated = 0",
            params![
                now,
                reason,
                ids_json,
                namespace,
                TimelineEventType::Deprecated.as_str()
            ],
        )
        .map_err(|e| Error::db("record deprecated event", e))?;
        let deprecated: Vec<String> = {
            let mut stmt = tx
                .prepare(
                    "UPDATE memories SET deprecated = 1, \
                     valid_until = CASE WHEN valid_until < ?1 THEN valid_until ELSE ?1 END, \
                     deprecate_reason = ?2, updated_at = ?1, deprecated_at = ?1 \
                     WHERE (id IN (SELECT value FROM json_each(?3)) OR namespace = ?4) AND +deprecated = 0 \
                     RETURNING id",
                )
                .map_err(|e| Error::db("database operation", e))?;
            let rows = stmt
                .query_map(params![now, reason, ids_json, namespace], |row| row.get(0))
                .map_err(|e| Error::db("database operation", e))?;
            rows.collect::<Result<_, _>>()
                .map_err(|e| Error::db("database operation", e))?
        };
        tx.commit()
            .map_err(|e| Error::db("commit transaction", e))?;
        Ok(deprecated)
    }

    /// Deprecate a memory by ID. Sets deprecated=1 and valid_until=now; a live
    /// memory whose caller-set valid_until is already earlier keeps it (#1598).
    /// An already deprecated memory is left as it is.
    pub fn deprecate(&self, id: &str) -> Result<(), Error> {
        let ids_json =
            serde_json::to_string(&[id]).map_err(|e| Error::db("database operation", e))?;
        self.deprecate_live(Some(&ids_json), None, None)?;
        Ok(())
    }

    /// Deprecate a memory with a human-readable reason (#929).
    ///
    /// Sets deprecated=1, valid_until=now (an earlier caller-set valid_until
    /// is kept, #1598), deprecate_reason=reason.
    /// The reason is stored for audit trail and pending-review display.
    pub fn deprecate_with_reason(&self, id: &str, reason: &str) -> Result<(), Error> {
        let ids_json =
            serde_json::to_string(&[id]).map_err(|e| Error::db("database operation", e))?;
        if self
            .deprecate_live(Some(&ids_json), None, Some(reason))?
            .is_empty()
        {
            // Check if the memory exists at all (already deprecated or not found)
            let exists: bool = self
                .conn
                .query_row("SELECT 1 FROM memories WHERE id = ?1", params![id], |_| {
                    Ok(true)
                })
                .unwrap_or(false);
            if !exists {
                return Err(Error::db_msg(format!(
                    "Memory with id='{id}' not found in store. Nothing was deprecated."
                )));
            }
            // Already deprecated: idempotent success.
        }
        Ok(())
    }

    /// Bulk deprecate by IDs with a shared reason (#929).
    ///
    /// Soft-delete variant of `delete_by_ids`. Returns count of deprecated rows.
    pub fn deprecate_by_ids(&self, ids: &[String], reason: &str) -> Result<usize, Error> {
        if ids.is_empty() {
            return Ok(0);
        }
        let ids_json =
            serde_json::to_string(ids).map_err(|e| Error::db("database operation", e))?;
        Ok(self
            .deprecate_live(Some(&ids_json), None, Some(reason))?
            .len())
    }

    /// Soft-delete (deprecate) every active memory in a namespace (#1181).
    ///
    /// Never hard-deletes — deprecated memories stay restorable via
    /// `promote()`, consistent with the lifecycle philosophy (#929).
    /// Returns the number of newly deprecated rows.
    pub fn deprecate_by_namespace(&self, name: &str, reason: &str) -> Result<usize, Error> {
        Ok(self.deprecate_live(None, Some(name), Some(reason))?.len())
    }

    /// Restore a deprecated memory to active state (#929).
    ///
    /// Clears the deprecated flag and deprecate_reason, and puts back the
    /// `valid_until` the deprecation recorded (#1877). The record is the
    /// `deprecated` or `superseded` event whose `valid_until_set` is the value
    /// now in the column. Without one (a memory deprecated by an earlier
    /// release, or imported as deprecated) `valid_until` is cleared.
    /// Returns false if the memory was not deprecated or doesn't exist.
    pub fn undeprecate(&self, id: &str) -> Result<bool, Error> {
        let now = chrono::Utc::now().to_rfc3339();
        let rows = self
            .conn
            .execute(
                "UPDATE memories SET deprecated = 0, deprecate_reason = NULL, deprecated_at = NULL, updated_at = ?1, \
                 valid_until = (SELECT json_extract(e.event_data, '$.valid_until_before') \
                     FROM timeline_events e \
                     WHERE e.memory_id = memories.id AND e.event_type IN (?3, ?4) \
                     AND CASE WHEN json_valid(e.event_data) \
                         THEN json_extract(e.event_data, '$.valid_until_set') END = memories.valid_until \
                     ORDER BY e.id DESC LIMIT 1) \
                 WHERE id = ?2 AND deprecated = 1",
                params![
                    now,
                    id,
                    TimelineEventType::Deprecated.as_str(),
                    TimelineEventType::Superseded.as_str()
                ],
            )
            .map_err(|e| Error::db("database operation", e))?;
        Ok(rows > 0)
    }

    /// Find memories that contradict a new embedding (high similarity, same namespace).
    /// Returns memories with cosine similarity > threshold that are not already deprecated.
    pub fn find_similar(&self, namespace: &str, limit: usize) -> Result<Vec<Memory>, Error> {
        let mut stmt = self
            .conn
            .prepare(
                concat!("SELECT ", memory_columns!(), "
                 FROM memories WHERE namespace = ?1 AND deprecated = 0 ORDER BY created_at DESC LIMIT ?2"),
            )
            .map_err(|e| Error::db("database operation", e))?;
        let rows = stmt
            .query_map(params![namespace, limit as i64], row_to_memory)
            .map_err(|e| Error::db("database operation", e))?;
        let mut memories = Vec::new();
        for row in rows {
            memories.push(row.map_err(|e| Error::db("database operation", e))?);
        }
        Ok(memories)
    }

    /// Prune (delete) cold, deprecated, or expired memories based on TTL.
    /// Returns count of pruned memories.
    pub fn prune_ttl(&self, ttl_days: u32, namespace: Option<&str>) -> Result<usize, Error> {
        let ns = namespace.unwrap_or(DEFAULT_NAMESPACE);
        // Compute cutoff in Rust (RFC3339) to match stored timestamp format.
        let cutoff = (chrono::Utc::now() - chrono::Duration::days(ttl_days as i64)).to_rfc3339();
        let deleted = self
            .conn
            .execute(
                "DELETE FROM memories WHERE namespace = ?1
                 AND deprecated = 1
                 AND updated_at < ?2",
                params![ns, cutoff],
            )
            .map_err(|e| Error::db("database operation", e))?;
        Ok(deleted)
    }

    /// Find deprecated memories eligible for pruning (dry-run).
    pub fn find_deprecated_for_prune(
        &self,
        ttl_days: u32,
        namespace: Option<&str>,
    ) -> Result<Vec<Memory>, Error> {
        let ns = namespace.unwrap_or(DEFAULT_NAMESPACE);
        let cutoff = (chrono::Utc::now() - chrono::Duration::days(ttl_days as i64)).to_rfc3339();
        let mut stmt = self
            .conn
            .prepare(concat!(
                "SELECT ",
                memory_columns!(),
                "
                 FROM memories WHERE namespace = ?1
                 AND deprecated = 1
                 AND updated_at < ?2
                 ORDER BY updated_at ASC"
            ))
            .map_err(|e| Error::db("database operation", e))?;
        let rows = stmt
            .query_map(params![ns, cutoff], row_to_memory)
            .map_err(|e| Error::db("database operation", e))?;
        let mut memories = Vec::new();
        for row in rows {
            memories.push(row.map_err(|e| Error::db("database operation", e))?);
        }
        Ok(memories)
    }

    /// Delete memories by specific IDs. Returns count of deleted rows.
    /// Use this instead of criteria-based delete to avoid TOCTOU races.
    pub fn delete_by_ids(&self, ids: &[String]) -> Result<usize, Error> {
        if ids.is_empty() {
            return Ok(0);
        }
        // Single statement (atomic) with the ids as one JSON-array parameter:
        // no dynamic SQL and no bound-parameter limit.
        let ids_json =
            serde_json::to_string(ids).map_err(|e| Error::db("database operation", e))?;
        let deleted = self
            .conn
            .execute(
                "DELETE FROM memories WHERE id IN (SELECT value FROM json_each(?1))",
                params![ids_json],
            )
            .map_err(|e| Error::db("database operation", e))?;
        Ok(deleted)
    }
}
