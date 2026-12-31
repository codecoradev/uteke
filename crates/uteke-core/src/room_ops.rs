//! Room-based collaborative memory operations.

use crate::error::Error;
use crate::memory::types::{Memory, RecallStrategy, SearchResult};
use crate::memory::{Room, RoomDocument, RoomStats, RoomSummary};
use crate::operations::RememberOutcome;

/// What a room write did ([`crate::Uteke::remember_in_room_reporting`]).
#[derive(Debug, Clone)]
pub struct RoomRememberOutcome {
    /// The stored memory.
    pub outcome: RememberOutcome,
    /// True when the room did not exist and this write created it.
    pub room_created: bool,
    /// The `category:title` naming warning (#1715, stage 1): set only when this
    /// write created the room and its id is not of that shape.
    pub room_warning: Option<String>,
}

impl crate::Uteke {
    /// Attach to each hit the rooms its memory belongs to (#1703).
    ///
    /// One id-scoped query for the whole slice. Call it on the FINAL result
    /// list, after the recall cache and after any cut to `limit`: the cache
    /// would otherwise keep reporting a membership that has since changed, and
    /// a cut list is cheaper to look up. Ranking and scores are never touched.
    pub fn attach_rooms(&self, results: &mut [SearchResult]) -> Result<(), Error> {
        let ids: Vec<String> = results.iter().map(|r| r.memory.id.clone()).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        if refs.is_empty() {
            return Ok(());
        }
        let map = self.store.room_refs_for_memories(&refs)?;
        for result in results.iter_mut() {
            result.rooms = map.get(&result.memory.id).cloned().unwrap_or_default();
        }
        Ok(())
    }

    /// [`Self::attach_rooms`] for `recall --explain` results.
    pub fn attach_rooms_explained(
        &self,
        results: &mut [crate::recall_explain::ExplainedRecall],
    ) -> Result<(), Error> {
        let mut hits: Vec<SearchResult> = results.iter().map(|e| e.result.clone()).collect();
        self.attach_rooms(&mut hits)?;
        for (item, hit) in results.iter_mut().zip(hits) {
            item.result.rooms = hit.rooms;
        }
        Ok(())
    }

    /// [`Self::attach_rooms`] for unified results: only the memory-typed items
    /// (a document has no rooms) are looked up.
    pub fn attach_rooms_unified(
        &self,
        results: &mut [crate::memory::types::UnifiedSearchResult],
    ) -> Result<(), Error> {
        let ids: Vec<String> = results.iter().filter_map(|r| r.memory_id.clone()).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        if refs.is_empty() {
            return Ok(());
        }
        let map = self.store.room_refs_for_memories(&refs)?;
        for result in results.iter_mut() {
            if let Some(id) = &result.memory_id {
                result.rooms = map.get(id).cloned().unwrap_or_default();
            }
        }
        Ok(())
    }

    /// Create a new room for collaborative memory. With `[rooms]
    /// require_category_title` on, an id that is not of the form
    /// `category:title` is refused ([`Error::InvalidRoomId`], #1715 stage 3).
    pub fn create_room(
        &self,
        room_id: &str,
        title: Option<&str>,
        namespace: &str,
    ) -> Result<(), Error> {
        crate::room_naming::check_new_room_id(room_id, self.room_naming_settings())?;
        self.store.create_room(room_id, title, namespace)
    }

    /// The canonical id of a room: an alias (the old id of a renamed room,
    /// #1714) gives the room it points to, any other id comes back unchanged.
    /// Surfaces use it to answer with the canonical id whatever id was sent.
    /// A failed lookup returns the id as given (it can only fail on a broken
    /// store, which the operation itself reports).
    pub fn canonical_room_id(&self, room_id: &str) -> String {
        self.store
            .canonical_room(room_id)
            .unwrap_or_else(|_| room_id.to_string())
    }

    /// Get a room by ID.
    pub fn get_room(&self, room_id: &str) -> Result<Option<Room>, Error> {
        self.store.get_room(room_id)
    }

    /// List rooms for a namespace (or all rooms if namespace is None).
    pub fn list_rooms(&self, namespace: Option<&str>) -> Result<Vec<Room>, Error> {
        self.store.list_rooms(namespace)
    }

    /// Get statistics about a room.
    pub fn room_stats(&self, room_id: &str) -> Result<Option<RoomStats>, Error> {
        self.store.room_stats(room_id)
    }

    /// Store a memory and link it to a room.
    /// Dual-write: memory is stored in the agent's namespace AND linked to the room.
    #[allow(clippy::too_many_arguments)]
    pub fn remember_in_room(
        &self,
        content: &str,
        tags: &[&str],
        metadata: Option<serde_json::Value>,
        namespace: Option<&str>,
        memory_type: &str,
        room_id: &str,
        author: &str,
    ) -> Result<RememberOutcome, Error> {
        self.remember_in_room_reporting(
            content,
            tags,
            metadata,
            namespace,
            memory_type,
            room_id,
            author,
        )
        .map(|w| w.outcome)
    }

    /// [`Self::remember_in_room`], also reporting whether the write created the
    /// room. A room created this way gets the same `category:title` naming
    /// warning as `room create` (#1715, stage 1); a write into a room that
    /// already exists (or into an alias of one, #1714) is never warned.
    #[allow(clippy::too_many_arguments)]
    pub fn remember_in_room_reporting(
        &self,
        content: &str,
        tags: &[&str],
        metadata: Option<serde_json::Value>,
        namespace: Option<&str>,
        memory_type: &str,
        room_id: &str,
        author: &str,
    ) -> Result<RoomRememberOutcome, Error> {
        // A room this write would create is a new canonical id: with the shape
        // required (#1715 stage 3) it is refused BEFORE the memory is stored, so
        // a refused write leaves nothing behind.
        if self.store.get_room(room_id)?.is_none() {
            crate::room_naming::check_new_room_id(room_id, self.room_naming_settings())?;
        }
        // Store the memory normally (lazy-loads embedder if needed),
        // keeping the honest embedding status (#1273).
        let outcome =
            self.remember_typed_detailed(content, tags, metadata, namespace, memory_type)?;
        let memory_id = outcome.id.clone();

        // Ensure room exists (auto-create if needed)
        let room_created = self.store.get_room(room_id)?.is_none();
        if room_created {
            let ns = namespace.unwrap_or(crate::memory::types::DEFAULT_NAMESPACE);
            self.store.create_room(room_id, None, ns)?;
        }

        // Link memory to room
        self.store
            .link_memory_to_room(room_id, &memory_id, author, "participant")?;

        let room_warning = if room_created {
            crate::room_naming::room_id_warning(room_id)
        } else {
            None
        };
        Ok(RoomRememberOutcome {
            outcome,
            room_created,
            room_warning,
        })
    }

