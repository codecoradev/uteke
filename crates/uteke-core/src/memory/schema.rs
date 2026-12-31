//! Schema management — initialization, migrations, versioning.

use crate::Error;
use rusqlite::{OptionalExtension, params};

use super::store::{CURRENT_SCHEMA_VERSION, SCHEMA, SCHEMA_INDEXES};

/// `documents_fts` is an FTS5 *external-content* table (`content='documents'`).
/// For such tables FTS5 must be told the OLD values through the special
/// `'delete'` command; a plain `UPDATE documents_fts SET ...` or
/// `DELETE FROM documents_fts` re-reads the already-modified content row and
/// fails with "database disk image is malformed" (#1349). `memories_fts`
/// already follows this pattern.
const DOCUMENTS_FTS_TRIGGER_INSERT: &str = "CREATE TRIGGER IF NOT EXISTS documents_fts_insert AFTER INSERT ON documents BEGIN INSERT INTO documents_fts(rowid, title, slug, content) VALUES (new.rowid, new.title, new.slug, new.content); END";
const DOCUMENTS_FTS_TRIGGER_UPDATE: &str = "CREATE TRIGGER IF NOT EXISTS documents_fts_update AFTER UPDATE ON documents BEGIN INSERT INTO documents_fts(documents_fts, rowid, title, slug, content) VALUES ('delete', old.rowid, old.title, old.slug, old.content); INSERT INTO documents_fts(rowid, title, slug, content) VALUES (new.rowid, new.title, new.slug, new.content); END";
const DOCUMENTS_FTS_TRIGGER_DELETE: &str = "CREATE TRIGGER IF NOT EXISTS documents_fts_delete AFTER DELETE ON documents BEGIN INSERT INTO documents_fts(documents_fts, rowid, title, slug, content) VALUES ('delete', old.rowid, old.title, old.slug, old.content); END";

impl super::Store {
    /// Run initial schema creation + legacy column migrations.
    pub(super) fn init_schema(&self) -> Result<(), Error> {
        self.conn
            .execute_batch(SCHEMA)
            .map_err(|e| Error::db("database operation", e))?;
        self.conn
            .execute_batch(crate::skill_library::SKILL_SCHEMA)
            .map_err(|e| Error::db("skill library schema", e))?;

        // Migration: add namespace column if missing (existing DBs)
        let has_namespace: bool = self
            .conn
            .prepare("SELECT namespace FROM memories LIMIT 1")
            .is_ok();
        if !has_namespace {
            self.conn
                .execute_batch(
                    "ALTER TABLE memories ADD COLUMN namespace TEXT NOT NULL DEFAULT 'default';",
                )
                .map_err(|e| Error::db("database operation", e))?;
        }

        // Migration: add access tracking columns
        if !self.column_exists("access_count") {
            self.conn
                .execute_batch(
                    "ALTER TABLE memories ADD COLUMN access_count INTEGER NOT NULL DEFAULT 0;",
                )
                .map_err(|e| Error::db("database operation", e))?;
        }
        if !self.column_exists("last_accessed") {
            self.conn
                .execute_batch("ALTER TABLE memories ADD COLUMN last_accessed TEXT;")
                .map_err(|e| Error::db("database operation", e))?;
        }

        // Migration: add temporal/deprecation columns
        if !self.column_exists("deprecated") {
            self.conn
                .execute_batch(
                    "ALTER TABLE memories ADD COLUMN deprecated INTEGER NOT NULL DEFAULT 0;",
                )
                .map_err(|e| Error::db("database operation", e))?;
        }
        if !self.column_exists("valid_from") {
            self.conn
                .execute_batch("ALTER TABLE memories ADD COLUMN valid_from TEXT;")
                .map_err(|e| Error::db("database operation", e))?;
        }
        if !self.column_exists("valid_until") {
            self.conn
                .execute_batch("ALTER TABLE memories ADD COLUMN valid_until TEXT;")
                .map_err(|e| Error::db("database operation", e))?;
        }
        // Migration: add deprecate_reason column (#929)
        if !self.column_exists("deprecate_reason") {
            self.conn
                .execute_batch("ALTER TABLE memories ADD COLUMN deprecate_reason TEXT;")
                .map_err(|e| Error::db("database operation", e))?;
        }
        if !self.column_exists("memory_type") {
            self.conn
                .execute_batch(
                    "ALTER TABLE memories ADD COLUMN memory_type TEXT NOT NULL DEFAULT 'fact';",
                )
                .map_err(|e| Error::db("database operation", e))?;
        }

        // The capture queue (#1466) gained columns while unreleased: a store
        // opened by an intermediate build has the table without them.
        for column in ["batch_id", "namespace"] {
            if !self.column_exists_in("observations", column) {
                self.conn
                    .execute_batch(&format!(
                        "ALTER TABLE observations ADD COLUMN {column} TEXT;"
                    ))
                    .map_err(|e| Error::db("observations column", e))?;
            }
        }

        // Run versioned migrations (adds slug, source, source_type, etc.)
        self.ensure_schema_version()?;

        // Create indexes on migration-added columns AFTER migrations complete.
        // These are safe now — all columns exist regardless of original DB version.
        for stmt in SCHEMA_INDEXES {
            // Best-effort: ignore errors if index already exists or column
            // somehow still missing (shouldn't happen after migrations).
            if let Err(e) = self.conn.execute_batch(stmt) {
                tracing::debug!("Schema index (best-effort): {stmt} → {e}");
            }
        }

        Ok(())
    }

