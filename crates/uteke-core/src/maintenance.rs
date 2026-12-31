//! Maintenance operations: doctor, verify, repair, stats, aging, prune, shutdown.

use crate::error::{Error, format_bytes};
use crate::index_sync::{self, SyncPolicy};
use crate::memory::types::{
    AgingStatus, CleanupResult, LifecycleCycleResult, Memory, PruneResult, StoreStats,
};
use crate::types::{
    CompactionReport, DoctorCheck, DoctorReport, DoctorStatus, ReembedOptions, ReembedReport,
    RepairReport, VerifyReport,
};
use crate::uteke_home;

/// `(index key, embedding)` pairs the vector index is (re)built from.
type IndexItems = Vec<(String, Vec<f32>)>;

impl crate::Uteke {
    /// Check system health: DB, index, model, consistency.
    pub fn doctor(&self) -> Result<DoctorReport, Error> {
        let mut checks = Vec::new();

        // 1. SQLite DB
        let db_count = self.store.count(None)?;
        let db_path = self.store.path();
        let db_size = db_path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);
        checks.push(DoctorCheck {
            name: "SQLite DB".to_string(),
            status: DoctorStatus::Ok,
            detail: format!("{} memories, {}", db_count, format_bytes(db_size)),
        });

        // 2. vector index (backend-aware label, #1112)
        let index = self
            .index
            .read()
            .map_err(|_| Error::lock("index read lock during doctor"))?;
        let index_count = index.len();
        checks.push(DoctorCheck {
            name: format!("{} index", crate::memory::vector::INDEX_EXT),
            status: DoctorStatus::Ok,
            detail: format!("{} vectors", index_count),
        });

        // 3. Index consistency
        // The vector index holds memories AND document chunk vectors
        // ("chunk:<id>" keys) — compare index.len() against both counts so
        // stores with documents don't report a false MISMATCH (#1111).
        let chunk_count = self.store.load_all_chunk_embeddings()?.len();
        let expected = db_count + chunk_count;
        if expected == index_count {
            checks.push(DoctorCheck {
                name: "Index consistency".to_string(),
                status: DoctorStatus::Ok,
                detail: format!(
                    "DB={} (+{} chunks) Index={}",
                    db_count, chunk_count, index_count
                ),
            });
        } else {
            checks.push(DoctorCheck {
                name: "Index consistency".to_string(),
                status: DoctorStatus::Error,
                detail: format!(
                    "MISMATCH: DB={} (+{} chunks) Index={} — run `uteke repair`",
                    db_count, chunk_count, index_count
                ),
            });
        }

        // 4. Embedding identity — what produced the persisted vectors (#1842).
        // Compares the store's recorded identity against the embedder of THIS
        // process: a same-dims model swap cannot be caught by the dimension
        // guard, so this is the drift detector. Building the embedder is cheap
        // (the model loads on the first embed) and without it `uteke doctor`,
        // which embeds nothing, would have nothing to compare with.
        if let Err(e) = self.ensure_embedder() {
            tracing::debug!("doctor: no embedder to compare with: {e}");
        }
        let stored_identity = self.store.embedding_identity().ok().flatten();
        let current_identity = self.current_embedder_identity();
        match (&stored_identity, &current_identity) {
            (Some(stored), Some(current)) if stored == current => {
                checks.push(DoctorCheck {
                    name: "Embedding identity".to_string(),
                    status: DoctorStatus::Ok,
                    detail: format!("{stored} — matches the current embedder"),
                });
            }
            (Some(stored), Some(current)) => {
                checks.push(DoctorCheck {
                    name: "Embedding identity".to_string(),
                    status: DoctorStatus::Error,
                    detail: format!(
                        "store was embedded with {stored}, the current embedder is {current} — \
                         vectors are stale or mixed; run `uteke repair --reembed --force`"
                    ),
                });
            }
            (Some(stored), None) => {
                checks.push(DoctorCheck {
                    name: "Embedding identity".to_string(),
                    status: DoctorStatus::Ok,
                    detail: format!("{stored} (not compared: the embedder is not available)"),
                });
            }
            (None, _) => {
                checks.push(DoctorCheck {
                    name: "Embedding identity".to_string(),
                    status: DoctorStatus::Warn,
                    detail: "not recorded yet (store predates fingerprinting) — run \
                             `uteke repair --reembed --force` to stamp it and enable drift \
                             detection"
                        .to_string(),
                });
            }
        }

        // 5. Long entries — content that exceeded the embedder's token context
        // at embed time was truncated (chars/token ≈ 3.5 for the multilingual
        // mix, so ~7.2K chars ≈ 2048 tokens). Heuristic estimate, not exact.
        const CONTEXT_PROBE_CHARS: i64 = 7_168;
        let long_entries = self
            .store
            .count_contents_over(CONTEXT_PROBE_CHARS)
            .unwrap_or(0);
        checks.push(DoctorCheck {
            name: "Long entries (context)".to_string(),
            status: if long_entries > 0 {
                DoctorStatus::Warn
            } else {
                DoctorStatus::Ok
            },
            detail: if long_entries > 0 {
                format!(
                    "≈{long_entries} memories exceed the ~2048-token embedding context \
                     (estimate: >7.2K chars); their vectors cover only the first ~2048 tokens"
                )
            } else {
                "no memories appear to exceed the ~2048-token embedding context (estimate)"
                    .to_string()
            },
        });

        // 6. Embedding model
        let home = match &self.onnx_paths.home {
            Some(home) => Ok(home.clone()),
            None => uteke_home(),
        };
        let model_dir = match home {
            Ok(p) => p.join("models").join("embeddinggemma-q4"),
            Err(_) => {
                checks.push(DoctorCheck {
                    name: "Home directory".to_string(),
                    status: DoctorStatus::Error,
                    detail: "Cannot determine home directory. Set UTEKE_HOME.".to_string(),
                });
                return Ok(DoctorReport { checks });
            }
        };
        let model_file = model_dir.join("onnx").join("model_q4.onnx");
        let tokenizer_file = model_dir.join("tokenizer.json");
        let model_exists = model_file.exists() && tokenizer_file.exists();
        checks.push(DoctorCheck {
            name: "Embedding model".to_string(),
            status: if model_exists {
                DoctorStatus::Ok
            } else {
                DoctorStatus::Error
            },
            detail: if model_exists {
                "embeddinggemma-q4".to_string()
            } else {
                "Model files not found — will download on first use".to_string()
            },
        });