    /// Recall all memories in a room (cross-namespace).
    /// Optionally filter by author.
    pub fn recall_room(
        &self,
        room_id: &str,
        author: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Memory>, Error> {
        self.store.recall_room(room_id, author, limit)
    }

    /// Recall all memories in a room, optionally filtered by author AND/OR
    /// namespace (#1288). `namespace = None` keeps the cross-namespace default.
    pub fn recall_room_scoped(
        &self,
        room_id: &str,
        author: Option<&str>,
        namespace: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Memory>, Error> {
        self.store
            .recall_room_scoped(room_id, author, namespace, limit)
    }

    /// [`Self::recall_room`] as the room was at `point_in_time` (#1598): the
    /// memories that existed then, those deprecated after it included, oldest
    /// link first. `limit` 0 = all.
    pub fn recall_room_at_time(
        &self,
        room_id: &str,
        author: Option<&str>,
        limit: usize,
        point_in_time: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<Memory>, Error> {
        let mut memories: Vec<Memory> = self
            .store
            .room_memories_at_time(room_id, author, point_in_time)?
            .into_iter()
            .filter(|m| crate::operations::memory_existed_at(m, point_in_time))
            .collect();
        if limit > 0 {
            memories.truncate(limit);
        }
        Ok(memories)
    }

    /// [`Self::recall_room_semantic`] as the room was at `point_in_time`
    /// (#1598). The live room memories are ranked as usual and filtered by
    /// [`crate::operations::memory_existed_at`]; the room memories deprecated
    /// after the instant (their vector left the index) are scored by cosine
    /// similarity against the embedding kept in the row, with the hot boost,
    /// and merged by score. `limit` 0 = all.
    pub fn recall_room_semantic_at_time(
        &self,
        room_id: &str,
        query: &str,
        limit: usize,
        author: Option<&str>,
        min_score: f32,
        point_in_time: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<SearchResult>, Error> {
        let mut results: Vec<SearchResult> = self
            .recall_room_semantic_filtered(room_id, query, 0, author, min_score, None)?
            .into_iter()
            .filter(|sr| crate::operations::memory_existed_at(&sr.memory, point_in_time))
            .collect();
        let retired: Vec<Memory> = self
            .store
            .room_memories_at_time(room_id, author, point_in_time)?
            .into_iter()
            .filter(|m| m.deprecated && !m.embedding.is_empty())
            .filter(|m| crate::operations::memory_existed_at(m, point_in_time))
            .collect();
        if !retired.is_empty() {
            let query_embedding = self.embed(query)?;
            for memory in retired {
                if memory.embedding.len() != query_embedding.len() {
                    continue;
                }
                let similarity =
                    crate::consolidate::cosine_similarity(&query_embedding, &memory.embedding)
                        .clamp(0.0, 1.0);
                let score = self.hot_boosted(&memory, similarity);
                if min_score > 0.0 && score < min_score {
                    continue;
                }
                results.push(SearchResult {
                    memory,
                    score,
                    similarity: Some(similarity),
                    rooms: Vec::new(),
                });
            }
        }
        results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if limit > 0 {
            results.truncate(limit);
        }
        self.attach_rooms(&mut results)?;
        Ok(results)
    }

    /// Semantic recall within room context using hybrid search (vector + FTS5).
    ///
    /// Returns room memories ranked by relevance to query, with scores.
    ///
    /// Algorithm (two-stage, bounded):
    /// 1. **Primary**: hybrid search with adaptive bounded limit, post-filter to room IDs.
    /// 2. **Fallback**: if primary returns fewer room memories than the room contains,
    ///    load remaining room memories directly and score them with cosine similarity
    ///    against the query embedding. This guarantees complete room coverage without
    ///    unbounded global fetch (#894 follow-up).
    pub fn recall_room_semantic(
        &self,
        room_id: &str,
        query: &str,
        limit: usize,
        author: Option<&str>,
        min_score: f32,
    ) -> Result<Vec<SearchResult>, Error> {
        self.recall_room_semantic_filtered(room_id, query, limit, author, min_score, None)
    }

    /// [`Self::recall_room_semantic`] with an optional tag filter.
    ///
    /// `min_score` is compared with the score each result carries: the hybrid
    /// search score for memories found by search, and the raw cosine
    /// similarity for room memories rescued by the #894 fallback. The two are
    /// similarity-like but not guaranteed to share a scale (#1391), so treat
    /// small thresholds as a coarse floor rather than an exact cut.
    ///
    /// `tags` keeps a memory when it carries AT LEAST ONE of the given tags
    /// (same semantics as the tag filter of `recall`). The filter runs before
    /// the final truncation, so `limit` counts matching memories.
    pub fn recall_room_semantic_filtered(
        &self,
        room_id: &str,
        query: &str,
        limit: usize,
        author: Option<&str>,
        min_score: f32,
        tags: Option<&[&str]>,
    ) -> Result<Vec<SearchResult>, Error> {
        // 1. Get room memory IDs (cheap — IDs only)
        let room_ids = self.store.get_room_memory_ids(room_id, author)?;
        if room_ids.is_empty() {
            return Ok(Vec::new());
        }
        let room_size = room_ids.len();
        let id_set: std::collections::HashSet<String> = room_ids.into_iter().collect();

        // 2. Adaptive bounded fetch_limit.
        //
        // Scale with room size (×10 gives generous over-fetch for post-filter)
        // and caller limit (×5). Hard cap at MAX_ROOM_FETCH prevents unbounded
        // scans on large databases (50K+ memories).
        const MAX_ROOM_FETCH: usize = 5_000;
        let effective_limit = if limit == 0 { 1000 } else { limit };
        let total_memories = self.store.count_all_memories()?;
        let fetch_limit = (room_size * 10)
            .max(effective_limit * 5)
            .min(total_memories)
            .min(MAX_ROOM_FETCH);

        // 3. Primary: hybrid search → post-filter to room IDs
        let hybrid_results = self.recall_hybrid(
            query,
            fetch_limit,
            None, // no tag filter
            None, // no namespace filter — rooms are cross-namespace
            RecallStrategy::Hybrid,
            0.0,
        )?;

        let mut results: Vec<SearchResult> = hybrid_results
            .into_iter()
            .filter(|sr| id_set.contains(&sr.memory.id))
            .collect();

        // 4. Fallback: if hybrid missed some room memories, score them directly.
        //
        // This happens when room memories rank below the fetch_limit boundary in
        // global search (e.g. small room in a large DB — the original #894 bug).
        // We embed the query and compute cosine similarity for the missing IDs.
        let found_ids: std::collections::HashSet<&str> =
            results.iter().map(|sr| sr.memory.id.as_str()).collect();
        let mut missing_ids: Vec<&str> = id_set
            .iter()
            .filter(|id| !found_ids.contains(id.as_str()))
            .map(|s| s.as_str())
            .collect();
        // Out of a hash set: sorted, so equal scores keep one order.
        missing_ids.sort_unstable();

        if !missing_ids.is_empty() {
            // Batch-fetch all missing room memories in one query (eliminates N+1).
            let missing_memories: Vec<_> = self
                .store
                .get_by_ids(&missing_ids)?
                .into_iter()
                .filter(|m| !m.deprecated)
                .collect();

            if !missing_memories.is_empty() {
                // Embed query and score each missing memory by cosine similarity.
                let query_emb = self.embed(query)?;

                for mem in missing_memories {
                    let score = crate::consolidate::cosine_similarity(&query_emb, &mem.embedding);
                    results.push(SearchResult {
                        memory: mem,
                        score,
                        similarity: Some(score.clamp(0.0, 1.0)),
                        rooms: Vec::new(),
                    });
                }
            }
        }

        // 5. Apply min_score and tag filters
        if min_score > 0.0 {
            results.retain(|sr| sr.score >= min_score);
        }
        if let Some(filter) = tags.filter(|t| !t.is_empty()) {
            results.retain(|sr| {
                filter
                    .iter()
                    .any(|ft| sr.memory.tags.iter().any(|t| t == ft))
            });
        }

        // 6. Sort by score descending
        results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // 7. Truncate to limit (0 = return all, no truncation)
        if limit > 0 {
            results.truncate(limit);
        }

        // 8. The rooms of the survivors (#1703): after the cut, one query.
        self.attach_rooms(&mut results)?;
        Ok(results)
    }

    /// Room recall packed into a character budget (#1335): the room
    /// counterpart of `recall_unified_packed`. Rank order is preserved.
    ///
    /// `exclude_ids` are memory ids already injected this turn. They are
    /// removed BEFORE `limit` is applied (#1391), so `limit` counts memories
    /// that can actually be selected; the excluded hits are still reported in
    /// `skipped` with reason `excluded`.
    #[allow(clippy::too_many_arguments)]
    pub fn recall_room_packed(
        &self,
        room_id: &str,
        query: &str,
        limit: usize,
        author: Option<&str>,
        min_score: f32,
        tags: Option<&[&str]>,
        budget_chars: usize,
        exclude_ids: &[String],
    ) -> Result<crate::pack_mode::ContextPack, Error> {
        // limit 0 = every match, so exclusion cannot starve the result.
        let (excluded, mut kept): (Vec<_>, Vec<_>) = self
            .recall_room_semantic_filtered(room_id, query, 0, author, min_score, tags)?
            .into_iter()
            .partition(|sr| exclude_ids.iter().any(|x| x == &sr.memory.id));
        if limit > 0 {
            kept.truncate(limit);
        }
        let unified: Vec<crate::memory::types::UnifiedSearchResult> = kept
            .iter()
            .chain(excluded.iter())
            .map(crate::memory::types::UnifiedSearchResult::from_memory_result)
            .collect();
        Ok(crate::pack_mode::pack_context(
            unified,
            budget_chars,
            exclude_ids,
        ))
    }

    /// Delete a room (unlink-only).
    /// Returns the number of memory links removed; memories and documents
    /// themselves are NOT deleted — they remain in their namespaces.
    pub fn delete_room(&self, room_id: &str) -> Result<usize, Error> {
        self.store.delete_room(room_id)
    }

    /// Rename a room: the registry row and every member/document link move
    /// in ONE transaction (#1202). Namespace, title, and description are
    /// preserved. Errors when the room is missing or the target ID is taken.
    pub fn rename_room(&self, old_id: &str, new_id: &str) -> Result<Room, Error> {
        // The target becomes a new canonical id (#1715 stage 3); the old id
        // stays valid as an alias whatever its shape.
        crate::room_naming::check_new_room_id(new_id, self.room_naming_settings())?;
        self.store.rename_room(old_id, new_id)
    }

    /// Update a room's title and/or description (#1202). `None` fields are
    /// left unchanged. Returns the updated room, or `None` when the room
    /// does not exist.
    pub fn update_room(
        &self,
        room_id: &str,
        title: Option<&str>,
        description: Option<&str>,
    ) -> Result<Option<Room>, Error> {
        self.store.update_room(room_id, title, description)
    }

    /// Move a memory from one room to another (#1202), preserving the link's
    /// author/role/joined_at provenance. Returns `Ok(0)` when the memory is
    /// not a member of `from_room`, `Ok(1)` on success. The target room must
    /// exist; namespace stays untouched (no recall-cache impact).
    pub fn move_memory_to_room(
        &self,
        memory_id: &str,
        from_room: &str,
        to_room: &str,
    ) -> Result<usize, Error> {
        self.store
            .move_memory_to_room(memory_id, from_room, to_room)
    }

    /// Replace every room link of a memory with a single link to `to_room`, all
    /// or nothing (#1854). It keeps the author, role and date of the memory's
    /// oldest link. `Ok(false)` when the memory is in no room, or already in
    /// that room only; `NotFound` when the room does not exist.
    pub fn move_memory_to_room_exclusive(
        &self,
        memory_id: &str,
        to_room: &str,
    ) -> Result<bool, Error> {
        self.store.move_memory_to_room_exclusive(memory_id, to_room)
    }

    /// Add an existing memory (full id) to a room without copying it (#1589).
    /// `NotFound` when the room or the memory does not exist; linking twice is
    /// not an error and returns `Ok(false)`.
    pub fn add_memory_to_room(
        &self,
        memory_id: &str,
        room_id: &str,
        author: &str,
    ) -> Result<bool, Error> {
        self.store.add_memory_to_room(memory_id, room_id, author)
    }

    /// Generate a summary of room discussion (topic clustering, no LLM needed).
    /// Enriched with embedding-distance semantic segments (#1088) when
    /// embeddings exist — these are the batching units for future
    /// segment-level LLM consolidation.
    pub fn room_summary(&self, room_id: &str) -> Result<Option<RoomSummary>, Error> {
        let mut summary = match self.store.room_summary(room_id)? {
            Some(s) => s,
            None => return Ok(None),
        };
        if summary.total_memories > 0 && summary.segments.is_none() {
            // Segment only when embeddings are present; otherwise keep None.
            let memories = self.store.recall_room(room_id, None, 0)?;
            if memories.iter().any(|m| !m.embedding.is_empty()) {
                let segmentation = self.room_segments_inner(room_id, &memories, 0.45, 12, 3)?;
                summary.segments = Some(segmentation.segments);
            }
        }
        Ok(Some(summary))
    }

    /// Get room summary with referenced documents populated.
    pub fn room_summary_with_docs(&self, room_id: &str) -> Result<Option<RoomSummary>, Error> {
        self.store.room_summary_with_docs(room_id)
    }

    /// Generate a structured summary document from room memories.
    /// API endpoint: POST /room/summary (#735)
    pub fn room_summary_document(&self, room_id: &str) -> Result<Option<RoomDocument>, Error> {
        self.store.room_summary_document(room_id)
    }

    // ── Room ↔ Document junction (v15, #689) ─────────────────────────────

    /// Link a document to a room. No-op if already linked.
    pub fn room_add_document(&self, room_id: &str, doc_slug: &str) -> Result<(), Error> {
        self.store.room_add_document(room_id, doc_slug)
    }

    /// Unlink a document from a room.
    pub fn room_remove_document(&self, room_id: &str, doc_slug: &str) -> Result<(), Error> {
        self.store.room_remove_document(room_id, doc_slug)
    }

    /// List document slugs linked to a room.
    pub fn room_list_documents(&self, room_id: &str) -> Result<Vec<String>, Error> {
        self.store.room_list_documents(room_id)
    }

    /// List room IDs that have a given document linked.
    pub fn document_list_rooms(&self, doc_slug: &str) -> Result<Vec<String>, Error> {
        self.store.document_list_rooms(doc_slug)
    }
}

#[cfg(test)]
mod tests {

    /// Create an Uteke instance backed by an in-memory store.
    /// The embedder is lazy-loaded on first use, so tests that only
    /// exercise CRUD methods (no embedding) don't need the ONNX model.
    fn open_in_memory() -> crate::Uteke {
        crate::test_support::open_keyword()
    }

    // ── Room CRUD ──────────────────────────────────────────────────

    #[test]
    fn create_and_get_room() {
        let uteke = open_in_memory();
        uteke
            .create_room("room-1", Some("Test"), "default")
            .unwrap();
        let room = uteke.get_room("room-1").unwrap().unwrap();
        assert_eq!(room.id, "room-1");
        assert_eq!(room.title, Some("Test".to_string()));
        assert_eq!(room.namespace, "default");
    }

    #[test]
    fn list_rooms_with_namespace_filter() {
        let uteke = open_in_memory();
        uteke.create_room("r1", None, "ns-a").unwrap();
        uteke.create_room("r2", None, "ns-b").unwrap();
        uteke.create_room("r3", None, "ns-a").unwrap();

        let all = uteke.list_rooms(None).unwrap();
        assert_eq!(all.len(), 3);

        let filtered = uteke.list_rooms(Some("ns-a")).unwrap();
        assert_eq!(filtered.len(), 2);
    }

    #[test]
    fn delete_room() {
        let uteke = open_in_memory();
        uteke.create_room("del", None, "default").unwrap();
        uteke.delete_room("del").unwrap();
        assert!(uteke.get_room("del").unwrap().is_none());
    }

    #[test]
    fn room_stats() {
        let uteke = open_in_memory();
        uteke
            .create_room("stats-room", Some("Stats"), "default")
            .unwrap();

        // No memories linked
        let stats = uteke.room_stats("stats-room").unwrap().unwrap();
        assert_eq!(stats.memory_count, 0);
        assert_eq!(stats.title, Some("Stats".to_string()));

        // Nonexistent room → None
        assert!(uteke.room_stats("nope").unwrap().is_none());
    }

    #[test]
    fn room_summary_empty() {
        let uteke = open_in_memory();
        uteke.create_room("sum-empty", None, "default").unwrap();

        let summary = uteke.room_summary("sum-empty").unwrap().unwrap();
        assert_eq!(summary.total_memories, 0);
        assert!(summary.clusters.is_empty());
    }

    #[test]
    fn room_summary_with_memories() {
        let uteke = open_in_memory();
        uteke
            .remember_in_room(
                "Architecture decision",
                &["arch"],
                None,
                None,
                "decision",
                "sum-pop",
                "alice",
            )
            .unwrap();

        let summary = uteke.room_summary("sum-pop").unwrap().unwrap();
        assert_eq!(summary.total_memories, 1);
        assert_eq!(summary.recent_decisions.len(), 1);
        assert!(summary.recent_decisions[0].contains("Architecture decision"));
    }

    #[test]
    fn room_document() {
        let uteke = open_in_memory();
        uteke
            .create_room("doc-room", Some("Doc"), "default")
            .unwrap();

        // Empty room → no sections
        let doc = uteke.room_summary_document("doc-room").unwrap().unwrap();
        assert!(doc.sections.is_empty());
    }

    #[test]
    fn room_document_with_memories() {
        let uteke = open_in_memory();
        uteke
            .remember_in_room("Some fact", &[], None, None, "fact", "doc-room", "bob")
            .unwrap();

        let doc = uteke.room_summary_document("doc-room").unwrap().unwrap();
        assert_eq!(doc.room_id, "doc-room");
        assert_eq!(doc.sections.len(), 1); // Research & Facts
    }
    #[test]
    fn room_document_nonexistent_returns_none() {
        let uteke = open_in_memory();
        assert!(uteke.room_summary_document("nope").unwrap().is_none());
    }

    #[test]
    fn count_all_memories_empty() {
        let uteke = open_in_memory();
        assert_eq!(uteke.store.count_all_memories().unwrap(), 0);
    }

    #[test]
    fn count_all_memories_with_data() {
        let uteke = open_in_memory();
        uteke
            .remember_in_room("Fact one", &[], None, None, "fact", "r", "a")
            .unwrap();
        uteke
            .remember_in_room("Fact two", &[], None, None, "fact", "r", "a")
            .unwrap();
        assert_eq!(uteke.store.count_all_memories().unwrap(), 2);
    }

    /// Regression test for #894: semantic room recall must return results
    /// even when the room has few memories in a large database.
    /// The old fixed cap of 200 caused small rooms to return zero.
    #[test]
    fn recall_room_semantic_small_room_large_db() {
        let uteke = open_in_memory();

        // Fill DB with 30+ unrelated memories to ensure the room's memories
        // are a small fraction of the total. The old fixed cap of 200 would
        // miss them; the new dynamic fetch_limit scales to total_memories.
        for i in 0..30 {
            uteke
                .remember(
                    &format!("Noise memory number {i} about weather and cooking"),
                    &[],
                    None,
                    Some("noise-ns"),
                )
                .unwrap();
        }

        // Create a small room with 2 memories
        uteke
            .remember_in_room(
                "Rust is a systems programming language",
                &[],
                None,
                None,
                "fact",
                "small-room",
                "alice",
            )
            .unwrap();
        uteke
            .remember_in_room(
                "Rust uses ownership for memory safety",
                &[],
                None,
                None,
                "fact",
                "small-room",
                "alice",
            )
            .unwrap();

        // Semantic recall must find room memories despite small room size
        let results = uteke
            .recall_room_semantic("small-room", "Rust programming", 10, None, 0.0)
            .unwrap();
        assert!(
            !results.is_empty(),
            "small room must return semantic results (#894)"
        );
        assert!(results.iter().any(|r| r.memory.content.contains("Rust")));
    }

    // ── Room recall filters + packing (#1335) ───────────────────────

    use crate::test_support::open_keyword;

    /// Room "r1" with three memories: m1 (best match for "alpha beta"),
    /// m2 (shares "alpha"), m3 (unrelated). Tags: m1 t-a, m2 t-b, m3 t-a+t-b.
    fn seeded_room() -> (crate::Uteke, [String; 3]) {
        let u = open_keyword();
        u.create_room("r1", Some("Room one"), "default").unwrap();
        let mut ids = Vec::new();
        for (content, tags) in [
            ("alpha beta gamma delta", &["t-a"][..]),
            ("alpha epsilon zeta eta", &["t-b"][..]),
            ("omega sigma tau upsilon", &["t-a", "t-b"][..]),
        ] {
            let out = u
                .remember_in_room(content, tags, None, Some("default"), "fact", "r1", "alice")
                .unwrap();
            ids.push(out.id);
        }
        let [a, b, c]: [String; 3] = ids.try_into().unwrap();
        (u, [a, b, c])
    }

    #[test]
    #[serial_test::serial]
    fn room_recall_ranks_the_best_match_first() {
        let (u, [m1, ..]) = seeded_room();
        let res = u
            .recall_room_semantic_filtered("r1", "alpha beta", 10, None, 0.0, None)
            .unwrap();
        assert!(res.len() >= 2, "fixture must return several results");
        assert_eq!(res[0].memory.id, m1);
    }

    #[test]
    #[serial_test::serial]
    fn room_recall_min_score_drops_weaker_results() {
        let (u, [m1, ..]) = seeded_room();
        let all = u
            .recall_room_semantic_filtered("r1", "alpha beta", 10, None, 0.0, None)
            .unwrap();
        let (s0, s1) = (all[0].score, all[1].score);
        assert!(s0 > s1, "need a gap between the first two scores");
        let thr = (s0 + s1) / 2.0;
        let kept = u
            .recall_room_semantic_filtered("r1", "alpha beta", 10, None, thr, None)
            .unwrap();
        assert!(!kept.is_empty() && kept.iter().all(|r| r.score >= thr));
        assert_eq!(kept[0].memory.id, m1);
        assert!(kept.len() < all.len());
    }

    #[test]
    #[serial_test::serial]
    fn room_recall_tag_filter_is_any_of_and_applies_before_limit() {
        let (u, [m1, m2, m3]) = seeded_room();
        let ids = |res: Vec<crate::memory::types::SearchResult>| -> Vec<String> {
            res.into_iter().map(|r| r.memory.id).collect()
        };
        // t-b: m2 and m3, never m1
        let got = ids(u
            .recall_room_semantic_filtered("r1", "alpha beta", 10, None, 0.0, Some(&["t-b"]))
            .unwrap());
        assert!(
            got.contains(&m2) && got.contains(&m3) && !got.contains(&m1),
            "{got:?}"
        );
        // limit counts MATCHING memories: asking for 1 with t-b still returns one
        let one = u
            .recall_room_semantic_filtered("r1", "alpha beta", 1, None, 0.0, Some(&["t-b"]))
            .unwrap();
        assert_eq!(one.len(), 1);
        assert_ne!(one[0].memory.id, m1);
        // several tags = any of them
        let any = ids(u
            .recall_room_semantic_filtered(
                "r1",
                "alpha beta",
                10,
                None,
                0.0,
                Some(&["t-a", "nonexistent"]),
            )
            .unwrap());
        assert!(
            any.contains(&m1) && any.contains(&m3) && !any.contains(&m2),
            "{any:?}"
        );
        // empty filter = no filter
        let none = u
            .recall_room_semantic_filtered("r1", "alpha beta", 10, None, 0.0, Some(&[]))
            .unwrap();
        assert!(none.len() >= 3);
    }

    #[test]
    #[serial_test::serial]
    fn room_recall_packed_respects_budget_and_exclude_ids_and_reports_ids() {
        let (u, [m1, m2, _m3]) = seeded_room();
        // each item costs content (~23 chars) + 24 overhead = ~47; budget 60 fits one
        let pack = u
            .recall_room_packed("r1", "alpha beta", 10, None, 0.0, None, 60, &[])
            .unwrap();
        assert_eq!(pack.selected.len(), 1);
        assert_eq!(pack.selected[0].memory_id.as_deref(), Some(m1.as_str()));
        assert!(pack.skipped.iter().all(|s| s.reason == "budget"));
        assert!(pack.budget_used <= 60 && pack.budget_chars == 60);

        // exclude the best match: it is reported as skipped(excluded) and the
        // next one is packed instead
        let pack = u
            .recall_room_packed(
                "r1",
                "alpha beta",
                10,
                None,
                0.0,
                None,
                60,
                std::slice::from_ref(&m1),
            )
            .unwrap();
        assert_eq!(pack.selected.len(), 1);
        assert_eq!(pack.selected[0].memory_id.as_deref(), Some(m2.as_str()));
        assert!(
            pack.skipped
                .iter()
                .any(|s| s.reason == "excluded" && s.memory_id.as_deref() == Some(m1.as_str()))
        );
    }

    #[test]
    #[serial_test::serial]
    fn room_recall_packed_limit_counts_only_non_excluded_hits() {
        let (u, [m1, m2, _m3]) = seeded_room();
        // limit 1 with the best hit excluded must still yield the next one (#1391)
        let pack = u
            .recall_room_packed(
                "r1",
                "alpha beta",
                1,
                None,
                0.0,
                None,
                4000,
                std::slice::from_ref(&m1),
            )
            .unwrap();
        assert_eq!(pack.selected.len(), 1);
        assert_eq!(pack.selected[0].memory_id.as_deref(), Some(m2.as_str()));
        assert!(
            pack.skipped
                .iter()
                .any(|s| s.reason == "excluded" && s.memory_id.as_deref() == Some(m1.as_str()))
        );

        // everything excluded: nothing selected, but `skipped` explains why
        let all: Vec<String> = u
            .recall_room_semantic_filtered("r1", "alpha beta", 0, None, 0.0, None)
            .unwrap()
            .into_iter()
            .map(|r| r.memory.id)
            .collect();
        let pack = u
            .recall_room_packed("r1", "alpha beta", 1, None, 0.0, None, 4000, &all)
            .unwrap();
        assert!(pack.selected.is_empty());
        assert!(!pack.skipped.is_empty());
        assert!(pack.skipped.iter().all(|s| s.reason == "excluded"));
    }

    #[test]
    #[serial_test::serial]
    fn room_recall_semantic_wrapper_matches_the_filtered_call() {
        let (u, [m1, ..]) = seeded_room();
        let plain = u
            .recall_room_semantic("r1", "alpha beta", 10, None, 0.0)
            .unwrap();
        let filtered = u
            .recall_room_semantic_filtered("r1", "alpha beta", 10, None, 0.0, None)
            .unwrap();
        assert!(!plain.is_empty());
        assert_eq!(plain[0].memory.id, m1);
        let ids = |v: &[crate::memory::types::SearchResult]| -> Vec<String> {
            v.iter().map(|r| r.memory.id.clone()).collect()
        };
        assert_eq!(ids(&plain), ids(&filtered));
    }

    #[test]
    #[serial_test::serial]
    fn room_recall_packed_limit_zero_means_every_match() {
        let (u, _ids) = seeded_room();
        let all = u
            .recall_room_semantic_filtered("r1", "alpha beta", 0, None, 0.0, None)
            .unwrap()
            .len();
        assert!(all >= 3, "fixture has three memories, got {all}");
        let pack = u
            .recall_room_packed("r1", "alpha beta", 0, None, 0.0, None, 100_000, &[])
            .unwrap();
        assert_eq!(pack.selected.len(), all);
        // limit 1 still caps the selection
        let one = u
            .recall_room_packed("r1", "alpha beta", 1, None, 0.0, None, 100_000, &[])
            .unwrap();
        assert_eq!(one.selected.len(), 1);
    }

    // ── Room rename / update / memory room-move (#1202) ─────────────

    /// Embedder-less engine — these ops never touch embeddings, and CI has
    /// no ONNX runtime (same pattern as operations::namespace_management_tests).
    fn open_no_embedder() -> crate::Uteke {
        crate::Uteke::open_with_backend(":memory:", None).unwrap()
    }

    #[test]
    fn rename_room_moves_registry_and_links() {
        let uteke = open_no_embedder();
        uteke
            .create_room("old-room", Some("Old"), "default")
            .unwrap();
        let m1 = uteke.remember("m one", &[], None, Some("default")).unwrap();
        let m2 = uteke.remember("m two", &[], None, Some("default")).unwrap();
        uteke
            .store
            .link_memory_to_room("old-room", &m1, "alice", "participant")
            .unwrap();
        uteke
            .store
            .link_memory_to_room("old-room", &m2, "bob", "lead")
            .unwrap();

        let room = uteke.rename_room("old-room", "new-room").unwrap();
        assert_eq!(room.id, "new-room");
        assert_eq!(room.title, Some("Old".to_string()));
        assert_eq!(room.namespace, "default");

        // The old name is now an alias of the renamed room (#1714); members followed.
        assert_eq!(uteke.get_room("old-room").unwrap().unwrap().id, "new-room");
        assert_eq!(uteke.recall_room("new-room", None, 0).unwrap().len(), 2);
        // Cross-namespace room recall is author-filterable on the new ID.
        assert_eq!(
            uteke.recall_room("new-room", Some("bob"), 0).unwrap().len(),
            1
        );
    }

    #[test]
    fn rename_room_preserves_document_links() {
        let store = crate::memory::Store::open(":memory:").unwrap();
        store.create_room("r-old", None, "default").unwrap();
        let doc = crate::memory::documents::Document {
            id: "doc-1".to_string(),
            slug: "doc-1".to_string(),
            title: "Doc One".to_string(),
            content: "# Doc One\nContent".to_string(),
            namespace: None,
            author: None,
            tags: vec![],
            metadata: serde_json::json!({}),
            version: 1,
            content_type: "markdown".to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: chrono::Utc::now().to_rfc3339(),
            parent_id: None,
            path: "/doc-1/".to_string(),
            depth: 0,
            sort_order: 0,
            has_children: false,
        };
        store.upsert_document(&doc).unwrap();
        store.room_add_document("r-old", "doc-1").unwrap();

        store.rename_room("r-old", "r-new").unwrap();

        assert_eq!(store.room_list_documents("r-new").unwrap(), vec!["doc-1"]);
        // The old id is an alias of the renamed room now (#1714).
        assert_eq!(store.room_list_documents("r-old").unwrap(), vec!["doc-1"]);
    }

    #[test]
    fn rename_room_rejects_missing_source_and_taken_target() {
        let uteke = open_no_embedder();
        uteke.create_room("a", None, "default").unwrap();
        uteke.create_room("b", None, "default").unwrap();

        let missing = uteke.rename_room("nope", "c");
        assert!(matches!(missing, Err(crate::Error::NotFound(_))));

        let taken = uteke.rename_room("a", "b");
        assert!(matches!(taken, Err(crate::Error::Validation(_))));

        let same = uteke.rename_room("a", "a");
        assert!(matches!(same, Err(crate::Error::Validation(_))));
    }

    // ── Room aliases: a rename keeps the old id working (#1714) ──────

    #[test]
    fn an_old_room_id_resolves_on_every_room_operation() {
        let u = open_no_embedder();
        u.create_room("old", Some("Old"), "default").unwrap();
        let m = u
            .remember("alias member", &[], None, Some("default"))
            .unwrap();
        u.store
            .link_memory_to_room("old", &m, "alice", "participant")
            .unwrap();
        let m2 = u
            .remember("later member", &[], None, Some("default"))
            .unwrap();
        let doc = crate::memory::documents::Document {
            id: "d1".into(),
            slug: "d1".into(),
            title: "D1".into(),
            content: "# D1".into(),
            namespace: None,
            author: None,
            tags: vec![],
            metadata: serde_json::json!({}),
            version: 1,
            content_type: "markdown".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: chrono::Utc::now().to_rfc3339(),
            parent_id: None,
            path: "/d1/".into(),
            depth: 0,
            sort_order: 0,
            has_children: false,
        };
        u.store.upsert_document(&doc).unwrap();
        u.rename_room("old", "new").unwrap();

        // Reads answer with the canonical id.
        assert_eq!(u.get_room("old").unwrap().unwrap().id, "new");
        assert_eq!(u.room_stats("old").unwrap().unwrap().room_id, "new");
        assert_eq!(u.recall_room("old", None, 0).unwrap().len(), 1);
        assert_eq!(u.room_summary("old").unwrap().unwrap().room_id, "new");
        assert_eq!(u.store.get_room_memory_ids("old", None).unwrap().len(), 1);
        // Writes land on the renamed room.
        assert!(u.add_memory_to_room(&m2, "old", "bob").unwrap());
        assert_eq!(u.recall_room("new", None, 0).unwrap().len(), 2);
        u.room_add_document("old", "d1").unwrap();
        assert_eq!(u.room_list_documents("new").unwrap(), vec!["d1"]);
        assert_eq!(u.room_list_documents("old").unwrap(), vec!["d1"]);
        u.room_remove_document("old", "d1").unwrap();
        assert!(u.room_list_documents("new").unwrap().is_empty());
        let updated = u
            .update_room("old", Some("Renamed"), None)
            .unwrap()
            .unwrap();
        assert_eq!(
            (updated.id.as_str(), updated.title.as_deref()),
            ("new", Some("Renamed"))
        );
        // list shows the canonical room only.
        let ids: Vec<String> = u
            .list_rooms(None)
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, vec!["new"]);
    }

    #[test]
    fn a_chain_of_renames_resolves_every_earlier_name() {
        let u = open_no_embedder();
        u.create_room("a", None, "default").unwrap();
        u.rename_room("a", "b").unwrap();
        u.rename_room("b", "c").unwrap();
        for name in ["a", "b", "c"] {
            assert_eq!(u.get_room(name).unwrap().unwrap().id, "c", "{name}");
        }
        // Renaming through an alias renames the room it points to.
        let room = u.rename_room("a", "d").unwrap();
        assert_eq!(room.id, "d");
        for name in ["a", "b", "c", "d"] {
            assert_eq!(u.get_room(name).unwrap().unwrap().id, "d", "{name}");
        }
    }

    #[test]
    fn an_alias_is_never_a_room_and_cannot_shadow_one() {
        let u = open_no_embedder();
        u.create_room("a", None, "default").unwrap();
        u.create_room("other", None, "default").unwrap();
        u.rename_room("a", "b").unwrap();

        // A room cannot be created under an alias.
        let e = u.create_room("a", None, "default").unwrap_err();
        assert!(
            matches!(&e, crate::Error::Validation(m) if m.contains("alias of b")),
            "{e:?}"
        );
        // Another room cannot be renamed onto an alias of a different room.
        let e = u.rename_room("other", "a").unwrap_err();
        assert!(
            matches!(&e, crate::Error::Validation(m) if m.contains("alias of b")),
            "{e:?}"
        );
        assert_eq!(u.get_room("a").unwrap().unwrap().id, "b");
        assert_eq!(u.get_room("other").unwrap().unwrap().id, "other");
    }

    #[test]
    fn a_room_can_take_back_a_former_name() {
        let u = open_no_embedder();
        u.create_room("a", None, "default").unwrap();
        u.rename_room("a", "b").unwrap();
        let room = u.rename_room("b", "a").unwrap();
        assert_eq!(room.id, "a");
        // b is the alias now; a is a real room again.
        assert_eq!(u.get_room("a").unwrap().unwrap().id, "a");
        assert_eq!(u.get_room("b").unwrap().unwrap().id, "a");
        assert_eq!(u.list_rooms(None).unwrap().len(), 1);
    }

    #[test]
    fn deleting_a_room_drops_its_aliases() {
        let u = open_no_embedder();
        u.create_room("a", None, "default").unwrap();
        u.rename_room("a", "b").unwrap();
        u.rename_room("b", "c").unwrap();
        // Deleting through an alias deletes the room it points to.
        u.delete_room("a").unwrap();
        for name in ["a", "b", "c"] {
            assert!(u.get_room(name).unwrap().is_none(), "{name}");
        }
        // The names are free again.
        u.create_room("a", None, "default").unwrap();
        u.create_room("b", None, "default").unwrap();
        assert_eq!(u.get_room("a").unwrap().unwrap().id, "a");
    }

    #[test]
    fn moving_between_a_room_and_its_alias_is_the_identity_move() {
        let u = open_no_embedder();
        u.create_room("a", None, "default").unwrap();
        u.rename_room("a", "b").unwrap();
        let m = u.remember("x", &[], None, Some("default")).unwrap();
        u.store
            .link_memory_to_room("b", &m, "alice", "participant")
            .unwrap();
        let e = u.move_memory_to_room(&m, "a", "b").unwrap_err();
        assert!(matches!(e, crate::Error::Validation(_)), "{e:?}");
    }

    #[test]
    fn update_room_sets_title_and_description() {
        let uteke = open_no_embedder();
        uteke.create_room("r", Some("Title"), "default").unwrap();

        // Description only — title must survive.
        let room = uteke
            .update_room("r", None, Some("First description"))
            .unwrap();
        let room = room.expect("room exists");
        assert_eq!(room.title, Some("Title".to_string()));
        assert_eq!(room.description, Some("First description".to_string()));

        // Overwrite both.
        let room = uteke
            .update_room("r", Some("New title"), Some("Updated desc"))
            .unwrap()
            .unwrap();
        assert_eq!(room.title, Some("New title".to_string()));
        assert_eq!(room.description, Some("Updated desc".to_string()));

        // Missing room → None.
        assert!(
            uteke
                .update_room("ghost", Some("x"), None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_existing_memory_is_linked_without_a_copy_and_twice_is_fine() {
        let uteke = open_no_embedder();
        uteke.create_room("r", None, "default").unwrap();
        let mid = uteke
            .remember("one memory, two rooms", &[], None, Some("default"))
            .unwrap();
        let before = uteke.count(None).unwrap();

        assert!(uteke.add_memory_to_room(&mid, "r", "alice").unwrap());
        // Idempotent: the second call links nothing and keeps the first author.
        assert!(!uteke.add_memory_to_room(&mid, "r", "bob").unwrap());
        assert_eq!(uteke.count(None).unwrap(), before, "no copy was made");
        let members = uteke.recall_room("r", None, 0).unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].id, mid);
        let stats = uteke.room_stats("r").unwrap().unwrap();
        assert_eq!(stats.participants, vec!["alice".to_string()]);
    }

    #[test]
    fn linking_needs_an_existing_room_and_memory() {
        let uteke = open_no_embedder();
        uteke.create_room("r", None, "default").unwrap();
        let mid = uteke.remember("exists", &[], None, None).unwrap();
        let e = uteke.add_memory_to_room(&mid, "nope", "a").unwrap_err();
        assert!(matches!(e, crate::Error::NotFound(_)), "{e:?}");
        assert!(e.to_string().contains("Room not found: nope"), "{e}");
        let e = uteke
            .add_memory_to_room("missing-id", "r", "a")
            .unwrap_err();
        assert!(matches!(e, crate::Error::NotFound(_)), "{e:?}");
        assert!(
            e.to_string().contains("Memory not found: missing-id"),
            "{e}"
        );
        assert!(uteke.recall_room("r", None, 0).unwrap().is_empty());
    }

    #[test]
    fn move_memory_between_rooms_preserves_link_provenance() {
        let uteke = open_no_embedder();
        uteke.create_room("src", None, "default").unwrap();
        uteke.create_room("dst", None, "default").unwrap();
        let mid = uteke
            .remember("traveler", &[], None, Some("default"))
            .unwrap();
        uteke
            .store
            .link_memory_to_room("src", &mid, "carol", "moderator")
            .unwrap();

        let moved = uteke.move_memory_to_room(&mid, "src", "dst").unwrap();
        assert_eq!(moved, 1);

        // Out of source, present in target.
        assert!(uteke.recall_room("src", None, 0).unwrap().is_empty());
        let dst = uteke.recall_room("dst", None, 0).unwrap();
        assert_eq!(dst.len(), 1);
        assert_eq!(dst[0].id, mid);

        // Link provenance (author/role) moved with the link.
        let (author, role): (String, String) = uteke
            .store()
            .conn
            .query_row(
                "SELECT author, role FROM room_memories WHERE room_id = 'dst' AND memory_id = ?1",
                [&mid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((author.as_str(), role.as_str()), ("carol", "moderator"));

        // Move again — nothing left in source → Ok(0), store untouched.
        assert_eq!(uteke.move_memory_to_room(&mid, "src", "dst").unwrap(), 0);
    }

    #[test]
    fn move_memory_rejects_bad_targets() {
        let uteke = open_no_embedder();
        uteke.create_room("s", None, "default").unwrap();
        let mid = uteke.remember("x", &[], None, Some("default")).unwrap();
        uteke
            .store
            .link_memory_to_room("s", &mid, "a", "participant")
            .unwrap();

        // Target room missing.
        let missing_target = uteke.move_memory_to_room(&mid, "s", "nope");
        assert!(matches!(missing_target, Err(crate::Error::NotFound(_))));

        // Same room.
        let same = uteke.move_memory_to_room(&mid, "s", "s");
        assert!(matches!(same, Err(crate::Error::Validation(_))));
    }

    /// #1854: every link becomes one, with the oldest link's provenance, or
    /// nothing changes.
    #[test]
    fn exclusive_move_leaves_one_link_or_changes_nothing() {
        let u = crate::test_support::open_keyword();
        for room in ["a", "b", "to"] {
            u.create_room(room, None, "default").unwrap();
        }
        let m = u.remember("in two rooms", &[], None, None).unwrap();
        assert!(!u.move_memory_to_room_exclusive(&m, "to").unwrap());
        for (room, author, at) in [("b", "bea", "2026-01-02"), ("a", "ann", "2026-01-03")] {
            u.graph_store()
                .execute(
                    "INSERT INTO room_memories (room_id, memory_id, author, role, joined_at) \
                     VALUES (?1, ?2, ?3, 'lead', ?4)",
                    rusqlite::params![room, m, author, at],
                )
                .unwrap();
        }
        let links = || -> Vec<(String, String, String, String)> {
            let mut stmt = u
                .graph_store()
                .prepare(
                    "SELECT room_id, author, role, joined_at FROM room_memories \
                     WHERE memory_id = ?1 ORDER BY room_id",
                )
                .unwrap();
            stmt.query_map([&m], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let before = links();
        assert_eq!(before.len(), 2);
        let missing = u.move_memory_to_room_exclusive(&m, "nope").unwrap_err();
        assert!(matches!(missing, crate::Error::NotFound(_)), "{missing}");
        assert_eq!(links(), before);

        let one = |room: &str| {
            let text = |s: &str| s.to_string();
            vec![(text(room), text("bea"), text("lead"), text("2026-01-02"))]
        };
        assert!(u.move_memory_to_room_exclusive(&m, "to").unwrap());
        assert_eq!(links(), one("to"));
        assert!(!u.move_memory_to_room_exclusive(&m, "to").unwrap());
        // A target the memory is already in is not a conflict.
        u.add_memory_to_room(&m, "a", "ann").unwrap();
        assert!(u.move_memory_to_room_exclusive(&m, "a").unwrap());
        assert_eq!(links(), one("a"));
    }

    // ── Room ↔ Document junction ──────────────────────────────────
    // NOTE: room_add_document / room_remove_document / document_list_rooms
    // call Store::room_add_document which validates document slug existence.
    // Creating documents requires the ONNX embedder via Uteke::doc_upsert,
    // so these junction tests live in memory/rooms.rs (Store-level) where
    // we can use Store::upsert_document directly without an embedder.

    // ── remember_in_room (requires embedder) ───────────────────────

    #[test]
    fn remember_in_room_stores_and_links() {
        let uteke = open_in_memory();
        let mem_id = uteke
            .remember_in_room(
                "Hello world",
                &["greeting"],
                None,
                None,
                "fact",
                "room-x",
                "alice",
            )
            .unwrap()
            .id;

        // Memory was stored and linked
        let recalled = uteke.recall_room("room-x", None, 0).unwrap();
        assert_eq!(recalled.len(), 1);
        assert_eq!(recalled[0].id, mem_id);

        // Room was auto-created
        let room = uteke.get_room("room-x").unwrap().unwrap();
        assert_eq!(room.id, "room-x");
    }

    #[test]
    fn recall_room_with_author_filter() {
        let uteke = open_in_memory();
        uteke
            .remember_in_room("From alice", &[], None, None, "fact", "ar", "alice")
            .unwrap();
        uteke
            .remember_in_room("From bob", &[], None, None, "fact", "ar", "bob")
            .unwrap();

        let alice = uteke.recall_room("ar", Some("alice"), 0).unwrap();
        assert_eq!(alice.len(), 1);
        assert!(alice[0].content.contains("alice"));
    }

    // ── #1703: rooms next to search and room recall hits ─────────────────

    #[test]
    fn room_refs_use_the_id_when_the_title_is_blank_and_sort_by_id() {
        let uteke = open_in_memory();
        uteke.create_room("zeta", Some("Zeta"), "default").unwrap();
        uteke.create_room("blank", Some("   "), "default").unwrap();
        let id = uteke
            .remember_in_room("quokka note", &[], None, None, "fact", "zeta", "a")
            .unwrap()
            .id;
        assert!(uteke.add_memory_to_room(&id, "blank", "a").unwrap());
        let map = uteke.store.room_refs_for_memories(&[id.as_str()]).unwrap();
        let rooms = &map[&id];
        assert_eq!(rooms[0].room_id, "blank");
        assert_eq!(rooms[0].room_name, "blank", "blank title falls back to id");
        assert_eq!(rooms[1].room_id, "zeta");
        assert_eq!(rooms[1].room_name, "Zeta");
    }

    #[test]
    fn room_refs_look_up_more_ids_than_one_query_holds() {
        let uteke = open_in_memory();
        let id = uteke
            .remember_in_room("quokka note", &[], None, None, "fact", "r", "a")
            .unwrap()
            .id;
        let fakes: Vec<String> = (0..900).map(|i| format!("no-such-memory-{i}")).collect();
        let mut ids: Vec<&str> = fakes.iter().map(String::as_str).collect();
        ids.push(id.as_str());
        let map = uteke.store.room_refs_for_memories(&ids).unwrap();
        assert_eq!(map.len(), 1, "only the memory in a room is present");
        assert_eq!(map[&id][0].room_id, "r");
        assert!(uteke.store.room_refs_for_memories(&[]).unwrap().is_empty());
    }

    #[test]
    fn keyword_search_and_room_recall_report_the_rooms() {
        let uteke = open_in_memory();
        uteke
            .remember("quokka without a room", &[], None, None)
            .unwrap();
        let id = uteke
            .remember_in_room("quokka in a room", &[], None, None, "fact", "wild", "a")
            .unwrap()
            .id;
        let hits = uteke.search("quokka", 10, None, None).unwrap();
        assert_eq!(hits.len(), 2);
        for hit in &hits {
            if hit.memory.id == id {
                assert_eq!(hit.rooms.len(), 1);
                assert_eq!(hit.rooms[0].room_id, "wild");
            } else {
                assert!(hit.rooms.is_empty());
            }
        }
        let in_room = uteke
            .recall_room_semantic("wild", "quokka", 5, None, 0.0)
            .unwrap();
        assert_eq!(in_room.len(), 1);
        assert_eq!(in_room[0].rooms[0].room_id, "wild");
        let packed = uteke
            .recall_room_packed("wild", "quokka", 5, None, 0.0, None, 4000, &[])
            .unwrap();
        assert_eq!(packed.selected[0].rooms[0].room_id, "wild");
    }
}

/// Canonical room ids and point-in-time limits (#1729).
#[cfg(test)]
mod canonical_and_limit_tests {
    use crate::test_support::open_keyword;

    #[test]
    fn a_renamed_rooms_old_id_gives_the_new_one_and_other_ids_stay() {
        let u = open_keyword();
        u.create_room("ops:old", None, "default").unwrap();
        u.rename_room("ops:old", "ops:new").unwrap();
        assert_eq!(u.canonical_room_id("ops:old"), "ops:new");
        assert_eq!(u.canonical_room_id("ops:new"), "ops:new");
        assert_eq!(u.canonical_room_id("nope:none"), "nope:none");
    }

    #[test]
    fn recall_room_at_time_limit_zero_is_all_and_a_limit_cuts() {
        let u = open_keyword();
        for i in 0..3 {
            u.remember_in_room(
                &format!("room fact number {i}"),
                &[],
                None,
                None,
                "fact",
                "ops:alpha",
                "tester",
            )
            .unwrap();
        }
        let later = chrono::Utc::now() + chrono::Duration::seconds(30);
        let count = |limit: usize| {
            u.recall_room_at_time("ops:alpha", None, limit, later)
                .unwrap()
                .len()
        };
        assert_eq!(count(0), 3, "limit 0 means all");
        assert_eq!(count(2), 2);
        assert_eq!(count(1), 1);
        assert_eq!(count(10), 3, "a limit above the number of memories");
    }
}