    /// Ensure the schema_version table exists and the database is at the
    /// correct schema version, running migrations if necessary.
    fn ensure_schema_version(&self) -> Result<(), Error> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL, applied_at TEXT NOT NULL);",
            )
            .map_err(|e| Error::db("database operation", e))?;

        let current: Option<i32> = self
            .conn
            .query_row(
                "SELECT version FROM schema_version ORDER BY version DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| Error::db("database operation", e))?;

        match current {
            None => {
                // Fresh database — stamp version 1.
                let now = chrono::Utc::now().to_rfc3339();
                self.conn
                    .execute(
                        "INSERT INTO schema_version (version, applied_at) VALUES (?1, ?2)",
                        params![CURRENT_SCHEMA_VERSION, now],
                    )
                    .map_err(|e| Error::db("database operation", e))?;
            }
            Some(v) if v == CURRENT_SCHEMA_VERSION => {
                // Already at the correct version — nothing to do.
            }
            Some(v) if v < CURRENT_SCHEMA_VERSION => {
                // Run migrations from v to CURRENT_SCHEMA_VERSION.
                self.run_migrations(v)?;
            }
            Some(v) => {
                return Err(Error::db_msg(format!(
                    "database schema version {v} is newer than supported version {CURRENT_SCHEMA_VERSION}; \
                     please upgrade uteke (current binary: uteke-core v{}, schema v{CURRENT_SCHEMA_VERSION})",
                    env!("CARGO_PKG_VERSION")
                )));
            }
        }

        // Post-migration consistency checks: repair partially-migrated databases
        // where a migration stamped the version but failed partway through (#500).
        self.ensure_documents_has_children()?;
        self.ensure_documents_fts()?;

        // Ensure FTS5 virtual table and sync triggers exist (#544).
        //
        // Fresh databases skip all migrations (version is stamped directly at
        // CURRENT_SCHEMA_VERSION), so migrate_v1_to_v2() — which calls init_fts5()
        // — never runs. Existing databases at the correct version also skip
        // migrations. In both cases FTS5 may be missing even though memories
        // exist, causing FTS5 recall to return empty results.
        //
        // init_fts5() is idempotent (CREATE IF NOT EXISTS / TRIGGER IF NOT EXISTS),
        // so it's safe to call on every open.
        if !self.fts5_exists()? {
            tracing::info!("FTS5 virtual table missing — initializing (#544)");
            self.init_fts5()?;
            let count: i64 = self
                .conn
                .query_row("SELECT COUNT(*) FROM memories", [], |row| row.get(0))
                .unwrap_or(0);
            if count > 0 {
                tracing::info!("Rebuilding FTS5 index for {count} existing memories");
                self.rebuild_fts5()?;
            }
        }

        // Repair datetime strings that lack timezone suffix.
        //
        // Older binaries (or manual inserts) may have written ISO 8601 strings
        // without the mandatory RFC3339 timezone offset (e.g.
        // "2026-07-09T19:53:45.493962" instead of
        // "2026-07-09T19:53:45.493962+00:00"). This causes
        // chrono::DateTime::parse_from_rfc3339() to fail with "premature end
        // of input", crashing load_all().
        self.repair_datetime_timezones()?;

        Ok(())
    }

    /// Fix datetime columns that are missing the RFC3339 timezone suffix.
    ///
    /// Affected columns: `created_at`, `updated_at` in `memories` and
    /// `created_at`, `updated_at` in `documents`. The fix appends `+00:00`
    /// (assumes UTC) to any datetime string that doesn't contain a timezone
    /// offset. This is idempotent — already-correct rows are untouched.
    fn repair_datetime_timezones(&self) -> Result<(), Error> {
        let datetime_cols: &[(&str, &str)] = &[
            ("memories", "created_at"),
            ("memories", "updated_at"),
            ("documents", "created_at"),
            ("documents", "updated_at"),
        ];

        let mut total_fixed = 0u64;

        for &(table, column) in datetime_cols {
            // Find rows where the datetime string doesn't contain '+' or 'Z' or
            // a timezone-like offset pattern. Valid RFC3339 always ends with
            // +HH:MM, -HH:MM, Z, or +00:00.
            let sql = format!(
                "SELECT id, {column} FROM {table} \
                 WHERE {column} IS NOT NULL \
                 AND {column} NOT LIKE '%+00:00' \
                 AND {column} NOT LIKE '%+%' \
                 AND {column} NOT LIKE '%Z'"
            );

            let rows: Vec<(String, String)> = {
                let mut stmt = self
                    .conn
                    .prepare(&sql)
                    .map_err(|e| Error::db("repair datetime: query", e))?;
                let iter = stmt
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                    .map_err(|e| Error::db("repair datetime: iterate", e))?
                    .filter_map(|r| r.ok());
                // Drop stmt before the iterator temporary is dropped,
                // avoiding a borrow-checker conflict (#E0597).
                let rows: Vec<(String, String)> = iter.collect();
                drop(stmt);
                rows
            };

            if !rows.is_empty() {
                tracing::info!(
                    table,
                    column,
                    count = rows.len(),
                    "Repairing datetime strings missing timezone suffix"
                );
            }

            for (id, val) in &rows {
                let fixed = format!("{val}+00:00");
                let update_sql = format!("UPDATE {table} SET {column} = ?1 WHERE id = ?2");
                self.conn
                    .execute(&update_sql, params![fixed, id])
                    .map_err(|e| Error::db("repair datetime: update", e))?;
                total_fixed += 1;
            }
        }

        if total_fixed > 0 {
            tracing::info!(total_fixed, "Datetime timezone repair complete");
        }

        Ok(())
    }

    /// Ensure the `has_children` column exists on the `documents` table.
    ///
    /// Schema v12 migration (`migrate_v11_to_v12`) adds this column, but a
    /// partially-migrated DB may have schema_version=12 without the column.
    /// This check runs after every `ensure_schema_version()` call (including on
    /// open) so the column is repaired on next access.
    fn ensure_documents_has_children(&self) -> Result<(), Error> {
        // Only relevant for schema v12+ databases.
        let version = self.schema_version().unwrap_or(0);
        if version < 12 {
            return Ok(());
        }
        if !self.column_exists_in("documents", "has_children") {
            tracing::warn!(
                "documents.has_children column missing on schema v{version} DB — repairing (#500)"
            );
            self.conn
                .execute(
                    "ALTER TABLE documents ADD COLUMN has_children INTEGER NOT NULL DEFAULT 0",
                    [],
                )
                .map_err(|e| Error::db("repair has_children column (#500)", e))?;
        }
        Ok(())
    }

    /// Ensure the `documents_fts` FTS5 virtual table exists and is populated (#549).
    ///
    /// Schema v12 migration creates this table with best-effort (`let _ = execute(...)`)
    /// which means a silent failure leaves the table absent. Existing documents are never
    /// backfilled. This check runs after every `ensure_schema_version()` call so the
    /// table is created and populated on next access.
    fn ensure_documents_fts(&self) -> Result<(), Error> {
        // Only relevant for schema v12+ databases.
        let version = self.schema_version().unwrap_or(0);
        if version < 12 {
            return Ok(());
        }

        // Check if the FTS table already exists.
        let exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='documents_fts')",
                [],
                |row| row.get(0),
            )
            .map_err(|e| Error::db("check documents_fts exists (#549)", e))?;

        // Check if FTS table has the `content` column (#860).
        // Old schema only indexed title+slug; new schema also indexes content body.
        let needs_content_upgrade = if exists {
            let cols: Vec<String> = self
                .conn
                .prepare("SELECT name FROM pragma_table_info('documents_fts')")
                .map_err(|e| Error::db("check documents_fts columns (#860)", e))?
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| Error::db("query documents_fts columns (#860)", e))?
                .filter_map(|r| r.ok())
                .collect();
            !cols.iter().any(|c| c == "content")
        } else {
            false
        };

        if needs_content_upgrade {
            tracing::info!("Upgrading documents_fts to include content column (#860)");
            // Drop old triggers, FTS table, then recreate with content column.
            self.conn
                .execute_batch(
                    "DROP TRIGGER IF EXISTS documents_fts_insert;
                     DROP TRIGGER IF EXISTS documents_fts_update;
                     DROP TRIGGER IF EXISTS documents_fts_delete;
                     DROP TABLE IF EXISTS documents_fts;",
                )
                .map_err(|e| Error::db("drop old documents_fts (#860)", e))?;
            // Force recreation below.
            return self.ensure_documents_fts_create();
        }

        if !exists {
            return self.ensure_documents_fts_create();
        }

        self.heal_documents_fts_triggers()
    }

    /// Replace the pre-#1349 `documents_fts_update` / `documents_fts_delete`
    /// triggers (plain UPDATE / DELETE on an external-content FTS5 table) with
    /// the `'delete'`-command form, then rebuild the index from `documents`
    /// so entries left stale by the old delete trigger disappear. Idempotent:
    /// does nothing once the triggers are correct.
    pub(crate) fn heal_documents_fts_triggers(&self) -> Result<(), Error> {
        let trigger_sql = |name: &str| -> Result<Option<String>, Error> {
            self.conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type='trigger' AND name=?1",
                    [name],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| Error::db("read documents_fts trigger (#1349)", e))
        };
        let outdated =
            |sql: &Option<String>| sql.as_deref().is_some_and(|t| !t.contains("'delete'"));
        if !outdated(&trigger_sql("documents_fts_update")?)
            && !outdated(&trigger_sql("documents_fts_delete")?)
        {
            return Ok(());
        }
        tracing::info!("Repairing documents_fts triggers (#1349)");
        let batch = format!(
            "DROP TRIGGER IF EXISTS documents_fts_update; \
             DROP TRIGGER IF EXISTS documents_fts_delete; \
             {DOCUMENTS_FTS_TRIGGER_UPDATE}; \
             {DOCUMENTS_FTS_TRIGGER_DELETE}; \
             INSERT INTO documents_fts(documents_fts) VALUES ('rebuild');"
        );
        self.conn
            .execute_batch(&batch)
            .map_err(|e| Error::db("repair documents_fts triggers (#1349)", e))
    }

    fn ensure_documents_fts_create(&self) -> Result<(), Error> {
        // Create FTS5 table with title, slug, AND content columns (#860).
        self.conn
            .execute_batch(
                "CREATE VIRTUAL TABLE IF NOT EXISTS documents_fts USING fts5(title, slug, content, content='documents', content_rowid='rowid')",
            )
            .map_err(|e| Error::db("create documents_fts (#860)", e))?;

        // Create sync triggers — include content body.
        self.conn
            .execute_batch(
                &format!("{DOCUMENTS_FTS_TRIGGER_INSERT}; {DOCUMENTS_FTS_TRIGGER_UPDATE}; {DOCUMENTS_FTS_TRIGGER_DELETE};"),
            )
            .map_err(|e| Error::db("create documents_fts triggers (#860)", e))?;

        // Backfill existing documents into FTS index.
        self.conn
            .execute_batch(
                "INSERT INTO documents_fts(rowid, title, slug, content) SELECT rowid, title, slug, content FROM documents",
            )
            .map_err(|e| Error::db("backfill documents_fts (#860)", e))?;

        tracing::info!("documents_fts table created and backfilled from existing documents (#860)");
        Ok(())
    }

    /// Ensure all expected columns exist for the current schema version.
    ///
    /// Called by `uteke repair` to fix partially-migrated databases.
    pub fn ensure_schema_consistency(&self) -> Result<(), Error> {
        self.ensure_documents_has_children()?;
        Ok(())
    }

    /// Run incremental migrations from `from_version` (exclusive) up to
    /// `CURRENT_SCHEMA_VERSION` (inclusive).
    ///
    /// Each migration step + version stamp is wrapped in a transaction for atomicity.
    fn run_migrations(&self, from_version: i32) -> Result<(), Error> {
        let mut version = from_version;
        loop {
            version += 1;
            if version > CURRENT_SCHEMA_VERSION {
                break;
            }
            tracing::warn!("applying schema migration v{version}");

            let tx = self
                .conn
                .unchecked_transaction()
                .map_err(|e| Error::db("begin migration transaction", e))?;

            match version {
                // v2: FTS5 full-text search virtual table + sync triggers
                2 => self.migrate_v1_to_v2()?,
                // v3: Room-based collaborative memory tables
                3 => self.migrate_v2_to_v3()?,
                // v4: Importance scoring + pinned memories
                4 => self.migrate_v3_to_v4()?,
                // v5: Tag junction table for O(log n) lookups
                5 => self.migrate_v4_to_v5()?,
                // v6: Content type column (text vs json)
                6 => self.migrate_v5_to_v6()?,
                // v7: Knowledge graph tables (graph_nodes, graph_edges)
                7 => self.migrate_v6_to_v7()?,
                // v8: memory_edges table + slug column (auto-wired graph, #346)
                8 => self.migrate_v7_to_v8()?,
                // v9: timeline_events table (per-memory audit log, #347)
                9 => self.migrate_v8_to_v9()?,
                // v10: source + source_type columns (citation/provenance, #348)
                10 => self.migrate_v9_to_v10()?,
                // v11: Document engine tables (#406)
                11 => self.migrate_v10_to_v11()?,
                // v12: Hierarchical documents (#438)
                12 => self.migrate_v11_to_v12()?,
                // v13: Global documents — remove namespace isolation (#614)
                13 => self.migrate_v12_to_v13()?,
                // v14: Add memory_type to FTS5 index (#662)
                14 => self.migrate_v13_to_v14()?,
                // v15: room_documents junction table (#689)
                15 => self.migrate_v14_to_v15()?,
                // v16: author_type column (human|agent) (#1083)
                16 => self.migrate_v15_to_v16()?,
                // v17: deprecated_at column — time-travel deprecation predicate (#1086)
                17 => self.migrate_v16_to_v17()?,
                // v18: provenance chain — source_hash, actor, evidence_json (#1172)
                18 => self.migrate_v17_to_v18()?,
                // v19: room description column — room rename/update support (#1202)
                19 => self.migrate_v18_to_v19()?,
                // v20: timeline audit-grade — drop FK CASCADE (history survives
                // memory deletion, owner decision 2026-09-18) + backfill Created
                20 => self.migrate_v19_to_v20()?,
                // v21: recall_count column — recall/search hits are counted apart
                // from explicit gets (#1337)
                21 => self.migrate_v20_to_v21()?,
                // v22: memories.author — who wrote it, with or without a room
                // (#1427 phase 2)
                22 => self.migrate_v21_to_v22()?,
                // v23: rejected_values — tombstones of values forgotten as
                // wrong (#1597)
                23 => self.migrate_v22_to_v23()?,
                // v24: observations — the raw capture queue (#1466)
                24 => self.migrate_v23_to_v24()?,
                // v25: index on memories.source — the session view looks
                // memories up by source (#1670)
                25 => self.migrate_v24_to_v25()?,
                // v26: room_aliases — a rename keeps the old room id working
                // (#1714)
                26 => self.migrate_v25_to_v26()?,
                // v27: the personal skill library tables (#1731)
                27 => self.migrate_v26_to_v27()?,
                // v28: partial index for `list_pinned` (#1804)
                28 => self.migrate_v27_to_v28()?,
                // v29: memory_document_edges, a provenance edge from a memory
                // to the document it came from (#1846)
                29 => self.migrate_v28_to_v29()?,
                // v30: embedding_meta — records which embedder produced the
                // persisted vectors (#1842)
                30 => self.migrate_v29_to_v30()?,
                // v31: forgotten_values, marks of forgotten texts (#1911)
                31 => self.migrate_v30_to_v31()?,
                _ => {
                    // No-op for future versions.
                }
            }

            let now = chrono::Utc::now().to_rfc3339();
            tx.execute(
                "INSERT INTO schema_version (version, applied_at) VALUES (?1, ?2)",
                params![version, now],
            )
            .map_err(|e| Error::db("database operation", e))?;

            tx.commit()
                .map_err(|e| Error::db("commit migration transaction", e))?;
        }
        Ok(())
    }

    /// Return the current schema version recorded in the database.
    ///
    /// Returns an error if no version is recorded (shouldn't happen after init_schema).
    pub fn schema_version(&self) -> Result<i32, Error> {
        let version: Option<i32> = self
            .conn
            .query_row(
                "SELECT version FROM schema_version ORDER BY version DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| Error::db("database operation", e))?;
        version.ok_or_else(|| Error::db_msg("no schema version recorded"))
    }

    /// Migration v1 → v2: Add FTS5 virtual table for hybrid search.
    fn migrate_v1_to_v2(&self) -> Result<(), Error> {
        self.init_fts5()?;

        // Rebuild FTS5 index from existing memories
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM memories", [], |row| row.get(0))
            .map_err(|e| Error::db("count memories for FTS5 migration", e))?;

        if count > 0 {
            tracing::info!("Rebuilding FTS5 index for {count} existing memories...");
            self.rebuild_fts5()?;
            tracing::info!("FTS5 index rebuilt successfully.");
        }

        Ok(())
    }

    /// Migration v2 → v3: Add rooms and room_memories tables.
    fn migrate_v2_to_v3(&self) -> Result<(), Error> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS rooms (\n\
                    id TEXT PRIMARY KEY,\n\
                    title TEXT,\n\
                    namespace TEXT NOT NULL,\n\
                    created_at TEXT NOT NULL,\n\
                    updated_at TEXT NOT NULL\n\
                );\n\
                CREATE INDEX IF NOT EXISTS idx_rooms_namespace ON rooms(namespace);\n\
                \n\
                CREATE TABLE IF NOT EXISTS room_memories (\n\
                    room_id TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,\n\
                    memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,\n\
                    author TEXT NOT NULL,\n\
                    role TEXT NOT NULL DEFAULT 'participant',\n\
                    joined_at TEXT NOT NULL,\n\
                    PRIMARY KEY (room_id, memory_id)\n\
                );\n\
                CREATE INDEX IF NOT EXISTS idx_room_memories_room ON room_memories(room_id);\n\
                CREATE INDEX IF NOT EXISTS idx_room_memories_author ON room_memories(author);",
            )
            .map_err(|e| Error::db("create rooms tables", e))?;
        Ok(())
    }

    /// Migration v3 → v4: Add importance scoring and pinned columns.
    fn migrate_v3_to_v4(&self) -> Result<(), Error> {
        if !self.column_exists("importance") {
            self.conn
                .execute_batch(
                    "ALTER TABLE memories ADD COLUMN importance REAL NOT NULL DEFAULT 0.5;",
                )
                .map_err(|e| Error::db("add importance column", e))?;
        }
        if !self.column_exists("pinned") {
            self.conn
                .execute_batch("ALTER TABLE memories ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;")
                .map_err(|e| Error::db("add pinned column", e))?;
        }
        Ok(())
    }

    /// Migration v4 → v5: Add memory_tags junction table for O(log n) tag lookups.
    ///
    /// Creates `memory_tags` table, populates from existing JSON `tags` column.
    /// The JSON column is kept for backward compat — dual-write to both.
    fn migrate_v4_to_v5(&self) -> Result<(), Error> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS memory_tags (\n\
                    memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,\n\
                    tag TEXT NOT NULL COLLATE NOCASE,\n\
                    PRIMARY KEY (memory_id, tag)\n\
                );\n\
                CREATE INDEX IF NOT EXISTS idx_memory_tags_tag ON memory_tags(tag);",
            )
            .map_err(|e| Error::db("create memory_tags table", e))?;

        // Populate from existing JSON tags column
        let mut stmt = self
            .conn
            .prepare("SELECT id, tags FROM memories")
            .map_err(|e| Error::db("select memories for tag migration", e))?;
        let rows: Vec<(String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| Error::db("tag migration query", e))?
            .filter_map(|r| r.ok())
            .collect();

        let mut insert_stmt = self
            .conn
            .prepare("INSERT OR IGNORE INTO memory_tags (memory_id, tag) VALUES (?1, ?2)")
            .map_err(|e| Error::db("prepare tag insert", e))?;

        for (id, tags_str) in &rows {
            let tags: Vec<String> = serde_json::from_str(tags_str).unwrap_or_default();
            for tag in &tags {
                insert_stmt
                    .execute(rusqlite::params![id, tag])
                    .map_err(|e| Error::db("insert tag row", e))?;
            }
        }

        tracing::info!("Tag junction table populated for {} memories", rows.len());
        Ok(())
    }

    /// Migration v5 → v6: Add content_type column for structured memory support.
    ///
    /// Stores whether memory content is "text" (default) or "json".
    /// Existing memories default to "text".
    fn migrate_v5_to_v6(&self) -> Result<(), Error> {
        if !self.column_exists("content_type") {
            self.conn
                .execute_batch(
                    "ALTER TABLE memories ADD COLUMN content_type TEXT NOT NULL DEFAULT 'text';",
                )
                .map_err(|e| Error::db("add content_type column", e))?;
        }
        Ok(())
    }

    pub(super) fn column_exists(&self, column: &str) -> bool {
        self.conn
            .prepare("SELECT * FROM memories LIMIT 0")
            .map(|stmt| stmt.column_names().any(|n| n == column))
            .unwrap_or(false)
    }

    /// Check if a column exists in a specific table.
    ///
    /// `table` must be a known internal table name (never user input).
    /// We validate against an allowlist to prevent SQL injection even
    /// though all current callers use hardcoded literals.
    pub(super) fn column_exists_in(&self, table: &str, column: &str) -> bool {
        const ALLOWED_TABLES: &[&str] = &[
            "memories",
            "memory_tags",
            "memory_metadata",
            "memory_embeddings",
            "memory_importance",
            "documents",
            "rooms",
            "room_members",
            "room_documents",
            "graph_nodes",
            "graph_edges",
            "memory_feedback",
            "memory_doc_refs",
            "doc_mem_refs",
            "timeline_events",
            "observations",
        ];
        if !ALLOWED_TABLES.contains(&table) {
            return false;
        }
        self.conn
            .prepare(&format!("SELECT * FROM {table} LIMIT 0"))
            .map(|stmt| stmt.column_names().any(|n| n == column))
            .unwrap_or(false)
    }

    /// v7: Knowledge graph tables (graph_nodes, graph_edges)
    fn migrate_v6_to_v7(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v6 to v7: knowledge graph tables");
        self.conn
            .execute_batch(
                r#"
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
                "#,
            )
            .map_err(|e| Error::db("schema migration v6 to v7", e))?;
        Ok(())
    }

    /// v8: memory_edges table + slug column (auto-wiring graph, #346).
    ///
    /// - Adds `slug TEXT` column to memories (nullable, for opt-in [[slug]] linking).
    /// - Creates `memory_edges` table for typed edges between memories.
    /// - Migrates any existing `metadata.relationships` JSON entries into
    ///   `memory_edges` rows so legacy data is searchable via the new table.
    fn migrate_v7_to_v8(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v7 to v8: memory_edges + slug column");

        // Add slug column if missing.
        if !self.column_exists("slug") {
            self.conn
                .execute_batch("ALTER TABLE memories ADD COLUMN slug TEXT;")
                .map_err(|e| Error::db("add slug column", e))?;
        }

        // Create memory_edges table + indices. CREATE IF NOT EXISTS is safe.
        self.conn
            .execute_batch(
                r#"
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
                "#,
            )
            .map_err(|e| Error::db("schema migration v7 to v8", e))?;

        // Slug index — hard failure since slug column was just added above.
        // If this somehow fails, the migration must not proceed (slug lookups
        // would break without the index on a non-trivial dataset).
        self.conn
            .execute_batch(
                "CREATE INDEX IF NOT EXISTS idx_memories_slug ON memories(slug) WHERE slug IS NOT NULL;",
            )
            .map_err(|e| Error::db("schema migration v7 to v8 (slug index)", e))?;

        // Backfill edges from legacy metadata.relationships JSON.
        // Shape: { "relationships": [{ "type": "supersedes", "target": "<uuid>" }, ...] }
        let mut stmt = self
            .conn
            .prepare("SELECT id, metadata FROM memories")
            .map_err(|e| Error::db("select memories for edge backfill", e))?;
        let rows: Vec<(String, Option<String>)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| Error::db("edge backfill query", e))?
            .filter_map(|r| r.ok())
            .collect();

        let mut insert_stmt = self
            .conn
            .prepare(
                "INSERT OR IGNORE INTO memory_edges (source_id, target_id, edge_type, created_at) \
                 SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM memories WHERE id = ?2)",
            )
            .map_err(|e| Error::db("prepare edge insert", e))?;

        let now = chrono::Utc::now().to_rfc3339();
        let mut migrated = 0usize;
        for (source_id, metadata_str) in &rows {
            let Some(meta_str) = metadata_str.as_deref() else {
                continue;
            };
            let Ok(meta_value) = serde_json::from_str::<serde_json::Value>(meta_str) else {
                continue;
            };
            let Some(rels) = meta_value.get("relationships").and_then(|v| v.as_array()) else {
                continue;
            };
            for rel in rels {
                let Some(rel_type) = rel.get("type").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Some(target) = rel.get("target").and_then(|v| v.as_str()) else {
                    continue;
                };
                let rows_changed = insert_stmt
                    .execute(rusqlite::params![source_id, target, rel_type, now])
                    .map_err(|e| Error::db("insert edge row", e))?;
                migrated += rows_changed;
            }
        }

        if migrated > 0 {
            tracing::info!("Backfilled {migrated} edges from legacy metadata.relationships");
        }
        Ok(())
    }

    /// v9: timeline_events table (#347).
    ///
    /// Append-only audit trail per memory (created, updated, recalled,
    /// consolidated, tagged, forgot). Table is created in the SCHEMA constant
    /// for fresh stores; this migration is for upgrading existing v8 stores.
    /// No data backfill — timeline tracking starts from this version forward.
    fn migrate_v8_to_v9(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v8 to v9: timeline_events table");
        self.conn
            .execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS timeline_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
                    event_type TEXT NOT NULL,
                    event_data TEXT,
                    created_at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_timeline_memory ON timeline_events(memory_id);
                CREATE INDEX IF NOT EXISTS idx_timeline_type ON timeline_events(event_type);
                CREATE INDEX IF NOT EXISTS idx_timeline_created ON timeline_events(created_at);
                "#,
            )
            .map_err(|e| Error::db("schema migration v8 to v9", e))?;
        Ok(())
    }

    /// v10: source + source_type columns (citation/provenance, #348).
    ///
    /// Adds provenance tracking to every memory. Existing rows get
    /// `source_type = 'unknown'` (legacy data without source info).
    fn migrate_v9_to_v10(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v9 to v10: source columns");
        // Guard with column_exists to handle partially-migrated databases
        // (e.g. fresh v0.3.0 DBs that already have these columns via SCHEMA).
        if !self.column_exists("source") {
            self.conn
                .execute_batch("ALTER TABLE memories ADD COLUMN source TEXT;")
                .map_err(|e| Error::db("schema migration v9 to v10", e))?;
        }
        if !self.column_exists("source_type") {
            // NOTE: DEFAULT 'unknown' for migrated rows — these are legacy
            // memories without source info. Fresh rows (via SCHEMA) use
            // DEFAULT 'user' since the code always sets source_type explicitly.
            self.conn
                .execute_batch(
                    "ALTER TABLE memories ADD COLUMN source_type TEXT NOT NULL DEFAULT 'unknown';",
                )
                .map_err(|e| Error::db("schema migration v9 to v10", e))?;
        }
        Ok(())
    }

    /// v11: Document engine tables (#406).
    ///
    /// Creates `documents` and `document_chunks` tables for wiki/knowledge
    /// base support. Full markdown content → documents table, chunked
    /// summaries → document_chunks with embeddings.
    fn migrate_v10_to_v11(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v10 to v11: document engine tables");
        self.conn
            .execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS documents (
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
                CREATE INDEX IF NOT EXISTS idx_documents_namespace ON documents(namespace);
                CREATE INDEX IF NOT EXISTS idx_documents_slug ON documents(slug);
                CREATE INDEX IF NOT EXISTS idx_documents_updated ON documents(updated_at);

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
                "#,
            )
            .map_err(|e| Error::db("schema migration v10 to v11", e))?;
        Ok(())
    }

    /// v12: Hierarchical documents (#438).
    ///
    /// Adds parent_id, path (materialized), depth, sort_order, has_children
    /// columns to the documents table for tree support with depth 10.
    fn migrate_v11_to_v12(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v11 to v12: hierarchical documents");

        // Add hierarchy columns with column_exists guards for idempotency.
        if !self.column_exists_in("documents", "parent_id") {
            self.conn
                .execute("ALTER TABLE documents ADD COLUMN parent_id TEXT REFERENCES documents(id) ON DELETE CASCADE", [])
                .map_err(|e| Error::db("migration v12: add parent_id", e))?;
        }
        if !self.column_exists_in("documents", "path") {
            self.conn
                .execute(
                    "ALTER TABLE documents ADD COLUMN path TEXT NOT NULL DEFAULT ''",
                    [],
                )
                .map_err(|e| Error::db("migration v12: add path", e))?;
        }
        if !self.column_exists_in("documents", "depth") {
            self.conn
                .execute(
                    "ALTER TABLE documents ADD COLUMN depth INTEGER NOT NULL DEFAULT 0",
                    [],
                )
                .map_err(|e| Error::db("migration v12: add depth", e))?;
        }
        if !self.column_exists_in("documents", "sort_order") {
            self.conn
                .execute(
                    "ALTER TABLE documents ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0",
                    [],
                )
                .map_err(|e| Error::db("migration v12: add sort_order", e))?;
        }
        if !self.column_exists_in("documents", "has_children") {
            self.conn
                .execute(
                    "ALTER TABLE documents ADD COLUMN has_children INTEGER NOT NULL DEFAULT 0",
                    [],
                )
                .map_err(|e| Error::db("migration v12: add has_children", e))?;
        }

        // Create indexes (best-effort — tolerate "already exists").
        let indexes = [
            "CREATE INDEX IF NOT EXISTS idx_documents_path ON documents(path)",
            "CREATE INDEX IF NOT EXISTS idx_documents_parent ON documents(parent_id)",
            "CREATE INDEX IF NOT EXISTS idx_documents_depth ON documents(depth)",
            "CREATE INDEX IF NOT EXISTS idx_documents_sort ON documents(parent_id, sort_order)",
        ];
        for idx in &indexes {
            let _ = self.conn.execute(idx, []);
        }

        // FTS5 virtual table for documents (title + slug + content search).
        // Best-effort: skip if FTS5 is not available (e.g., custom SQLite builds).
        let fts = [
            "CREATE VIRTUAL TABLE IF NOT EXISTS documents_fts USING fts5(title, slug, content, content='documents', content_rowid='rowid')",
            // Triggers to keep FTS in sync with documents table (#1349: 'delete' form).
            DOCUMENTS_FTS_TRIGGER_INSERT,
            DOCUMENTS_FTS_TRIGGER_UPDATE,
            DOCUMENTS_FTS_TRIGGER_DELETE,
        ];
        for sql in &fts {
            let _ = self.conn.execute(sql, []);
        }

        Ok(())
    }

    /// v13: Global documents — remove namespace isolation (#614).
    ///
    /// - Drop old UNIQUE(namespace, slug) index and create UNIQUE(slug) index
    /// - Add `author TEXT DEFAULT NULL` column
    /// - Migrate duplicate slugs across namespaces: rename to `slug-nsname`
    fn migrate_v12_to_v13(&self) -> Result<(), Error> {
        tracing::info!(
            "Applying schema migration v12 to v13: global documents (remove namespace isolation)"
        );

        // Add author column if missing.
        if !self.column_exists_in("documents", "author") {
            self.conn
                .execute(
                    "ALTER TABLE documents ADD COLUMN author TEXT DEFAULT NULL",
                    [],
                )
                .map_err(|e| Error::db("migration v13: add author column", e))?;
        }

        // Migrate duplicate slugs: find slugs that exist in multiple namespaces.
        // Rename conflicting ones to `slug-<namespace>`.
        let dup_slugs: Vec<(String, String)> = {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT slug, namespace FROM documents \
                     WHERE slug IN (SELECT slug FROM documents GROUP BY slug HAVING COUNT(DISTINCT namespace) > 1) \
                     ORDER BY slug, namespace",
                )
                .map_err(|e| Error::db("migration v13: find duplicate slugs", e))?;
            let rows: Vec<(String, String)> = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(|e| Error::db("migration v13: query duplicate slugs", e))?
                .filter_map(|r| r.ok())
                .collect();
            rows
        };

        if !dup_slugs.is_empty() {
            tracing::info!(
                "Migration v13: renaming {} duplicate slug entries across namespaces",
                dup_slugs.len()
            );
        }

        // Keep the first occurrence of each slug (from 'default' namespace if present),
        // rename the rest. We track which slugs we've already "kept".
        let mut kept: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (slug, ns) in &dup_slugs {
            if kept.contains(slug) {
                let new_slug = format!("{}-{}", slug, ns);
                tracing::info!(
                    "Migration v13: renaming slug '{}' in namespace '{}' to '{}'",
                    slug,
                    ns,
                    new_slug
                );
                self.conn
                    .execute(
                        "UPDATE documents SET slug = ?1 WHERE slug = ?2 AND namespace = ?3",
                        params![new_slug, slug, ns],
                    )
                    .map_err(|e| Error::db("migration v13: rename duplicate slug", e))?;
            } else {
                kept.insert(slug.clone());
            }
        }

        // Drop old unique index on (namespace, slug) if it exists.
        // SQLite auto-creates an index for UNIQUE constraints; the name may vary.
        // We try common names and ignore errors (index may not exist).
        for idx_name in &["sqlite_autoindex_documents_1", "idx_documents_ns_slug"] {
            let _ = self
                .conn
                .execute(&format!("DROP INDEX IF EXISTS {}", idx_name), []);
        }

        // Drop the per-namespace index if it exists.
        let _ = self
            .conn
            .execute("DROP INDEX IF EXISTS idx_documents_namespace", []);

        // Create new unique index on slug only.
        // We need to handle the case where duplicates might still exist (race safety).
        self.conn
            .execute(
                "CREATE UNIQUE INDEX IF NOT EXISTS idx_documents_slug_unique ON documents(slug)",
                [],
            )
            .map_err(|e| Error::db("migration v13: create unique slug index", e))?;

        tracing::info!("Migration v12 to v13 complete: documents are now global");
        Ok(())
    }

    /// v14: Add memory_type column to FTS5 index (#662).
    ///
    /// FTS5 virtual tables cannot be ALTERed, so we must:
    /// 1. Drop existing triggers (they reference old column set)
    /// 2. Drop existing FTS5 table
    /// 3. Recreate with memory_type column
    /// 4. Rebuild index from existing memories
    fn migrate_v13_to_v14(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v13 to v14: add memory_type to FTS5 index");

        // Drop old triggers first (they reference the old column set).
        for trigger_name in &["memories_fts_ai", "memories_fts_ad", "memories_fts_au"] {
            let _ = self
                .conn
                .execute(&format!("DROP TRIGGER IF EXISTS {}", trigger_name), []);
        }

        // Drop old FTS5 table.
        let _ = self.conn.execute("DROP TABLE IF EXISTS memories_fts", []);

        // Recreate FTS5 with memory_type column.
        self.init_fts5()?;

        // Rebuild FTS5 index from existing memories.
        self.rebuild_fts5()?;

        tracing::info!("Migration v13 to v14 complete: memory_type now in FTS5 index");
        Ok(())
    }

    /// v15: Add room_documents junction table for room→document associations (#689).
    fn migrate_v14_to_v15(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v14 to v15: room_documents junction table");

        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS room_documents (
                     room_id  TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
                     doc_slug TEXT NOT NULL,
                     added_at TEXT NOT NULL,
                     PRIMARY KEY (room_id, doc_slug)
                 )",
            )
            .map_err(|e| Error::db("create room_documents table", e))?;

        tracing::info!("Migration v14 to v15 complete: room_documents table created");
        Ok(())
    }

    /// v21: add `recall_count` (#1337). Recall/search hits are counted here
    /// instead of in `access_count`, which now only counts explicit `get`s.
    /// Existing rows start at 0: their historical `access_count` is left as it
    /// is (it cannot be split retroactively).
    fn migrate_v20_to_v21(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v20 to v21: recall_count column");
        if !self.column_exists("recall_count") {
            self.conn
                .execute_batch(
                    "ALTER TABLE memories ADD COLUMN recall_count INTEGER NOT NULL DEFAULT 0;",
                )
                .map_err(|e| Error::db("schema migration v20 to v21", e))?;
        }
        tracing::info!("Migration v20 to v21 complete: recall_count column added");
        Ok(())
    }

    /// v22: add `author` (#1427 phase 2), the agent or user that wrote a memory,
    /// usable without a room. Nullable and additive. A memory that belongs to
    /// exactly one room takes the author recorded on that room link; the rest
    /// stay NULL (unknown), never guessed.
    fn migrate_v21_to_v22(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v21 to v22: author column");
        if !self.column_exists("author") {
            self.conn
                .execute_batch("ALTER TABLE memories ADD COLUMN author TEXT;")
                .map_err(|e| Error::db("schema migration v21 to v22", e))?;
        }
        let backfilled = self
            .conn
            .execute(
                "UPDATE memories SET author = ( \
                     SELECT rm.author FROM room_memories rm WHERE rm.memory_id = memories.id \
                 ) \
                 WHERE author IS NULL \
                   AND (SELECT COUNT(*) FROM room_memories rm WHERE rm.memory_id = memories.id) = 1",
                [],
            )
            .map_err(|e| Error::db("backfill memories.author", e))?;
        tracing::info!(
            "Migration v21 to v22 complete: author column added, {backfilled} backfilled"
        );
        Ok(())
    }

    /// v23: the `rejected_values` table (#1597). `SCHEMA` already creates it
    /// on every open (IF NOT EXISTS); the step records the version.
    fn migrate_v22_to_v23(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v22 to v23: rejected_values table");
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS rejected_values (
                    hash       TEXT PRIMARY KEY,
                    memory_id  TEXT,
                    reason     TEXT NOT NULL,
                    preview    TEXT NOT NULL,
                    created_at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_rejected_values_memory ON rejected_values(memory_id);",
            )
            .map_err(|e| Error::db("schema migration v22 to v23", e))?;
        Ok(())
    }

    /// v24: the `observations` capture queue (#1466). `SCHEMA` already creates
    /// it on every open (IF NOT EXISTS); the step records the version.
    fn migrate_v23_to_v24(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v23 to v24: observations table");
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS observations (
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
CREATE INDEX IF NOT EXISTS idx_observations_batch ON observations(batch_id);",
            )
            .map_err(|e| Error::db("schema migration v23 to v24", e))?;
        Ok(())
    }

    /// v25: `idx_memories_source` (#1670). The session view matches `source` by
    /// equality and range; without an index every viewer request scans the table.
    /// Forward-only: an older binary ignores the extra index.
    fn migrate_v24_to_v25(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v24 to v25: idx_memories_source");
        self.conn
            .execute_batch("CREATE INDEX IF NOT EXISTS idx_memories_source ON memories(source);")
            .map_err(|e| Error::db("schema migration v24 to v25", e))?;
        Ok(())
    }

    /// v26: the `room_aliases` table (#1714). `SCHEMA` already creates it on
    /// every open (IF NOT EXISTS); the step creates it for a store opened by
    /// the migration path and records the version. Forward-only: an older
    /// binary ignores the extra table.
    fn migrate_v25_to_v26(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v25 to v26: room_aliases table");
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS room_aliases (
    alias_id   TEXT PRIMARY KEY,
    room_id    TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_room_aliases_room ON room_aliases(room_id);",
            )
            .map_err(|e| Error::db("schema migration v25 to v26", e))?;
        Ok(())
    }

    /// v27: the personal skill library tables (#1731). `init_schema` already
    /// creates them on every open; the statements are idempotent.
    fn migrate_v26_to_v27(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v26 to v27: skill library tables");
        self.conn
            .execute_batch(crate::skill_library::SKILL_SCHEMA)
            .map_err(|e| Error::db("schema migration v26 to v27", e))?;
        Ok(())
    }

    /// v28: partial index serving `list_pinned` (#1804). `init_schema`
    /// also creates it from SCHEMA_INDEXES on every open; the statement is
    /// idempotent.
    fn migrate_v27_to_v28(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v27 to v28: pinned memories index");
        self.conn
            .execute_batch(
                "CREATE INDEX IF NOT EXISTS idx_memories_pinned ON memories(namespace, created_at) WHERE pinned = 1 AND deprecated = 0;",
            )
            .map_err(|e| Error::db("schema migration v27 to v28", e))?;
        Ok(())
    }

    /// v29: the `memory_document_edges` table (#1846), a provenance edge from
    /// a memory to the document it came from. `SCHEMA` creates it on every
    /// open, so on the normal upgrade path this step only stamps the
    /// version; the statements stay here for a store that lost the table.
    fn migrate_v28_to_v29(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v28 to v29: memory_document_edges table");
        self.conn
            .execute_batch(
                r#"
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
                "#,
            )
            .map_err(|e| Error::db("schema migration v28 to v29", e))?;
        Ok(())
    }

    /// v30: `embedding_meta` key/value table (#1842).
    ///
    /// Records which embedder produced the persisted vectors (identity
    /// `<name>:<dims>`, the same string the embedding cache keys on). A model
    /// swap that keeps the same dimensions cannot be caught by the dimension
    /// guard, so doctor compares this identity against the current embedder
    /// and points at `uteke repair --reembed --force` on a mismatch.
    fn migrate_v29_to_v30(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v29 to v30: embedding_meta table");
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS embedding_meta (\
                    key TEXT PRIMARY KEY, \
                    value TEXT NOT NULL, \
                    updated_at TEXT NOT NULL\
                );",
            )
            .map_err(|e| Error::db("schema migration v29 to v30", e))?;
        Ok(())
    }

    /// v31: the `forgotten_values` table (#1911). `SCHEMA` already creates it
    /// on every open (IF NOT EXISTS); the step records the version.
    fn migrate_v30_to_v31(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v30 to v31: forgotten_values table");
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS forgotten_values (
    hash         TEXT NOT NULL,
    namespace    TEXT NOT NULL,
    forgotten_at TEXT NOT NULL,
    PRIMARY KEY (hash, namespace)
);",
            )
            .map_err(|e| Error::db("schema migration v30 to v31", e))?;
        Ok(())
    }

    /// v16: Add author_type column (human|agent) to memories (#1083).
    ///
    /// Distinguishes memories authored by a human (direct user capture) from
    /// memories authored by an agent (inference, consolidation, import).
    /// Default 'agent' matches the dominant pre-v16 write path. Validation of
    /// the human|agent domain happens at the application layer (SQLite CHECK
    /// on ALTER TABLE ADD COLUMN is unsupported for existing rows).
    ///
    /// Index lives here (not in SCHEMA_INDEXES) per the #492 convention:
    /// indexes on migration-added columns belong in the migration itself so
    /// fresh and upgraded DBs converge identically.
    fn migrate_v15_to_v16(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v15 to v16: author_type column");

        if !self.column_exists("author_type") {
            self.conn
                .execute_batch(
                    "ALTER TABLE memories ADD COLUMN author_type TEXT NOT NULL DEFAULT 'agent';",
                )
                .map_err(|e| Error::db("schema migration v15 to v16", e))?;
        }
        self.conn
            .execute_batch(
                "CREATE INDEX IF NOT EXISTS idx_memories_author_type ON memories(author_type);",
            )
            .map_err(|e| Error::db("create idx_memories_author_type", e))?;

        tracing::info!("Migration v15 to v16 complete: author_type column added");
        Ok(())
    }

    /// Schema v17 (#1086): add `deprecated_at` so time-travel recall can
    /// distinguish "deprecated before the point-in-time" from "deprecated
    /// after it".
    ///
    /// - Adds the column (no default; NULL = unknown).
    /// - Backfills legacy deprecated rows with `updated_at` as the best
    ///   available estimate of when the deprecation happened.
    /// - Active rows keep NULL.
    fn migrate_v16_to_v17(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v16 to v17: deprecated_at column (#1086)");

        if !self.column_exists("deprecated_at") {
            self.conn
                .execute_batch("ALTER TABLE memories ADD COLUMN deprecated_at TEXT;")
                .map_err(|e| Error::db("schema migration v16 to v17", e))?;
        }
        // Backfill: legacy deprecated rows have no timestamp; `updated_at` is
        // the closest estimate (deprecate paths always bump updated_at).
        let backfilled = self
            .conn
            .execute(
                "UPDATE memories SET deprecated_at = updated_at \
                 WHERE deprecated = 1 AND deprecated_at IS NULL",
                [],
            )
            .map_err(|e| Error::db("backfill deprecated_at", e))?;
        if backfilled > 0 {
            tracing::info!(
                count = backfilled,
                "Backfilled deprecated_at from updated_at"
            );
        }

        tracing::info!("Migration v16 to v17 complete: deprecated_at column added");
        Ok(())
    }

    /// v18: Provenance chain fields (#1172 Fase 1).
    ///
    /// Additive, zero data loss:
    /// - `memories.source_hash` — SHA-256 of the content at write time
    ///   (tamper-evidence for audits).
    /// - `timeline_events.actor` — who performed the event (agent id, "user",
    ///   "system").
    /// - `timeline_events.evidence_json` — JSON array of related memory IDs /
    ///   scores supporting the event (e.g. contradiction resolution evidence).
    fn migrate_v17_to_v18(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v17 to v18: provenance chain (#1172)");

        if !self.column_exists("source_hash") {
            self.conn
                .execute_batch("ALTER TABLE memories ADD COLUMN source_hash TEXT;")
                .map_err(|e| Error::db("schema migration v17 to v18: source_hash", e))?;
        }
        // Guard for stores missing the v9 table entirely (defensive — a
        // stamped v17 store should have it, but test fixtures / repaired
        // databases may not). Fresh shape includes the new columns.
        self.conn
            .execute_batch(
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
            .map_err(|e| Error::db("schema migration v17 to v18: timeline_events", e))?;
        if !self.column_exists_in("timeline_events", "actor") {
            self.conn
                .execute_batch("ALTER TABLE timeline_events ADD COLUMN actor TEXT;")
                .map_err(|e| Error::db("schema migration v17 to v18: actor", e))?;
        }
        if !self.column_exists_in("timeline_events", "evidence_json") {
            self.conn
                .execute_batch("ALTER TABLE timeline_events ADD COLUMN evidence_json TEXT;")
                .map_err(|e| Error::db("schema migration v17 to v18: evidence_json", e))?;
        }

        tracing::info!("Migration v17 to v18 complete: provenance chain columns added");
        Ok(())
    }

    /// Schema v19 (#1202): `rooms.description` — free-text room description
    /// for `room update`. Additive and NULL-safe: NULL = no description.
    /// Fresh stores get the column directly in CREATE TABLE; this migration
    /// only patches stores stamped at v18 or lower.
    fn migrate_v18_to_v19(&self) -> Result<(), Error> {
        tracing::info!("Applying schema migration v18 to v19: rooms.description (#1202)");

        if !self.column_exists_in("rooms", "description") {
            self.conn
                .execute_batch("ALTER TABLE rooms ADD COLUMN description TEXT;")
                .map_err(|e| Error::db("schema migration v18 to v19: rooms.description", e))?;
        }

        tracing::info!("Migration v18 to v19 complete: rooms.description added");
        Ok(())
    }

    /// v20: timeline audit-grade (owner decision 2026-09-18, contract doc
    /// kontrak-core-cloud/03 "history survives forget").
    ///
    /// Two changes:
    /// 1. Rebuild `timeline_events` WITHOUT the
    ///    `REFERENCES memories(id) ON DELETE CASCADE` FK — hard-deleting a
    ///    memory must no longer wipe its history. Events of deleted memories
    ///    become intentional orphans (audit tombstones).
    /// 2. Backfill `created` events (actor = 'backfill') for memories that
    ///    predate the timeline table or arrived via import paths.
    ///
    /// Atomicity: each execute_batch below is ONE batch = ONE implicit
    /// transaction (SQLite). The dispatcher (`run_migrations`) wraps this
    /// whole step in its own transaction and stamps v20 only on success, so
    /// an interrupted run either lands the rebuild+backfill completely or
    /// rolls back entirely — no partial-history-loss window.
    fn migrate_v19_to_v20(&self) -> Result<(), Error> {
        tracing::info!(
            "Applying schema migration v19 to v20: timeline_events FK drop + Created backfill"
        );

        // Some real-world v19 databases were created before the v9 timeline
        // table existed (e.g. stores migrated from ancient schemas where the
        // table was never materialized). Handle both cases.
        let timeline_exists: i32 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='timeline_events'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| Error::db("schema migration v19 to v20", e))?;

        if timeline_exists > 0 {
            // Rebuild WITHOUT the FK CASCADE (copy rows → drop → rename).
            self.conn
                .execute_batch(
                    r#"
                CREATE TABLE timeline_events_v20 (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_id TEXT NOT NULL,
                    event_type TEXT NOT NULL,
                    event_data TEXT,
                    created_at TEXT NOT NULL,
                    actor TEXT,
                    evidence_json TEXT
                );
                INSERT INTO timeline_events_v20
                    (id, memory_id, event_type, event_data, created_at, actor, evidence_json)
                SELECT id, memory_id, event_type, event_data, created_at, actor, evidence_json
                FROM timeline_events;
                DROP TABLE timeline_events;
                ALTER TABLE timeline_events_v20 RENAME TO timeline_events;
                "#,
                )
                .map_err(|e| Error::db("schema migration v19 to v20", e))?;
        } else {
            // Fresh table at the v20 shape (no FK).
            self.conn
                .execute_batch(
                    r#"
                CREATE TABLE IF NOT EXISTS timeline_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_id TEXT NOT NULL,
                    event_type TEXT NOT NULL,
                    event_data TEXT,
                    created_at TEXT NOT NULL,
                    actor TEXT,
                    evidence_json TEXT
                );
                "#,
                )
                .map_err(|e| Error::db("schema migration v19 to v20", e))?;
        }

        // Indexes + backfill apply to the final table in both cases.
        self.conn
            .execute_batch(
                r#"
                CREATE INDEX IF NOT EXISTS idx_timeline_memory ON timeline_events(memory_id);
                CREATE INDEX IF NOT EXISTS idx_timeline_type ON timeline_events(event_type);
                CREATE INDEX IF NOT EXISTS idx_timeline_created ON timeline_events(created_at);
                INSERT INTO timeline_events
                    (memory_id, event_type, event_data, created_at, actor)
                SELECT m.id, 'created', NULL, m.created_at, 'backfill'
                FROM memories m
                WHERE NOT EXISTS (
                    SELECT 1 FROM timeline_events t
                    WHERE t.memory_id = m.id AND t.event_type = 'created'
                );
                "#,
            )
            .map_err(|e| Error::db("schema migration v19 to v20", e))?;
        tracing::info!("Migration v19 to v20 complete: FK dropped, Created backfilled");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::store::Store;

    /// The DDL of `memory_document_edges` in a store: its table and named
    /// indexes with the whitespace collapsed, so two stores compare equal.
    fn edges_ddl(store: &Store) -> Vec<String> {
        store
            .conn
            .prepare(
                "SELECT type, sql FROM sqlite_master
                 WHERE name = 'memory_document_edges'
                    OR (type = 'index' AND tbl_name = 'memory_document_edges' AND sql IS NOT NULL)
                 ORDER BY type, name",
            )
            .unwrap()
            .query_map([], |r| {
                let sql: String = r.get(1)?;
                Ok(format!(
                    "{} {}",
                    r.get::<_, String>(0)?,
                    sql.split_whitespace().collect::<Vec<_>>().join(" ")
                ))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// #1846: a fresh store gets the table from `SCHEMA` alone (it never runs
    /// a migration) and an upgraded one from `migrate_v28_to_v29`. Both
    /// definitions are kept by hand and must describe the same table.
    #[test]
    fn v29_migration_builds_the_table_the_base_schema_builds() {
        let fresh = Store::open(":memory:").unwrap();
        let upgraded = Store::open(":memory:").unwrap();
        upgraded
            .conn
            .execute_batch("DROP TABLE memory_document_edges;")
            .unwrap();
        upgraded.migrate_v28_to_v29().unwrap();

        let ddl = edges_ddl(&upgraded);
        assert_eq!(ddl, edges_ddl(&fresh));
        assert_eq!(ddl.len(), 4, "the table and its three indexes: {ddl:?}");
        let joined = ddl.join("\n");
        for expected in [
            "REFERENCES memories(id) ON DELETE CASCADE",
            "REFERENCES documents(id) ON DELETE CASCADE",
            "COLLATE NOCASE DEFAULT 'derived_from'",
            "UNIQUE(memory_id, document_id, edge_type)",
        ] {
            assert!(
                joined.contains(expected),
                "missing {expected:?} in {joined}"
            );
        }
    }
}