        Ok(DoctorReport { checks })
    }

    /// Verify DB and index consistency. Returns mismatch count.
    pub fn verify(&self) -> Result<VerifyReport, Error> {
        let db_count = self.store.count(None)?;
        // Chunk vectors share the index ("chunk:<id>" keys) — include them on
        // the DB side so stores with documents don't report false MISMATCH (#1111).
        let chunk_count = self.store.load_all_chunk_embeddings()?.len();
        let index = self
            .index
            .read()
            .map_err(|_| Error::lock("index read lock during verify"))?;
        let index_count = index.len();

        let consistent = db_count + chunk_count == index_count;
        Ok(VerifyReport {
            db_count,
            chunk_count,
            index_count,
            consistent,
        })
    }

    /// Repair: rebuild usearch index from SQLite + fix schema inconsistencies.
    pub fn repair(&self) -> Result<RepairReport, Error> {
        // Fix partially-migrated schema (e.g. missing has_children column, #500).
        self.store.ensure_schema_consistency()?;

        let before_db = self.store.count(None)?;
        let before_index = {
            let index = self
                .index
                .read()
                .map_err(|_| Error::lock("index read lock during repair (count before)"))?;
            index.len()
        };

        let (mut items, chunk_count) = self.load_index_items()?;
        if chunk_count > 0 {
            tracing::info!(
                chunks = chunk_count,
                "including document chunks in index rebuild"
            );
        }

        {
            let mut index = self
                .index
                .write()
                .map_err(|_| Error::lock("index write lock during repair (rebuild)"))?;
            crate::dimension_check::keep_one_width(&mut items, index.dims());
            index.build(&items)?;
            if let Err(e) = index_sync::persist(&mut *index, &SyncPolicy::STANDARD) {
                tracing::warn!("Failed to save index after repair rebuild: {e}");
            }
        }

        Ok(RepairReport {
            db_count: before_db,
            index_before: before_index,
            index_after: items.len(),
            chunk_count,
        })
    }

    /// Every vector the index should hold, straight from SQLite: memories
    /// (NULL embeddings filtered in `load_all`) plus document chunks under
    /// `chunk:<id>` keys. Returns the items and how many are chunks.
    ///
    /// Without the chunks a rebuild silently evicts every chunk entry (#1110);
    /// their embeddings are persisted in `document_chunks`, so nothing is
    /// re-embedded.
    fn load_index_items(&self) -> Result<(IndexItems, usize), Error> {
        let all_memories = self.store.load_all(None)?;
        let mut items: IndexItems = all_memories
            .iter()
            .filter(|m| !m.embedding.is_empty())
            .map(|m| (m.id.clone(), m.embedding.clone()))
            .collect();
        let chunks = self.store.load_all_chunk_embeddings()?;
        let chunk_count = chunks.len();
        items.extend(
            chunks
                .into_iter()
                .map(|(id, emb)| (format!("chunk:{id}"), emb)),
        );
        Ok((items, chunk_count))
    }

    /// Rebuild a vecq index from SQLite when more than a quarter of its rows
    /// are dead (#1324). vecq is append-only, so updates and deletes leave
    /// tombstoned rows that grow the files and force every search to
    /// over-fetch `k + dead`. Returns `None` when no compaction is due.
    ///
    /// The index write lock is held across the SQLite read and the rebuild:
    /// a concurrent writer has either committed before we load (so its row is
    /// rebuilt in) or blocks on the lock until we are done (so its insert
    /// lands in the compacted index). `dry_run` only reports.
    pub fn compact_index_if_needed(
        &self,
        dry_run: bool,
    ) -> Result<Option<CompactionReport>, Error> {
        // Cheap check under a read lock: the server calls this every second.
        {
            let index = self
                .index
                .read()
                .map_err(|_| Error::lock("index read lock during compaction check"))?;
            if !index.needs_compaction() {
                return Ok(None);
            }
        }
        let mut index = self
            .index
            .write()
            .map_err(|_| Error::lock("index write lock during compaction"))?;
        // Re-check: another thread may have compacted while we waited.
        if !index.needs_compaction() {
            return Ok(None);
        }
        let rows_before = index.physical_rows();
        let dead_before = index.dead_rows();
        if dry_run {
            return Ok(Some(CompactionReport {
                rows_before,
                dead_before,
                rows_after: rows_before,
                dry_run: true,
            }));
        }

        let (mut items, _chunks) = self.load_index_items()?;
        // `build` resets the index before validating, so never hand it a
        // vector of the wrong width.
        let dims = index.dims();
        let before = items.len();
        items.retain(|(_, emb)| emb.len() == dims);
        if items.len() != before {
            tracing::warn!(
                skipped = before - items.len(),
                "skipping vectors with the wrong dimensionality during index compaction"
            );
        }
        if items.is_empty() {
            return Ok(None);
        }
        index.build(&items)?;
        let rows_after = index.physical_rows();
        if let Err(e) = index_sync::persist(&mut *index, &SyncPolicy::STANDARD) {
            tracing::warn!("Failed to save index after compaction: {e}");
        }
        tracing::info!(
            rows_before,
            dead_before,
            rows_after,
            "Compacted vecq index (dead rows dropped)"
        );
        Ok(Some(CompactionReport {
            rows_before,
            dead_before,
            rows_after,
            dry_run: false,
        }))
    }

    /// Re-embed memories that have missing or empty embedding vectors.
    ///
    /// Scans active memories with NULL/empty embeddings via a dedicated SQL
    /// query (`load_missing_embeddings`), generates new embeddings, updates
    /// the database, and adds them to the index.
    pub fn reembed_missing(&self) -> Result<ReembedReport, Error> {
        self.reembed_missing_with(ReembedOptions::default())
    }

    /// [`Self::reembed_missing`] in a controlled way (#1608): it stops after
    /// `options.limit` rows were embedded (memories first, then document
    /// chunks), with `options.pause` between rows. A row that fails does not
    /// count toward the limit, so rows that always fail cannot hold back the
    /// rest. Only rows without a vector are picked, so running it again
    /// continues where the last run stopped; `ReembedReport::remaining` counts
    /// the rows not tried this run.
    pub fn reembed_missing_with(&self, options: ReembedOptions) -> Result<ReembedReport, Error> {
        if options.force {
            if options.limit.is_some() {
                return Err(Error::validation(
                    "a forced re-embed replaces every vector and cannot stop after a limit",
                ));
            }
            return self.reembed_everything(options.pause);
        }
        let mut budget = options.limit.unwrap_or(usize::MAX);
        let mut report = self.reembed_missing_memories(&mut budget, options.pause)?;
        let (missing, reembedded, failed, attempted) =
            self.reembed_chunks(&mut budget, options.pause)?;
        report.chunks_missing = missing;
        report.chunks_reembedded = reembedded;
        report.chunks_failed = failed;
        report.remaining += missing - attempted;
        // Only a complete forced pass records the embedder; this one can only
        // have added to a mix.
        if report.reembedded + report.chunks_reembedded > 0 {
            self.warn_if_identity_differs();
        }
        Ok(report)
    }

    /// Replace every vector of the store with one of the current embedder
    /// (#1842), then rebuild the index. Deprecated memories too: restoring one
    /// must not bring back a vector of the old model.
    fn reembed_everything(&self, pause: std::time::Duration) -> Result<ReembedReport, Error> {
        self.ensure_embedder()?;
        let memories = self.store.all_memory_texts()?;
        let chunks = self.store.all_chunks_for_reembed()?;
        let mut report = ReembedReport {
            total_scanned: memories.len(),
            missing_count: memories.len(),
            reembedded: 0,
            failed: 0,
            chunks_missing: chunks.len(),
            chunks_reembedded: 0,
            chunks_failed: 0,
            remaining: 0,
        };
        let total = memories.len() + chunks.len();
        tracing::info!(
            memories = memories.len(),
            chunks = chunks.len(),
            "Re-embedding everything"
        );
        let rows = memories
            .iter()
            .map(|row| (row, false))
            .chain(chunks.iter().map(|row| (row, true)));
        for (i, ((id, content), is_chunk)) in rows.enumerate() {
            if i > 0 && !pause.is_zero() {
                std::thread::sleep(pause);
            }
            let stored = if is_chunk {
                self.embed_with_primary(content)
                    .and_then(|v| self.store.set_chunk_embedding(id, &v))
            } else {
                // Only while the text is the one embedded here: an edit made
                // during this pass brought its own vector.
                self.embed_with_primary(&crate::memory::crud::embedding_text(content))
                    .and_then(|v| self.store.set_memory_embedding(id, content, &v))
            };
            let (done, failed) = if is_chunk {
                (&mut report.chunks_reembedded, &mut report.chunks_failed)
            } else {
                (&mut report.reembedded, &mut report.failed)
            };
            match stored {
                Ok(_) => *done += 1,
                Err(e) => {
                    tracing::warn!(id = %id, error = %e, "Failed to re-embed");
                    *failed += 1;
                }
            }
            if (i + 1) % 100 == 0 {
                tracing::info!(done = i + 1, of = total, "Re-embed progress");
            }
        }

        // A failed row keeps its old vector, so only a pass without failures
        // may say that one embedder made them all.
        let complete = report.failed == 0 && report.chunks_failed == 0;
        // At the width of the embedder: a failed row of another width stays out
        // of the index (still found by words) until a later pass replaces it.
        let dims = self
            .current_embedder_dims()
            .ok_or_else(|| Error::embed_msg("No embedder configured"))?;
        let (mut items, _) = self.load_index_items()?;
        items.retain(|(_, v)| v.len() == dims);
        {
            let mut index = self
                .index
                .write()
                .map_err(|_| Error::lock("index write lock during reembed"))?;
            index.build_with_dims(dims, &items)?;
            if let Err(e) = index_sync::persist(&mut *index, &SyncPolicy::STANDARD) {
                tracing::warn!("Failed to save index after re-embed: {e}");
            }
        }
        self.recall_cache.clear();
        if complete {
            self.stamp_embedding_identity();
        } else {
            self.warn_if_identity_differs();
        }
        Ok(report)
    }

    fn current_embedder_dims(&self) -> Option<usize> {
        self.embedder.get().ok().map(|b| b.dims())
    }

    /// The identity of the currently-initialized embedder, if any (#1842).
    pub(crate) fn current_embedder_identity(&self) -> Option<String> {
        self.embedder.get().ok().map(|b| b.model_identity())
    }

    /// Record the current embedder identity as the producer of this store's
    /// vectors (#1842). Called after a full `--force` re-embed pass, so the
    /// stamp always matches every persisted vector.
    fn stamp_embedding_identity(&self) {
        let Some(identity) = self.current_embedder_identity() else {
            tracing::warn!("Cannot record embedding identity: embedder not initialized");
            return;
        };
        match self.store.set_embedding_identity(&identity) {
            Ok(()) => {
                tracing::info!(identity = %identity, "Recorded embedding identity for this store")
            }
            Err(e) => tracing::warn!(error = %e, "Failed to record embedding identity"),
        }
    }

    /// Warn when vectors just written disagree with the store's recorded
    /// identity — the store now holds vectors from two embedders (#1842).
    /// A partial (missing-only or limited) re-embed never stamps; only a
    /// full `--force` pass does.
    fn warn_if_identity_differs(&self) {
        let Some(current) = self.current_embedder_identity() else {
            return;
        };
        if let Ok(Some(stored)) = self.store.embedding_identity() {
            if stored != current {
                tracing::warn!(
                    stored = %stored,
                    current = %current,
                    "This re-embed mixed two embedders' vectors; \
                     run `uteke repair --reembed --force` for a consistent store"
                );
            }
        }
    }

    /// Re-embed document chunks that have no vector (#1587) and add them to the
    /// index. Returns `(missing, reembedded, failed)`. One attempt per chunk, so
    /// a dead backend is reported per chunk instead of waiting on retries.
    pub fn reembed_missing_chunks(&self) -> Result<(usize, usize, usize), Error> {
        let mut all = usize::MAX;
        let (missing, reembedded, failed, _) =
            self.reembed_chunks(&mut all, std::time::Duration::ZERO)?;
        Ok((missing, reembedded, failed))
    }

    /// Chunks without a vector, until `budget` of them were embedded (the
    /// budget is reduced by that number; failures do not count). Returns
    /// `(missing, reembedded, failed, attempted)`.
    fn reembed_chunks(
        &self,
        budget: &mut usize,
        pause: std::time::Duration,
    ) -> Result<(usize, usize, usize, usize), Error> {
        let missing = self.store.chunks_missing_embeddings()?;
        if missing.is_empty() || *budget == 0 {
            return Ok((missing.len(), 0, 0, 0));
        }
        // An embedder that cannot start is an error, not one failed chunk each.
        self.ensure_embedder()?;
        let (mut reembedded, mut failed, mut attempted) = (0usize, 0usize, 0usize);
        let mut new_items: Vec<(String, Vec<f32>)> = Vec::new();
        for (id, content) in &missing {
            if reembedded == *budget {
                break;
            }
            if attempted > 0 && !pause.is_zero() {
                std::thread::sleep(pause);
            }
            attempted += 1;
            match self.embed_once(content) {
                Ok(vec) => match self.store.set_chunk_embedding(id, &vec) {
                    Ok(_) => {
                        new_items.push((format!("chunk:{id}"), vec));
                        reembedded += 1;
                    }
                    Err(e) => {
                        tracing::warn!(chunk = %id, error = %e, "Failed to store chunk embedding");
                        failed += 1;
                    }
                },
                Err(e) => {
                    tracing::warn!(chunk = %id, error = %e, "Failed to embed chunk");
                    failed += 1;
                }
            }
        }
        if !new_items.is_empty() {
            let mut index = self
                .index
                .write()
                .map_err(|_| Error::lock("index write during chunk reembed"))?;
            for (key, vec) in &new_items {
                if let Err(e) =
                    index_sync::insert_unsaved(&mut *index, key, vec, &SyncPolicy::STANDARD)
                {
                    tracing::warn!(key = %key, error = %e, "Failed to add chunk to index");
                }
            }
            if let Err(e) = index_sync::persist(&mut *index, &SyncPolicy::STANDARD) {
                tracing::warn!(error = %e, "Failed to save index after chunk reembed");
            }
        }
        *budget -= reembedded;
        Ok((missing.len(), reembedded, failed, attempted))
    }

    fn reembed_missing_memories(
        &self,
        budget: &mut usize,
        pause: std::time::Duration,
    ) -> Result<ReembedReport, Error> {
        // Scan directly for NULL/empty embeddings (#1146). This must NOT go
        // through load_all(): its `embedding IS NOT NULL` guard (kept for
        // index.build() safety, #992) filtered out exactly the rows this
        // function exists to repair, making NULL rows permanently invisible.
        let missing: Vec<Memory> = self.store.load_missing_embeddings(None)?;
        let total_scanned = self.store.load_all(None)?.len();

        let missing_count = missing.len();
        let mut report = ReembedReport {
            total_scanned,
            missing_count,
            reembedded: 0,
            failed: 0,
            chunks_missing: 0,
            chunks_reembedded: 0,
            chunks_failed: 0,
            remaining: missing_count,
        };
        if missing.is_empty() || *budget == 0 {
            return Ok(report);
        }

        tracing::info!(
            total = total_scanned,
            missing = missing_count,
            "Re-embedding memories with missing vectors"
        );

        // An embedder that cannot start is an error, not one failed row each.
        self.ensure_embedder()?;

        let mut new_items: Vec<(&Memory, Vec<f32>)> = Vec::new();

        // One attempt per row, and the embedder lock is taken per row: a repair
        // over a dead backend reports each failed row instead of waiting on a
        // retry for every one, and does not block recall for the whole loop.
        for (i, mem) in missing.iter().enumerate() {
            if report.reembedded == *budget {
                break;
            }
            if i > 0 && !pause.is_zero() {
                std::thread::sleep(pause);
            }
            report.remaining -= 1;
            match self.embed_once(&crate::memory::crud::embedding_text(&mem.content)) {
                Ok(vec) => {
                    // Update memory in database.
                    let mut updated = (*mem).clone();
                    updated.embedding = vec.clone();
                    updated.updated_at = chrono::Utc::now();
                    if let Err(e) = self.store.update(&updated) {
                        tracing::warn!(id = %mem.id, error = %e, "Failed to update embedding in DB");
                        report.failed += 1;
                        continue;
                    }
                    new_items.push((mem, vec));
                    report.reembedded += 1;
                }
                Err(e) => {
                    tracing::warn!(id = %mem.id, error = %e, "Failed to generate embedding");
                    report.failed += 1;
                }
            }
            if (i + 1) % 100 == 0 {
                tracing::info!(done = i + 1, of = missing_count, "Re-embed progress");
            }
        }
        *budget -= report.reembedded;

        // Add newly-embedded memories to the index.
        if !new_items.is_empty() {
            let mut index = self
                .index
                .write()
                .map_err(|_| Error::lock("index write during reembed"))?;
            for (mem, vec) in &new_items {
                if let Err(e) =
                    index_sync::insert_unsaved(&mut *index, &mem.id, vec, &SyncPolicy::STANDARD)
                {
                    tracing::warn!(id = %mem.id, error = %e, "Failed to add to index");
                }
            }
            if let Err(e) = index_sync::persist(&mut *index, &SyncPolicy::STANDARD) {
                tracing::warn!(error = %e, "Failed to save index after reembed");
            }
        }
        // The cosine links `remember` makes once a vector exists (#401); a row
        // stored without one (deferred import, embedder down) gets them now.
        // After the write lock is dropped: auto-linking reads the index.
        for (mem, vec) in &new_items {
            self.auto_link_cosine(&mem.id, vec, Some(mem.namespace.as_str()));
        }

        tracing::info!(
            reembedded = report.reembedded,
            failed = report.failed,
            remaining = report.remaining,
            "Re-embed complete"
        );

        Ok(report)
    }

    /// Get statistics about the memory store.
    pub fn stats(&self, namespace: Option<&str>) -> Result<StoreStats, Error> {
        let total_memories = self.store.count(namespace)?;
        let unique_tags = self.store.unique_tags(namespace)?.len();
        let (hot, warm, cold) = self.store.tier_counts(
            namespace,
            self.tier_config.hot_days,
            self.tier_config.warm_days,
        )?;

        let db_size_bytes = self
            .store
            .path()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);

        let (cache_hits, cache_misses) = self.recall_cache.metrics();

        Ok(StoreStats {
            total_memories,
            unique_tags,
            db_size_bytes,
            hot,
            warm,
            cold,
            cache_hits,
            cache_misses,
        })
    }

    /// Count PINNED (never-decay) memories, optionally per namespace (#1052).
    /// Surfaced for MCP stats triage output.
    pub fn count_pinned(&self, namespace: Option<&str>) -> Result<usize, Error> {
        self.store.count_pinned(namespace)
    }

    /// Count DEPRECATED (soft-deleted) memories, optionally per namespace.
    /// Audit/triage counter — hidden from recall but restorable (#1052).
    pub fn count_deprecated(&self, namespace: Option<&str>) -> Result<usize, Error> {
        self.store.count_deprecated(namespace)
    }

    /// Per-namespace memory counts for stats breakdown (#1052).
    pub fn namespace_counts(&self) -> Result<Vec<(String, usize)>, Error> {
        self.store.list_namespaces_with_counts()
    }

    /// Get aging status — breakdown of memories by access tier.
    pub fn aging_status(&self, namespace: Option<&str>) -> Result<AgingStatus, Error> {
        let total = self.store.count(namespace)?;
        let (hot, warm, cold) = self.store.tier_counts(
            namespace,
            self.tier_config.hot_days,
            self.tier_config.warm_days,
        )?;
        let never_accessed = self.store.count_never_accessed(namespace)?;

        Ok(AgingStatus {
            total,
            hot,
            warm,
            cold,
            never_accessed,
        })
    }

    /// Preview aged memories eligible for cleanup (dry-run).
    pub fn aging_preview(
        &self,
        older_than_days: u32,
        max_access_count: u32,
        namespace: Option<&str>,
    ) -> Result<Vec<Memory>, Error> {
        self.store
            .find_aged(older_than_days, max_access_count, namespace)
    }

    /// Cleanup aged memories — deprecates (soft-delete) or deletes based on lifecycle config.
    ///
    /// When `soft_delete_only` is enabled (default, #930): deprecates aged memories
    /// instead of hard-deleting them. The memories remain in SQLite but are hidden
    /// from recall and restorable via `promote()`.
    ///
    /// When `soft_delete_only` is disabled: hard-deletes from SQLite AND vector index
    /// (legacy behavior, use with caution).
    ///
    /// Safety limits (#933):
    /// - Caps at `max_deprecate_percent`% of total memories per cycle
    /// - Never more than `max_deprecate_per_cycle` items
    /// - Never less than `min_deprecate_per_cycle` (if candidates exist)
    pub fn aging_cleanup(
        &self,
        older_than_days: u32,
        max_access_count: u32,
        namespace: Option<&str>,
    ) -> Result<CleanupResult, Error> {
        // Find aged memories first to get IDs for vector index removal
        let aged = self
            .store
            .find_aged(older_than_days, max_access_count, namespace)?;

        if aged.is_empty() {
            return Ok(CleanupResult { deleted: 0 });
        }

        // Dynamic cap: limit deprecations to max_deprecate_percent of total memories.
        let total = self.store.count(namespace)?;
        let lc = &self.lifecycle_config;
        let pct_cap = ((total as f64 * lc.max_deprecate_percent / 100.0).round() as usize)
            .max(lc.min_deprecate_per_cycle)
            .min(lc.max_deprecate_per_cycle);
        let cap = pct_cap.min(aged.len());

        let ids: Vec<String> = aged.into_iter().take(cap).map(|m| m.id).collect();

        if ids.is_empty() {
            return Ok(CleanupResult { deleted: 0 });
        }

        if lc.soft_delete_only {
            // Soft-delete: deprecate with reason (#930)
            let reason = format!(
                "auto-aging: older than {older_than_days} days, access count ≤ {max_access_count}"
            );
            let deprecated = self.store.deprecate_by_ids(&ids, &reason)?;

            // Remove from vector index (so they don't appear in recall)
            {
                let mut index = self
                    .index
                    .write()
                    .map_err(|_| Error::lock("index write lock during aging_cleanup"))?;
                index_sync::remove_ids(
                    &mut *index,
                    ids.iter().map(String::as_str),
                    &SyncPolicy::STANDARD,
                )
                .warn_if_stale("aging_cleanup (soft-delete)");
            }

            tracing::info!(
                "Aging cleanup (soft-delete): deprecated {} of {} candidates (cap={cap}, total={total})",
                deprecated,
                ids.len(),
            );
            Ok(CleanupResult {
                deleted: deprecated,
            })
        } else {
            // Hard delete (legacy behavior, only when soft_delete_only=false)
            let deleted = self.store.delete_by_ids(&ids)?;

            // Remove from vector index
            {
                let mut index = self
                    .index
                    .write()
                    .map_err(|_| Error::lock("index write lock during aging_cleanup"))?;
                index_sync::remove_ids(
                    &mut *index,
                    ids.iter().map(String::as_str),
                    &SyncPolicy::STANDARD,
                )
                .warn_if_stale("aging_cleanup (hard delete)");
            }

            tracing::info!(
                "Aging cleanup (hard delete): deleted {} of {} candidates (cap={cap}, total={total})",
                deleted,
                ids.len(),
            );
            Ok(CleanupResult { deleted })
        }
    }

    /// Prune deprecated memories older than TTL days.
    ///
    /// Deletes from both SQLite and vector index.
    pub fn prune(
        &self,
        ttl_days: u32,
        namespace: Option<&str>,
        dry_run: bool,
    ) -> Result<PruneResult, Error> {
        let deprecated = self.store.find_deprecated_for_prune(ttl_days, namespace)?;
        let ids: Vec<String> = deprecated.iter().map(|m| m.id.clone()).collect();
        let count = ids.len();

        if dry_run || count == 0 {
            return Ok(PruneResult {
                pruned: 0,
                ids: vec![],
                deprecated: count,
                deprecated_ids: ids,
            });
        }

        // Delete by specific IDs to avoid TOCTOU race (not re-query by criteria)
        let pruned = self.store.delete_by_ids(&ids)?;

        // Remove from vector index
        {
            let mut index = self
                .index
                .write()
                .map_err(|_| Error::lock("index write lock during prune"))?;
            index_sync::remove_ids(
                &mut *index,
                ids.iter().map(String::as_str),
                &SyncPolicy::STANDARD,
            )
            .warn_if_stale("prune");
        }

        Ok(PruneResult {
            pruned,
            ids: ids.clone(),
            deprecated: count,
            deprecated_ids: ids,
        })
    }

    /// Run one lifecycle cycle (#933).
    ///
    /// Two-phase operation:
    /// 1. **Deprecate phase**: find aged memories, cap to max N% of total active,
    ///    soft-delete (deprecate) the oldest ones.
    /// 2. **Prune phase**: hard-delete memories that have been deprecated longer
    ///    than `deprecated_ttl_days`.
    ///
    /// The percentage cap (`max_deprecate_percent`) limits how many memories can
    /// be deprecated per cycle — defaults to 1.0%, clamped between
    /// `min_deprecate_per_cycle` and `max_deprecate_per_cycle`.
    pub fn lifecycle_cycle(&self, namespace: Option<&str>) -> Result<LifecycleCycleResult, Error> {
        let cfg = &self.lifecycle_config;

        // Phase 1: Find candidates and apply percentage cap.
        let total_active = self.store.count_active(namespace)?;
        let candidates = self
            .store
            .find_aged(cfg.min_age_days, cfg.max_access_count, namespace)?;

        // Calculate cap: percentage of total, clamped to [min, max].
        let raw_cap = ((total_active as f64) * cfg.max_deprecate_percent / 100.0) as usize;
        let cap = raw_cap
            .max(cfg.min_deprecate_per_cycle)
            .min(cfg.max_deprecate_per_cycle);

        // Take oldest `cap` candidates (find_aged already sorts by created_at ASC).
        let to_deprecate: Vec<String> = candidates.iter().take(cap).map(|m| m.id.clone()).collect();

        let deprecated_ids = to_deprecate.clone();
        let deprecated_count = if !to_deprecate.is_empty() {
            let reason = "lifecycle_cycle: aged memory (auto-deprecate)";
            self.store.deprecate_by_ids(&to_deprecate, reason)?
        } else {
            0
        };

        // Remove deprecated from vector index.
        if !to_deprecate.is_empty() {
            let mut index = self
                .index
                .write()
                .map_err(|_| Error::lock("index write lock during lifecycle_cycle"))?;
            index_sync::remove_ids(
                &mut *index,
                to_deprecate.iter().map(String::as_str),
                &SyncPolicy::STANDARD,
            )
            .warn_if_stale("lifecycle_cycle deprecate");
        }

        // Invalidate recall cache.
        if let Some(ns) = namespace {
            self.recall_cache.invalidate_namespace(ns);
        } else {
            self.recall_cache.clear();
        }

        tracing::info!(
            "Lifecycle cycle: {} of {} candidates deprecated (cap={}, total_active={})",
            deprecated_count,
            candidates.len(),
            cap,
            total_active
        );

        // Phase 2: Auto-prune expired deprecated memories.
        // soft_delete_only only restricts forget() from hard-deleting active memories.
        // Prune operates on already-deprecated memories past their TTL, which is the
        // intended hard-delete path regardless of soft_delete_only.
        let (pruned, pruned_ids) = if cfg.auto_prune_enabled {
            let expired = self
                .store
                .find_deprecated_for_prune(cfg.deprecated_ttl_days, namespace)?;
            let expired_ids: Vec<String> = expired.iter().map(|m| m.id.clone()).collect();
            if expired_ids.is_empty() {
                (0, vec![])
            } else {
                let pruned_count = self.store.delete_by_ids(&expired_ids)?;
                // Remove from vector index.
                let mut index = self
                    .index
                    .write()
                    .map_err(|_| Error::lock("index write lock during lifecycle prune"))?;
                index_sync::remove_ids(
                    &mut *index,
                    expired_ids.iter().map(String::as_str),
                    &SyncPolicy::STANDARD,
                )
                .warn_if_stale("lifecycle_cycle prune");
                tracing::info!(
                    "Lifecycle cycle: pruned {} expired deprecated memories (ttl={}d)",
                    pruned_count,
                    cfg.deprecated_ttl_days
                );
                (pruned_count, expired_ids)
            }
        } else {
            (0, vec![])
        };

        Ok(LifecycleCycleResult {
            total_active,
            candidates: candidates.len(),
            cap,
            deprecated: deprecated_count,
            deprecated_ids,
            pruned,
            pruned_ids,
        })
    }

    /// Write any pending vector-index changes to disk. Per-operation saves
    /// are batched (#1322); long-lived hosts call this on a timer so a single
    /// write followed by idle time still reaches disk.
    pub fn flush_index(&self) -> Result<(), Error> {
        // Cheap read-lock peek first: the server calls this every second and
        // must not take the write lock (blocking recall) when nothing is pending.
        if !self
            .index
            .read()
            .map_err(|_| Error::lock("index read lock during flush"))?
            .is_dirty()
        {
            return Ok(());
        }
        let mut index = self
            .index
            .write()
            .map_err(|_| Error::lock("index write lock during flush"))?;
        if index.is_dirty() {
            index_sync::persist(&mut *index, &SyncPolicy::STANDARD)?;
        }
        Ok(())
    }

    /// Graceful shutdown — save dirty index to disk.
    pub fn shutdown(&self) -> Result<(), Error> {
        self.flush_index()
    }
}

