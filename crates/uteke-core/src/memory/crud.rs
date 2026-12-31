//! Core CRUD operations — insert, get, delete, update, list, search, count.

use crate::Error;
use crate::memory::store::{memory_columns, memory_columns_m};
use crate::memory::types::Memory;
use rusqlite::{OptionalExtension, params};

use super::store::{row_to_memory, serialize_embedding};

/// The `+` keeps SQLite off the `deprecated` index: nearly every row matches
/// there, so it read the whole store to check a handful of ids (#1888).
const LIVE_IDS_SQL: &str = "SELECT id FROM memories \
     WHERE id IN (SELECT value FROM json_each(?1)) \
       AND +deprecated = 0 \
       AND (?2 IS NULL OR namespace = ?2)";

/// Detect whether content is valid JSON (object or array).
/// Returns "json" if it parses as JSON and starts with `{` or `[`, otherwise "text".
pub fn detect_content_type(content: &str) -> &'static str {
    let trimmed = content.trim();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && serde_json::from_str::<serde_json::Value>(content).is_ok()
    {
        "json"
    } else {
        "text"
    }
}

/// The text a memory is embedded as: JSON is flattened first.
pub(crate) fn embedding_text(content: &str) -> String {
    if detect_content_type(content) == "json" {
        flatten_json_for_embedding(content)
    } else {
        content.to_string()
    }
}

/// Flatten JSON content to a text representation for embedding.
/// Example: `{"name": "Alice", "role": "CTO"}` → "name: Alice, role: CTO"
pub(crate) fn flatten_json_for_embedding(content: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(content) {
        if let Some(obj) = v.as_object() {
            let pairs: Vec<String> = obj
                .iter()
                .map(|(k, v)| format!("{}: {}", k, flatten_value(v)))
                .collect();
            return pairs.join(", ");
        }
        // For arrays, flatten each element
        if let Some(arr) = v.as_array() {
            let items: Vec<String> = arr.iter().map(flatten_value).collect();
            return items.join(", ");
        }
    }
    content.to_string()
}

fn flatten_value(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Object(map) => {
            let pairs: Vec<String> = map
                .iter()
                .map(|(k, val)| format!("{}: {}", k, flatten_value(val)))
                .collect();
            format!("{{{}}}", pairs.join(", "))
        }
        serde_json::Value::Array(arr) => {
            let items: Vec<String> = arr.iter().map(flatten_value).collect();
            format!("[{}]", items.join(", "))
        }
    }
}

impl super::Store {
    /// Insert a new memory. Returns the inserted memory's ID.
    pub fn insert(&self, memory: &Memory) -> Result<(), Error> {
        let embedding_blob = serialize_embedding(&memory.embedding);
        let tags_json =
            serde_json::to_string(&memory.tags).map_err(|e| Error::db("database operation", e))?;
        let metadata_json = serde_json::to_string(&memory.metadata)
            .map_err(|e| Error::db("database operation", e))?;

        // Wrap INSERT + tag inserts in a transaction for atomicity.
        // If any tag insert fails, the entire operation rolls back.
        // Using unchecked_transaction (same pattern as tags.rs/documents.rs) for
        // consistency — safe because Store access is serialized via Mutex<Uteke>.
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("Failed to begin transaction", e))?;

