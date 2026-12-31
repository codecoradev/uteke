//! SQLite-backed persistence for memories.

use crate::Error;
use crate::memory::types::Memory;
use rusqlite::Connection;

/// Schema SQL for initial table creation.
/// Base schema — CREATE TABLE statements only.
/// Indexes on migration-added columns are in SCHEMA_INDEXES, run after migrations.
pub(super) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS memories (
    id TEXT PRIMARY KEY,
    content TEXT NOT NULL,
    embedding BLOB,
    tags TEXT,
    metadata TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    namespace TEXT NOT NULL DEFAULT 'default',
    access_count INTEGER NOT NULL DEFAULT 0,
    recall_count INTEGER NOT NULL DEFAULT 0,
    last_accessed TEXT,
    deprecated INTEGER NOT NULL DEFAULT 0,
    deprecate_reason TEXT,
    deprecated_at TEXT,
    valid_from TEXT,
    valid_until TEXT,
    memory_type TEXT NOT NULL DEFAULT 'fact',
    importance REAL NOT NULL DEFAULT 0.5,
    pinned INTEGER NOT NULL DEFAULT 0,
    content_type TEXT NOT NULL DEFAULT 'text',
    slug TEXT,
    source TEXT,
    source_type TEXT NOT NULL DEFAULT 'user',
    author_type TEXT NOT NULL DEFAULT 'agent',
    author TEXT,
    source_hash TEXT
);
CREATE INDEX IF NOT EXISTS idx_memories_tags ON memories(tags);
CREATE INDEX IF NOT EXISTS idx_memories_created ON memories(created_at);

CREATE TABLE IF NOT EXISTS memory_tags (
    memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    tag TEXT NOT NULL COLLATE NOCASE,
    PRIMARY KEY (memory_id, tag)
);
CREATE INDEX IF NOT EXISTS idx_memory_tags_tag ON memory_tags(tag);

