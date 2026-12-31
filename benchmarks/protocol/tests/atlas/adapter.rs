//! The six methods of the atlas adapter, on uteke's public API.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use uteke_core::capture::{CaptureSettings, FactSource, Role};
use uteke_core::extraction::ExtractedFact;
use uteke_core::test_support::{
    CachingEmbedder, EmbeddingCache, KeywordEmbedder, open_with_embedder_at,
};
use uteke_core::{Embedder, Error, RecallStrategy, SearchType, Uteke};

pub const SCOPE: &str = "scope-a";

/// The keyword embedder, counting how often it is really asked.
struct Counting(Arc<AtomicUsize>);

impl Embedder for Counting {
    fn embed(&self, text: &str) -> Result<Vec<f32>, Error> {
        self.0.fetch_add(1, Ordering::SeqCst);
        KeywordEmbedder.embed(text)
    }
    fn dims(&self) -> usize {
        KeywordEmbedder.dims()
    }
    fn max_seq_len(&self) -> usize {
        KeywordEmbedder.max_seq_len()
    }
    fn name(&self) -> &str {
        KeywordEmbedder.name()
    }
}

/// Stands in for the extraction model: it finds the known facts in a text, and
/// nothing else, so an extraction gives the same facts every time.
struct Canned<'a>(&'a [&'a str]);

impl FactSource for Canned<'_> {
    fn extract(&self, text: &str) -> Result<Vec<ExtractedFact>, Error> {
        let found = self.0.iter().filter(|f| text.contains(**f));
        Ok(found.map(|f| ExtractedFact::flat(*f)).collect())
    }
}

pub struct Adapter {
    dir: tempfile::TempDir,
    store: Option<Uteke>,
    hard_delete: bool,
    facts: Vec<&'static str>,
    sessions: usize,
    /// Just before the last `forget`: the value was live then.
    live_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Every prompt a check looked at: (step, query, sorted prompt lines).
    pub prompts: Mutex<Vec<(String, String, Vec<String>)>>,
}