        let result = self.try_insert_memory(memory, &embedding_blob, &tags_json, &metadata_json);
        match result {
            Ok(()) => {
                tx.commit()
                    .map_err(|e| Error::db("Failed to commit transaction", e))?;
                Ok(())
            }
            Err(e) => {
                // Drop tx triggers automatic rollback.
                Err(e)
            }
        }
    }

    /// Internal helper: performs the actual INSERT + tag inserts.
    /// Called within a transaction by `insert()`.
    fn try_insert_memory(
        &self,
        memory: &Memory,
        embedding_blob: &[u8],
        tags_json: &str,
        metadata_json: &str,
    ) -> Result<(), Error> {
        self.conn
            .execute(
                "INSERT INTO memories (id, content, embedding, tags, metadata, created_at, updated_at, namespace, access_count, last_accessed, deprecated, valid_from, valid_until, memory_type, importance, pinned, content_type, slug, source, source_type, author_type, deprecated_at, recall_count, author)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
                params![
                    memory.id,
                    memory.content,
                    embedding_blob,
                    tags_json,
                    metadata_json,
                    memory.created_at.to_rfc3339(),
                    memory.updated_at.to_rfc3339(),
                    memory.namespace,
                    memory.access_count,
                    memory.last_accessed.map(|t| t.to_rfc3339()),
                    memory.deprecated as i32,
                    memory.valid_from.map(|t| t.to_rfc3339()),
                    memory.valid_until.map(|t| t.to_rfc3339()),
                    memory.memory_type,
                    memory.importance,
                    memory.pinned as i32,
                    memory.content_type,
                    memory.slug,
                    memory.source,
                    memory.source_type,
                    memory.author_type,
                    memory.deprecated_at.map(|t| t.to_rfc3339()),
                    memory.recall_count,
                    memory.author,
                ],
            )
            .map_err(|e| Error::db("Failed to insert memory", e))?;

        // Dual-write: insert tags into junction table
        for tag in &memory.tags {
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO memory_tags (memory_id, tag) VALUES (?1, ?2)",
                    params![memory.id, tag],
                )
                .map_err(|e| Error::db("Failed to insert tag", e))?;
        }

        Ok(())
    }

    /// Count all active (non-deprecated) memories across all namespaces.
    /// Used by room recall to set a dynamic fetch limit (#894).
    pub fn count_all_memories(&self) -> Result<usize, Error> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM memories WHERE deprecated = 0",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|c| c as usize)
            .map_err(|e| Error::db("count_all_memories", e))
    }

    /// Get a memory by its ID.
    pub fn get_by_id(&self, id: &str) -> Result<Option<Memory>, Error> {
        let mut stmt = self
            .conn
            .prepare(concat!(
                "SELECT ",
                memory_columns!(),
                " FROM memories WHERE id = ?1"
            ))
            .map_err(|e| Error::db("Failed to prepare statement for get_by_id", e))?;

        let result = stmt
            .query_row(params![id], row_to_memory)
            .optional()
            .map_err(|e| Error::db("Failed to get memory by ID", e))?;

        Ok(result)
    }

    /// Batch-fetch multiple memories by ID in a single query.
    ///
    /// Eliminates N+1 queries in recall(), room_recall(), and graph BFS
    /// where many IDs are looked up one-by-one.
    /// Returns memories in arbitrary order; callers should build a HashMap.
    pub fn get_by_ids(&self, ids: &[&str]) -> Result<Vec<Memory>, Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut memories = Vec::new();
        // SQLite has a default limit of 999 host parameters (SQLITE_MAX_VARIABLE_NUMBER).
        // Chunk to stay safely under the limit.
        const CHUNK_SIZE: usize = 900;
        for chunk in ids.chunks(CHUNK_SIZE) {
            let placeholders = chunk.iter().map(|_| "?").collect::<Vec<_>>().join(",");
            let sql = format!(
                concat!(
                    "SELECT ",
                    memory_columns!(),
                    " FROM memories WHERE id IN ({})"
                ),
                placeholders
            );
            let mut stmt = self
                .conn
                .prepare(&sql)
                .map_err(|e| Error::db("Failed to prepare statement for get_by_ids", e))?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(chunk.iter()), |row| {
                    row_to_memory(row)
                })
                .map_err(|e| Error::db("Failed to query memories by IDs", e))?;
            for row in rows {
                memories.push(row.map_err(|e| Error::db("Failed to deserialize memory row", e))?);
            }
        }
        Ok(memories)
    }

    /// Resolve a short ID (prefix) to a full memory ID.
    ///
    /// `list` and `room_recall` display only the first 8 chars of each UUID.
    /// This method resolves that prefix back to the full ID so `forget` can
    /// accept what `list` shows (#794).
    ///
    /// Returns `Ok(Some(id))` if exactly one match, `Ok(None)` if zero,
    /// or `Err` if multiple matches (ambiguous prefix).
    pub fn resolve_id_prefix(&self, prefix: &str) -> Result<Option<String>, Error> {
        // `%`, `_` and the escape character are literals here: an id is never a
        // pattern, and a wildcard would let `forget` resolve (and delete) a
        // memory the caller did not name.
        let escaped = prefix
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("{escaped}%");
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM memories WHERE id LIKE ?1 ESCAPE '\\'")
            .map_err(|e| Error::db("Failed to prepare statement for resolve_id_prefix", e))?;

        let ids: Vec<String> = stmt
            .query_map(params![pattern], |row| row.get(0))
            .map_err(|e| Error::db("Failed to query id prefix", e))?
            .filter_map(|r| r.ok())
            .collect();

        match ids.len() {
            0 => Ok(None),
            1 => Ok(Some(ids[0].clone())),
            _ => Err(Error::Validation(format!(
                "Ambiguous ID prefix '{prefix}' — matches {} memories. Use a longer prefix.",
                ids.len()
            ))),
        }
    }

    /// Get a memory by its ID, only if it belongs to `namespace`.
    ///
    /// Used by edge auto-wiring (#346) to enforce namespace isolation on
    /// `^<uuid>` / `><uuid>` / `rel:*:<id>` references. Returns None when the
    /// memory does not exist OR exists in a different namespace.
    pub fn get_by_id_in_namespace(
        &self,
        id: &str,
        namespace: Option<&str>,
    ) -> Result<Option<Memory>, Error> {
        let ns = namespace.unwrap_or(crate::memory::types::DEFAULT_NAMESPACE);
        let mut stmt = self
            .conn
            .prepare(concat!(
                "SELECT ",
                memory_columns!(),
                " FROM memories WHERE id = ?1 AND namespace = ?2"
            ))
            .map_err(|e| Error::db("Failed to prepare statement for get_by_id_in_namespace", e))?;

        let result = stmt
            .query_row(params![id, ns], row_to_memory)
            .optional()
            .map_err(|e| Error::db("Failed to get memory by ID in namespace", e))?;

        Ok(result)
    }

    /// Delete a memory by ID. Returns true if a row was deleted.
    pub fn delete(&self, id: &str) -> Result<bool, Error> {
        let deleted = self
            .conn
            .execute("DELETE FROM memories WHERE id = ?1", params![id])
            .map_err(|e| Error::db("Failed to delete memory", e))?;
        Ok(deleted > 0)
    }

    /// Update an existing memory.
    ///
    /// Note: Only updates content, embedding, tags, metadata, updated_at, and namespace.
    /// Fields NOT updated: access_count, last_accessed, deprecated, valid_from,
    /// valid_until, memory_type. Use dedicated methods for those.
    #[allow(dead_code)]
    pub fn update(&self, memory: &Memory) -> Result<(), Error> {
        let embedding_blob = serialize_embedding(&memory.embedding);
        let tags_json =
            serde_json::to_string(&memory.tags).map_err(|e| Error::db("database operation", e))?;
        let metadata_json = serde_json::to_string(&memory.metadata)
            .map_err(|e| Error::db("database operation", e))?;

        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("begin transaction", e))?;

        tx.execute(
            "UPDATE memories SET content = ?2, embedding = ?3, tags = ?4, metadata = ?5, updated_at = ?6, namespace = ?7
             WHERE id = ?1",
            params![
                memory.id,
                memory.content,
                embedding_blob,
                tags_json,
                metadata_json,
                memory.updated_at.to_rfc3339(),
                memory.namespace,
            ],
        )
        .map_err(|e| Error::db("database operation", e))?;

        // Dual-write: sync junction table tags
        tx.execute(
            "DELETE FROM memory_tags WHERE memory_id = ?1",
            params![memory.id],
        )
        .map_err(|e| Error::db("delete old tags", e))?;
        for tag in &memory.tags {
            tx.execute(
                "INSERT OR IGNORE INTO memory_tags (memory_id, tag) VALUES (?1, ?2)",
                params![memory.id, tag],
            )
            .map_err(|e| Error::db("insert tag", e))?;
        }

        tx.commit()
            .map_err(|e| Error::db("commit transaction", e))?;
        Ok(())
    }

    /// Partial update of specific memory fields (#659).
    ///
    /// Only modifies fields that are `Some(...)` in the parameters.
    /// Returns true if a row was found and updated, false if the memory ID
    /// does not exist. Always sets `updated_at` to the provided timestamp.
    ///
    /// When `tags` is `Some`, performs dual-write: replaces junction table.
    /// `content` comes with its new vector: a rebuild of the index reads the
    /// vectors from here, so one that only reached the index would be undone.
    #[allow(clippy::too_many_arguments)]
    pub fn update_fields(
        &self,
        id: &str,
        content: Option<(&str, &[f32])>,
        tags: Option<&[String]>,
        metadata: Option<&serde_json::Value>,
        importance: Option<f64>,
        pinned: Option<bool>,
        memory_type: Option<&str>,
        updated_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool, Error> {
        let mut set_clauses: Vec<String> = Vec::new();
        let mut params_vec: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

        // updated_at is always set
        set_clauses.push("updated_at = ?".to_string());
        params_vec.push(Box::new(updated_at.to_rfc3339()));

        if let Some((c, embedding)) = content {
            set_clauses.push("content = ?".to_string());
            params_vec.push(Box::new(c.to_string()));
            set_clauses.push("embedding = ?".to_string());
            params_vec.push(Box::new(super::store::serialize_embedding(embedding)));
            // Detect content_type for JSON content
            let ct = detect_content_type(c);
            set_clauses.push("content_type = ?".to_string());
            params_vec.push(Box::new(ct.to_string()));
        }
        if let Some(t) = tags {
            let tags_json =
                serde_json::to_string(t).map_err(|e| Error::db("database operation", e))?;
            set_clauses.push("tags = ?".to_string());
            params_vec.push(Box::new(tags_json));
        }
        if let Some(m) = metadata {
            let meta_json =
                serde_json::to_string(m).map_err(|e| Error::db("database operation", e))?;
            set_clauses.push("metadata = ?".to_string());
            params_vec.push(Box::new(meta_json));
        }
        if let Some(imp) = importance {
            set_clauses.push("importance = ?".to_string());
            params_vec.push(Box::new(imp));
        }
        if let Some(p) = pinned {
            set_clauses.push("pinned = ?".to_string());
            params_vec.push(Box::new(p as i32));
        }
        if let Some(mt) = memory_type {
            set_clauses.push("memory_type = ?".to_string());
            params_vec.push(Box::new(mt.to_string()));
        }

        if set_clauses.is_empty() {
            // Nothing to update — check existence
            let exists: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM memories WHERE id = ?1)",
                    params![id],
                    |row| row.get(0),
                )
                .map_err(|e| Error::db("database operation", e))?;
            return Ok(exists);
        }

        let sql = format!(
            "UPDATE memories SET {} WHERE id = ?",
            set_clauses.join(", ")
        );
        params_vec.push(Box::new(id.to_string()));

        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("begin transaction", e))?;

        // The hash before the write, for the `updated` event below. Read in
        // the transaction so the chain links the row that was overwritten.
        let previous_hash: Option<String> = if content.is_some() {
            tx.query_row(
                "SELECT source_hash FROM memories WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| Error::db("read source hash", e))?
            .flatten()
        } else {
            None
        };

        let param_refs: Vec<&dyn rusqlite::types::ToSql> =
            params_vec.iter().map(|b| b.as_ref()).collect();
        let rows = tx
            .execute(&sql, param_refs.as_slice())
            .map_err(|e| Error::db("update memory fields", e))?;

        // A content write through the API refreshes `source_hash` and records
        // an `updated` event that links the old hash to the new one (#1595,
        // the same shape as uteke-cloud #354). Both happen in this
        // transaction: if either fails, the content write rolls back, so a
        // hash mismatch only ever means the content changed outside the API.
        if let (Some((c, _)), true) = (content, rows > 0) {
            let new_hash = crate::provenance::content_hash(c);
            tx.execute(
                "UPDATE memories SET source_hash = ?1 WHERE id = ?2",
                params![new_hash, id],
            )
            .map_err(|e| Error::db("refresh source hash", e))?;
            let event_data = serde_json::json!({
                "fields": ["content"],
                "previous_hash": previous_hash,
                "source_hash": new_hash,
            });
            let evidence = serde_json::json!([{ "memory": id, "relation": "subject" }]);
            tx.execute(
                "INSERT INTO timeline_events (memory_id, event_type, event_data, created_at, actor, evidence_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    id,
                    crate::timeline::TimelineEventType::Updated.as_str(),
                    event_data.to_string(),
                    updated_at.to_rfc3339(),
                    "system:edit",
                    evidence.to_string(),
                ],
            )
            .map_err(|e| Error::db("record update event", e))?;
        }

        // Dual-write: sync junction table tags if tags were provided
        if tags.is_some() {
            tx.execute("DELETE FROM memory_tags WHERE memory_id = ?1", params![id])
                .map_err(|e| Error::db("delete old tags", e))?;
            if let Some(t) = tags {
                for tag in t {
                    tx.execute(
                        "INSERT OR IGNORE INTO memory_tags (memory_id, tag) VALUES (?1, ?2)",
                        params![id, tag],
                    )
                    .map_err(|e| Error::db("insert tag", e))?;
                }
            }
        }

        tx.commit()
            .map_err(|e| Error::db("commit transaction", e))?;
        Ok(rows > 0)
    }

    /// List memories with optional tag filter, namespace filter, and pagination.
    ///
    /// When `namespace` is `None`, returns memories from ALL namespaces (#526).
    /// When `tag` is provided, filters by tag across the specified (or all) namespaces.
    pub fn list(
        &self,
        tag: Option<&str>,
        namespace: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<Memory>, Error> {
        let mut memories = Vec::new();

        match (namespace, tag) {
            // Both namespace and tag specified
            (Some(ns), Some(t)) => {
                let mut stmt = self
                    .conn
                    .prepare(concat!(
                        "SELECT ",
                        memory_columns!(),
                        " \
                         FROM memories WHERE namespace = ?1 AND deprecated = 0 AND EXISTS \
                         (SELECT 1 FROM memory_tags WHERE memory_id = memories.id AND tag = ?2) \
                         ORDER BY created_at DESC LIMIT ?3 OFFSET ?4"
                    ))
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map(params![ns, t, limit as i64, offset as i64], row_to_memory)
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    memories.push(row.map_err(|e| Error::db("database operation", e))?);
                }
            }
            // Namespace specified, no tag
            (Some(ns), None) => {
                let mut stmt = self
                    .conn
                    .prepare(concat!(
                        "SELECT ",
                        memory_columns!(),
                        " \
                         FROM memories WHERE namespace = ?1 AND deprecated = 0 \
                         ORDER BY created_at DESC LIMIT ?2 OFFSET ?3"
                    ))
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map(params![ns, limit as i64, offset as i64], row_to_memory)
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    memories.push(row.map_err(|e| Error::db("database operation", e))?);
                }
            }
            // Tag specified, no namespace (cross-namespace tag search)
            (None, Some(t)) => {
                let mut stmt = self
                    .conn
                    .prepare(concat!(
                        "SELECT ",
                        memory_columns!(),
                        " \
                         FROM memories WHERE deprecated = 0 AND EXISTS \
                         (SELECT 1 FROM memory_tags WHERE memory_id = memories.id AND tag = ?1) \
                         ORDER BY created_at DESC LIMIT ?2 OFFSET ?3"
                    ))
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map(params![t, limit as i64, offset as i64], row_to_memory)
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    memories.push(row.map_err(|e| Error::db("database operation", e))?);
                }
            }
            // No namespace, no tag — all memories across all namespaces (#526)
            (None, None) => {
                let mut stmt = self
                    .conn
                    .prepare(concat!(
                        "SELECT ",
                        memory_columns!(),
                        " \
                         FROM memories WHERE deprecated = 0 \
                         ORDER BY created_at DESC LIMIT ?1 OFFSET ?2"
                    ))
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map(params![limit as i64, offset as i64], row_to_memory)
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    memories.push(row.map_err(|e| Error::db("database operation", e))?);
                }
            }
        }
        Ok(memories)
    }

    /// Search memories by content using LIKE (simple full-text for v2).
    /// Search memories by content using LIKE (simple full-text for v2).
    ///
    /// `namespace=None` searches ACROSS all namespaces (matches list(None)
    /// semantics, #526) — previously it coerced None to the default namespace,
    /// hiding results from other namespaces from cross-namespace callers
    /// such as MCP `uteke_search` invoked without a namespace argument (#1051).
    pub fn search_content(
        &self,
        query: &str,
        namespace: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Memory>, Error> {
        // Escape SQL LIKE wildcards so user input is treated as literal text
        // Using '!' as escape character — unambiguous on all platforms
        let escaped = query
            .replace('!', "!!")
            .replace('%', "!%")
            .replace('_', "!_");
        let pattern = format!("%{escaped}%");
        let sql = match namespace {
            Some(_) => {
                concat!("SELECT ", memory_columns!(), "
                 FROM memories WHERE namespace = ?1 AND deprecated = 0 AND content LIKE ?2 ESCAPE '!'
                 ORDER BY created_at DESC LIMIT ?3")
            }
            None => {
                concat!(
                    "SELECT ",
                    memory_columns!(),
                    "
                 FROM memories WHERE deprecated = 0 AND content LIKE ?1 ESCAPE '!'
                 ORDER BY created_at DESC LIMIT ?2"
                )
            }
        };
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| Error::db("database operation", e))?;

        let rows = match namespace {
            Some(ns) => stmt
                .query_map(params![ns, pattern, limit as i64], row_to_memory)
                .map_err(|e| Error::db("database operation", e))?,
            None => stmt
                .query_map(params![pattern, limit as i64], row_to_memory)
                .map_err(|e| Error::db("database operation", e))?,
        };

        let mut memories = Vec::new();
        for row in rows {
            let m = row.map_err(|e| Error::db("database operation", e))?;
            memories.push(m);
        }
        Ok(memories)
    }

    /// The current vector of an index key, a memory id or `chunk:<id>`; `None`
    /// for one that is gone, deprecated or not embedded yet.
    pub(crate) fn stored_vector(&self, key: &str) -> Result<Option<Vec<f32>>, Error> {
        let (sql, id) = match key.strip_prefix("chunk:") {
            Some(chunk) => ("SELECT embedding FROM document_chunks WHERE id = ?1", chunk),
            None => (
                "SELECT embedding FROM memories WHERE id = ?1 AND deprecated = 0",
                key,
            ),
        };
        let blob: Option<Option<Vec<u8>>> = self
            .conn
            .query_row(sql, params![id], |row| row.get(0))
            .optional()
            .map_err(|e| Error::db("read stored vector", e))?;
        Ok(blob
            .flatten()
            .map(|b| super::store::deserialize_embedding(&b))
            .filter(|v| !v.is_empty()))
    }

    /// Load all memories for index rebuilding, optionally filtered by namespace.
    pub fn load_all(&self, namespace: Option<&str>) -> Result<Vec<Memory>, Error> {
        // Filter out NULL embeddings — they cannot be inserted into the vector
        // index and cause dimension-mismatch crashes during build() (#992).
        // Deprecated (soft-deleted) rows are excluded: they are hidden from
        // recall and must not re-enter the vector index on repair/verify (#1047).
        let sql = match namespace {
            Some(_) => {
                concat!(
                    "SELECT ",
                    memory_columns!(),
                    " FROM memories WHERE namespace = ?1 AND embedding IS NOT NULL AND deprecated = 0 ORDER BY created_at"
                )
            }
            None => {
                concat!(
                    "SELECT ",
                    memory_columns!(),
                    " FROM memories WHERE embedding IS NOT NULL AND deprecated = 0 ORDER BY created_at"
                )
            }
        };

        let mut memories = Vec::new();
        match namespace {
            Some(ns) => {
                let mut stmt = self
                    .conn
                    .prepare(sql)
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map(params![ns], row_to_memory)
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    let m = row.map_err(|e| Error::db("database operation", e))?;
                    memories.push(m);
                }
            }
            None => {
                let mut stmt = self
                    .conn
                    .prepare(sql)
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map([], row_to_memory)
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    let m = row.map_err(|e| Error::db("database operation", e))?;
                    memories.push(m);
                }
            }
        }
        Ok(memories)
    }

    /// Load active memories whose embedding is missing (SQL NULL or empty blob).
    ///
    /// Unlike [`load_all`], this deliberately includes NULL-embedding rows: it is
    /// the scan source for `repair --reembed` (#1146). The NULL guard in
    /// `load_all` exists to keep such rows out of `index.build()` (#992), but
    /// reusing it as the reembed scan made NULL rows permanently invisible to
    /// the one tool designed to fix them.
    pub fn load_missing_embeddings(&self, namespace: Option<&str>) -> Result<Vec<Memory>, Error> {
        let sql = match namespace {
            Some(_) => {
                concat!(
                    "SELECT ",
                    memory_columns!(),
                    " FROM memories WHERE namespace = ?1 AND (embedding IS NULL OR length(embedding) = 0) AND deprecated = 0 ORDER BY created_at"
                )
            }
            None => {
                concat!(
                    "SELECT ",
                    memory_columns!(),
                    " FROM memories WHERE (embedding IS NULL OR length(embedding) = 0) AND deprecated = 0 ORDER BY created_at"
                )
            }
        };

        let mut memories = Vec::new();
        match namespace {
            Some(ns) => {
                let mut stmt = self
                    .conn
                    .prepare(sql)
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map(params![ns], row_to_memory)
                    .map_err(|e| Error::db("database store operation", e))?;
                for row in rows {
                    let m = row.map_err(|e| Error::db("database operation", e))?;
                    memories.push(m);
                }
            }
            None => {
                let mut stmt = self
                    .conn
                    .prepare(sql)
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map([], row_to_memory)
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    let m = row.map_err(|e| Error::db("database operation", e))?;
                    memories.push(m);
                }
            }
        }
        Ok(memories)
    }

    /// `(id, content)` of every memory, deprecated ones included (#1842).
    pub(crate) fn all_memory_texts(&self) -> Result<Vec<(String, String)>, Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, content FROM memories ORDER BY created_at")
            .map_err(|e| Error::db("prepare memory texts", e))?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| Error::db("read memory texts", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| Error::db("read memory texts", e))
    }

    /// Store the vector of `content` and touch nothing else. `false` when the
    /// memory is gone or its text is another one by now.
    pub(crate) fn set_memory_embedding(
        &self,
        id: &str,
        content: &str,
        embedding: &[f32],
    ) -> Result<bool, Error> {
        self.conn
            .execute(
                "UPDATE memories SET embedding = ?1 WHERE id = ?2 AND content = ?3",
                params![serialize_embedding(embedding), id, content],
            )
            .map(|rows| rows > 0)
            .map_err(|e| Error::db("set memory embedding", e))
    }

    /// The recorded embedding identity — what produced the persisted vectors
    /// (#1842). `None` for stores predating the fingerprint (identity
    /// unknown; doctor reports it as such until the first
    /// `repair --reembed --force` stamps it).
    pub fn embedding_identity(&self) -> Result<Option<String>, Error> {
        self.conn
            .query_row(
                "SELECT value FROM embedding_meta WHERE key = 'identity'",
                [],
                |row| row.get::<_, String>(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                e => Err(Error::db("read embedding identity", e)),
            })
    }

    /// Record the embedding identity of the vectors in this store (#1842).
    pub fn set_embedding_identity(&self, identity: &str) -> Result<(), Error> {
        self.conn
            .execute(
                "INSERT INTO embedding_meta (key, value, updated_at) \
                 VALUES ('identity', ?1, strftime('%Y-%m-%dT%H:%M:%fZ','now')) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![identity],
            )
            .map(|_| ())
            .map_err(|e| Error::db("write embedding identity", e))
    }

    /// Whether ANY persisted vector exists (memories or document chunks).
    /// A store without vectors is fresh: the first embedder that builds
    /// stamps its identity (#1842). EXISTS probes, not COUNTs — this runs
    /// on every open and must not scan every embedding BLOB on populated
    /// stores.
    pub fn has_persisted_vectors(&self) -> Result<bool, Error> {
        let has_memory_vector: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM memories WHERE embedding IS NOT NULL AND length(embedding) > 0)",
                [],
                |row| row.get(0),
            )
            .map_err(|e| Error::db("probe persisted memory vectors", e))?;
        let has_chunk_vector: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM document_chunks WHERE embedding IS NOT NULL AND length(embedding) > 0)",
                [],
                |row| row.get(0),
            )
            .map_err(|e| Error::db("probe persisted chunk vectors", e))?;
        Ok(has_memory_vector || has_chunk_vector)
    }

    /// Count live memories whose content exceeds `min_chars` characters —
    /// a heuristic for entries that exceed the embedder's token context
    /// and were truncated at embed time (#1842).
    pub fn count_contents_over(&self, min_chars: i64) -> Result<i64, Error> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM memories WHERE deprecated = 0 AND length(content) > ?1",
                params![min_chars],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|e| Error::db("count long contents", e))
    }

    /// Count total memories, optionally filtered by namespace.
    /// Count ACTIVE (non-deprecated) memories, optionally filtered by namespace.
    ///
    /// Uniform contract: deprecated (soft-deleted) rows are excluded for both
    /// the namespaced and un-namespaced paths. The vector index only ever holds
    /// active rows (#1047), so counts from this method are directly comparable
    /// against `index.len()` in doctor/verify.
    ///
    /// Callers that need totals INCLUDING deprecated rows (reporting, stats)
    /// should use [`Store::count_all`].
    pub fn count(&self, namespace: Option<&str>) -> Result<usize, Error> {
        let count: usize = match namespace {
            Some(ns) => self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM memories WHERE namespace = ?1 AND deprecated = 0",
                    params![ns],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|e| Error::db("database operation", e))? as usize,
            None => self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM memories WHERE deprecated = 0",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|e| Error::db("database operation", e))? as usize,
        };
        Ok(count)
    }

    /// Count ALL memories including deprecated (soft-deleted) rows,
    /// optionally filtered by namespace. For reporting/audit callers that
    /// need raw totals; index comparisons should use [`Store::count`].
    pub fn count_all(&self, namespace: Option<&str>) -> Result<usize, Error> {
        let count: usize = match namespace {
            Some(ns) => self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM memories WHERE namespace = ?1",
                    params![ns],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|e| Error::db("database operation", e))? as usize,
            None => self
                .conn
                .query_row("SELECT COUNT(*) FROM memories", [], |row| {
                    row.get::<_, i64>(0)
                })
                .map_err(|e| Error::db("database operation", e))? as usize,
        };
        Ok(count)
    }

    /// Get all memory IDs in a namespace (#401).
    /// Used for namespace-scoped cosine auto-linking.
    pub fn memories_in_namespace(&self, namespace: &str) -> Result<Vec<String>, Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM memories WHERE namespace = ?1")
            .map_err(|e| Error::db("prepare memories_in_namespace", e))?;
        let ids: Vec<String> = stmt
            .query_map(params![namespace], |row| row.get(0))
            .map_err(|e| Error::db("query memories_in_namespace", e))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(ids)
    }

    /// Which of `ids` are live (not deprecated) memories, optionally limited
    /// to `namespace`? One query over the candidates only, so the cost is
    /// O(candidates) instead of O(memories in the namespace) — the hot
    /// `remember` path (dedup + cosine auto-link) used to load every id of the
    /// namespace on each write. Ids that are not memories (e.g. `chunk:<id>`
    /// document-chunk index keys) simply do not appear in the result.
    pub fn live_ids_in_namespace<S: AsRef<str>>(
        &self,
        ids: &[S],
        namespace: Option<&str>,
    ) -> Result<std::collections::HashSet<String>, Error> {
        if ids.is_empty() {
            return Ok(std::collections::HashSet::new());
        }
        let json = serde_json::to_string(&ids.iter().map(|s| s.as_ref()).collect::<Vec<_>>())
            .map_err(|e| Error::Validation(format!("candidate id list: {e}")))?;
        let mut stmt = self
            .conn
            .prepare_cached(LIVE_IDS_SQL)
            .map_err(|e| Error::db("prepare live_ids_in_namespace", e))?;
        let found = stmt
            .query_map(params![json, namespace], |row| row.get::<_, String>(0))
            .map_err(|e| Error::db("query live_ids_in_namespace", e))?
            .collect::<Result<_, _>>()
            .map_err(|e| Error::db("read live_ids_in_namespace", e))?;
        Ok(found)
    }

    /// Count memories grouped by memory_type in a namespace.
    pub fn memory_type_counts(&self, namespace: &str) -> Result<Vec<(String, usize)>, Error> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT memory_type, COUNT(*) as cnt FROM memories
                 WHERE namespace = ?1 AND deprecated = 0
                 GROUP BY memory_type ORDER BY cnt DESC",
            )
            .map_err(|e| Error::db("prepare memory_type_counts", e))?;
        let rows = stmt
            .query_map(params![namespace], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize))
            })
            .map_err(|e| Error::db("query memory_type_counts", e))?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row.map_err(|e| Error::db("memory_type_counts row", e))?);
        }
        Ok(result)
    }

    /// List memories that existed at a specific point in time.
    ///
    /// A memory existed at `point_in_time` if:
    /// - `created_at <= point_in_time`
    /// - `valid_from IS NULL OR valid_from <= point_in_time`
    /// - `valid_until IS NULL OR valid_until > point_in_time`
    /// - not deprecated, or deprecated after `point_in_time` (#1598)
    pub fn list_at_time(
        &self,
        tag: Option<&str>,
        namespace: Option<&str>,
        limit: usize,
        offset: usize,
        point_in_time: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<Memory>, Error> {
        self.list_at_time_with(tag, namespace, limit, offset, point_in_time, true)
    }

    /// [`Self::list_at_time`], optionally in history mode (#1598): with
    /// `history` a deprecated memory is kept when it was deprecated after
    /// `point_in_time` (`deprecated_at` unset or later, the rule of
    /// `memory_existed_at`), instead of every deprecated row being dropped.
    pub fn list_at_time_with(
        &self,
        tag: Option<&str>,
        namespace: Option<&str>,
        limit: usize,
        offset: usize,
        point_in_time: chrono::DateTime<chrono::Utc>,
        history: bool,
    ) -> Result<Vec<Memory>, Error> {
        let pit = point_in_time.to_rfc3339();

        let mut memories = Vec::new();
        match (namespace, tag) {
            // Both namespace and tag specified
            (Some(ns), Some(t)) => {
                let mut stmt = self
                    .conn
                    .prepare(concat!(
                        "SELECT ",
                        memory_columns_m!(),
                        " \
                         FROM memories m \
                         INNER JOIN memory_tags mt ON mt.memory_id = m.id \
                         WHERE m.namespace = ?1 \
                           AND m.created_at <= ?2 \
                           AND (m.valid_from IS NULL OR m.valid_from <= ?2) \
                           AND (m.valid_until IS NULL OR m.valid_until > ?2) \
                           AND (m.deprecated = 0 OR (?6 AND (m.deprecated_at IS NULL OR m.deprecated_at > ?2))) \
                           AND mt.tag = ?3 \
                         ORDER BY m.created_at DESC LIMIT ?4 OFFSET ?5"
                    ))
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map(
                        params![ns, pit, t, limit as i64, offset as i64, history],
                        row_to_memory,
                    )
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    memories.push(row.map_err(|e| Error::db("database operation", e))?);
                }
            }
            // Namespace specified, no tag
            (Some(ns), None) => {
                let mut stmt = self
                    .conn
                    .prepare(concat!(
                        "SELECT ",
                        memory_columns!(),
                        " \
                         FROM memories \
                         WHERE namespace = ?1 \
                           AND created_at <= ?2 \
                           AND (valid_from IS NULL OR valid_from <= ?2) \
                           AND (valid_until IS NULL OR valid_until > ?2) \
                           AND (deprecated = 0 OR (?5 AND (deprecated_at IS NULL OR deprecated_at > ?2))) \
                         ORDER BY created_at DESC LIMIT ?3 OFFSET ?4"
                    ))
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map(
                        params![ns, pit, limit as i64, offset as i64, history],
                        row_to_memory,
                    )
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    memories.push(row.map_err(|e| Error::db("database operation", e))?);
                }
            }
            // Tag specified, no namespace (cross-namespace tag search)
            (None, Some(t)) => {
                let mut stmt = self
                    .conn
                    .prepare(concat!(
                        "SELECT ",
                        memory_columns_m!(),
                        " \
                         FROM memories m \
                         INNER JOIN memory_tags mt ON mt.memory_id = m.id \
                         WHERE m.created_at <= ?1 \
                           AND (m.valid_from IS NULL OR m.valid_from <= ?1) \
                           AND (m.valid_until IS NULL OR m.valid_until > ?1) \
                           AND (m.deprecated = 0 OR (?5 AND (m.deprecated_at IS NULL OR m.deprecated_at > ?1))) \
                           AND mt.tag = ?2 \
                         ORDER BY m.created_at DESC LIMIT ?3 OFFSET ?4"
                    ))
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map(
                        params![pit, t, limit as i64, offset as i64, history],
                        row_to_memory,
                    )
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    memories.push(row.map_err(|e| Error::db("database operation", e))?);
                }
            }
            // No namespace, no tag — all namespaces at point in time (#526)
            (None, None) => {
                let mut stmt = self
                    .conn
                    .prepare(concat!(
                        "SELECT ",
                        memory_columns!(),
                        " \
                         FROM memories \
                         WHERE created_at <= ?1 \
                           AND (valid_from IS NULL OR valid_from <= ?1) \
                           AND (valid_until IS NULL OR valid_until > ?1) \
                           AND (deprecated = 0 OR (?4 AND (deprecated_at IS NULL OR deprecated_at > ?1))) \
                         ORDER BY created_at DESC LIMIT ?2 OFFSET ?3"
                    ))
                    .map_err(|e| Error::db("database operation", e))?;
                let rows = stmt
                    .query_map(
                        params![pit, limit as i64, offset as i64, history],
                        row_to_memory,
                    )
                    .map_err(|e| Error::db("database operation", e))?;
                for row in rows {
                    memories.push(row.map_err(|e| Error::db("database operation", e))?);
                }
            }
        }
        Ok(memories)
    }

    /// Deprecated memories that existed at `point_in_time` (#1598): written at
    /// or before it, deprecated after it (`deprecated_at` unset counts as
    /// after, like `memory_existed_at`). Deprecation removed their vector
    /// from the index, so history-mode recall scores them from the embedding
    /// kept in the row; rows without one are left out. `namespace` `None` =
    /// every namespace. The validity bounds are checked by the caller.
    pub fn deprecated_after(
        &self,
        namespace: Option<&str>,
        point_in_time: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<Memory>, Error> {
        let pit = point_in_time.to_rfc3339();
        let mut stmt = self
            .conn
            .prepare(concat!(
                "SELECT ",
                memory_columns!(),
                " \
                 FROM memories \
                 WHERE deprecated = 1 \
                   AND (deprecated_at IS NULL OR deprecated_at > ?1) \
                   AND created_at <= ?1 \
                   AND (?2 IS NULL OR namespace = ?2) \
                   AND length(embedding) > 0"
            ))
            .map_err(|e| Error::db("prepare deprecated_after", e))?;
        let rows = stmt
            .query_map(params![pit, namespace], row_to_memory)
            .map_err(|e| Error::db("query deprecated_after", e))?;
        rows.collect::<Result<_, _>>()
            .map_err(|e| Error::db("read deprecated_after", e))
    }

    /// Get the underlying database path, if file-based.
    pub fn path(&self) -> Option<std::path::PathBuf> {
        self.conn.path().map(std::path::PathBuf::from)
    }
}