#[cfg(test)]
mod tests {
    use crate::memory::types::AgingStatus;

    #[test]
    fn test_aging_status_type_serialization() {
        let status = AgingStatus {
            total: 100,
            hot: 10,
            warm: 20,
            cold: 50,
            never_accessed: 20,
        };
        let json = serde_json::to_string(&status).unwrap();
        let restored: AgingStatus = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.total, 100);
        assert_eq!(restored.never_accessed, 20);
    }

    #[test]
    fn test_prune_result_serialization() {
        use crate::memory::types::PruneResult;
        let result = PruneResult {
            pruned: 5,
            ids: vec!["a".to_string(), "b".to_string()],
            deprecated: 3,
            deprecated_ids: vec!["c".to_string()],
        };
        let json = serde_json::to_string(&result).unwrap();
        let restored: PruneResult = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.pruned, 5);
        assert_eq!(restored.deprecated, 3);
    }

    #[test]
    fn test_reembed_repairs_null_embedding_rows() {
        // Regression test for #1146: `repair --reembed` used to scan through
        // load_all(), whose `embedding IS NOT NULL` guard (#992) filtered out
        // exactly the rows needing repair. NULL-embedding rows (write-path
        // crash artifacts) were permanently invisible to reembed and doctor
        // reported an unresolvable MISMATCH.
        let dir = tempfile::tempdir().unwrap();
        let uteke = crate::test_support::open_keyword_at(dir.path().join("uteke.db"));

        // Create one healthy memory (gets a real embedding).
        let id = uteke
            .remember("raft consensus requires a majority quorum", &[], None, None)
            .unwrap();

        // Simulate a write-path crash artifact: NULL embedding.
        let id_null = uteke
            .remember("vector quantization compresses embeddings", &[], None, None)
            .unwrap();
        uteke
            .graph_store()
            .execute(
                "UPDATE memories SET embedding = NULL WHERE id = ?1",
                rusqlite::params![id_null],
            )
            .unwrap();

        // And the empty-blob variant (what the old code could only see).
        let id_empty = uteke
            .remember(
                "hybrid search blends keyword and vector signals",
                &[],
                None,
                None,
            )
            .unwrap();
        uteke
            .graph_store()
            .execute(
                "UPDATE memories SET embedding = X'' WHERE id = ?1",
                rusqlite::params![id_empty],
            )
            .unwrap();

        // Scan finds both NULL and empty-blob rows.
        let scanned = uteke.store.load_missing_embeddings(None).unwrap();
        assert_eq!(
            scanned.len(),
            2,
            "scan must see NULL-embedding rows, not just empty-blob ones"
        );

        // Reembed repairs both; the healthy row is untouched.
        let report = uteke.reembed_missing().unwrap();
        assert_eq!(report.missing_count, 2);
        assert_eq!(report.reembedded, 2, "both rows must be re-embedded");
        assert_eq!(report.failed, 0);

        // DB no longer has NULL/empty embeddings among active memories.
        let remaining: i64 = uteke
            .graph_store()
            .query_row(
                "SELECT COUNT(*) FROM memories WHERE (embedding IS NULL OR length(embedding) = 0) AND deprecated = 0",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(remaining, 0);

        // End-to-end: verify() reports a consistent store after repair.
        let v = uteke.verify().unwrap();
        assert!(
            v.consistent,
            "store must be consistent after reembed, got db={} index={}",
            v.db_count, v.index_count
        );

        // Reembed is now a no-op.
        let again = uteke.reembed_missing().unwrap();
        assert_eq!(again.missing_count, 0);
        assert_eq!(again.reembedded, 0);
        let _ = (id, id_null, id_empty);
    }

    #[test]
    fn test_cleanup_result_serialization() {
        use crate::memory::types::CleanupResult;
        let result = CleanupResult { deleted: 5 };
        let json = serde_json::to_string(&result).unwrap();
        let restored: CleanupResult = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.deleted, 5);
    }

    #[test]
    fn test_verify_counts_doc_chunks() {
        // Regression test for #1111: verify()/doctor() must count document
        // chunk vectors on the DB side, otherwise any store with documents
        // reports a memory-only count vs index (which holds memories AND
        // chunk vectors) and flags a false MISMATCH.
        let dir = tempfile::tempdir().unwrap();
        let uteke = crate::test_support::open_keyword_at(dir.path().join("uteke.db"));
        uteke
            .doc_upsert(
                "verify-chunks-doc",
                "Verify Chunks Doc",
                "A document about distributed systems and consensus algorithms like raft.",
                &[],
                None,
            )
            .unwrap();

        let report = uteke.verify().unwrap();
        assert_eq!(report.db_count, 0, "no memories in this store");
        assert!(report.chunk_count >= 1, "doc chunks must be counted");
        assert_eq!(
            report.index_count,
            report.db_count + report.chunk_count,
            "index holds memories + chunk vectors"
        );
        assert!(
            report.consistent,
            "no false MISMATCH with documents present"
        );
    }

    #[test]
    fn test_repair_preserves_doc_chunk_vectors() {
        // Regression test for #1110: repair() rebuilt the index from
        // load_all() (memories only), silently evicting every "chunk:<id>"
        // vector. After repair, semantic doc search must still find chunks.
        let dir = tempfile::tempdir().unwrap();
        let uteke = crate::test_support::open_keyword_at(dir.path().join("uteke.db"));
        let doc_id = uteke
            .doc_upsert(
                "repair-chunks-doc",
                "Repair Chunks Doc",
                "Chapter one introduces the architecture. Chapter two covers vector quantization theory in depth with mathematical foundations.",
                &[],
                None,
            )
            .unwrap();

        // Sanity: semantic search finds the doc before repair.
        let before = uteke
            .doc_search("quantization theory mathematics", 5, "semantic")
            .unwrap();
        assert!(
            !before.is_empty(),
            "semantic doc search should find the doc pre-repair"
        );

        let report = uteke.repair().unwrap();
        // Index must include memories (0 here) + doc chunks (>= 1).
        assert!(
            report.index_after >= 1,
            "rebuild must include document chunk vectors, got index_after={}",
            report.index_after
        );

        // After repair, the chunk vector must still be searchable.
        let after = uteke
            .doc_search("quantization theory mathematics", 5, "semantic")
            .unwrap();
        assert!(
            !after.is_empty(),
            "semantic doc search must still find doc {} after repair",
            doc_id
        );
    }
}