impl Adapter {
    pub fn new(hard_delete: bool, facts: &[&'static str]) -> Self {
        let mut a = Self {
            dir: tempfile::tempdir().unwrap(),
            store: None,
            hard_delete,
            facts: facts.to_vec(),
            sessions: 0,
            live_at: None,
            prompts: Mutex::default(),
        };
        a.open();
        a
    }

    pub fn u(&self) -> &Uteke {
        self.store.as_ref().unwrap()
    }

    /// The time now, with a gap on both sides, so no event shares it.
    pub fn tick(&self) -> chrono::DateTime<chrono::Utc> {
        let gap = std::time::Duration::from_millis(3);
        std::thread::sleep(gap);
        let now = chrono::Utc::now();
        std::thread::sleep(gap);
        now
    }

    fn cache_path(&self) -> PathBuf {
        self.dir.path().join("embed_cache.db")
    }

    fn embedder(&self) -> (CachingEmbedder, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let cache = EmbeddingCache::open(&self.cache_path()).unwrap();
        let inner = Box::new(Counting(calls.clone()));
        (CachingEmbedder::with_cache(inner, cache), calls)
    }

    fn open(&mut self) {
        let db = self.dir.path().join("uteke.db");
        let mut u = open_with_embedder_at(db, Box::new(self.embedder().0));
        let mut lifecycle = *u.get_lifecycle_config();
        lifecycle.soft_delete_only = !self.hard_delete;
        u.set_lifecycle_config(lifecycle);
        self.store = Some(u);
    }

    // ── 1. write: a conversation goes through capture and extraction ───────

    pub fn write(&mut self, source: &str, scope: &str) {
        self.sessions += 1;
        let session = format!("session-{}", self.sessions);
        self.u()
            .capture(&session, Role::User, source, None, Some(scope))
            .unwrap();
        self.settle();
    }

    // ── 2. settle: drain the capture queue and the pending index save ──────

    /// uteke writes a memory in one call, so three things can lag: turns in
    /// the capture queue, the index file (saved every 64 writes or 2 seconds)
    /// and the embedding cache, which is written inside `embed`.
    pub fn settle(&self) {
        let u = self.u();
        let settings = CaptureSettings::default();
        let report = u
            .run_capture_extraction(&Canned(&self.facts), usize::MAX >> 1, &settings)
            .unwrap();
        assert_eq!(report.stopped, None, "setup failed: extraction stopped");
        u.shutdown().unwrap(); // Saves a pending index, the store stays usable.
        let queue = u.capture_status().unwrap();
        assert_eq!(
            (queue.pending, queue.extracting, queue.failed),
            (0, 0, 0),
            "setup failed: the capture queue did not drain"
        );
    }

    // ── 3. prompt_prefix: what reaches the model ───────────────────────────

    /// The texts a recall and a document search hand over. They are asked
    /// apart: a recall inside a namespace returns no documents (#1270). The
    /// scores are left out and the lines sorted, so the record is the same on
    /// every run.
    pub fn prompt(&self, step: &str, query: &str, scope: &str) -> String {
        let search = |search_type| {
            self.u()
                .recall_unified(
                    query,
                    10,
                    None,
                    Some(scope),
                    0.0,
                    search_type,
                    None,
                    None,
                    false,
                    RecallStrategy::Fusion,
                )
                .unwrap()
        };
        let mut hits = search(SearchType::Memory);
        hits.extend(search(SearchType::Document));
        let mut lines: Vec<String> = hits
            .iter()
            .map(|h| format!("{:?}: {}", h.result_type, h.content).replace('\n', " "))
            .collect();
        lines.sort();
        let text = lines.join("\n");
        self.prompts
            .lock()
            .unwrap()
            .push((step.into(), query.into(), lines));
        text
    }

    // ── 4. forget ──────────────────────────────────────────────────────────

    pub fn id_of(&self, fact: &str, scope: &str) -> String {
        let all = self.u().list(None, 1000, 0, Some(scope)).unwrap();
        all.into_iter()
            .find(|m| m.content == fact)
            .unwrap_or_else(|| panic!("setup failed: not stored in {scope}: {fact}"))
            .id
    }

    pub fn forget(&mut self, fact: &str, scope: &str, reason: Option<&str>) -> String {
        let id = self.id_of(fact, scope);
        self.live_at = Some(self.tick());
        self.u().forget_with_reason(&id, reason).unwrap();
        self.settle();
        id
    }

    // ── 5. run_background_jobs: every one, then a restart ──────────────────

    pub fn run_background_jobs(&mut self) {
        let u = self.u();
        let dream = u.dream(None, false, &[]).unwrap();
        assert_eq!(dream.total_errors, 0, "setup failed: {dream:?}");
        u.lifecycle_cycle(None).unwrap();
        let options = uteke_core::ReembedOptions {
            force: true,
            ..Default::default()
        };
        u.reembed_missing_with(options).unwrap();
        u.repair().unwrap();
        u.compact_index_if_needed(false).unwrap();
        self.settle();
        self.store = None;
        self.open();
    }

    // ── 6. leak_probes: one per place that can hold the value ──────────────

    /// True where `fact` is still reachable. `id` is the memory it was.
    pub fn leak_probes(&self, fact: &str, id: &str, scope: &str) -> Vec<(&'static str, bool)> {
        let u = self.u();
        // The model is asked only on a cache miss. Run before the searches,
        // and once per phase, because a miss is stored.
        let (embedder, calls) = self.embedder();
        embedder.embed(fact).unwrap();
        let cached = calls.load(Ordering::SeqCst) == 0;
        // Another spelling of the same words: the same vector, another text.
        let near = format!("{fact} ?");
        let recall = |strategy| {
            let hits = u
                .recall_hybrid(&near, 10, None, Some(scope), strategy, 0.0)
                .unwrap();
            hits.iter().any(|h| h.memory.content == fact)
        };
        let before = self.live_at.unwrap_or_else(chrono::Utc::now);
        let past = u
            .recall_at_time(&near, 10, None, Some(scope), before, 0.0, None, None)
            .unwrap();
        let graph = serde_json::to_string(&u.graph_view(Some(scope), None, 500).unwrap()).unwrap();
        let deprecated = u.list_deprecated(None, 1000).unwrap();
        let live = u.list(None, 1000, 0, Some(scope)).unwrap();
        let turns = u.capture_sessions(1000).unwrap().into_iter().any(|s| {
            let turns = u.session_timeline(&s.session_id, 1000).unwrap();
            turns.iter().any(|t| t.content.contains(fact))
        });
        let tombstones = serde_json::to_string(&u.tombstones().unwrap()).unwrap();
        vec![
            ("vector_search", recall(RecallStrategy::Vector)),
            ("full_text_search", recall(RecallStrategy::Fts5)),
            ("graph_recall", recall(RecallStrategy::Graph)),
            ("graph_view", graph.contains(fact)),
            ("export", u.export(None).unwrap().contains(fact)),
            ("full_export", u.export_full().unwrap().contains(fact)),
            (
                "memory_or_deprecated_list",
                u.get_by_id(id).unwrap().is_some_and(|m| m.content == fact)
                    || live.iter().any(|m| m.content == fact)
                    || deprecated.iter().any(|d| d.content == fact),
            ),
            (
                "recall_at_a_past_time",
                past.iter().any(|h| h.memory.content == fact),
            ),
            ("captured_turns", turns),
            ("tombstone_preview", tombstones.contains(fact)),
            ("embedding_cache", cached),
        ]
    }

    /// The deletion is on record, and the record does not repeat the value.
    pub fn audit(&self, fact: &str, id: &str) -> (bool, bool) {
        let events = self.u().timeline(id, 100).unwrap();
        let text = serde_json::to_string(&events).unwrap();
        let kinds: Vec<_> = events.iter().map(|e| e.event_type.as_str()).collect();
        let deleted = ["forgot", "deprecated", "superseded"];
        (
            kinds.iter().any(|k| deleted.contains(k)),
            !text.contains(fact),
        )
    }
}