impl super::Store {
    /// Count PINNED (never-decay) memories, optionally per namespace (#1052).
    pub fn count_pinned(&self, namespace: Option<&str>) -> Result<usize, Error> {
        let count: usize = match namespace {
            Some(ns) => self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM memories WHERE namespace = ?1 AND pinned = 1 AND deprecated = 0",
                    params![ns],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|e| Error::db("count_pinned", e))? as usize,
            None => self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM memories WHERE pinned = 1 AND deprecated = 0",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|e| Error::db("count_pinned", e))? as usize,
        };
        Ok(count)
    }

    /// List PINNED (never-decay) memories, newest first, optionally per namespace (#1804).
    pub fn list_pinned(&self, namespace: Option<&str>, limit: usize) -> Result<Vec<Memory>, Error> {
        // The namespace branch binds `?1` = namespace, `?2` = limit.
        let per_namespace = namespace.is_some();
        let mut stmt = self
            .conn
            .prepare(if per_namespace {
                concat!(
                    "SELECT ",
                    memory_columns!(),
                    " \
                     FROM memories \
                     WHERE pinned = 1 AND deprecated = 0 AND namespace = ?1 \
                     ORDER BY created_at DESC LIMIT ?2"
                )
            } else {
                concat!(
                    "SELECT ",
                    memory_columns!(),
                    " \
                     FROM memories \
                     WHERE pinned = 1 AND deprecated = 0 \
                     ORDER BY created_at DESC LIMIT ?1"
                )
            })
            .map_err(|e| Error::db("list_pinned", e))?;
        let rows = if per_namespace {
            stmt.query_map(params![namespace, limit as i64], row_to_memory)
        } else {
            stmt.query_map(params![limit as i64], row_to_memory)
        }
        .map_err(|e| Error::db("list_pinned", e))?;
        rows.collect::<Result<_, _>>()
            .map_err(|e| Error::db("list_pinned", e))
    }
}