/// Exact-value tests for the re-embed loops (#1729): the pause between
/// attempts, the start-up check and the failure count.
#[cfg(test)]
mod reembed_loop_tests {
    use crate::test_support::{RecordingEmbedder, open_with_embedder};
    use crate::{ReembedOptions, Uteke};
    use std::time::{Duration, Instant};

    /// Long enough to measure with coarse timers, short enough for a test.
    const PAUSE: Duration = Duration::from_millis(200);

    fn paced(limit: Option<usize>) -> ReembedOptions {
        ReembedOptions {
            limit,
            pause: PAUSE,
            ..Default::default()
        }
    }

    /// A store whose embedder cannot be built: the `openai` backend without an
    /// API key fails every start-up attempt (no network involved).
    fn open_unstartable() -> Uteke {
        let (_db, store) = Uteke::open_store(":memory:").expect("open_store");
        Uteke::finish_open_full(
            store,
            None,
            "openai".to_string(),
            crate::TierConfig::default(),
            crate::RecallConfig::default(),
            crate::EmbeddingSettings::default(),
            crate::graph_rerank::GraphRerankConfig::default(),
            None,
        )
        .expect("finish_open_full")
    }

    fn null_out_memory_vectors(u: &Uteke) {
        u.graph_store()
            .execute("UPDATE memories SET embedding = NULL", [])
            .unwrap();
    }