CREATE TABLE IF NOT EXISTS graph_nodes (
    id TEXT PRIMARY KEY,
    label TEXT NOT NULL COLLATE NOCASE,
    entity_type TEXT,
    properties_json TEXT DEFAULT '{}',
    memory_id TEXT REFERENCES memories(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS graph_edges (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL REFERENCES graph_nodes(id) ON DELETE CASCADE,
    target_id TEXT NOT NULL REFERENCES graph_nodes(id) ON DELETE CASCADE,
    relation TEXT NOT NULL COLLATE NOCASE,
    weight REAL NOT NULL DEFAULT 1.0,
    created_at TEXT NOT NULL,
    UNIQUE(source_id, target_id, relation)
);
CREATE INDEX IF NOT EXISTS idx_graph_nodes_label ON graph_nodes(label);
CREATE INDEX IF NOT EXISTS idx_graph_edges_source ON graph_edges(source_id);
CREATE INDEX IF NOT EXISTS idx_graph_edges_target ON graph_edges(target_id);

-- memory_edges: typed auto-wired edges between memories (v8, #346).
CREATE TABLE IF NOT EXISTS memory_edges (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    target_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    edge_type TEXT NOT NULL COLLATE NOCASE,
    created_at TEXT NOT NULL,
    UNIQUE(source_id, target_id, edge_type)
);
CREATE INDEX IF NOT EXISTS idx_memory_edges_source ON memory_edges(source_id);
CREATE INDEX IF NOT EXISTS idx_memory_edges_target ON memory_edges(target_id);
CREATE INDEX IF NOT EXISTS idx_memory_edges_type ON memory_edges(edge_type);

-- v9: Timeline events log (#347).
CREATE TABLE IF NOT EXISTS timeline_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    memory_id TEXT NOT NULL,
    event_type TEXT NOT NULL,
    event_data TEXT,
    created_at TEXT NOT NULL,
    actor TEXT,
    evidence_json TEXT
);
CREATE INDEX IF NOT EXISTS idx_timeline_memory ON timeline_events(memory_id);
CREATE INDEX IF NOT EXISTS idx_timeline_type ON timeline_events(event_type);
CREATE INDEX IF NOT EXISTS idx_timeline_created ON timeline_events(created_at);

-- v11: Document engine (#406, #438).
CREATE TABLE IF NOT EXISTS documents (
    id TEXT PRIMARY KEY,
    slug TEXT NOT NULL COLLATE NOCASE,
    title TEXT NOT NULL,
    content TEXT NOT NULL,
    namespace TEXT DEFAULT NULL,
    tags TEXT DEFAULT '[]',
    metadata TEXT DEFAULT '{}',
    version INTEGER NOT NULL DEFAULT 1,
    content_type TEXT NOT NULL DEFAULT 'markdown',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    parent_id TEXT REFERENCES documents(id) ON DELETE CASCADE,
    path TEXT NOT NULL DEFAULT '',
    depth INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0,
    has_children INTEGER NOT NULL DEFAULT 0,
    author TEXT DEFAULT NULL,
    UNIQUE(slug)
);
-- Base indexes on columns that always exist (present in CREATE TABLE above).
CREATE INDEX IF NOT EXISTS idx_documents_slug ON documents(slug);
CREATE INDEX IF NOT EXISTS idx_documents_updated ON documents(updated_at);
-- NOTE: idx_documents_path/parent/depth/sort are NOT here.
-- They depend on columns added by migration v11→v12 (migrate_v11_to_v12),
-- so they live exclusively in that migration function to avoid referencing
-- columns that don't exist in DBs upgrading from v0.4.x (see #492).

CREATE TABLE IF NOT EXISTS document_chunks (
    id TEXT PRIMARY KEY,
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL,
    heading TEXT NOT NULL DEFAULT '',
    content TEXT NOT NULL,
    embedding BLOB,
    char_start INTEGER NOT NULL DEFAULT 0,
    char_end INTEGER NOT NULL DEFAULT 0,
    tags TEXT DEFAULT '[]',
    created_at TEXT NOT NULL,
    UNIQUE(document_id, chunk_index)
);
CREATE INDEX IF NOT EXISTS idx_doc_chunks_doc ON document_chunks(document_id);
CREATE INDEX IF NOT EXISTS idx_doc_chunks_heading ON document_chunks(heading);

-- v29: provenance edges from a memory to the document it came from (#1846).
-- Both foreign keys cascade: deleting the memory or the document removes the edge.
CREATE TABLE IF NOT EXISTS memory_document_edges (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    edge_type TEXT NOT NULL COLLATE NOCASE DEFAULT 'derived_from',
    created_at TEXT NOT NULL,
    UNIQUE(memory_id, document_id, edge_type)
);
CREATE INDEX IF NOT EXISTS idx_memory_document_edges_memory ON memory_document_edges(memory_id);
CREATE INDEX IF NOT EXISTS idx_memory_document_edges_document ON memory_document_edges(document_id);
CREATE INDEX IF NOT EXISTS idx_memory_document_edges_type ON memory_document_edges(edge_type);

-- v3: Room-based collaborative memory tables.
CREATE TABLE IF NOT EXISTS rooms (
    id TEXT PRIMARY KEY,
    title TEXT,
    namespace TEXT NOT NULL DEFAULT 'default',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    description TEXT
);
CREATE INDEX IF NOT EXISTS idx_rooms_namespace ON rooms(namespace);

CREATE TABLE IF NOT EXISTS room_memories (
    room_id TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    author TEXT NOT NULL DEFAULT 'unknown',
    role TEXT NOT NULL DEFAULT 'participant',
    joined_at TEXT NOT NULL,
    PRIMARY KEY (room_id, memory_id)
);
CREATE INDEX IF NOT EXISTS idx_room_memories_room ON room_memories(room_id);
CREATE INDEX IF NOT EXISTS idx_room_memories_author ON room_memories(author);

-- v15: Room→document junction table (#689).
CREATE TABLE IF NOT EXISTS room_documents (
    room_id  TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    doc_slug TEXT NOT NULL,
    added_at TEXT NOT NULL,
    PRIMARY KEY (room_id, doc_slug)
);
CREATE INDEX IF NOT EXISTS idx_room_documents_room ON room_documents(room_id);
CREATE INDEX IF NOT EXISTS idx_room_documents_slug ON room_documents(doc_slug);

-- v26: room aliases (#1714). A rename keeps the old id working: alias_id points
-- at the canonical room. An alias is never also a room id; the code enforces it.
CREATE TABLE IF NOT EXISTS room_aliases (
    alias_id   TEXT PRIMARY KEY,
    room_id    TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_room_aliases_room ON room_aliases(room_id);

-- v23: rejected-value tombstones (#1597). Not touched by prune, TTL or forget.
CREATE TABLE IF NOT EXISTS rejected_values (
    hash       TEXT PRIMARY KEY,
    memory_id  TEXT,
    reason     TEXT NOT NULL,
    preview    TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_rejected_values_memory ON rejected_values(memory_id);

-- v24: raw observation capture queue (#1466). Turns wait here, after the
-- privacy filter, until an extraction run turns them into memories.
CREATE TABLE IF NOT EXISTS observations (
    id           TEXT PRIMARY KEY,
    session_id   TEXT NOT NULL,
    seq          INTEGER NOT NULL,
    role         TEXT NOT NULL,
    content      TEXT NOT NULL,
    content_hash TEXT NOT NULL UNIQUE,
    source       TEXT,
    captured_at  TEXT NOT NULL,
    status       TEXT NOT NULL DEFAULT 'pending',
    claimed_at   TEXT,
    attempts     INTEGER NOT NULL DEFAULT 0,
    finished_at  TEXT,
    batch_id     TEXT,
    namespace    TEXT
);
CREATE INDEX IF NOT EXISTS idx_observations_status ON observations(status, session_id);

-- v30: which embedder produced the persisted vectors (#1842). Fresh DBs are
-- stamped at the current version without running migrations, so the table
-- lives here AND in migration v29_to_v30 for existing databases.
CREATE TABLE IF NOT EXISTS embedding_meta (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

-- v31: marks of forgotten texts, which capture does not store again (#1911).
-- Not touched by prune or a hard delete.
CREATE TABLE IF NOT EXISTS forgotten_values (
    hash         TEXT NOT NULL,
    namespace    TEXT NOT NULL,
    forgotten_at TEXT NOT NULL,
    PRIMARY KEY (hash, namespace)
);
"#;

/// Indexes that depend on migration-added columns.
/// Run AFTER migrations complete so columns like `slug` exist.
/// Each statement is executed individually with error tolerance.
pub(super) const SCHEMA_INDEXES: &[&str] = &[
    "CREATE INDEX IF NOT EXISTS idx_memories_namespace ON memories(namespace);",
    "CREATE INDEX IF NOT EXISTS idx_memories_deprecated ON memories(deprecated);",
    "CREATE INDEX IF NOT EXISTS idx_memories_slug ON memories(slug) WHERE slug IS NOT NULL;",
    // The session view matches `source` by equality and range (#1670).
    "CREATE INDEX IF NOT EXISTS idx_memories_source ON memories(source);",
    // After the observations column check: an early build lacked batch_id.
    "CREATE INDEX IF NOT EXISTS idx_observations_batch ON observations(batch_id);",
    // `list_pinned` reads pinned rows newest first, per namespace (#1804).
    "CREATE INDEX IF NOT EXISTS idx_memories_pinned ON memories(namespace, created_at) WHERE pinned = 1 AND deprecated = 0;",
];

/// Current schema version. Increment when adding migrations.
pub(crate) const CURRENT_SCHEMA_VERSION: i32 = 31;

/// Persistent SQLite store for memories.
pub struct Store {
    pub conn: Connection,
}

/// `(namespace, content hash)` -> `(id, deprecated)` of the stored memories
/// (#1633, [`Store::content_hashes_with_state`]).
pub type ContentHashes = std::collections::HashMap<(String, String), (String, bool)>;

impl Store {
    /// Open or create a store at the given path.
    /// Pass `:memory:` for an in-memory database (testing).
    pub fn open(path: &str) -> Result<Self, Error> {
        let conn = if path == ":memory:" {
            Connection::open_in_memory()
        } else {
            Connection::open(path)
        }
        .map_err(|e| Error::db("Failed to open database", e))?;

        conn.execute_batch("PRAGMA journal_mode=WAL;")
            .map_err(|e| Error::db("Failed to set WAL mode", e))?;
        conn.execute_batch("PRAGMA busy_timeout=5000;")
            .map_err(|e| Error::db("Failed to set busy timeout", e))?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")
            .map_err(|e| Error::db("Failed to enable foreign keys", e))?;

        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    /// Open an existing store **read-only** (#1667): `SQLITE_OPEN_READ_ONLY`, no
    /// WAL pragma, no schema migration, nothing created.
    ///
    /// Fails when the file does not exist or its schema is not the one this
    /// build expects, so a reader never migrates a store behind a writer's back.
    /// An older store is brought up by running any normal `uteke` command once.
    pub fn open_read_only(path: &str) -> Result<Self, Error> {
        use rusqlite::OpenFlags;

        if path == ":memory:" || !std::path::Path::new(path).is_file() {
            return Err(Error::db_msg(format!(
                "No store at {path}; run any `uteke` command once to create it"
            )));
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| Error::db("Failed to open database read-only", e))?;
        conn.execute_batch("PRAGMA busy_timeout=5000; PRAGMA query_only=ON;")
            .map_err(|e| Error::db("Failed to configure read-only connection", e))?;

        let store = Self { conn };
        let found = store.schema_version().ok();
        match found {
            Some(v) if v == CURRENT_SCHEMA_VERSION => {}
            Some(v) if v > CURRENT_SCHEMA_VERSION => {
                return Err(Error::db_msg(format!(
                    "The store schema (version {v}) is newer than this build understands \
                     (version {CURRENT_SCHEMA_VERSION}); upgrade uteke"
                )));
            }
            other => {
                let found = other.map_or_else(|| "none".to_string(), |v| v.to_string());
                return Err(Error::db_msg(format!(
                    "The store schema (version {found}) is older than this build expects \
                     (version {CURRENT_SCHEMA_VERSION}); run any normal `uteke` command once \
                     (for example `uteke stats`) to bring it up to date, then try again"
                )));
            }
        }
        Ok(store)
    }

    /// Wrap an existing connection as a Store and run init_schema.
    /// Used in tests to set up a pre-seeded database before migration.
    #[cfg(test)]
    fn from_conn(conn: Connection) -> Result<Self, Error> {
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    /// Set a memory's importance score directly (0.0-1.0).
    /// Returns false if the memory does not exist.
    pub fn set_importance(&self, id: &str, importance: f64) -> Result<bool, Error> {
        if !(0.0..=1.0).contains(&importance) {
            return Err(Error::validation("importance must be between 0.0 and 1.0"));
        }
        let rows = self
            .conn
            .execute(
                "UPDATE memories SET importance = ?1 WHERE id = ?2",
                rusqlite::params![importance, id],
            )
            .map_err(|e| Error::db("set importance", e))?;
        Ok(rows > 0)
    }

    /// Pin a memory (never decays).
    pub fn pin(&self, id: &str) -> Result<bool, Error> {
        let rows = self
            .conn
            .execute(
                "UPDATE memories SET pinned = 1 WHERE id = ?1",
                rusqlite::params![id],
            )
            .map_err(|e| Error::db("pin memory", e))?;
        Ok(rows > 0)
    }

    /// Unpin a memory.
    pub fn unpin(&self, id: &str) -> Result<bool, Error> {
        let rows = self
            .conn
            .execute(
                "UPDATE memories SET pinned = 0 WHERE id = ?1",
                rusqlite::params![id],
            )
            .map_err(|e| Error::db("unpin memory", e))?;
        Ok(rows > 0)
    }

    /// Set source provenance on a memory (#348).
    pub fn set_source(
        &self,
        id: &str,
        source: Option<&str>,
        source_type: &str,
    ) -> Result<bool, Error> {
        let rows = self
            .conn
            .execute(
                "UPDATE memories SET source = ?1, source_type = ?2 WHERE id = ?3",
                rusqlite::params![source, source_type, id],
            )
            .map_err(|e| Error::db("set source", e))?;
        Ok(rows > 0)
    }

    /// Set the provenance content hash for a memory (#1172 Fase 1).
    ///
    /// `None` clears the hash (used by repair/backfill tooling). Returns
    /// `false` when the memory does not exist.
    pub fn set_source_hash(&self, id: &str, source_hash: Option<&str>) -> Result<bool, Error> {
        let rows = self
            .conn
            .execute(
                "UPDATE memories SET source_hash = ?1 WHERE id = ?2",
                rusqlite::params![source_hash, id],
            )
            .map_err(|e| Error::db("set source hash", e))?;
        Ok(rows > 0)
    }

    /// Read the provenance content hash for a memory (#1172 Fase 1).
    pub fn get_source_hash(&self, id: &str) -> Result<Option<String>, Error> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row(
                "SELECT source_hash FROM memories WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| Error::db("get source hash", e))
    }

    /// The hash of the CURRENT content of every active memory, mapped to its
    /// id, optionally in one namespace (#1608). An import that defers
    /// embedding has no vector for the cosine duplicate check, so it skips
    /// exact copies with this map. Hashed from the content rather than read
    /// from `source_hash`, so a row edited outside the API still matches
    /// what it holds now.
    pub fn active_content_hashes(
        &self,
        namespace: Option<&str>,
    ) -> Result<std::collections::HashMap<String, String>, Error> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT content, id FROM memories
                 WHERE deprecated = 0 AND (?1 IS NULL OR namespace = ?1)",
            )
            .map_err(|e| Error::db("prepare active content hashes", e))?;
        let rows = stmt
            .query_map(rusqlite::params![namespace], |row| {
                Ok((
                    crate::provenance::content_hash(&row.get::<_, String>(0)?),
                    row.get::<_, String>(1)?,
                ))
            })
            .map_err(|e| Error::db("query active content hashes", e))?;
        rows.collect::<Result<_, _>>()
            .map_err(|e| Error::db("read active content hashes", e))
    }

    /// The hash of the current content of every memory, live or soft-deleted,
    /// keyed by `(namespace, hash)` and mapped to `(id, deprecated)`,
    /// optionally in one namespace (#1633). Where a live and a deprecated row
    /// share a key, the live one wins. Import uses it to skip exact copies of
    /// rows that carry an id, and to leave soft-deleted content forgotten.
    pub fn content_hashes_with_state(
        &self,
        namespace: Option<&str>,
    ) -> Result<ContentHashes, Error> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT namespace, content, id, deprecated FROM memories
                 WHERE (?1 IS NULL OR namespace = ?1)
                 ORDER BY deprecated DESC",
            )
            .map_err(|e| Error::db("prepare content hashes", e))?;
        let rows = stmt
            .query_map(rusqlite::params![namespace], |row| {
                Ok((
                    (
                        row.get::<_, String>(0)?,
                        crate::provenance::content_hash(&row.get::<_, String>(1)?),
                    ),
                    (row.get::<_, String>(2)?, row.get::<_, i64>(3)? != 0),
                ))
            })
            .map_err(|e| Error::db("query content hashes", e))?;
        // Deprecated rows come first, so a live row with the same key
        // overwrites them.
        rows.collect::<Result<_, _>>()
            .map_err(|e| Error::db("read content hashes", e))
    }

    /// The namespace, content and soft-delete state of the memory with this
    /// id, live or not (#1633).
    pub fn content_and_state(&self, id: &str) -> Result<Option<(String, String, bool)>, Error> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row(
                "SELECT namespace, content, deprecated FROM memories WHERE id = ?1",
                rusqlite::params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0)),
            )
            .optional()
            .map_err(|e| Error::db("get content and state", e))
    }

    /// Set author type on a memory (#1083): "human" or "agent".
    /// Returns false if the memory does not exist.
    pub fn set_author_type(&self, id: &str, author_type: &str) -> Result<bool, Error> {
        crate::memory::types::validate_author_type(author_type)?;
        let rows = self
            .conn
            .execute(
                "UPDATE memories SET author_type = ?1 WHERE id = ?2",
                rusqlite::params![author_type, id],
            )
            .map_err(|e| Error::db("set author_type", e))?;
        Ok(rows > 0)
    }

    /// Set or clear who wrote a memory (#1427 phase 2). `None` clears it.
    /// Returns false if the memory does not exist.
    pub fn set_author(&self, id: &str, author: Option<&str>) -> Result<bool, Error> {
        let author = author
            .map(crate::memory::types::validate_author)
            .transpose()?;
        let rows = self
            .conn
            .execute(
                "UPDATE memories SET author = ?1 WHERE id = ?2",
                rusqlite::params![author, id],
            )
            .map_err(|e| Error::db("set author", e))?;
        Ok(rows > 0)
    }

    /// Write the caller's validity interval (#1598) on a live memory; `None`
    /// on a side keeps the stored value. Returns false when no live memory
    /// has this id (a deprecated row's `valid_until` is deprecation
    /// bookkeeping and is not touched).
    pub fn set_validity(
        &self,
        id: &str,
        validity: &crate::memory::types::Validity,
    ) -> Result<bool, Error> {
        let rows = self
            .conn
            .execute(
                "UPDATE memories SET valid_from = COALESCE(?1, valid_from), \
                 valid_until = COALESCE(?2, valid_until) \
                 WHERE id = ?3 AND deprecated = 0",
                rusqlite::params![
                    validity.from.map(|t| t.to_rfc3339()),
                    validity.until.map(|t| t.to_rfc3339()),
                    id
                ],
            )
            .map_err(|e| Error::db("set validity", e))?;
        Ok(rows > 0)
    }

    /// Recalculate importance for all memories.
    /// importance =0.3*access_score + 0.3*recency_score + 0.2*connectivity + 0.2*is_pinned
    pub fn recompute_importance(&self) -> Result<usize, Error> {
        // Only the columns the formula needs: the old `load_all` pulled every
        // embedding blob into memory for no reason (#1332). Same predicate as
        // `load_all(None)`: live memories that have an embedding.
        struct Row {
            id: String,
            importance: f64,
            pinned: bool,
            access_count: i64,
            recall_count: i64,
            last_accessed: Option<chrono::DateTime<chrono::Utc>>,
            metadata: serde_json::Value,
        }
        let rows: Vec<Row> = {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, importance, pinned, access_count, last_accessed, metadata, recall_count \
                     FROM memories WHERE embedding IS NOT NULL AND deprecated = 0",
                )
                .map_err(|e| Error::db("prepare recompute_importance", e))?;
            stmt.query_map([], |r| {
                let last: Option<String> = r.get(4)?;
                let meta: Option<String> = r.get(5)?;
                Ok(Row {
                    id: r.get(0)?,
                    importance: r.get::<_, f64>(1)?,
                    pinned: r.get::<_, i64>(2)? != 0,
                    access_count: r.get(3)?,
                    recall_count: r.get(6)?,
                    last_accessed: last.as_deref().and_then(parse_datetime_opt),
                    metadata: meta
                        .and_then(|m| serde_json::from_str(&m).ok())
                        .unwrap_or(serde_json::Value::Null),
                })
            })
            .map_err(|e| Error::db("query recompute_importance", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| Error::db("read recompute_importance", e))?
        };

        // One transaction for the whole pass: per-row autocommit made this one
        // fsync per memory.
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("begin recompute_importance", e))?;
        let mut update = tx
            .prepare("UPDATE memories SET importance = ?1 WHERE id = ?2")
            .map_err(|e| Error::db("prepare importance update", e))?;
        let mut updated = 0;
        let now = chrono::Utc::now();

        for m in &rows {
            // Skip pinned — they stay at 1.0
            if m.pinned {
                if (m.importance - 1.0).abs() > f64::EPSILON {
                    update
                        .execute(rusqlite::params![1.0_f64, m.id])
                        .map_err(|e| Error::db("update importance", e))?;
                    updated += 1;
                }
                continue;
            }

            // access_score: normalized by count (cap at 10 accesses = 1.0)
            let access_signal = m.access_count as f64
                + f64::from(crate::memory::types::RECALL_ACCESS_WEIGHT) * m.recall_count as f64;
            let access_score = (access_signal / 10.0).min(1.0);

            // recency_score: exponential decay (half-life 30 days)
            let days_since = m
                .last_accessed
                .map(|la| (now - la).num_days().max(0) as f64)
                .unwrap_or(365.0); // Never accessed = very old
            let recency_score = (-0.693_f64 * days_since / 30.0_f64).exp(); // e^(-ln2 * days/30)

            // connectivity: count relationships in metadata
            let rel_count = m
                .metadata
                .get("relationships")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0) as f64;
            let connectivity = (rel_count / 5.0).min(1.0);

            // (pinned rows `continue`d above, so the pinned term is always 0 here.)
            let importance = 0.3 * access_score + 0.3 * recency_score + 0.2 * connectivity;
            let importance = importance.clamp(0.0_f64, 1.0_f64);

            if (m.importance - importance).abs() > f64::EPSILON {
                update
                    .execute(rusqlite::params![importance, m.id])
                    .map_err(|e| Error::db("update importance", e))?;
                updated += 1;
            }
        }
        drop(update);
        tx.commit()
            .map_err(|e| Error::db("commit recompute_importance", e))?;
        Ok(updated)
    }

    /// Infer embedding dimensions from any persisted embedding (#1166).
    ///
    /// Returns None when the store has no embeddings at all (fresh store).
    /// Used when opening without an embedder backend on builds compiled
    /// without the `onnx` feature: the vector index needs valid dims, and
    /// existing data is the most truthful source.
    pub fn infer_embedding_dims(&self) -> Option<usize> {
        self.conn
            .query_row(
                "SELECT length(embedding) / 4 FROM memories \
                 WHERE embedding IS NOT NULL AND length(embedding) > 0 \
                 LIMIT 1",
                [],
                |row| row.get::<_, i64>(0),
            )
            .ok()
            .map(|n| n as usize)
    }
}

/// Serialize an embedding vector to a byte blob (little-endian f32).
pub(crate) fn serialize_embedding(embedding: &[f32]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(embedding.len() * 4);
    for &val in embedding {
        blob.extend_from_slice(&val.to_le_bytes());
    }
    blob
}

/// Deserialize an embedding vector from a byte blob.
pub(super) fn deserialize_embedding(blob: &[u8]) -> Vec<f32> {
    if !blob.len().is_multiple_of(4) {
        tracing::warn!(
            "Embedding blob length ({}) is not a multiple of 4, trailing bytes will be skipped",
            blob.len()
        );
    }
    blob.as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect()
}

/// Parse a datetime string with fallback for missing timezone suffix.
///
/// Accepts both RFC3339 (`2026-07-09T19:53:45.493962+00:00`) and
/// ISO 8601 without timezone (`2026-07-09T19:53:45.493962`),
/// treating the latter as UTC.
fn parse_datetime_flexible(
    s: &str,
    col_index: usize,
) -> Result<chrono::DateTime<chrono::Utc>, rusqlite::Error> {
    // Fast path: strict RFC3339 (the normal case)
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return Ok(dt.to_utc());
    }
    // Fallback: try appending UTC offset for ISO 8601 without timezone
    let with_tz = format!("{s}+00:00");
    chrono::DateTime::parse_from_rfc3339(&with_tz)
        .map(|dt| dt.to_utc())
        .map_err(|e| {
            tracing::warn!(
                col = col_index,
                value = s,
                "Failed to parse datetime string (tried RFC3339 and ISO8601+UTC)"
            );
            rusqlite::Error::FromSqlConversionFailure(
                col_index,
                rusqlite::types::Type::Text,
                Box::new(e),
            )
        })
}

/// Optional variant of [parse_datetime_flexible] — returns None on parse failure
/// instead of an error. Used for nullable datetime columns (last_accessed, valid_from, etc).
pub(crate) fn parse_datetime_opt(s: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    parse_datetime_flexible(s, 0).ok()
}

/// Canonical column list decoded **by position** by [`row_to_memory`].
///
/// Every `SELECT` that feeds `row_to_memory` must use this macro (or
/// [`memory_columns_m`] for queries aliasing `memories AS m`) instead of
/// hand-writing the list: a SELECT that drifts from this order or stops short
/// silently yields wrong `slug` / `source` / `source_type` / `author_type` /
/// `deprecated_at` values. It expands to a string literal, so it composes with
/// `concat!` into a compile-time SQL constant (no runtime formatting).
macro_rules! memory_columns {
    () => {
        "id, content, embedding, tags, metadata, created_at, updated_at, namespace, \
         access_count, last_accessed, deprecated, valid_from, valid_until, memory_type, \
         importance, pinned, content_type, slug, source, source_type, author_type, \
         deprecated_at, recall_count, author"
    };
}

/// [`memory_columns`] with every column qualified by the `m.` alias.
macro_rules! memory_columns_m {
    () => {
        "m.id, m.content, m.embedding, m.tags, m.metadata, m.created_at, m.updated_at, \
         m.namespace, m.access_count, m.last_accessed, m.deprecated, m.valid_from, \
         m.valid_until, m.memory_type, m.importance, m.pinned, m.content_type, m.slug, \
         m.source, m.source_type, m.author_type, m.deprecated_at, m.recall_count, m.author"
    };
}

pub(crate) use {memory_columns, memory_columns_m};

/// Convert a database row to a Memory.
pub(crate) fn row_to_memory(row: &rusqlite::Row<'_>) -> Result<Memory, rusqlite::Error> {
    let id: String = row.get(0)?;
    let content: String = row.get(1)?;
    let embedding_blob: Option<Vec<u8>> = row.get(2)?;
    let embedding = embedding_blob
        .as_deref()
        .map(deserialize_embedding)
        .unwrap_or_default();
    let tags_str: Option<String> = row.get(3)?;
    let tags = tags_str
        .as_deref()
        .and_then(|s| match serde_json::from_str::<Vec<String>>(s) {
            Ok(t) => Some(t),
            Err(e) => {
                tracing::warn!("Corrupted tags JSON for memory (will use empty): {e}");
                None
            }
        })
        .unwrap_or_default();
    let metadata_str: Option<String> = row.get(4)?;
    let metadata = metadata_str
        .as_deref()
        .and_then(|s| match serde_json::from_str::<serde_json::Value>(s) {
            Ok(v) => Some(v),
            Err(e) => {
                tracing::warn!("Corrupted metadata JSON for memory (will use null): {e}");
                None
            }
        })
        .unwrap_or(serde_json::Value::Null);
    let created_at_str: String = row.get(5)?;
    let created_at = parse_datetime_flexible(&created_at_str, 5)?;
    let updated_at_str: String = row.get(6)?;
    let updated_at = parse_datetime_flexible(&updated_at_str, 6)?;
    let namespace: String = row
        .get(7)
        .unwrap_or_else(|_| crate::memory::types::DEFAULT_NAMESPACE.to_string());
    let access_count: u32 = row.get(8).unwrap_or(0);
    let last_accessed_str: Option<String> = row.get(9).ok().flatten();
    let last_accessed = last_accessed_str.as_deref().and_then(parse_datetime_opt);
    let deprecated: bool = row.get(10).unwrap_or_else(|e| {
        tracing::debug!("Failed to read deprecated field: {e}, defaulting to false");
        false
    });
    let deprecated_at_str: Option<String> = row.get(21).ok().flatten();
    let deprecated_at = deprecated_at_str.as_deref().and_then(parse_datetime_opt);
    let valid_from_str: Option<String> = row.get(11).ok().flatten();
    let valid_from = valid_from_str.as_deref().and_then(parse_datetime_opt);
    let valid_until_str: Option<String> = row.get(12).ok().flatten();
    let valid_until = valid_until_str.as_deref().and_then(parse_datetime_opt);
    let memory_type: String = row.get(13).unwrap_or_else(|_| "fact".to_string());
    let importance: f64 = row.get(14).unwrap_or(0.5);
    let pinned: bool = row.get(15).unwrap_or(false);
    let content_type: String = row.get(16).unwrap_or_else(|_| "text".to_string());
    let slug: Option<String> = row.get(17).ok().flatten();
    let source: Option<String> = row.get(18).ok().flatten();
    let source_type: String = row.get(19).unwrap_or_else(|_| "unknown".to_string());
    let author_type: String = row.get(20).unwrap_or_else(|_| "agent".to_string());
    let recall_count: u32 = row.get(22).unwrap_or(0);
    let author: Option<String> = row.get(23).ok().flatten();

    Ok(Memory {
        id,
        content,
        embedding,
        tags,
        metadata,
        created_at,
        updated_at,
        namespace,
        access_count,
        recall_count,
        last_accessed,
        deprecated,
        deprecated_at,
        valid_from,
        valid_until,
        memory_type,
        importance,
        pinned,
        content_type,
        slug,
        source,
        source_type,
        author_type,
        author,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::types::Memory;
    use chrono::Utc;

    fn make_test_memory(id: &str, content: &str, tags: &[&str]) -> Memory {
        Memory {
            id: id.to_string(),
            content: content.to_string(),
            embedding: vec![0.1; 768],
            tags: tags.iter().map(|t| t.to_string()).collect(),
            metadata: serde_json::json!({}),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            namespace: crate::memory::types::DEFAULT_NAMESPACE.to_string(),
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
        }
    }

    fn make_test_memory_ns(id: &str, content: &str, tags: &[&str], namespace: &str) -> Memory {
        Memory {
            id: id.to_string(),
            content: content.to_string(),
            embedding: vec![0.1; 768],
            tags: tags.iter().map(|t| t.to_string()).collect(),
            metadata: serde_json::json!({}),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            namespace: namespace.to_string(),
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
        }
    }

    #[test]
    fn test_bulk_ids_exceed_sqlite_param_limit() {
        let store = Store::open(":memory:").unwrap();
        let ids: Vec<String> = (0..1200).map(|i| format!("bulk-{i}")).collect();
        for id in &ids {
            store.insert(&make_test_memory(id, "x", &[])).unwrap();
        }

        let deprecated = store.deprecate_by_ids(&ids, "test").unwrap();
        assert_eq!(deprecated, 1200);

        let deleted = store.delete_by_ids(&ids).unwrap();
        assert_eq!(deleted, 1200);
    }

    #[test]
    fn test_store_crud() {
        let store = Store::open(":memory:").unwrap();

        let m = make_test_memory("test-id-1", "hello world", &["greeting"]);
        store.insert(&m).unwrap();

        let got = store.get_by_id("test-id-1").unwrap().unwrap();
        assert_eq!(got.id, "test-id-1");
        assert_eq!(got.content, "hello world");
        assert_eq!(got.tags, vec!["greeting"]);

        let deleted = store.delete("test-id-1").unwrap();
        assert!(deleted);

        let gone = store.get_by_id("test-id-1").unwrap();
        assert!(gone.is_none());
    }

    #[test]
    fn test_store_list_with_tag_filter() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "a", &["rust"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["python"]))
            .unwrap();
        store
            .insert(&make_test_memory("3", "c", &["rust", "ai"]))
            .unwrap();

        let rust_memories = store.list(Some("rust"), None, 10, 0).unwrap();
        assert_eq!(rust_memories.len(), 2);

        let all = store.list(None, None, 10, 0).unwrap();
        assert_eq!(all.len(), 3);
    }

    #[test]
    fn test_author_type_defaults_to_agent_on_fresh_db() {
        // #1083: fresh DB — column default 'agent' applies on insert.
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory("at1", "fresh db default", &[]))
            .unwrap();
        let got = store.get_by_id("at1").unwrap().unwrap();
        assert_eq!(got.author_type, "agent");
    }

    #[test]
    fn test_author_type_set_and_invalid_rejected() {
        // #1083: set_author_type writes valid values; invalid → Validation error.
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory("at2", "settable", &[]))
            .unwrap();

        assert!(store.set_author_type("at2", "human").unwrap());
        assert_eq!(
            store.get_by_id("at2").unwrap().unwrap().author_type,
            "human"
        );

        assert!(store.set_author_type("at2", "agent").unwrap());
        assert_eq!(
            store.get_by_id("at2").unwrap().unwrap().author_type,
            "agent"
        );

        let err = store.set_author_type("at2", "robot").unwrap_err();
        assert!(
            err.to_string().contains("Invalid author_type"),
            "got: {err}"
        );

        // Nonexistent id → false, not error.
        assert!(!store.set_author_type("nope", "human").unwrap());
    }

    #[test]
    fn test_author_type_migration_v15_to_v16() {
        // #1083: simulate a v15 DB (no author_type column) with existing rows,
        // then reopen → init_schema applies migrate_v15_to_v16 → existing rows
        // backfill to 'agent'.
        let dir = std::env::temp_dir().join(format!("uteke-at-mig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mig.db");

        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_version (version INTEGER NOT NULL, applied_at TEXT NOT NULL);
                 INSERT INTO schema_version (version, applied_at) VALUES (15, '2026-01-01T00:00:00Z');
                 CREATE TABLE memories (
                    id TEXT PRIMARY KEY,
                    content TEXT NOT NULL,
                    embedding BLOB,
                    tags TEXT,
                    metadata TEXT,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL,
                    namespace TEXT NOT NULL DEFAULT 'default',
                    access_count INTEGER NOT NULL DEFAULT 0,
                    last_accessed TEXT,
                    deprecated INTEGER NOT NULL DEFAULT 0,
                    deprecate_reason TEXT,
                    valid_from TEXT,
                    valid_until TEXT,
                    memory_type TEXT NOT NULL DEFAULT 'fact',
                    importance REAL NOT NULL DEFAULT 0.5,
                    pinned INTEGER NOT NULL DEFAULT 0,
                    content_type TEXT NOT NULL DEFAULT 'text',
                    slug TEXT,
                    source TEXT,
                    source_type TEXT NOT NULL DEFAULT 'user'
                 );
                 INSERT INTO memories (id, content, embedding, tags, metadata, created_at, updated_at)
                 VALUES ('old1', 'legacy row', NULL, '[]', '{}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
            )
            .unwrap();
        }

        // Reopen runs migrations up to v16.
        let store = Store::open(path.to_str().unwrap()).unwrap();

        let version: i32 = store
            .conn
            .query_row("SELECT MAX(version) FROM schema_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            version, CURRENT_SCHEMA_VERSION,
            "schema should be upgraded to current"
        );

        // Legacy row backfilled to 'agent'.
        let at: String = store
            .conn
            .query_row(
                "SELECT author_type FROM memories WHERE id = 'old1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(at, "agent");

        // New insert with 'human' persists after migration.
        assert!(store.set_author_type("old1", "human").unwrap());
        let at2: String = store
            .conn
            .query_row(
                "SELECT author_type FROM memories WHERE id = 'old1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(at2, "human");

        std::fs::remove_file(&path).ok();
        std::fs::remove_file(dir.join("mig.db-wal")).ok();
        std::fs::remove_file(dir.join("mig.db-shm")).ok();
        std::fs::remove_dir(&dir).ok();
    }

    #[test]
    fn test_store_search_content() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "rust programming language", &[]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "python machine learning", &[]))
            .unwrap();

        let results = store.search_content("rust", None, 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "1");
    }

    #[test]
    fn test_store_update() {
        let store = Store::open(":memory:").unwrap();

        let mut m = make_test_memory("u1", "original", &[]);
        store.insert(&m).unwrap();

        m.content = "updated".to_string();
        store.update(&m).unwrap();

        let got = store.get_by_id("u1").unwrap().unwrap();
        assert_eq!(got.content, "updated");
    }

    #[test]
    fn test_embedding_serialization() {
        let original: Vec<f32> = vec![0.1, -0.2, 0.3, 0.0, 1.0];
        let blob = serialize_embedding(&original);
        let restored = deserialize_embedding(&blob);
        assert_eq!(original, restored);
    }

    #[test]
    fn test_unique_tags() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory("1", "a", &["rust", "ai"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["rust", "web"]))
            .unwrap();

        let tags = store.unique_tags(None).unwrap();
        assert_eq!(tags.len(), 3);
    }

    #[test]
    fn test_namespace_isolation() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory_ns(
                "a1",
                "app deploy",
                &["deploy"],
                "app-alpha",
            ))
            .unwrap();
        store
            .insert(&make_test_memory_ns(
                "a2",
                "app config",
                &["config"],
                "app-alpha",
            ))
            .unwrap();
        store
            .insert(&make_test_memory_ns(
                "b1",
                "cli preference",
                &["pref"],
                "cli-beta",
            ))
            .unwrap();

        assert_eq!(store.count(Some("app-alpha")).unwrap(), 2);
        assert_eq!(store.count(Some("cli-beta")).unwrap(), 1);
        assert_eq!(store.count(None).unwrap(), 3);

        let alpha_list = store.list(None, Some("app-alpha"), 10, 0).unwrap();
        assert_eq!(alpha_list.len(), 2);

        let beta_list = store.list(None, Some("cli-beta"), 10, 0).unwrap();
        assert_eq!(beta_list.len(), 1);
        assert_eq!(beta_list[0].content, "cli preference");

        let alpha_search = store
            .search_content("deploy", Some("app-alpha"), 10)
            .unwrap();
        assert_eq!(alpha_search.len(), 1);

        let beta_search = store
            .search_content("deploy", Some("cli-beta"), 10)
            .unwrap();
        assert_eq!(beta_search.len(), 0);

        let ns = store.list_namespaces().unwrap();
        assert_eq!(ns.len(), 2);
        assert!(ns.contains(&"app-alpha".to_string()));
        assert!(ns.contains(&"cli-beta".to_string()));
    }

    // ── json_each() tag query tests ──────────────────────────────────────

    #[test]
    fn test_tag_filter_with_json_each() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "a", &["rust"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["python"]))
            .unwrap();
        store
            .insert(&make_test_memory("3", "c", &["rust", "ai"]))
            .unwrap();

        let rust_memories = store.list(Some("rust"), None, 10, 0).unwrap();
        assert_eq!(rust_memories.len(), 2);
        let ids: Vec<&str> = rust_memories.iter().map(|m| m.id.as_str()).collect();
        assert!(ids.contains(&"1"));
        assert!(ids.contains(&"3"));

        store
            .insert(&make_test_memory("4", "d", &["rustlang"]))
            .unwrap();
        let rust_exact = store.list(Some("rust"), None, 10, 0).unwrap();
        assert_eq!(rust_exact.len(), 2);
        assert!(rust_exact.iter().all(|m| m.id != "4"));
    }

    #[test]
    fn test_unique_tags_json_each() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "a", &["rust", "ai"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["rust", "web"]))
            .unwrap();
        store
            .insert(&make_test_memory("3", "c", &["python"]))
            .unwrap();

        let tags = store.unique_tags(None).unwrap();
        assert_eq!(tags.len(), 4);
        assert!(tags.contains(&"rust".to_string()));
        assert!(tags.contains(&"ai".to_string()));
        assert!(tags.contains(&"web".to_string()));
        assert!(tags.contains(&"python".to_string()));
    }

    #[test]
    fn test_unique_tags_namespace_filtered_json_each() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory_ns("1", "a", &["rust", "ai"], "ns-alpha"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "b", &["rust", "web"], "ns-beta"))
            .unwrap();

        let alpha_tags = store.unique_tags(Some("ns-alpha")).unwrap();
        assert_eq!(alpha_tags.len(), 2);
        assert!(alpha_tags.contains(&"rust".to_string()));
        assert!(alpha_tags.contains(&"ai".to_string()));

        let beta_tags = store.unique_tags(Some("ns-beta")).unwrap();
        assert_eq!(beta_tags.len(), 2);
        assert!(beta_tags.contains(&"rust".to_string()));
        assert!(beta_tags.contains(&"web".to_string()));
    }

    #[test]
    fn test_tags_with_counts_single_query() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "a", &["rust", "ai"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["rust", "web"]))
            .unwrap();
        store
            .insert(&make_test_memory("3", "c", &["python"]))
            .unwrap();

        let info = store.tags_with_counts(None).unwrap();
        assert_eq!(info[0].name, "rust");
        assert_eq!(info[0].count, 2);
        assert_eq!(info.len(), 4);

        let total: usize = info.iter().map(|t| t.count).sum();
        assert_eq!(total, 5);
    }

    #[test]
    fn test_tags_with_counts_namespace_filtered() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory_ns("1", "a", &["rust"], "ns-a"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "b", &["rust"], "ns-a"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("3", "c", &["python"], "ns-b"))
            .unwrap();

        let info_a = store.tags_with_counts(Some("ns-a")).unwrap();
        assert_eq!(info_a.len(), 1);
        assert_eq!(info_a[0].name, "rust");
        assert_eq!(info_a[0].count, 2);

        let info_b = store.tags_with_counts(Some("ns-b")).unwrap();
        assert_eq!(info_b.len(), 1);
        assert_eq!(info_b[0].name, "python");
        assert_eq!(info_b[0].count, 1);
    }

    #[test]
    fn test_rename_tag_json_each() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "a", &["old-tag"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["old-tag", "other"]))
            .unwrap();
        store
            .insert(&make_test_memory("3", "c", &["unrelated"]))
            .unwrap();

        let updated = store.rename_tag("old-tag", "new-tag", None).unwrap();
        assert_eq!(updated, 2);

        let old_matches = store.list(Some("old-tag"), None, 10, 0).unwrap();
        assert_eq!(old_matches.len(), 0);

        let new_matches = store.list(Some("new-tag"), None, 10, 0).unwrap();
        assert_eq!(new_matches.len(), 2);
    }

    /// #1332: renaming onto a tag the memory already has must not duplicate it.
    #[test]
    fn test_rename_tag_onto_existing_tag_does_not_duplicate() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory("1", "has both", &["alpha", "beta"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "only old", &["alpha"]))
            .unwrap();

        store.rename_tag("alpha", "beta", None).unwrap();

        let both = store.get_by_id("1").unwrap().unwrap();
        assert_eq!(both.tags, vec!["beta".to_string()], "no duplicate entry");
        let only = store.get_by_id("2").unwrap().unwrap();
        assert_eq!(only.tags, vec!["beta".to_string()]);
        assert_eq!(store.list(Some("beta"), None, 10, 0).unwrap().len(), 2);
        assert_eq!(store.list(Some("alpha"), None, 10, 0).unwrap().len(), 0);
    }

    /// recompute_importance keeps its formula after the rewrite (#1332).
    #[test]
    fn test_recompute_importance_formula_and_pinned() {
        let store = Store::open(":memory:").unwrap();
        // 10+ accesses, accessed just now, no relationships: 0.3*1 + 0.3*~1.
        let mut hot = make_test_memory("hot", "hot", &[]);
        hot.access_count = 10;
        hot.last_accessed = Some(chrono::Utc::now());
        hot.importance = 0.5;
        store.insert(&hot).unwrap();
        // never accessed, no relationships: 0.3*0 + 0.3*e^(-ln2*365/30) ~ 0.
        let mut cold = make_test_memory("cold", "cold", &[]);
        cold.importance = 0.5;
        store.insert(&cold).unwrap();
        // pinned memories are forced to 1.0.
        let mut pin = make_test_memory("pin", "pin", &[]);
        pin.pinned = true;
        pin.importance = 0.2;
        store.insert(&pin).unwrap();

        let changed = store.recompute_importance().unwrap();
        assert_eq!(changed, 3);
        let imp = |id: &str| store.get_by_id(id).unwrap().unwrap().importance;
        assert!((imp("hot") - 0.6).abs() < 0.01, "hot = {}", imp("hot"));
        assert!(imp("cold") < 0.001, "cold = {}", imp("cold"));
        assert!((imp("pin") - 1.0).abs() < f64::EPSILON);
        // a second pass changes nothing
        assert_eq!(store.recompute_importance().unwrap(), 0);
    }

    #[test]
    fn test_delete_tag_json_each() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "a", &["remove-me", "keep"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["remove-me"]))
            .unwrap();
        store
            .insert(&make_test_memory("3", "c", &["other"]))
            .unwrap();

        let updated = store.delete_tag("remove-me", None).unwrap();
        assert_eq!(updated, 2);

        let remaining_tags = store.unique_tags(None).unwrap();
        assert!(!remaining_tags.contains(&"remove-me".to_string()));
        assert!(remaining_tags.contains(&"keep".to_string()));
        assert!(remaining_tags.contains(&"other".to_string()));
    }

    #[test]
    fn test_bulk_delete_by_tag_json_each() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "a", &["doom"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["doom", "safe"]))
            .unwrap();
        store
            .insert(&make_test_memory("3", "c", &["safe"]))
            .unwrap();

        let deleted_ids = store.bulk_delete_by_tag("doom", None).unwrap();
        assert_eq!(deleted_ids.len(), 2);
        assert!(deleted_ids.contains(&"1".to_string()));
        assert!(deleted_ids.contains(&"2".to_string()));

        let all = store.list(None, None, 10, 0).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, "3");
    }

    #[test]
    fn test_count_by_tag_json_each() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "a", &["rust"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["rust", "ai"]))
            .unwrap();
        store
            .insert(&make_test_memory("3", "c", &["python"]))
            .unwrap();

        assert_eq!(store.count_by_tag("rust", None).unwrap(), 2);
        assert_eq!(store.count_by_tag("ai", None).unwrap(), 1);
        assert_eq!(store.count_by_tag("python", None).unwrap(), 1);
        assert_eq!(store.count_by_tag("nonexistent", None).unwrap(), 0);
    }

    #[test]
    fn test_tag_with_special_chars() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "a", &["tag-with-dash"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["tag.with.dots"]))
            .unwrap();
        store
            .insert(&make_test_memory("3", "c", &["tag_with_underscore"]))
            .unwrap();

        assert_eq!(
            store
                .list(Some("tag-with-dash"), None, 10, 0)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .list(Some("tag.with.dots"), None, 10, 0)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .list(Some("tag_with_underscore"), None, 10, 0)
                .unwrap()
                .len(),
            1
        );

        let tags = store.unique_tags(None).unwrap();
        assert_eq!(tags.len(), 3);
    }

    #[test]
    fn test_tag_substring_not_matched() {
        let store = Store::open(":memory:").unwrap();

        store
            .insert(&make_test_memory("1", "a", &["rust"]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "b", &["rustacean"]))
            .unwrap();

        let rust_only = store.list(Some("rust"), None, 10, 0).unwrap();
        assert_eq!(rust_only.len(), 1);
        assert_eq!(rust_only[0].id, "1");

        let rustacean_only = store.list(Some("rustacean"), None, 10, 0).unwrap();
        assert_eq!(rustacean_only.len(), 1);
        assert_eq!(rustacean_only[0].id, "2");
    }

    // ── Additional coverage tests ──────────────────────────────────────────

    #[test]
    fn test_bulk_delete_all() {
        let store = Store::open(":memory:").unwrap();
        store.insert(&make_test_memory("1", "a", &["x"])).unwrap();
        store.insert(&make_test_memory("2", "b", &["y"])).unwrap();
        store.insert(&make_test_memory("3", "c", &[])).unwrap();

        let deleted_ids = store.bulk_delete_all(None).unwrap();
        assert_eq!(deleted_ids.len(), 3);
        assert_eq!(store.count(None).unwrap(), 0);
    }

    #[test]
    fn test_bulk_delete_all_namespace_scoped() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "a", &[], "ns-a"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "b", &[], "ns-a"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("3", "c", &[], "ns-b"))
            .unwrap();

        let deleted = store.bulk_delete_all(Some("ns-a")).unwrap();
        assert_eq!(deleted.len(), 2);
        assert_eq!(store.count(Some("ns-a")).unwrap(), 0);
        assert_eq!(store.count(Some("ns-b")).unwrap(), 1);
    }

    #[test]
    fn test_bulk_delete_by_tag_namespace_scoped() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "a", &["doom"], "ns-a"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "b", &["doom"], "ns-b"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("3", "c", &["safe"], "ns-a"))
            .unwrap();

        let deleted = store.bulk_delete_by_tag("doom", Some("ns-a")).unwrap();
        assert_eq!(deleted.len(), 1);
        assert_eq!(deleted[0], "1");
        assert_eq!(store.count(Some("ns-b")).unwrap(), 1);
    }

    /// Every read path must hand back the full row: queries that stop short
    /// of the shared column list silently default slug/source/source_type/
    /// author_type (row_to_memory decodes by position).
    #[test]
    fn test_every_memory_reader_returns_full_row() {
        let store = Store::open(":memory:").unwrap();
        let mut m = make_test_memory("full-row", "fullrowterm", &["t1"]);
        m.slug = Some("my-slug".to_string());
        m.source = Some("notes.md".to_string());
        m.source_type = "file".to_string();
        m.author_type = "human".to_string();
        m.recall_count = 7;
        m.author = Some("full-row-author".to_string());
        store.insert(&m).unwrap();

        let check = |what: &str, got: &Memory| {
            assert_eq!(got.recall_count, 7, "{what}: recall_count");
            assert_eq!(got.slug.as_deref(), Some("my-slug"), "{what}: slug");
            assert_eq!(got.source.as_deref(), Some("notes.md"), "{what}: source");
            assert_eq!(got.source_type, "file", "{what}: source_type");
            assert_eq!(got.author_type, "human", "{what}: author_type");
            assert_eq!(
                got.author.as_deref(),
                Some("full-row-author"),
                "{what}: author"
            );
        };
        let one = |what: &str, v: Vec<Memory>| {
            assert_eq!(v.len(), 1, "{what}: expected exactly the inserted row");
            check(what, &v[0]);
        };

        check("get_by_id", &store.get_by_id("full-row").unwrap().unwrap());
        one("get_by_ids", store.get_by_ids(&["full-row"]).unwrap());
        check(
            "get_by_id_in_namespace",
            &store
                .get_by_id_in_namespace("full-row", Some(crate::memory::types::DEFAULT_NAMESPACE))
                .unwrap()
                .unwrap(),
        );
        one("load_all", store.load_all(None).unwrap());
        one("list", store.list(None, None, 10, 0).unwrap());
        one("list(tag)", store.list(Some("t1"), None, 10, 0).unwrap());
        one(
            "search_content",
            store.search_content("fullrowterm", None, 10).unwrap(),
        );
        let future = chrono::Utc::now() + chrono::Duration::days(1);
        one(
            "list_at_time",
            store.list_at_time(None, None, 10, 0, future).unwrap(),
        );
        one(
            "list_at_time(tag)",
            store.list_at_time(Some("t1"), None, 10, 0, future).unwrap(),
        );
        one("find_similar", store.find_similar("default", 10).unwrap());
        one("find_aged", store.find_aged(0, u32::MAX, None).unwrap());

        // deprecated_at (index 21), recall_count (22) and author (23) must survive too.
        store.deprecate("full-row").unwrap();
        let got = store.get_by_id("full-row").unwrap().unwrap();
        assert!(
            got.deprecated && got.deprecated_at.is_some(),
            "deprecated_at"
        );
        check("get_by_id after deprecate", &got);
    }

    /// The `m.`-aliased macro must stay in lockstep with the plain one.
    #[test]
    fn test_memory_column_macros_agree() {
        let plain: Vec<&str> = memory_columns!().split(',').map(str::trim).collect();
        let aliased: Vec<&str> = memory_columns_m!().split(',').map(str::trim).collect();
        assert_eq!(plain.len(), 24, "row_to_memory decodes 24 columns");
        assert_eq!(plain.len(), aliased.len());
        for (p, a) in plain.iter().zip(&aliased) {
            assert_eq!(format!("m.{p}"), *a);
        }
    }

    #[test]
    fn test_bulk_cold_skips_pinned() {
        let store = Store::open(":memory:").unwrap();
        let mut pinned = make_test_memory("pinned-cold", "keep me", &[]);
        pinned.pinned = true; // last_accessed None => otherwise "cold"
        store.insert(&pinned).unwrap();
        store
            .insert(&make_test_memory("plain-cold", "drop me", &[]))
            .unwrap();

        let found = store.find_ids_cold(None, 30).unwrap();
        assert_eq!(found, vec!["plain-cold".to_string()]);

        let deleted = store.bulk_delete_cold(None, 30).unwrap();
        assert_eq!(deleted, vec!["plain-cold".to_string()]);
        assert!(store.get_by_id("pinned-cold").unwrap().is_some());
    }

    #[test]
    fn test_bulk_delete_cold() {
        let store = Store::open(":memory:").unwrap();
        store.insert(&make_test_memory("1", "cold-1", &[])).unwrap();
        store.insert(&make_test_memory("2", "cold-2", &[])).unwrap();

        let deleted = store.bulk_delete_cold(None, 30).unwrap();
        assert_eq!(deleted.len(), 2);
        assert_eq!(store.count(None).unwrap(), 0);
    }

    #[test]
    fn test_deprecate() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory("dep1", "will be deprecated", &[]))
            .unwrap();

        store.deprecate("dep1").unwrap();
        let m = store.get_by_id("dep1").unwrap().unwrap();
        assert!(m.deprecated);
        assert!(m.valid_until.is_some());
    }

    #[test]
    fn test_deprecate_nonexistent() {
        let store = Store::open(":memory:").unwrap();
        store.deprecate("nonexistent").unwrap();
    }

    #[test]
    fn test_tier_counts() {
        let store = Store::open(":memory:").unwrap();
        store.insert(&make_test_memory("1", "a", &[])).unwrap();
        store.insert(&make_test_memory("2", "b", &[])).unwrap();
        store.insert(&make_test_memory("3", "c", &[])).unwrap();

        let (hot, warm, cold) = store.tier_counts(None, 7, 30).unwrap();
        assert_eq!(hot, 0);
        assert_eq!(warm, 0);
        assert_eq!(cold, 3);
    }

    #[test]
    fn test_tier_counts_namespace_scoped() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "a", &[], "ns-a"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "b", &[], "ns-b"))
            .unwrap();

        let (_, _, cold_a) = store.tier_counts(Some("ns-a"), 7, 30).unwrap();
        assert_eq!(cold_a, 1);

        let (_, _, cold_b) = store.tier_counts(Some("ns-b"), 7, 30).unwrap();
        assert_eq!(cold_b, 1);
    }

    #[test]
    fn test_count_never_accessed() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory("1", "never accessed", &[]))
            .unwrap();

        assert_eq!(store.count_never_accessed(None).unwrap(), 1);

        store.touch_access("1").unwrap();
        let m = store.get_by_id("1").unwrap().unwrap();
        assert!(m.last_accessed.is_some());
        assert_eq!(m.access_count, 1);

        assert_eq!(store.count_never_accessed(None).unwrap(), 0);
    }

    #[test]
    fn test_count_never_accessed_namespace_scoped() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "a", &[], "ns-a"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "b", &[], "ns-b"))
            .unwrap();

        assert_eq!(store.count_never_accessed(Some("ns-a")).unwrap(), 1);
        assert_eq!(store.count_never_accessed(Some("ns-b")).unwrap(), 1);
    }

    #[test]
    fn test_touch_access() {
        let store = Store::open(":memory:").unwrap();
        store.insert(&make_test_memory("t1", "test", &[])).unwrap();

        store.touch_access("t1").unwrap();
        store.touch_access("t1").unwrap();

        let m = store.get_by_id("t1").unwrap().unwrap();
        assert_eq!(m.access_count, 2);
        assert!(m.last_accessed.is_some());
    }

    /// #1337: recall/search hits and explicit gets are counted apart.
    #[test]
    fn test_recall_and_access_counters_are_separate() {
        let store = Store::open(":memory:").unwrap();
        store.insert(&make_test_memory("t1", "test", &[])).unwrap();

        store.touch_recall_batch(&["t1"]).unwrap();
        store.touch_recall_batch(&["t1"]).unwrap();
        store.touch_recall_batch(&["t1"]).unwrap();
        let m = store.get_by_id("t1").unwrap().unwrap();
        assert_eq!((m.access_count, m.recall_count), (0, 3));
        assert!(m.last_accessed.is_some());

        store.touch_access("t1").unwrap();
        let m = store.get_by_id("t1").unwrap().unwrap();
        assert_eq!((m.access_count, m.recall_count), (1, 3));
        // 1 explicit get + 3 recall hits at half weight
        assert!((m.access_signal() - 2.5).abs() < 1e-6);
        // empty batches are a no-op
        store.touch_recall_batch(&[]).unwrap();
    }

    /// #1670: a v24 store (no `idx_memories_source`) upgrades in place, keeps
    /// its data and ends with the index, which the session lookup uses.
    #[test]
    fn test_migration_v25_adds_source_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v24.db");
        let path = path.to_str().unwrap();
        {
            let store = Store::open(path).unwrap();
            store
                .insert(&make_test_memory("old", "legacy memory", &[]))
                .unwrap();
            store
                .conn
                .execute_batch(
                    "DROP INDEX idx_memories_source;
                     UPDATE schema_version SET version = 24;",
                )
                .unwrap();
        }
        let store = Store::open(path).unwrap();
        assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
        assert!(store.get_by_id("old").unwrap().is_some());
        let n: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'index' AND name = 'idx_memories_source'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
        // Reopening at the current version is a no-op.
        drop(store);
        assert!(Store::open(path).is_ok());
    }

    /// #1337: a v20 store (no `recall_count`) upgrades in place and keeps its
    /// data; the new column starts at 0.
    #[test]
    fn test_migration_v21_adds_recall_count() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v20.db");
        let path = path.to_str().unwrap();
        {
            let store = Store::open(path).unwrap();
            let mut m = make_test_memory("old", "legacy memory", &[]);
            m.access_count = 4;
            store.insert(&m).unwrap();
            store
                .conn
                .execute_batch(
                    "ALTER TABLE memories DROP COLUMN recall_count;
                     UPDATE schema_version SET version = 20;",
                )
                .unwrap();
        }
        let store = Store::open(path).unwrap();
        let m = store.get_by_id("old").unwrap().unwrap();
        assert_eq!((m.access_count, m.recall_count), (4, 0));
        store.touch_recall_batch(&["old"]).unwrap();
        assert_eq!(store.get_by_id("old").unwrap().unwrap().recall_count, 1);
    }

    /// #1427 phase 2: a v21 store (no `author`) upgrades in place. A memory in
    /// exactly one room takes that room link's author; one in two rooms, one in
    /// no room and one already attributed are not guessed.
    #[test]
    fn test_migration_v22_adds_author_and_backfills_single_room_links() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v21.db");
        let path = path.to_str().unwrap();
        {
            let store = Store::open(path).unwrap();
            for id in ["solo", "twice", "none"] {
                store.insert(&make_test_memory(id, "legacy", &[])).unwrap();
            }
            store
                .conn
                .execute_batch(
                    "INSERT INTO rooms (id, title, namespace, created_at, updated_at) \
                         VALUES ('r1', NULL, 'default', 't', 't'), ('r2', NULL, 'default', 't', 't'); \
                     INSERT INTO room_memories (room_id, memory_id, author, joined_at) VALUES \
                         ('r1', 'solo', 'agent-a', 't'), \
                         ('r1', 'twice', 'agent-a', 't'), ('r2', 'twice', 'agent-b', 't'); \
                     ALTER TABLE memories DROP COLUMN author; \
                     UPDATE schema_version SET version = 21;",
                )
                .unwrap();
        }
        let store = Store::open(path).unwrap();
        let author = |id: &str| store.get_by_id(id).unwrap().unwrap().author;
        assert_eq!(author("solo").as_deref(), Some("agent-a"));
        assert_eq!(author("twice"), None, "two rooms: not guessed");
        assert_eq!(author("none"), None);
        // The migration is idempotent: reopening changes nothing.
        drop(store);
        let store = Store::open(path).unwrap();
        assert_eq!(
            store.get_by_id("solo").unwrap().unwrap().author.as_deref(),
            Some("agent-a")
        );
    }

    #[test]
    fn test_author_roundtrips_and_is_validated() {
        let store = Store::open(":memory:").unwrap();
        let mut m = make_test_memory("a1", "attributed", &[]);
        m.author = Some("claude-code".to_string());
        store.insert(&m).unwrap();
        assert_eq!(
            store.get_by_id("a1").unwrap().unwrap().author.as_deref(),
            Some("claude-code")
        );
        // Set, replace (trimmed) and clear.
        store.insert(&make_test_memory("a2", "plain", &[])).unwrap();
        assert_eq!(store.get_by_id("a2").unwrap().unwrap().author, None);
        assert!(store.set_author("a2", Some("  hermes  ")).unwrap());
        assert_eq!(
            store.get_by_id("a2").unwrap().unwrap().author.as_deref(),
            Some("hermes")
        );
        assert!(store.set_author("a2", None).unwrap());
        assert_eq!(store.get_by_id("a2").unwrap().unwrap().author, None);
        assert!(!store.set_author("missing", Some("x")).unwrap());
        // Validation: empty, too long, control characters.
        for bad in ["", "   ", "line\nbreak", &"x".repeat(129)] {
            let e = store.set_author("a2", Some(bad)).unwrap_err();
            assert!(e.to_string().contains("author"), "{bad:?}: {e}");
        }
        assert!(store.set_author("a2", Some(&"x".repeat(128))).unwrap());
        // The field is omitted from JSON when unset and present when set.
        let a2 = serde_json::to_value(store.get_by_id("a2").unwrap().unwrap()).unwrap();
        let a1 = serde_json::to_value(store.get_by_id("a1").unwrap().unwrap()).unwrap();
        assert_eq!(a2["author"], "x".repeat(128));
        assert_eq!(a1["author"], "claude-code");
        let none = serde_json::to_value(make_test_memory("a3", "x", &[])).unwrap();
        assert!(
            none.get("author").is_none(),
            "unset author is not serialized"
        );
    }

    #[test]
    fn test_search_content_edge_cases() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory("1", "Hello World", &[]))
            .unwrap();
        store
            .insert(&make_test_memory("2", "hello world too", &[]))
            .unwrap();

        let results = store.search_content("Hello", None, 10).unwrap();
        assert_eq!(results.len(), 2);

        let lower = store.search_content("hello", None, 10).unwrap();
        assert_eq!(lower.len(), 2);
    }

    /// #1051: search_content(None) must search ACROSS namespaces — it used to
    /// coerce None to the default namespace, hiding hits from other namespaces
    /// (e.g. MCP uteke_search without a namespace argument). Also pins
    /// hyphenated-identifier matching on the LIKE path.
    #[test]
    fn test_search_content_cross_namespace_and_hyphen() {
        let store = Store::open(":memory:").unwrap();

        let mut m = make_test_memory("x1", "uteke-cloud-dev is the private repo", &[]);
        m.namespace = "repo-uteke".to_string();
        store.insert(&m).unwrap();

        let mut m2 = make_test_memory("x2", "unrelated note", &[]);
        m2.namespace = "default".to_string();
        store.insert(&m2).unwrap();

        // Cross-namespace: None must find the non-default-namespace hit
        let across = store.search_content("uteke-cloud-dev", None, 10).unwrap();
        assert_eq!(across.len(), 1, "None must search across namespaces");
        assert_eq!(across[0].id, "x1");

        // Scoped search still works
        let scoped = store
            .search_content("uteke-cloud-dev", Some("repo-uteke"), 10)
            .unwrap();
        assert_eq!(scoped.len(), 1);

        // Hyphenated identifier matches as literal substring
        let hyphen = store.search_content("uteke-cloud-dev", None, 10).unwrap();
        assert!(!hyphen.is_empty());

        // Partial hyphen prefix also matches (substring semantics)
        let partial = store.search_content("uteke-cloud", None, 10).unwrap();
        assert_eq!(partial.len(), 1);
    }

    #[test]
    fn test_search_content_namespace_scoped() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "shared keyword", &[], "ns-x"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "shared keyword", &[], "ns-y"))
            .unwrap();

        let results = store.search_content("shared", Some("ns-x"), 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].namespace, "ns-x");
    }

    #[test]
    fn test_search_content_empty_result() {
        let store = Store::open(":memory:").unwrap();
        store.insert(&make_test_memory("1", "hello", &[])).unwrap();

        let results = store.search_content("xyznotfound", None, 10).unwrap();
        assert!(results.is_empty());
    }

    #[test]
    fn test_search_content_limit() {
        let store = Store::open(":memory:").unwrap();
        for i in 0..20 {
            store
                .insert(&make_test_memory(
                    &format!("m{i}"),
                    &format!("common content {i}"),
                    &[],
                ))
                .unwrap();
        }

        let results = store.search_content("common", None, 5).unwrap();
        assert_eq!(results.len(), 5);
    }

    #[test]
    fn test_load_all() {
        let store = Store::open(":memory:").unwrap();
        store.insert(&make_test_memory("1", "a", &[])).unwrap();
        store.insert(&make_test_memory("2", "b", &[])).unwrap();
        store.insert(&make_test_memory("3", "c", &[])).unwrap();

        let all = store.load_all(None).unwrap();
        assert_eq!(all.len(), 3);
    }

    #[test]
    fn test_load_all_namespace_filtered() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "a", &[], "alpha"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "b", &[], "beta"))
            .unwrap();

        let alpha = store.load_all(Some("alpha")).unwrap();
        assert_eq!(alpha.len(), 1);
        assert_eq!(alpha[0].id, "1");
    }

    #[test]
    fn test_load_all_empty() {
        let store = Store::open(":memory:").unwrap();
        let all = store.load_all(None).unwrap();
        assert!(all.is_empty());
    }

    #[test]
    fn test_list_pagination() {
        let store = Store::open(":memory:").unwrap();
        for i in 0..10 {
            store
                .insert(&make_test_memory(
                    &format!("p{i}"),
                    &format!("item {i}"),
                    &[],
                ))
                .unwrap();
        }

        let page1 = store.list(None, None, 3, 0).unwrap();
        assert_eq!(page1.len(), 3);

        let page2 = store.list(None, None, 3, 3).unwrap();
        assert_eq!(page2.len(), 3);

        assert_eq!(store.count(None).unwrap(), 10);
    }

    fn ts(month: u32) -> chrono::DateTime<Utc> {
        chrono::DateTime::parse_from_rfc3339(&format!("2026-{month:02}-01T00:00:00Z"))
            .unwrap()
            .with_timezone(&Utc)
    }

    /// #1804: `list_pinned` returns only pinned, non-deprecated rows, newest
    /// first, honours `limit`, and agrees with `count_pinned`.
    #[test]
    fn test_list_pinned_only_pinned_newest_first_and_limit() {
        let store = Store::open(":memory:").unwrap();
        for (id, month, pinned) in [
            ("p-old", 1, true),
            ("p-new", 3, true),
            ("p-mid", 2, true),
            ("plain", 4, false),
        ] {
            let mut m = make_test_memory(id, id, &[]);
            m.created_at = ts(month);
            m.pinned = pinned;
            store.insert(&m).unwrap();
        }

        let all = store.list_pinned(None, 10).unwrap();
        let ids: Vec<&str> = all.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["p-new", "p-mid", "p-old"]);
        assert!(all.iter().all(|m| m.pinned));

        assert_eq!(store.list_pinned(None, 2).unwrap().len(), 2);
        assert_eq!(store.list_pinned(None, 0).unwrap().len(), 0);
        assert_eq!(
            store.list_pinned(None, usize::MAX).unwrap().len(),
            store.count_pinned(None).unwrap()
        );
    }

    /// #1804: `namespace = Some(..)` restricts to that namespace; `None`
    /// spans all namespaces; a soft-deleted (deprecated) pinned row is left
    /// out, exactly like `count_pinned`.
    #[test]
    fn test_list_pinned_namespace_filter_and_excludes_deprecated() {
        let store = Store::open(":memory:").unwrap();
        for (id, ns, month, pinned) in [
            ("a1", "ns-a", 1, true),
            ("a2", "ns-a", 4, true),
            ("b1", "ns-b", 2, true),
            ("a-plain", "ns-a", 3, false),
            ("b-dep", "ns-b", 5, true),
        ] {
            let mut m = make_test_memory_ns(id, id, &[], ns);
            m.created_at = ts(month);
            m.pinned = pinned;
            m.deprecated = id == "b-dep";
            store.insert(&m).unwrap();
        }

        let a = store.list_pinned(Some("ns-a"), 10).unwrap();
        assert_eq!(
            a.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            vec!["a2", "a1"]
        );
        assert!(a.iter().all(|m| m.namespace == "ns-a"));

        let b = store.list_pinned(Some("ns-b"), 10).unwrap();
        assert_eq!(
            b.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            vec!["b1"],
            "deprecated pinned row must be excluded"
        );

        let all = store.list_pinned(None, 10).unwrap();
        assert_eq!(
            all.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            vec!["a2", "b1", "a1"]
        );
        assert!(store.list_pinned(Some("nope"), 10).unwrap().is_empty());

        for ns in [None, Some("ns-a"), Some("ns-b")] {
            assert_eq!(
                store.list_pinned(ns, usize::MAX).unwrap().len(),
                store.count_pinned(ns).unwrap()
            );
        }
    }

    /// #1804: a v27 store (no `idx_memories_pinned`) reopens at the current
    /// version, keeps its rows and ends with the partial index.
    #[test]
    fn test_migration_v28_adds_list_pinned_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v27.db");
        let path = path.to_str().unwrap();
        {
            let store = Store::open(path).unwrap();
            let mut m = make_test_memory("old", "legacy memory", &[]);
            m.pinned = true;
            store.insert(&m).unwrap();
            store
                .conn
                .execute_batch(
                    "DROP INDEX idx_memories_pinned;
                     UPDATE schema_version SET version = 27;",
                )
                .unwrap();
        }
        let store = Store::open(path).unwrap();
        assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
        assert_eq!(
            store.list_pinned(None, 10).unwrap().len(),
            1,
            "rows survive the migration"
        );
        let n: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'index' AND name = 'idx_memories_pinned'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
        // Reopening at the current version is a no-op.
        drop(store);
        assert!(Store::open(path).is_ok());
    }

    /// Rows of `sqlite_master` for `memory_document_edges` (#1846): the table
    /// and its three named indexes, so 4 when the schema is complete.
    fn memory_document_edges_objects(conn: &rusqlite::Connection) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE (type = 'table' AND name = 'memory_document_edges')
                OR (type = 'index' AND tbl_name = 'memory_document_edges'
                    AND name LIKE 'idx_memory_document_edges_%')",
            [],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// #1842: a v29 store (no `embedding_meta`) reopens at the current version
    /// with the table, its rows, and no claim about who embedded them.
    #[test]
    fn test_migration_v30_adds_embedding_meta() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v29.db");
        let path = path.to_str().unwrap();
        {
            let store = Store::open(path).unwrap();
            store
                .insert(&make_test_memory("old", "legacy memory", &[]))
                .unwrap();
            store
                .conn
                .execute_batch("DROP TABLE embedding_meta; UPDATE schema_version SET version = 29;")
                .unwrap();
        }
        let store = Store::open(path).unwrap();
        assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
        assert!(store.get_by_id("old").unwrap().is_some());
        assert_eq!(store.embedding_identity().unwrap(), None);
        store.set_embedding_identity("m:3").unwrap();
        assert_eq!(store.embedding_identity().unwrap().as_deref(), Some("m:3"));
    }

    /// #1846: a v28 store (no `memory_document_edges`) reopens at the current
    /// version with the table and its indexes, and keeps its rows.
    #[test]
    fn test_migration_v29_adds_memory_document_edges() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v28.db");
        let path = path.to_str().unwrap();
        {
            let store = Store::open(path).unwrap();
            store
                .insert(&make_test_memory("old", "legacy memory", &[]))
                .unwrap();
            store
                .conn
                .execute_batch(
                    "DROP TABLE memory_document_edges;
                     UPDATE schema_version SET version = 28;",
                )
                .unwrap();
        }
        let store = Store::open(path).unwrap();
        assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
        assert!(
            store.get_by_id("old").unwrap().is_some(),
            "rows survive the migration"
        );
        assert_eq!(
            memory_document_edges_objects(&store.conn),
            4,
            "the table and its three indexes"
        );
        // Reopening at the current version is a no-op.
        drop(store);
        assert!(Store::open(path).is_ok());
    }

    /// #1846: a fresh store never runs a migration, so the base schema alone
    /// must give it `memory_document_edges`, cascading on both foreign keys.
    #[test]
    fn fresh_store_has_memory_document_edges() {
        let store = Store::open(":memory:").unwrap();
        assert_eq!(memory_document_edges_objects(&store.conn), 4);
        let mut cascades: Vec<(String, String, String)> = store
            .conn
            .prepare("PRAGMA foreign_key_list(memory_document_edges)")
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(6)?,
                ))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        cascades.sort();
        assert_eq!(
            cascades,
            vec![
                (
                    "documents".to_string(),
                    "document_id".to_string(),
                    "CASCADE".to_string()
                ),
                (
                    "memories".to_string(),
                    "memory_id".to_string(),
                    "CASCADE".to_string()
                ),
            ]
        );
    }

    /// #1804: on a store with enough rows, the per-namespace query is served
    /// by the partial index `idx_memories_pinned` instead of a table scan.
    #[test]
    fn test_list_pinned_uses_partial_index() {
        let store = Store::open(":memory:").unwrap();
        for i in 0..500 {
            let ns = if i % 2 == 0 { "ns-a" } else { "ns-b" };
            let mut m = make_test_memory_ns(&format!("m{i}"), "x", &[], ns);
            m.embedding = vec![];
            m.pinned = i % 50 == 0;
            store.insert(&m).unwrap();
        }
        // `EXPLAIN QUERY PLAN` takes no bound parameters: the plan depends on
        // the schema, not on the namespace value, so inline a literal.
        let plan: String = store
            .conn
            .query_row(
                "EXPLAIN QUERY PLAN SELECT id FROM memories
                 WHERE pinned = 1 AND deprecated = 0 AND namespace = 'ns-a'
                 ORDER BY created_at DESC LIMIT 10",
                [],
                |r| r.get(3),
            )
            .unwrap();
        assert!(
            plan.contains("idx_memories_pinned") && !plan.contains("SCAN memories"),
            "expected the partial index, got: {plan}"
        );
        assert_eq!(store.list_pinned(Some("ns-a"), 10).unwrap().len(), 10);
    }

    #[test]
    fn test_delete_nonexistent() {
        let store = Store::open(":memory:").unwrap();
        let deleted = store.delete("nonexistent").unwrap();
        assert!(!deleted);
    }

    #[test]
    fn test_get_by_id_nonexistent() {
        let store = Store::open(":memory:").unwrap();
        let result = store.get_by_id("nonexistent").unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_count_empty_store() {
        let store = Store::open(":memory:").unwrap();
        assert_eq!(store.count(None).unwrap(), 0);
        assert_eq!(store.count(Some("ns")).unwrap(), 0);
    }

    #[test]
    fn test_path_in_memory() {
        let store = Store::open(":memory:").unwrap();
        let path = store.path();
        if let Some(p) = path {
            assert!(p.to_string_lossy().is_empty() || p.to_string_lossy() == ":memory:");
        }
    }

    #[test]
    fn test_list_namespaces_empty() {
        let store = Store::open(":memory:").unwrap();
        let ns = store.list_namespaces().unwrap();
        assert!(ns.is_empty());
    }

    #[test]
    fn test_find_aged_empty() {
        let store = Store::open(":memory:").unwrap();
        let aged = store.find_aged(30, 0, None).unwrap();
        assert!(aged.is_empty());
    }

    #[test]
    fn test_find_aged_with_recent_memories() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory("recent", "recent memory", &[]))
            .unwrap();

        let aged = store.find_aged(999, 0, None).unwrap();
        assert!(aged.is_empty());
    }

    #[test]
    fn test_cleanup_aged_empty() {
        let store = Store::open(":memory:").unwrap();
        let deleted = store.cleanup_aged(30, 0, None).unwrap();
        assert_eq!(deleted, 0);
    }

    #[test]
    fn test_find_aged_namespace_scoped() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "a", &[], "ns-a"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "b", &[], "ns-b"))
            .unwrap();

        let aged_a = store.find_aged(999, 0, Some("ns-a")).unwrap();
        assert!(aged_a.is_empty());
    }

    #[test]
    fn test_prune_ttl_no_deprecated() {
        let store = Store::open(":memory:").unwrap();
        store.insert(&make_test_memory("1", "active", &[])).unwrap();

        let pruned = store.prune_ttl(30, None).unwrap();
        assert_eq!(pruned, 0);
    }

    #[test]
    fn test_find_deprecated_for_prune() {
        let store = Store::open(":memory:").unwrap();
        store.insert(&make_test_memory("1", "active", &[])).unwrap();
        store.deprecate("1").unwrap();

        let found = store.find_deprecated_for_prune(999, None).unwrap();
        assert!(found.is_empty());
    }

    #[test]
    fn test_find_similar() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "hello world", &[], "test-ns"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "foo bar", &[], "test-ns"))
            .unwrap();

        let similar = store.find_similar("test-ns", 10).unwrap();
        assert_eq!(similar.len(), 2);
        assert_eq!(similar[0].id, "2");
    }

    #[test]
    fn test_find_similar_empty_namespace() {
        let store = Store::open(":memory:").unwrap();
        let similar = store.find_similar("empty-ns", 10).unwrap();
        assert!(similar.is_empty());
    }

    #[test]
    fn test_rename_tag_namespace_scoped() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "a", &["old"], "ns-a"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "b", &["old"], "ns-b"))
            .unwrap();

        let updated = store.rename_tag("old", "new", Some("ns-a")).unwrap();
        assert_eq!(updated, 1);

        let ns_a_tags = store.unique_tags(Some("ns-a")).unwrap();
        assert!(ns_a_tags.contains(&"new".to_string()));
        assert!(!ns_a_tags.contains(&"old".to_string()));

        let ns_b_tags = store.unique_tags(Some("ns-b")).unwrap();
        assert!(ns_b_tags.contains(&"old".to_string()));
    }

    #[test]
    fn test_delete_tag_namespace_scoped() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "a", &["remove"], "ns-a"))
            .unwrap();
        store
            .insert(&make_test_memory_ns("2", "b", &["remove"], "ns-b"))
            .unwrap();

        let updated = store.delete_tag("remove", Some("ns-a")).unwrap();
        assert_eq!(updated, 1);

        let ns_a_tags = store.unique_tags(Some("ns-a")).unwrap();
        assert!(!ns_a_tags.contains(&"remove".to_string()));

        let ns_b_tags = store.unique_tags(Some("ns-b")).unwrap();
        assert!(ns_b_tags.contains(&"remove".to_string()));
    }

    #[test]
    fn test_rename_tag_nonexistent() {
        let store = Store::open(":memory:").unwrap();
        let updated = store.rename_tag("nope", "new", None).unwrap();
        assert_eq!(updated, 0);
    }

    #[test]
    fn test_delete_tag_nonexistent() {
        let store = Store::open(":memory:").unwrap();
        let updated = store.delete_tag("nope", None).unwrap();
        assert_eq!(updated, 0);
    }

    #[test]
    fn test_count_by_tag_nonexistent() {
        let store = Store::open(":memory:").unwrap();
        assert_eq!(store.count_by_tag("nope", None).unwrap(), 0);
    }

    #[test]
    fn test_bulk_delete_by_tag_nonexistent() {
        let store = Store::open(":memory:").unwrap();
        let deleted = store.bulk_delete_by_tag("nope", None).unwrap();
        assert!(deleted.is_empty());
    }

    #[test]
    fn test_bulk_delete_cold_empty() {
        let store = Store::open(":memory:").unwrap();
        let deleted = store.bulk_delete_cold(None, 30).unwrap();
        assert!(deleted.is_empty());
    }

    #[test]
    fn test_bulk_delete_all_empty() {
        let store = Store::open(":memory:").unwrap();
        let deleted = store.bulk_delete_all(None).unwrap();
        assert!(deleted.is_empty());
    }

    #[test]
    fn test_unique_tags_empty_store() {
        let store = Store::open(":memory:").unwrap();
        let tags = store.unique_tags(None).unwrap();
        assert!(tags.is_empty());
    }

    #[test]
    fn test_unique_tags_empty_namespace() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory_ns("1", "a", &["tag"], "ns-a"))
            .unwrap();

        let tags = store.unique_tags(Some("ns-b")).unwrap();
        assert!(tags.is_empty());
    }

    #[test]
    fn test_tags_with_counts_empty() {
        let store = Store::open(":memory:").unwrap();
        let info = store.tags_with_counts(None).unwrap();
        assert!(info.is_empty());
    }

    #[test]
    fn test_insert_and_retrieve_with_metadata() {
        let store = Store::open(":memory:").unwrap();
        let mut m = make_test_memory("meta1", "with metadata", &[]);
        m.metadata = serde_json::json!({"key": "value", "number": 42});
        store.insert(&m).unwrap();

        let got = store.get_by_id("meta1").unwrap().unwrap();
        assert_eq!(got.metadata["key"], "value");
        assert_eq!(got.metadata["number"], 42);
    }

    #[test]
    fn test_insert_with_memory_type() {
        let store = Store::open(":memory:").unwrap();
        let mut m = make_test_memory("mt1", "procedure memory", &[]);
        m.memory_type = "procedure".to_string();
        store.insert(&m).unwrap();

        let got = store.get_by_id("mt1").unwrap().unwrap();
        assert_eq!(got.memory_type, "procedure");
    }

    #[test]
    fn test_insert_with_valid_from() {
        let store = Store::open(":memory:").unwrap();
        let now = chrono::Utc::now();
        let mut m = make_test_memory("vf1", "temporal", &[]);
        m.valid_from = Some(now);
        store.insert(&m).unwrap();

        let got = store.get_by_id("vf1").unwrap().unwrap();
        assert!(got.valid_from.is_some());
    }

    #[test]
    fn test_update_preserves_namespace() {
        let store = Store::open(":memory:").unwrap();
        let m = make_test_memory_ns("u1", "original", &[], "my-ns");
        store.insert(&m).unwrap();

        let mut m2 = make_test_memory_ns("u1", "updated", &[], "my-ns");
        m2.content = "updated".to_string();
        store.update(&m2).unwrap();

        let got = store.get_by_id("u1").unwrap().unwrap();
        assert_eq!(got.content, "updated");
        assert_eq!(got.namespace, "my-ns");
    }

    #[test]
    fn test_double_insert_same_id() {
        let store = Store::open(":memory:").unwrap();
        store
            .insert(&make_test_memory("dup", "first", &[]))
            .unwrap();

        let result = store.insert(&make_test_memory("dup", "second", &[]));
        assert!(result.is_err());
    }

    fn make_temporal_memory(
        id: &str,
        content: &str,
        created_at: chrono::DateTime<Utc>,
        valid_from: Option<chrono::DateTime<Utc>>,
        valid_until: Option<chrono::DateTime<Utc>>,
        deprecated: bool,
    ) -> Memory {
        Memory {
            id: id.to_string(),
            content: content.to_string(),
            embedding: vec![0.1; 768],
            tags: vec![],
            metadata: serde_json::json!({}),
            created_at,
            updated_at: created_at,
            namespace: crate::memory::types::DEFAULT_NAMESPACE.to_string(),
            access_count: 0,
            recall_count: 0,
            last_accessed: None,
            deprecated,
            deprecated_at: None,
            valid_from,
            valid_until,
            memory_type: "fact".to_string(),
            importance: 0.5,
            pinned: false,
            content_type: "text".to_string(),
            slug: None,
            source: None,
            source_type: "user".to_string(),
            author_type: "agent".to_string(),
            author: None,
        }
    }

    #[test]
    fn test_list_at_time_basic() {
        let store = Store::open(":memory:").unwrap();
        let t0 = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let t1 = chrono::DateTime::parse_from_rfc3339("2026-06-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let t2 = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        // Memory created at t0, still valid → exists at t1
        store
            .insert(&make_temporal_memory("m1", "old", t0, None, None, false))
            .unwrap();
        // Memory created at t2 → did NOT exist at t1
        store
            .insert(&make_temporal_memory("m2", "future", t2, None, None, false))
            .unwrap();

        let results = store.list_at_time(None, None, 100, 0, t1).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "m1");
    }

    #[test]
    fn test_list_at_time_excludes_expired() {
        let store = Store::open(":memory:").unwrap();
        let t0 = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let t1 = chrono::DateTime::parse_from_rfc3339("2026-06-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let t2 = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        // valid_until = t1 → expired AT t1 (valid_until > pit required)
        store
            .insert(&make_temporal_memory(
                "expired",
                "gone",
                t0,
                None,
                Some(t1),
                false,
            ))
            .unwrap();
        // valid_until = t2 → still valid at t1
        store
            .insert(&make_temporal_memory(
                "active",
                "here",
                t0,
                None,
                Some(t2),
                false,
            ))
            .unwrap();

        let results = store.list_at_time(None, None, 100, 0, t1).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "active");
    }

    #[test]
    fn test_list_at_time_excludes_deprecated() {
        let store = Store::open(":memory:").unwrap();
        let t0 = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let t1 = chrono::DateTime::parse_from_rfc3339("2026-06-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        store
            .insert(&make_temporal_memory(
                "dep",
                "deprecated",
                t0,
                None,
                None,
                true,
            ))
            .unwrap();
        store
            .insert(&make_temporal_memory("ok", "active", t0, None, None, false))
            .unwrap();

        // Deprecated before the instant: gone then.
        store
            .conn
            .execute(
                "UPDATE memories SET deprecated_at = ?1 WHERE id = 'dep'",
                rusqlite::params!["2026-03-01T00:00:00+00:00"],
            )
            .unwrap();
        let results = store.list_at_time(None, None, 100, 0, t1).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "ok");

        // Deprecated after the instant (#1598): it existed then.
        let t_early = chrono::DateTime::parse_from_rfc3339("2026-02-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let mut ids: Vec<String> = store
            .list_at_time(None, None, 100, 0, t_early)
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        ids.sort();
        assert_eq!(ids, vec!["dep".to_string(), "ok".to_string()]);
    }

    #[test]
    fn test_list_at_time_excludes_future_valid_from() {
        let store = Store::open(":memory:").unwrap();
        let t0 = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let t1 = chrono::DateTime::parse_from_rfc3339("2026-06-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let t2 = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        // valid_from = t2 → not yet valid at t1
        store
            .insert(&make_temporal_memory(
                "future_vf",
                "scheduled",
                t0,
                Some(t2),
                None,
                false,
            ))
            .unwrap();
        // valid_from = t0 → valid at t1
        store
            .insert(&make_temporal_memory(
                "past_vf",
                "ready",
                t0,
                Some(t0),
                None,
                false,
            ))
            .unwrap();

        let results = store.list_at_time(None, None, 100, 0, t1).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "past_vf");
    }

    #[test]
    fn test_set_source() {
        let store = Store::open(":memory:").unwrap();
        let m = make_test_memory("src1", "test source", &["t"]);
        store.insert(&m).unwrap();

        // Set source.
        assert!(
            store
                .set_source("src1", Some("https://rust-lang.org"), "url")
                .unwrap()
        );

        // Verify via direct SQL.
        let (source, source_type): (Option<String>, String) = store
            .conn
            .query_row(
                "SELECT source, source_type FROM memories WHERE id = ?1",
                rusqlite::params!["src1"],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(source.as_deref(), Some("https://rust-lang.org"));
        assert_eq!(source_type, "url");
    }

    /// A store created before documents became global keeps the `documents`
    /// table of schema v11: `namespace TEXT NOT NULL DEFAULT 'default'`.
    /// Migration v13 only drops the unique index, so the column stays NOT NULL.
    /// `Document::namespace` is `None` for every document the engine writes, so
    /// the insert must leave the column to its default instead of binding NULL
    /// (`NOT NULL constraint failed: documents.namespace`, CLI, HTTP and MCP).
    #[test]
    fn a_store_with_the_old_not_null_namespace_column_takes_a_new_document() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE memories (
                id TEXT PRIMARY KEY,
                content TEXT NOT NULL,
                embedding BLOB,
                tags TEXT DEFAULT '[]',
                metadata TEXT DEFAULT '{}',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                namespace TEXT NOT NULL DEFAULT 'default',
                access_count INTEGER NOT NULL DEFAULT 0,
                last_accessed TEXT,
                deprecated INTEGER NOT NULL DEFAULT 0,
                valid_from TEXT,
                valid_until TEXT,
                memory_type TEXT NOT NULL DEFAULT 'fact',
                importance REAL NOT NULL DEFAULT 0.5,
                pinned INTEGER NOT NULL DEFAULT 0,
                content_type TEXT NOT NULL DEFAULT 'text',
                slug TEXT,
                source TEXT,
                source_type TEXT NOT NULL DEFAULT 'user'
            );
            CREATE TABLE documents (
                id TEXT PRIMARY KEY,
                slug TEXT NOT NULL COLLATE NOCASE,
                title TEXT NOT NULL,
                content TEXT NOT NULL,
                namespace TEXT NOT NULL DEFAULT 'default',
                tags TEXT DEFAULT '[]',
                metadata TEXT DEFAULT '{}',
                version INTEGER NOT NULL DEFAULT 1,
                content_type TEXT NOT NULL DEFAULT 'markdown',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                UNIQUE(namespace, slug)
            );
            CREATE TABLE schema_version (
                version INTEGER NOT NULL,
                applied_at TEXT NOT NULL
            );
            INSERT INTO schema_version (version, applied_at) VALUES (11, '2026-06-27T00:00:00Z');",
        )
        .unwrap();
        let store = Store::from_conn(conn).unwrap();

        let now = chrono::Utc::now().to_rfc3339();
        let doc = crate::memory::documents::Document {
            id: "doc-1".into(),
            slug: "test-slug".into(),
            title: "t".into(),
            content: "# t".into(),
            namespace: None,
            author: None,
            tags: vec![],
            metadata: serde_json::json!({}),
            version: 1,
            content_type: "markdown".into(),
            created_at: now.clone(),
            updated_at: now,
            parent_id: None,
            path: "/doc-1/".into(),
            depth: 0,
            sort_order: 0,
            has_children: false,
        };
        store.upsert_document(&doc).unwrap();

        let stored = store.get_document_by_slug("test-slug").unwrap().unwrap();
        assert_eq!(stored.id, "doc-1");
        assert_eq!(
            stored.namespace.as_deref(),
            Some("default"),
            "the column default applies when the engine names no namespace"
        );
    }

    /// A store created by this version has a nullable `namespace` column and
    /// documents carry no namespace by design (#614, #1271): the fix for the
    /// old NOT NULL column must not stamp 'default' onto them.
    #[test]
    fn a_new_store_keeps_the_namespace_of_a_new_document_empty() {
        let store = Store::open(":memory:").unwrap();
        let now = chrono::Utc::now().to_rfc3339();
        let doc = crate::memory::documents::Document {
            id: "doc-1".into(),
            slug: "test-slug".into(),
            title: "t".into(),
            content: "# t".into(),
            namespace: None,
            author: None,
            tags: vec![],
            metadata: serde_json::json!({}),
            version: 1,
            content_type: "markdown".into(),
            created_at: now.clone(),
            updated_at: now,
            parent_id: None,
            path: "/doc-1/".into(),
            depth: 0,
            sort_order: 0,
            has_children: false,
        };
        store.upsert_document(&doc).unwrap();
        let stored = store.get_document_by_slug("test-slug").unwrap().unwrap();
        assert_eq!(stored.namespace, None);
    }

    // ────────────────────────────────────────────────────────────
    // Migration upgrade-path tests (regression guard for #492)
    // ────────────────────────────────────────────────────────────

    /// Simulate a v0.4.x database (schema_version=11) with a documents table
    /// that lacks the hierarchical columns (parent_id, path, depth, sort_order,
    /// has_children). Verify that Store::open succeeds — meaning init_schema +
    /// migration v11→v12 complete without error.
    #[test]
    fn test_migration_v11_to_v12_from_v04x_db() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();

        // 1. Create the base memories table (present in all versions).
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS memories (
                id TEXT PRIMARY KEY,
                content TEXT NOT NULL,
                embedding BLOB,
                tags TEXT DEFAULT '[]',
                metadata TEXT DEFAULT '{}',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                namespace TEXT NOT NULL DEFAULT 'default',
                access_count INTEGER NOT NULL DEFAULT 0,
                last_accessed TEXT,
                deprecated INTEGER NOT NULL DEFAULT 0,
                valid_from TEXT,
                valid_until TEXT,
                memory_type TEXT NOT NULL DEFAULT 'fact',
                importance REAL NOT NULL DEFAULT 0.5,
                pinned INTEGER NOT NULL DEFAULT 0,
                content_type TEXT NOT NULL DEFAULT 'text',
                slug TEXT,
                source TEXT,
                source_type TEXT NOT NULL DEFAULT 'user'
            );",
        )
        .unwrap();

        // 2. Create the documents table as it existed in v0.4.x — WITHOUT
        //    hierarchy columns (parent_id, path, depth, sort_order, has_children).
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS documents (
                id TEXT PRIMARY KEY,
                slug TEXT NOT NULL COLLATE NOCASE,
                title TEXT NOT NULL,
                content TEXT NOT NULL,
                namespace TEXT NOT NULL DEFAULT 'default',
                tags TEXT DEFAULT '[]',
                metadata TEXT DEFAULT '{}',
                version INTEGER NOT NULL DEFAULT 1,
                content_type TEXT NOT NULL DEFAULT 'markdown',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                UNIQUE(namespace, slug)
            );",
        )
        .unwrap();

        // 3. Set schema_version to 11 (v0.4.x state).
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_version (
                version INTEGER NOT NULL,
                applied_at TEXT NOT NULL
            );
            INSERT INTO schema_version (version, applied_at) VALUES (11, '2026-06-27T00:00:00Z');",
        )
        .unwrap();

        // Insert one memory so the DB isn't empty.
        conn.execute(
            "INSERT INTO memories (id, content, embedding, created_at, updated_at) VALUES (?1, ?2, X'', ?3, ?4)",
            rusqlite::params!["mem-1", "hello", "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"],
        )
        .unwrap();

        // 4. Verify the hierarchy columns do NOT exist yet.
        let has_parent: bool = conn
            .prepare("SELECT parent_id FROM documents LIMIT 0")
            .is_ok();
        assert!(!has_parent, "parent_id should not exist before migration");

        // 5. Now open the Store — this triggers init_schema → ensure_schema_version → migrate_v11_to_v12.
        let store = Store::from_conn(conn).unwrap();

        // 6. Verify migration succeeded: schema_version should now be 12.
        let version: i32 = store
            .conn
            .query_row(
                "SELECT version FROM schema_version ORDER BY version DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            version, CURRENT_SCHEMA_VERSION,
            "schema_version should reach CURRENT after migration"
        );

        // 7. Verify hierarchy columns now exist (in documents table).
        let cols = ["parent_id", "path", "depth", "sort_order", "has_children"];
        for col in &cols {
            let exists = store.column_exists_in("documents", col);
            assert!(exists, "column {col} should exist after migration");
        }

        // 8. Verify indexes were created.
        let indexes = [
            "idx_documents_path",
            "idx_documents_parent",
            "idx_documents_depth",
            "idx_documents_sort",
        ];
        for idx in &indexes {
            let count: i32 = store
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1",
                    rusqlite::params![idx],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(count, 1, "index {idx} should exist after migration");
        }
    }

    /// v20 (owner decision 2026-09-18): timeline_events rebuilt WITHOUT the
    /// FK CASCADE — hard-deleting a memory must NOT wipe its history — and
    /// memories lacking a `created` event get one backfilled (actor='backfill').
    #[test]
    fn test_migration_v19_to_v20_history_survives_delete_and_backfills_created() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();

        // 1. Base memories table (v19 shape is a superset of the columns used here).
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS memories (
                id TEXT PRIMARY KEY,
                content TEXT NOT NULL,
                embedding BLOB,
                tags TEXT DEFAULT '[]',
                metadata TEXT DEFAULT '{}',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                namespace TEXT NOT NULL DEFAULT 'default',
                access_count INTEGER NOT NULL DEFAULT 0,
                last_accessed TEXT,
                deprecated INTEGER NOT NULL DEFAULT 0,
                valid_from TEXT,
                valid_until TEXT,
                memory_type TEXT NOT NULL DEFAULT 'fact',
                importance REAL NOT NULL DEFAULT 0.5,
                pinned INTEGER NOT NULL DEFAULT 0,
                content_type TEXT NOT NULL DEFAULT 'text',
                slug TEXT,
                source TEXT,
                source_type TEXT NOT NULL DEFAULT 'user'
            );",
        )
        .unwrap();

        // 2. timeline_events at the v9 shape — WITH the FK CASCADE.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS timeline_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
                event_type TEXT NOT NULL,
                event_data TEXT,
                created_at TEXT NOT NULL,
                actor TEXT,
                evidence_json TEXT
            );",
        )
        .unwrap();

        // 3. Stamp v19.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_version (
                version INTEGER NOT NULL,
                applied_at TEXT NOT NULL
            );
            INSERT INTO schema_version (version, applied_at) VALUES (19, '2026-09-17T00:00:00Z');",
        )
        .unwrap();

        // 4. Two memories: one WITH an existing created event, one WITHOUT
        //    (pre-timeline-schema or import path).
        conn.execute(
            "INSERT INTO memories (id, content, embedding, created_at, updated_at)
             VALUES ('mem-with', 'has event', X'', '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO memories (id, content, embedding, created_at, updated_at)
             VALUES ('mem-no', 'no event', X'', '2026-08-02T00:00:00Z', '2026-08-02T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO timeline_events (memory_id, event_type, event_data, created_at, actor)
             VALUES ('mem-with', 'created', NULL, '2026-08-01T00:00:00Z', 'cli')",
            [],
        )
        .unwrap();

        // 5. Migrate.
        let store = Store::from_conn(conn).unwrap();

        let version: i32 = store
            .conn
            .query_row(
                "SELECT version FROM schema_version ORDER BY version DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(version, CURRENT_SCHEMA_VERSION);

        // 6. Backfill: mem-no gets exactly one created event (actor='backfill'),
        //    mem-with is NOT duplicated.
        let count: i32 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM timeline_events WHERE memory_id='mem-with' AND event_type='created'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "existing created event must not be duplicated");
        let (etype, actor): (String, String) = store
            .conn
            .query_row(
                "SELECT event_type, actor FROM timeline_events WHERE memory_id='mem-no'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(etype, "created");
        assert_eq!(actor, "backfill");

        // 7. THE core assertion: delete the memory, its history must survive.
        store
            .conn
            .execute("DELETE FROM memories WHERE id='mem-with'", [])
            .unwrap();
        let survived: i32 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM timeline_events WHERE memory_id='mem-with'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            survived, 1,
            "timeline events must survive memory deletion after v20 (no FK CASCADE)"
        );

        // 8. FK must be gone from the fresh table definition.
        let fk_count: i32 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_foreign_key_list('timeline_events')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(fk_count, 0, "timeline_events must have no FK after v20");
    }

    // --- read-only open (#1667) ---

    #[test]
    fn open_read_only_does_not_touch_an_older_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_version (version INTEGER NOT NULL, applied_at TEXT NOT NULL);
                 INSERT INTO schema_version VALUES (19, '2026-01-01T00:00:00Z');",
            )
            .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let err = Store::open_read_only(path.to_str().unwrap())
            .err()
            .expect("an older schema is refused")
            .to_string();
        assert!(err.contains("run any normal `uteke` command"), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "file changed");
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "stray files: {names:?}");
    }

    #[test]
    fn open_read_only_refuses_a_missing_store_without_creating_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("none.db");
        assert!(Store::open_read_only(path.to_str().unwrap()).is_err());
        assert!(!path.exists());
        assert!(Store::open_read_only(":memory:").is_err());
    }

    #[test]
    fn open_read_only_handle_cannot_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cur.db");
        let path = path.to_str().unwrap();
        drop(Store::open(path).unwrap());
        let ro = Store::open_read_only(path).expect("current schema opens");
        assert!(ro.conn.execute_batch("CREATE TABLE t (x INTEGER)").is_err());
        assert!(
            ro.conn
                .execute("UPDATE memories SET pinned = 1", [])
                .is_err()
        );
        assert!(ro.pin("nope").is_err());
        assert_eq!(ro.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    }
}