#[cfg(test)]
mod content_type_tests {
    use super::*;

    #[test]
    fn test_detect_json_object() {
        assert_eq!(
            detect_content_type(r#"{"name": "Alice", "role": "CTO"}"#),
            "json"
        );
    }

    #[test]
    fn test_detect_json_array() {
        assert_eq!(detect_content_type(r#"[1, 2, 3]"#), "json");
    }

    #[test]
    fn test_detect_text_not_json() {
        assert_eq!(detect_content_type("hello world"), "text");
    }

    #[test]
    fn test_detect_text_looks_like_json_but_invalid() {
        assert_eq!(detect_content_type("{not valid json}"), "text");
    }

    #[test]
    fn test_flatten_simple_object() {
        let result = flatten_json_for_embedding(r#"{"name": "Alice", "role": "CTO"}"#);
        assert!(result.contains("name: Alice"));
        assert!(result.contains("role: CTO"));
    }

    #[test]
    fn test_flatten_with_numbers() {
        let result = flatten_json_for_embedding(r#"{"count": 42, "active": true}"#);
        assert!(result.contains("count: 42"));
        assert!(result.contains("active: true"));
    }

    #[test]
    fn test_flatten_array() {
        let result = flatten_json_for_embedding(r#"["rust", "python", "go"]"#);
        assert_eq!(result, "rust, python, go");
    }

    #[test]
    fn test_flatten_nested_object() {
        let result =
            flatten_json_for_embedding(r#"{"name": "Alice", "addr": {"city": "Jakarta"}}"#);
        assert!(result.contains("name: Alice"));
        assert!(result.contains("addr: {city: Jakarta}"));
    }

    #[test]
    fn test_flatten_invalid_json_returns_raw() {
        let result = flatten_json_for_embedding("not json at all");
        assert_eq!(result, "not json at all");
    }

    #[test]
    fn test_json_content_stored_with_correct_type() {
        let store = super::super::store::Store::open(":memory:").unwrap();
        let json_content = r#"{"name": "Alice", "role": "CTO", "timezone": "UTC+7"}"#;
        let memory = crate::memory::types::Memory {
            id: "json-test-1".to_string(),
            content: json_content.to_string(),
            embedding: vec![0.1; 768],
            tags: vec!["person".to_string()],
            metadata: serde_json::Value::Null,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            namespace: "default".to_string(),
            access_count: 0,
            recall_count: 0,
            last_accessed: None,
            deprecated: false,
            deprecated_at: None,
            valid_from: None,
            valid_until: None,
            memory_type: "fact".to_string(),
            importance: 0.5,
            pinned: false,
            content_type: "json".to_string(),
            slug: None,
            source: None,
            source_type: "user".to_string(),
            author_type: "agent".to_string(),
            author: None,
        };
        store.insert(&memory).unwrap();

        let retrieved = store.get_by_id("json-test-1").unwrap().unwrap();
        assert_eq!(retrieved.content_type, "json");
        assert_eq!(retrieved.content, json_content);
    }

    #[test]
    fn test_text_content_still_works() {
        let store = super::super::store::Store::open(":memory:").unwrap();
        let memory = crate::memory::types::Memory {
            id: "text-test-1".to_string(),
            content: "plain text memory".to_string(),
            embedding: vec![0.1; 768],
            tags: vec![],
            metadata: serde_json::Value::Null,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            namespace: "default".to_string(),
            access_count: 0,
            recall_count: 0,
            last_accessed: None,
            deprecated: false,
            deprecated_at: None,
            valid_from: None,
            valid_until: None,
            memory_type: "fact".to_string(),
            importance: 0.5,
            pinned: false,
            content_type: "text".to_string(),
            slug: None,
            source: None,
            source_type: "user".to_string(),
            author_type: "agent".to_string(),
            author: None,
        };
        store.insert(&memory).unwrap();

        let retrieved = store.get_by_id("text-test-1").unwrap().unwrap();
        assert_eq!(retrieved.content_type, "text");
        assert_eq!(retrieved.content, "plain text memory");
    }

    #[test]
    fn test_schema_migration_v5_to_v6_adds_content_type() {
        // Fresh DB should have content_type column
        let store = super::super::store::Store::open(":memory:").unwrap();
        assert!(store.column_exists("content_type"));
        let version = store.schema_version().unwrap();
        assert_eq!(version, crate::memory::store::CURRENT_SCHEMA_VERSION); // v16 = author_type (#1083); v15 = room_documents junction (#689); v14 = FTS5 memory_type column (#662); v13 = global docs no namespace (#614); v12 = hierarchical docs (#438); v11 = document engine (#406); v10 = source columns (#348); v9 = timeline (#347); v8 = edges + slug; v7 = graph
    }

    #[test]
    fn test_load_all_excludes_null_embeddings() {
        // Regression test for #992: load_all() must filter out NULL embeddings.
        use crate::memory::types::Memory;
        use chrono::Utc;

        let store = super::super::store::Store::open(":memory:").unwrap();

        // Insert a valid memory with embedding
        let m1 = Memory {
            id: "valid-1".to_string(),
            content: "has embedding".to_string(),
            embedding: vec![0.1; 4],
            tags: vec![],
            metadata: serde_json::Value::Null,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            namespace: "default".to_string(),
            access_count: 0,
            recall_count: 0,
            last_accessed: None,
            deprecated: false,
            deprecated_at: None,
            valid_from: None,
            valid_until: None,
            memory_type: "fact".to_string(),
            importance: 0.5,
            pinned: false,
            content_type: "text".to_string(),
            slug: None,
            source: None,
            source_type: "user".to_string(),
            author_type: "agent".to_string(),
            author: None,
        };
        store.insert(&m1).unwrap();

        // Insert a memory with NULL embedding (direct SQL to simulate corrupted data)
        store
            .conn
            .execute(
                "INSERT INTO memories (id, content, embedding, tags, metadata, created_at, updated_at, namespace, memory_type)
                 VALUES ('null-emb-1', 'no embedding', NULL, '[]', '{}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'default', 'fact')",
                [],
            )
            .unwrap();

        // load_all must exclude the NULL embedding row
        let all = store.load_all(None).unwrap();
        assert_eq!(all.len(), 1, "load_all should exclude NULL embeddings");
        assert_eq!(all[0].id, "valid-1");
    }

    /// Runs twice per `remember`, so it must not read every live memory.
    #[test]
    fn checking_a_few_ids_goes_through_the_primary_key() {
        let store = crate::memory::store::Store::open(":memory:").unwrap();
        let plan: Vec<String> = store
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {LIVE_IDS_SQL}"))
            .unwrap()
            .query_map(params!["[]", "default"], |r| r.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|p| p.contains("memories") && p.contains("(id=?)")),
            "{plan:?}"
        );
    }

    /// #1435: an id prefix is data, never a LIKE pattern.
    #[test]
    fn resolve_id_prefix_treats_wildcards_literally() {
        let store = super::super::store::Store::open(":memory:").unwrap();
        for id in [
            "abcd0000-0000-4000-8000-000000000001",
            "abce0000-0000-4000-8000-000000000002",
        ] {
            store
                .conn
                .execute(
                    "INSERT INTO memories (id, content, embedding, tags, metadata, created_at, updated_at, namespace, memory_type)
                     VALUES (?1, 'x', NULL, '[]', '{}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'default', 'fact')",
                    [id],
                )
                .unwrap();
        }
        // A real prefix still resolves; a shared prefix is still ambiguous.
        assert_eq!(
            store.resolve_id_prefix("abcd").unwrap().as_deref(),
            Some("abcd0000-0000-4000-8000-000000000001")
        );
        assert!(store.resolve_id_prefix("abc").is_err(), "ambiguous");
        // Wildcards and the escape character match nothing, not "everything".
        for wild in ["%", "_", "%25", "ab_d", "a%", "\\", "abcd%"] {
            assert_eq!(store.resolve_id_prefix(wild).unwrap(), None, "{wild:?}");
        }
    }
}