    fn store_with_missing_memories(n: usize) -> Uteke {
        let (emb, _) = RecordingEmbedder::new();
        let u = open_with_embedder(Box::new(emb));
        for i in 0..n {
            u.remember(&format!("pending fact number {i}"), &[], None, None)
                .unwrap();
        }
        null_out_memory_vectors(&u);
        u
    }

    fn store_with_missing_chunks(n: usize) -> Uteke {
        let (emb, _) = RecordingEmbedder::new();
        let u = open_with_embedder(Box::new(emb));
        for i in 0..n {
            u.doc_upsert(
                &format!("doc-{i}"),
                &format!("Doc {i}"),
                &format!("one short chunk {i}"),
                &[],
                None,
            )
            .unwrap();
        }
        let chunks = u
            .graph_store()
            .execute("UPDATE document_chunks SET embedding = NULL", [])
            .unwrap();
        assert_eq!(chunks, n, "one chunk per document");
        u
    }

    /// `n` attempts pause `n - 1` times: never before the first one, never
    /// after the last. Three attempts is two pauses, so the elapsed time is
    /// two pauses and short of three.
    fn assert_two_pauses(elapsed: Duration) {
        assert!(
            elapsed >= PAUSE * 2,
            "three attempts wait twice, got {elapsed:?}"
        );
        assert!(
            elapsed < PAUSE * 3,
            "no wait before the first attempt, got {elapsed:?}"
        );
    }

    #[test]
    fn nothing_missing_never_starts_the_embedder() {
        let u = open_unstartable();
        assert_eq!(u.reembed_missing_chunks().unwrap(), (0, 0, 0));
        let report = u.reembed_missing_with(ReembedOptions::default()).unwrap();
        assert_eq!(
            (report.missing_count, report.reembedded, report.failed),
            (0, 0, 0)
        );
        assert_eq!(report.chunks_missing, 0);
    }

    #[test]
    fn memories_pause_between_attempts_and_not_before_the_first() {
        let u = store_with_missing_memories(3);
        let started = Instant::now();
        let report = u.reembed_missing_with(paced(None)).unwrap();
        let elapsed = started.elapsed();
        assert_eq!(
            (report.reembedded, report.failed, report.remaining),
            (3, 0, 0)
        );
        assert_two_pauses(elapsed);
    }

    #[test]
    fn chunks_pause_between_attempts_and_not_before_the_first() {
        let u = store_with_missing_chunks(3);
        let started = Instant::now();
        let report = u.reembed_missing_with(paced(None)).unwrap();
        let elapsed = started.elapsed();
        assert_eq!(
            (
                report.chunks_missing,
                report.chunks_reembedded,
                report.chunks_failed
            ),
            (3, 3, 0)
        );
        assert_two_pauses(elapsed);
    }

    #[test]
    fn a_zero_pause_does_not_wait() {
        let u = store_with_missing_memories(3);
        let started = Instant::now();
        u.reembed_missing_with(ReembedOptions {
            limit: None,
            pause: Duration::ZERO,
            ..Default::default()
        })
        .unwrap();
        assert!(started.elapsed() < PAUSE, "no pause configured");
    }

    #[test]
    fn rows_that_cannot_be_stored_are_counted_as_failed() {
        let u = store_with_missing_memories(2);
        u.graph_store()
            .execute_batch(
                "CREATE TRIGGER refuse_updates BEFORE UPDATE ON memories \
                 BEGIN SELECT RAISE(ABORT, 'read-only for this test'); END;",
            )
            .unwrap();
        let report = u
            .reembed_missing_with(ReembedOptions {
                limit: None,
                pause: Duration::ZERO,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            (
                report.missing_count,
                report.reembedded,
                report.failed,
                report.remaining
            ),
            (2, 0, 2, 0)
        );
    }

    // --- embedding identity fingerprint (#1842) ---

    #[test]
    fn fresh_store_stamps_identity_at_open() {
        let u = open_with_embedder(Box::new(RecordingEmbedder::new().0));
        assert_eq!(
            u.store.embedding_identity().unwrap().as_deref(),
            Some("recording-test-embedder:64"),
            "a fresh store records the first embedder's identity"
        );
    }

    #[test]
    fn force_reembed_rewrites_vectors_that_already_exist() {
        let (emb, seen) = RecordingEmbedder::new();
        let u = open_with_embedder(Box::new(emb));
        u.remember("one", &[], None, None).unwrap();
        u.remember("two", &[], None, None).unwrap();
        let before = seen.lock().unwrap().len();

        let report = u
            .reembed_missing_with(ReembedOptions {
                limit: None,
                pause: Duration::ZERO,
                force: true,
            })
            .unwrap();

        assert_eq!(report.reembedded, 2, "rows WITH vectors are re-embedded");
        assert_eq!(report.remaining, 0);
        assert_eq!(
            seen.lock().unwrap().len(),
            before + 2,
            "both rows were embedded again"
        );
    }

    #[test]
    fn full_force_pass_restamps_identity() {
        let (emb, _seen) = RecordingEmbedder::new();
        let u = open_with_embedder(Box::new(emb));
        u.remember("one", &[], None, None).unwrap();
        u.remember("two", &[], None, None).unwrap();
        // Simulate vectors produced by an older embedder.
        u.store.set_embedding_identity("other-model:64").unwrap();

        let report = u
            .reembed_missing_with(ReembedOptions {
                limit: None,
                pause: Duration::ZERO,
                force: true,
            })
            .unwrap();

        assert_eq!(report.remaining, 0, "full pass: nothing left unattempted");
        assert_eq!(
            u.store.embedding_identity().unwrap().as_deref(),
            Some("recording-test-embedder:64"),
            "a completed force pass stamps the current embedder"
        );
    }

    #[test]
    fn a_forced_pass_refuses_a_limit() {
        let u = open_with_embedder(Box::new(RecordingEmbedder::new().0));
        u.remember("one", &[], None, None).unwrap();
        u.store.set_embedding_identity("other-model:64").unwrap();
        let options = ReembedOptions {
            limit: Some(1),
            force: true,
            ..Default::default()
        };
        assert!(u.reembed_missing_with(options).is_err());
        assert_eq!(
            u.store.embedding_identity().unwrap().as_deref(),
            Some("other-model:64")
        );
    }

    /// Only the vectors change: JSON is embedded as on a write, a deprecated
    /// row is included but stays out of the index, `updated_at` stays.
    #[test]
    fn a_forced_pass_replaces_vectors_and_nothing_else() {
        let u = crate::test_support::open_keyword();
        let json = u
            .remember(r#"{"service":"billing","retries":3}"#, &[], None, None)
            .unwrap();
        let retired = u.remember("the old orchid note", &[], None, None).unwrap();
        u.store.deprecate_with_reason(&retired, "old").unwrap();
        let before: Vec<_> = [&json, &retired]
            .iter()
            .map(|id| u.get_by_id(id).unwrap().unwrap())
            .collect();
        for m in &before {
            u.store
                .set_memory_embedding(&m.id, &m.content, &[0.5; 64])
                .unwrap();
        }
        // An edit between reading the text and storing its vector wins.
        assert!(
            !u.store
                .set_memory_embedding(&json, "another text", &[0.1; 64])
                .unwrap()
        );

        u.reembed_missing_with(ReembedOptions {
            force: true,
            ..Default::default()
        })
        .unwrap();
        for m in &before {
            let now = u.get_by_id(&m.id).unwrap().unwrap();
            assert_eq!(now.embedding, m.embedding, "{}", m.content);
            assert_eq!(now.updated_at, m.updated_at);
        }
        assert_eq!(u.index.read().unwrap().len(), 1);
    }

    /// A pass to another width that did not finish leaves two widths. The store
    /// still opens, repairs, and a second pass completes it.
    #[test]
    fn an_unfinished_change_of_width_can_be_run_again() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("u.db");
        let u = crate::test_support::open_keyword_at(&db);
        // The open check looks at the first row only.
        u.remember("new width", &[], None, None).unwrap();
        let failed = u.remember("old width", &[], None, None).unwrap();
        u.store
            .set_memory_embedding(&failed, "old width", &[0.1; 32])
            .unwrap();
        u.shutdown().unwrap();
        drop(u);
        for file in std::fs::read_dir(dir.path()).unwrap().flatten() {
            if !file.file_name().to_string_lossy().starts_with("u.db") {
                std::fs::remove_file(file.path()).unwrap();
            }
        }

        let u = crate::test_support::open_keyword_at(&db);
        u.repair().unwrap();
        assert_eq!(u.index.read().unwrap().len(), 1);
        let report = u
            .reembed_missing_with(ReembedOptions {
                force: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!((report.reembedded, report.failed), (2, 0));
        assert_eq!(u.index.read().unwrap().len(), 2);
    }

    /// A model that answers with another width than configured must not cost
    /// the store its good vectors.
    #[test]
    fn a_forced_pass_refuses_vectors_of_an_unexpected_width() {
        struct Misreports(std::sync::atomic::AtomicBool);
        impl crate::embed::Embedder for Misreports {
            fn embed(&self, _: &str) -> Result<Vec<f32>, crate::Error> {
                // The first call (the write) is right, later ones are not.
                let first = self.0.swap(false, std::sync::atomic::Ordering::SeqCst);
                Ok(vec![0.1; if first { 64 } else { 96 }])
            }
            fn dims(&self) -> usize {
                64
            }
            fn max_seq_len(&self) -> usize {
                128
            }
            fn name(&self) -> &str {
                "misreports"
            }
        }
        let u = open_with_embedder(Box::new(Misreports(true.into())));
        let id = u.remember("one", &[], None, None).unwrap();
        u.store.set_embedding_identity("other-model:64").unwrap();
        let report = u
            .reembed_missing_with(ReembedOptions {
                force: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!((report.reembedded, report.failed), (0, 1));
        assert_eq!(u.get_by_id(&id).unwrap().unwrap().embedding.len(), 64);
        assert_eq!(u.index.read().unwrap().len(), 1);
        assert_eq!(
            u.store.embedding_identity().unwrap().as_deref(),
            Some("other-model:64")
        );
    }

    /// A store without vectors has nothing stale: it follows the embedder.
    #[test]
    fn an_empty_store_takes_the_identity_of_the_current_embedder() {
        let u = open_with_embedder(Box::new(RecordingEmbedder::new().0));
        u.store.set_embedding_identity("other-model:64").unwrap();
        u.reconcile_embedding_identity("recording-test-embedder:64");
        assert_eq!(
            u.store.embedding_identity().unwrap().as_deref(),
            Some("recording-test-embedder:64")
        );
    }

    #[test]
    fn doctor_reports_identity_mismatch_as_error() {
        let (emb, _seen) = RecordingEmbedder::new();
        let u = open_with_embedder(Box::new(emb));
        u.remember("one", &[], None, None).unwrap();
        u.store.set_embedding_identity("other-model:64").unwrap();

        let report = u.doctor().unwrap();
        let check = report
            .checks
            .iter()
            .find(|c| c.name == "Embedding identity")
            .expect("identity check present");
        assert!(
            matches!(check.status, crate::DoctorStatus::Error),
            "mismatch must be an ERROR: {:?}",
            check.detail
        );
        assert!(check.detail.contains("other-model:64"));
        assert!(check.detail.contains("repair --reembed --force"));
    }

    /// `uteke doctor` embeds nothing, so it has to build the embedder itself to
    /// see that the model changed.
    #[cfg(feature = "onnx")]
    #[test]
    fn doctor_compares_before_anything_was_embedded() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("u.db");
        let other = crate::test_support::open_keyword();
        let id = other.remember("one", &[], None, None).unwrap();
        let mut row = other.get_by_id(&id).unwrap().unwrap();
        row.embedding = vec![0.1; 768];
        let u = crate::Uteke::open(&db).unwrap();
        u.store.insert(&row).unwrap();
        u.store.set_embedding_identity("other-model:768").unwrap();
        drop(u);
        let report = crate::Uteke::open(&db).unwrap().doctor().unwrap();
        let check = report
            .checks
            .iter()
            .find(|c| c.name == "Embedding identity")
            .unwrap();
        assert!(
            matches!(check.status, crate::DoctorStatus::Error),
            "{}",
            check.detail
        );
    }

    #[test]
    fn doctor_reports_matching_identity_as_ok() {
        let (emb, _seen) = RecordingEmbedder::new();
        let u = open_with_embedder(Box::new(emb));
        u.remember("one", &[], None, None).unwrap();

        let report = u.doctor().unwrap();
        let check = report
            .checks
            .iter()
            .find(|c| c.name == "Embedding identity")
            .expect("identity check present");
        assert!(matches!(check.status, crate::DoctorStatus::Ok));
    }

    #[test]
    fn doctor_flags_long_entries_over_the_context_estimate() {
        let (emb, _seen) = RecordingEmbedder::new();
        let u = open_with_embedder(Box::new(emb));
        u.remember("short", &[], None, None).unwrap();
        let long_text = "x".repeat(8_000);
        u.remember(&long_text, &[], None, None).unwrap();

        let report = u.doctor().unwrap();
        let check = report
            .checks
            .iter()
            .find(|c| c.name == "Long entries (context)")
            .expect("long-entry check present");
        assert!(matches!(check.status, crate::DoctorStatus::Warn));
        assert!(
            check.detail.contains('1'),
            "≈1 long entry: {}",
            check.detail
        );
    }

    /// Fails its `fail_on`-th embed call (1-based), succeeds everywhere else —
    /// so a force pass can be made to fail mid-way with old vectors surviving.
    struct FailNthEmbedder {
        fail_on: usize,
        calls: std::sync::Mutex<usize>,
    }

    impl crate::embed::Embedder for FailNthEmbedder {
        fn embed(&self, text: &str) -> Result<Vec<f32>, crate::Error> {
            let mut calls = self.calls.lock().unwrap();
            *calls += 1;
            if *calls == self.fail_on {
                return Err(crate::Error::embed_msg("injected mid-pass failure"));
            }
            // Content-derived so distinct texts get distinct vectors; uniform
            // vectors would cosine-match 1.0 and trip the 0.92 dedup gate,
            // collapsing the second remember into the first.
            let sum: u32 = text.bytes().map(u32::from).sum();
            Ok((0..64).map(|i| ((i as u32 + sum) % 7) as f32).collect())
        }
        fn dims(&self) -> usize {
            64
        }
        fn max_seq_len(&self) -> usize {
            128
        }
        fn name(&self) -> &str {
            "recording-test-embedder"
        }
    }

    #[test]
    fn force_pass_with_a_failed_row_does_not_stamp() {
        let u = open_with_embedder(Box::new(FailNthEmbedder {
            fail_on: 3, // remember, remember, then the FIRST force re-embed fails
            calls: std::sync::Mutex::new(0),
        }));
        u.remember("one", &[], None, None).unwrap();
        u.remember("two", &[], None, None).unwrap();
        u.store.set_embedding_identity("other-model:64").unwrap();

        let report = u
            .reembed_missing_with(ReembedOptions {
                limit: None,
                pause: Duration::ZERO,
                force: true,
            })
            .unwrap();

        assert_eq!(
            (report.reembedded, report.failed, report.remaining),
            (1, 1, 0),
            "one vector rewritten, one re-embed failed, all rows attempted"
        );
        assert_eq!(
            u.store.embedding_identity().unwrap().as_deref(),
            Some("other-model:64"),
            "a pass with a failed row must NOT stamp (the failed row keeps its old vector)"
        );
    }
}
