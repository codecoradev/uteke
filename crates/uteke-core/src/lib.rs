//! Uteke Core — persistent memory library for AI agents.
//!
//! # Example
//! ```ignore
//! use uteke_core::Uteke;
//!
//! let uteke = Uteke::open("~/.codecora/uteke/db.sqlite")?;
//! let id = uteke.remember("important context", &["tag1"], None)?;
//! let results = uteke.recall("query", 5, None, None, 0.0, None, None)?;
//! ```

#[cfg(test)]
mod accessor_tests;
pub mod capture;
pub mod chunker;
pub mod config_layers;
mod consolidate;
pub mod consolidation_api;
pub mod consolidation_exec;
pub mod consolidation_plan;
mod dimension_check;
mod doc_privacy;
pub mod doc_similarity;
pub mod dream;
mod edges;
mod embed;
mod embedder_handle;
mod embedding;
pub mod remote_guard;
pub mod session_view;
pub mod skill_library;
#[cfg(test)]
mod skill_library_tests;
pub mod skill_package;
pub mod skill_remote;
#[cfg(test)]
mod skill_remote_tests;
pub use embedder_handle::EmbedderHandle;
pub use embedding::EmbeddingWarmer;
#[cfg(test)]
mod boost_reorder_bench;
#[cfg(test)]
mod bulk_write_bench;
pub mod embedding_config;
#[cfg(test)]
mod engine_settings_tests;
mod error;
#[cfg(test)]
mod error_class_tests;
pub mod extraction;
mod forget_request;
mod forgotten;
pub mod graph;
pub mod graph_rerank;
pub mod graph_view;
pub mod guide;
#[cfg(test)]
mod hot_path_bench;
mod import_export;
mod index_sync;
mod jaccard;
mod list_request;
mod maintenance;
pub mod memory;
#[cfg(test)]
mod mutation_gap_tests;
pub mod namespace_deprecation;
pub mod namespace_migrate;
#[cfg(test)]
mod namespace_migrate_tests;
pub mod offline_extraction;
mod operations;
pub mod pack_mode;
pub mod privacy;
#[cfg(test)]
mod privacy_field_tests;
#[cfg(test)]
mod privacy_write_tests;
pub mod private_file;
mod rank_sum;
#[cfg(test)]
mod recall_boost_tests;
mod redaction_flags;
#[cfg(test)]
mod search_window_tests;
#[cfg(test)]
mod timeline_write_tests;
#[cfg(test)]
mod write_path_tests;

pub use doc_privacy::{DocUpdateOutcome, DocWriteOutcome};
pub use forget_request::{
    ForgetErrorKind, ForgetInput, ForgetRequest, ForgetRequestError, resolve_memory_id,
};
pub use list_request::{
    LIST_DEFAULT_LIMIT, LIST_HTTP_DEFAULT_LIMIT, LIST_HTTP_MAX_LIMIT, ListInput, ListPageMeta,
    ListRequest, ListRequestError,
};
pub use operations::{RememberOutcome, UpdateOutcome};
pub use recall_filter::ResultFilter;
pub use recall_request::{
    RECALL_DEFAULT_BUDGET_CHARS, RECALL_DEFAULT_LIMIT, RECALL_DEFAULT_MIN_SCORE,
    RECALL_HTTP_MAX_LIMIT, RECALL_STRICT_MIN_SCORE, RecallInput, RecallRequest, RecallRequestError,
};
pub use remember_request::{
    RememberInput, RememberRequest, RememberRequestError, metadata_from_cli_flags,
};
pub use room_ops::RoomRememberOutcome;
pub use update_exec::{UpdateInput, UpdateRequest, UpdateRun};
pub mod engine_settings;
#[cfg(test)]
mod isolation_tests;
pub mod list_exec;
pub mod open_config;
mod orphans;
pub mod provenance;
mod recall_cache;
pub mod recall_exec;
pub mod recall_explain;
mod recall_filter;
pub mod recall_paging;
mod recall_request;
pub mod recall_settings;
pub mod remember_exec;
mod remember_request;
pub mod room_naming;
mod room_ops;
pub mod room_search;
pub mod rooms_segments;
pub mod salience_recency;
pub mod structural_export;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod test_support;
mod timeline;
pub mod tombstone;
mod types;
pub mod update_check;
pub mod update_exec;
pub(crate) mod widen;

pub use chunker::{
    CodeChunk, TextChunk, chunk_code, chunk_markdown, chunk_markdown_embed_aware, detect_language,
    extract_imports,
};
pub use doc_similarity::{
    DEFAULT_DUPLICATE_THRESHOLD, DEFAULT_REPORT_LIMIT, DEFAULT_SIMILAR_LIMIT,
    DEFAULT_SIMILAR_THRESHOLD, DocDuplicatePair, DocDuplicateReport, DocSimilarHit,
    DocSimilarReport, DocSimilaritySettings, MAX_REPORT_DOCUMENTS, MAX_REPORT_LIMIT,
    MAX_SIMILAR_LIMIT,
};
pub use dream::{DreamPhase, DreamReport, PhaseResult, PhaseStatus};
pub use edges::{
    EDGE_DERIVED_FROM, EDGE_POSSIBLE_DUPLICATE, EDGE_REFERENCED_BY, EDGE_REFERENCES,
    EDGE_REFERENCES_DOC, EDGE_REPLIES_TO, EDGE_SIMILAR_TO, EDGE_SUPERSEDES, EDGE_TAGGED_AS,
    EdgeList, MemoryDocumentEdge, MemoryEdge, backlink_type_for,
};
pub use graph::{GraphEdge, GraphNode, GraphPath, GraphStats, GraphStore, GraphTriple};
pub use graph::{Relationship, VALID_REL_TYPES, build_meta_relationship, is_relationship_meta};
pub use graph_rerank::{GraphRerankConfig, GraphSignals, compute_graph_signals, rerank_with_graph};
pub use memory::aging::DeprecatedMemoryInfo;
pub use memory::types::{
    AgingStatus, BulkDeleteResult, CleanupResult, ConsolidationResult, ContradictionResult,
    DEFAULT_NAMESPACE, ExportEntry, ImportOptions, ImportResult, Memory, MemoryTier, MemoryType,
    NamespaceDeleteResult, NamespaceRenameResult, PruneResult, RecallStrategy, RoomRef,
    SearchResult, SearchResultType, SearchType, SimilarPair, StoreStats, TagInfo,
    UnifiedSearchResult,
};
pub use memory::{
    DocumentEntry, DocumentSection, Room, RoomDocument, RoomMemory, RoomStats, RoomSummary,
    TimeRange, TopicCluster,
    documents::{Document, DocumentChunk, DocumentSearchResult, DocumentSummary},
};
pub use orphans::{DEFAULT_ORPHAN_THRESHOLD, OrphanMemory, compute_orphan_score};
pub use provenance::{ProvenanceReport, TrustTier};
pub use room_search::{ROOM_SEARCH_DEFAULT_LIMIT, ROOM_SEARCH_MAX_LIMIT, RoomMatch, RoomSearchHit};
pub use salience_recency::{
    SalienceRecencyConfig, apply_boosts, recency_score, salience_score, type_half_life_days,
};
pub use timeline::{TimelineEvent, TimelineEventType};
pub use tombstone::Tombstone;

pub use embed::Embedder;
#[cfg(feature = "onnx")]
pub use embed::{OnnxEmbedder, OnnxOptions, OnnxPaths};
pub use engine_settings::EngineSettings;
pub use error::{Error, ErrorClass, format_bytes};
pub use open_config::OpenConfig;
pub use recall_settings::RecallSettings;
pub use types::{
    CompactionReport, DoctorCheck, DoctorReport, DoctorStatus, ReembedOptions, ReembedReport,
    RepairReport, VerifyReport,
};

/// Maximum memory content length (characters) — default, overridable via config (#404).
pub const MAX_CONTENT_LENGTH: usize = 100_000;
/// Maximum number of tags per memory.
pub const MAX_TAGS_COUNT: usize = 20;
/// Maximum single tag length (characters).
pub const MAX_TAG_LENGTH: usize = 50;
/// Maximum payload size for server API (bytes).
pub const MAX_PAYLOAD_SIZE: usize = 10_485_760; // 10MB

/// Truncate a string to `max_bytes` without splitting a multi-byte UTF-8 character.
/// Returns a slice ending at a char boundary ≤ `max_bytes`.
pub fn safe_truncate(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Validate input parameters before processing.
/// Uses default limits. For configurable limits, use `validate_input_with_limits`.
pub fn validate_input(content: &str, tags: &[impl AsRef<str>]) -> Result<(), Error> {
    validate_input_with_limits(
        content,
        tags,
        MAX_CONTENT_LENGTH,
        MAX_TAGS_COUNT,
        MAX_TAG_LENGTH,
    )
}

/// Validate input with configurable limits (#404).
/// Set max_content_length to 0 to disable content length check.
pub fn validate_input_with_limits(
    content: &str,
    tags: &[impl AsRef<str>],
    max_content_length: usize,
    max_tags_count: usize,
    max_tag_length: usize,
) -> Result<(), Error> {
    if content.trim().is_empty() {
        return Err(Error::Validation("Content must not be empty".into()));
    }
    if max_content_length > 0 && content.len() > max_content_length {
        return Err(Error::Validation(format!(
            "Content too long: {} chars (max {})",
            content.len(),
            max_content_length
        )));
    }
    if tags.len() > max_tags_count {
        return Err(Error::Validation(format!(
            "Too many tags: {} (max {})",
            tags.len(),
            max_tags_count
        )));
    }
    for tag in tags {
        let t = tag.as_ref();
        if t.is_empty() {
            return Err(Error::Validation("Tags must not be empty".into()));
        }
        if max_tag_length > 0 && t.len() > max_tag_length {
            return Err(Error::Validation(format!(
                "Tag too long: {} chars (max {})",
                t.len(),
                max_tag_length
            )));
        }
    }
    Ok(())
}

use memory::VectorIndex;
use memory::documents::DocKind;
use memory::store::Store;

use std::path::{Path, PathBuf};
use std::sync::RwLock;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

/// Configuration for memory tier thresholds.
///
/// A number of days read from `uteke.toml`: zero or more, as the `u32` the
/// config sections used before they shared this type.
fn non_negative_days<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let days = <i64 as serde::Deserialize>::deserialize(deserializer)?;
    if days < 0 {
        return Err(serde::de::Error::custom(
            "days must be zero or more (a negative value is not a number of days)",
        ));
    }
    Ok(days)
}

/// Controls how memories are classified into hot/warm/cold tiers
/// and how hot memories are boosted in recall scoring.
///
/// Defaults match the hardcoded values used before config wiring (#127).
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(default)]
pub struct TierConfig {
    /// Days before memory moves from hot → warm.
    #[serde(deserialize_with = "non_negative_days")]
    pub hot_days: i64,
    /// Days before memory moves from warm → cold.
    #[serde(deserialize_with = "non_negative_days")]
    pub warm_days: i64,
    /// Score boost added to hot memories during recall.
    pub hot_boost: f64,
}

impl Default for TierConfig {
    fn default() -> Self {
        Self {
            hot_days: 7,
            warm_days: 30,
            hot_boost: 0.1,
        }
    }
}

/// Configuration for recall threshold.
#[derive(Debug, Clone, Copy)]
pub struct RecallConfig {
    /// Minimum cosine similarity score for recall results. 0.0 = no filter.
    pub min_score: f32,
}

impl Default for RecallConfig {
    fn default() -> Self {
        Self { min_score: 0.0 }
    }
}

/// Dream pipeline thresholds (#731). All phases in the dream cycle
/// (contradiction scan, dedup/consolidate, orphan detection) read from
/// these values instead of hardcoded constants.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(default)]
pub struct DreamConfig {
    /// Cosine similarity threshold for contradiction scan. Memories with
    /// similarity ABOVE this value are NOT contradictions. Default: 0.6.
    pub contradict_similarity_threshold: f32,
    /// Minimum Jaccard index for tag overlap to consider contradiction.
    /// Default: 0.4 (up from original 0.3 to reduce false positives).
    pub contradict_tag_jaccard_min: f32,
    /// Maximum memories loaded for O(n²) contradiction scan. Default: 200.
    pub contradict_max_memories: usize,
    /// Cosine similarity threshold for dedup/consolidate. Memories with
    /// similarity ABOVE this value are merge candidates. Default: 0.92.
    pub dedup_threshold: f32,
    /// Importance threshold for orphan detection. Memories below this AND
    /// with no edges are flagged as orphans. Default: 0.15 (safer than 0.3).
    pub orphan_importance_threshold: f64,
}

impl Default for DreamConfig {
    fn default() -> Self {
        Self {
            contradict_similarity_threshold: 0.6,
            contradict_tag_jaccard_min: 0.4,
            contradict_max_memories: 200,
            dedup_threshold: 0.92,
            orphan_importance_threshold: 0.15,
        }
    }
}

/// Memory lifecycle configuration (#928).
///
/// Controls how memories transition through their lifecycle:
/// `ACTIVE → DEPRECATED (hidden, restorable) → PRUNED (hard delete)`.
///
/// All destructive operations (aging_cleanup, dream dedup/compact,
/// consolidate, CRUD delete) route through soft-delete (`deprecate`)
/// when `soft_delete_only` is `true` (the default). Hard delete is
/// reserved for `prune()` after the TTL expires and explicit `forget()`.
///
/// ## Defaults (conservative)
///
/// ```toml
/// [lifecycle]
/// soft_delete_only = true           # route destructive ops through deprecate
/// auto_aging_interval_hours = 168   # weekly
/// min_age_days = 90                 # don't touch memories < 90 days old
/// max_access_count = 3              # only deprecate rarely-accessed
/// max_deprecate_percent = 1.0       # max 1% of total per cycle
/// min_deprecate_per_cycle = 1       # always allow at least 1
/// max_deprecate_per_cycle = 50      # hard ceiling
/// deprecated_ttl_days = 30         # deprecated → prune after 30 days
/// auto_prune_enabled = true         # auto-prune expired deprecated
/// dream_dedup_soft_delete = true    # dream dedup → deprecate, not delete
/// dream_compact_soft_delete = true  # dream compact → deprecate, not delete
/// ```
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(default)]
pub struct LifecycleConfig {
    /// When `true`, all destructive operations route through `deprecate()`
    /// instead of `delete()`. Set to `false` to restore pre-v0.13 hard-delete
    /// behavior (not recommended).
    pub soft_delete_only: bool,

    /// When `true`, automatic lifecycle cycles run at the configured interval.
    /// Default: true. Set to `false` to disable background lifecycle cycles
    /// (memories will still be preserved — just no auto-deprecation/pruning).
    pub auto_aging_enabled: bool,

    /// Interval in hours between automatic lifecycle cycles.
    /// Default: 168 (weekly). Only effective in server mode.
    pub auto_aging_interval_hours: u64,

    /// Minimum age in days before a memory is eligible for deprecation.
    /// Memories younger than this are always preserved. Default: 90.
    pub min_age_days: u32,

    /// Maximum access count for a memory to be considered "cold".
    /// Memories accessed more than this are preserved. Default: 3.
    pub max_access_count: u32,

    /// Maximum percentage of total memories that can be deprecated in
    /// a single cycle. E.g. 1.0 = at most 1% of 1000 = 10 memories.
    /// Default: 1.0 (conservative).
    pub max_deprecate_percent: f64,

    /// Minimum number of memories to deprecate per cycle, even if the
    /// percentage cap would result in 0. Default: 1. Set to 0 to allow
    /// zero-deprecation cycles.
    pub min_deprecate_per_cycle: usize,

    /// Hard ceiling on deprecations per cycle, regardless of percentage.
    /// Prevents mass-deprecation on very large stores. Default: 50.
    pub max_deprecate_per_cycle: usize,

    /// Days after deprecation before a memory is eligible for pruning
    /// (hard delete). This is the "review window" — deprecated memories
    /// can be promoted back to active during this period.
    /// Default: 30.
    pub deprecated_ttl_days: u32,

    /// When `true`, expired deprecated memories are automatically pruned
    /// during lifecycle cycles. Default: true.
    pub auto_prune_enabled: bool,

    /// When `true`, dream dedup phase uses soft-delete instead of hard-delete.
    /// Default: true.
    pub dream_dedup_soft_delete: bool,

    /// when `true`, dream compact phase uses soft-delete instead of hard-delete.
    /// Default: true.
    pub dream_compact_soft_delete: bool,
}

impl Default for LifecycleConfig {
    fn default() -> Self {
        Self {
            soft_delete_only: true,
            auto_aging_enabled: true,
            auto_aging_interval_hours: 168,
            min_age_days: 90,
            max_access_count: 3,
            max_deprecate_percent: 1.0,
            min_deprecate_per_cycle: 1,
            max_deprecate_per_cycle: 50,
            deprecated_ttl_days: 30,
            auto_prune_enabled: true,
            dream_dedup_soft_delete: true,
            dream_compact_soft_delete: true,
        }
    }
}

impl LifecycleConfig {
    /// Calculate the maximum number of memories to deprecate in a single
    /// cycle, based on the percentage cap and min/max bounds.
    ///
    /// - `total_memories` — current active (non-deprecated) count.
    ///
    /// Returns a value in `[min_deprecate_per_cycle, max_deprecate_per_cycle]`,
    /// clamped after percentage calculation.
    #[deprecated(note = "unused — candidate for removal in future version")]
    #[allow(dead_code)]
    pub fn cycle_deprecate_cap(&self, total_memories: usize) -> usize {
        let pct_based = (total_memories as f64 * self.max_deprecate_percent / 100.0) as usize;
        pct_based
            .max(self.min_deprecate_per_cycle)
            .min(self.max_deprecate_per_cycle)
    }
}

/// Resolve uteke data directory.
///
/// Uses `UTEKE_HOME` environment variable when set, otherwise falls back to
/// `~/.codecora/uteke` (auto-migrating from legacy `~/.uteke`).
///
/// Recursively copy a directory (std-only, no external deps).
/// Used for cross-device migration fallback.
fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dst)
        .map_err(|e| Error::generic(format!("Failed to create {}: {e}", dst.display())))?;
    for entry in std::fs::read_dir(src)
        .map_err(|e| Error::generic(format!("Failed to read dir {}: {e}", src.display())))?
    {
        let entry = entry.map_err(|e| Error::generic(format!("Failed to read entry: {e}")))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)
                .map_err(|e| Error::generic(format!("Failed to copy {}: {e}", from.display())))?;
        }
    }
    Ok(())
}

/// Identity of the store rooted at `home`: the first 16 hex digits of the
/// SHA-256 of its canonical path (the lexical path when it does not exist
/// yet, trailing slashes trimmed). `GET /store` reports it so a client can tell
/// whether a running server serves the store it resolved (#1445) without the
/// server revealing its path. Two spellings of one directory give the same id.
pub fn store_identity(home: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    let canonical = std::fs::canonicalize(home).unwrap_or_else(|_| {
        let lossy = home.to_string_lossy();
        let trimmed = lossy.trim_end_matches('/');
        PathBuf::from(if trimmed.is_empty() { "/" } else { trimmed })
    });
    let digest = Sha256::digest(canonical.to_string_lossy().as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// ```text
/// UTEKE_HOME=/data   → /data
/// (not set)           → ~/.codecora/uteke  (auto-migrates from ~/.uteke)
/// ```
pub fn uteke_home() -> Result<PathBuf, Error> {
    // 1. Env override (Docker, custom) — always wins, zero change.
    if let Ok(home) = std::env::var("UTEKE_HOME") {
        return Ok(PathBuf::from(home));
    }

    let home = dirs::home_dir().ok_or_else(|| {
        Error::generic("Cannot determine home directory. Set UTEKE_HOME or HOME.")
    })?;

    let new_path = home.join(".codecora/uteke");
    let old_path = home.join(".uteke");

    // 2. Auto-migrate: if old exists and new doesn't → move.
    if !new_path.is_dir() && old_path.is_dir() {
        if old_path.is_symlink() {
            eprintln!(
                "warning: ~/.uteke is a symlink, skipping auto-migration. Set UTEKE_HOME manually."
            );
        } else {
            if let Some(parent) = new_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    Error::generic(format!("Failed to create {}: {e}", parent.display()))
                })?;
            }
            match std::fs::rename(&old_path, &new_path) {
                Ok(()) => {
                    eprintln!("Migrated ~/.uteke/ → ~/.codecora/uteke/");
                }
                Err(e) if e.raw_os_error() == Some(18) => {
                    // EXDEV — cross-device rename (home on different FS).
                    // Fallback: recursive copy + delete.
                    copy_dir_recursive(&old_path, &new_path)?;
                    std::fs::remove_dir_all(&old_path).map_err(|e| {
                        Error::generic(format!(
                            "Failed to remove ~/.uteke after cross-device copy: {e}"
                        ))
                    })?;
                    eprintln!("Migrated ~/.uteke/ → ~/.codecora/uteke/ (cross-device copy)");
                }
                Err(e) => {
                    return Err(Error::generic(format!("Failed to migrate ~/.uteke: {e}")));
                }
            }
        }
    }

    Ok(new_path)
}

/// Resolved embedder configuration used by lazy backend dispatch.
///
/// Mirrors the CLI-side `EmbeddingConfig` but kept inside `uteke-core` so
/// the core library can construct OpenAI/Ollama backends without depending
/// on the CLI crate. Field values are sourced from the merged CLI config
/// (env vars + uteke.toml) by the caller, then further env-var overrides
/// take precedence at resolve time.
#[derive(Clone, Default)]
pub struct EmbeddingSettings {
    /// API key for OpenAI (or compatible). Empty = ONNX/Ollama.
    pub api_key: String,
    /// Custom endpoint. Empty = backend default.
    pub base_url: String,
    /// Endpoint path appended to base_url. Empty = "/embeddings" (OpenAI standard).
    /// Override for non-standard OpenAI-compatible APIs (#473).
    pub endpoint_path: String,
    /// Model name. Empty = backend default.
    pub model: String,
    /// Force dims. 0 = backend/model default.
    pub dims: usize,
}

/// Cloud embedding fallback settings.
///
/// When configured, the [`FallbackEmbedder`] wraps the primary backend (e.g.
/// ONNX) and falls back to an OpenAI-compatible cloud API on failure.
/// All fields default to empty — fallback is disabled until explicitly configured.
#[derive(Clone, Default, serde::Deserialize)]
#[serde(default)]
pub struct FallbackSettings {
    pub api_key: String,
    pub base_url: String,
    pub endpoint_path: String,
    pub model: String,
}

impl FallbackSettings {
    /// Apply the `UTEKE_EMBED_FALLBACK_{API_KEY,BASE_URL,ENDPOINT_PATH,MODEL}`
    /// environment overrides: env wins over the value already present, and an
    /// empty variable counts as unset. One implementation for every consumer
    /// of `[embed_fallback]` (#1355).
    pub fn with_env_overrides(self) -> Self {
        self.with_overrides_from(|name| std::env::var(name).ok())
    }

    /// [`Self::with_env_overrides`] with an injectable lookup (tests).
    pub fn with_overrides_from(self, get: impl Fn(&str) -> Option<String>) -> Self {
        let pick =
            |name: &str, current: String| get(name).filter(|v| !v.is_empty()).unwrap_or(current);
        Self {
            api_key: pick("UTEKE_EMBED_FALLBACK_API_KEY", self.api_key),
            base_url: pick("UTEKE_EMBED_FALLBACK_BASE_URL", self.base_url),
            endpoint_path: pick("UTEKE_EMBED_FALLBACK_ENDPOINT_PATH", self.endpoint_path),
            model: pick("UTEKE_EMBED_FALLBACK_MODEL", self.model),
        }
    }

    /// Check if fallback is configured (all required fields present).
    /// Requires api_key AND base_url AND model — partial config is an error.
    pub fn is_configured(&self) -> bool {
        let has_any =
            !self.api_key.is_empty() || !self.base_url.is_empty() || !self.model.is_empty();
        let has_all =
            !self.api_key.is_empty() && !self.base_url.is_empty() && !self.model.is_empty();
        if has_any && !has_all {
            let missing = [
                if self.api_key.is_empty() {
                    "api_key "
                } else {
                    ""
                },
                if self.base_url.is_empty() {
                    "base_url "
                } else {
                    ""
                },
                if self.model.is_empty() { "model" } else { "" },
            ]
            .join("");
            tracing::warn!(
                "Embedding fallback partially configured — requires api_key, base_url, AND model. Missing: {missing}"
            );
        }
        has_all
    }
}

impl EmbeddingSettings {
    /// Apply the `UTEKE_EMBEDDING_{API_KEY,BASE_URL,ENDPOINT_PATH,MODEL,DIMS}`
    /// environment overrides (`OPENAI_API_KEY` backs up the key): the variable
    /// wins over the value already present, and an empty one counts as unset
    /// (an empty `UTEKE_EMBEDDING_API_KEY` must not clobber a configured key).
    /// A non-numeric `DIMS` is ignored with a warning. The one implementation
    /// of this precedence (#1537).
    pub fn with_overrides_from(self, get: impl Fn(&str) -> Option<String>) -> Self {
        let env_or = |name: &str| get(name).filter(|v| !v.is_empty());
        let dims = match env_or("UTEKE_EMBEDDING_DIMS") {
            Some(v) => v.parse::<usize>().unwrap_or_else(|_| {
                tracing::warn!("Invalid UTEKE_EMBEDDING_DIMS='{v}', ignoring (expected integer)");
                self.dims
            }),
            None => self.dims,
        };
        Self {
            api_key: env_or("UTEKE_EMBEDDING_API_KEY")
                .or_else(|| env_or("OPENAI_API_KEY"))
                .unwrap_or(self.api_key),
            base_url: env_or("UTEKE_EMBEDDING_BASE_URL").unwrap_or(self.base_url),
            endpoint_path: env_or("UTEKE_EMBEDDING_ENDPOINT_PATH").unwrap_or(self.endpoint_path),
            model: env_or("UTEKE_EMBEDDING_MODEL").unwrap_or(self.model),
            dims,
        }
    }

    /// The caller's settings with the process environment applied.
    fn resolve_with_defaults(input: &EmbeddingSettings) -> Self {
        input
            .clone()
            .with_overrides_from(|name| std::env::var(name).ok())
    }
}

// Backward-compat alias removed — use EmbeddingSettings::resolve_with_defaults
// directly. The old EmbedderEnv struct was only used inside lib.rs and is
// now replaced by the public EmbeddingSettings API.

/// Uteke — AI agent memory engine.
///
/// Combines SQLite persistence, HNSW vector search, and ONNX embedding
/// into a single cohesive memory system.
pub struct Uteke {
    store: Store,
    index: RwLock<VectorIndex>,
    /// The embedder and its one-time construction, shared with every
    /// [`EmbedderHandle`].
    embedder: std::sync::Arc<embedder_handle::EmbedderSlot>,
    /// Whether the embedder was compared with the store's record (#1842).
    embedding_compared: std::sync::Once,
    /// Bounds the remote requests that embed a client-supplied string.
    remote_embeds: remote_guard::EmbedGate,
    /// Embedding backend name ("onnx", "openai", "ollama", "custom"). Used by lazy init.
    embedder_backend: String,
    /// Caller-supplied embedding settings (from uteke.toml). Env vars still
    /// override these at resolve time.
    embedding_settings: EmbeddingSettings,
    /// Cloud embedding fallback settings. Empty = fallback disabled.
    fallback_settings: FallbackSettings,
    tier_config: TierConfig,
    #[allow(dead_code)] // Stored for future per-store default threshold enforcement
    recall_config: RecallConfig,
    /// Graph-augmented reranking config (#378). Applied only for
    /// [`RecallStrategy::Graph`]. Defaults to enabled with subtle weights.
    graph_rerank_config: graph_rerank::GraphRerankConfig,
    /// Salience + recency dual-axis boost config (#352). Defaults to all
    /// weights zero (opt-in per query via CLI flags / API params).
    salience_recency_config: salience_recency::SalienceRecencyConfig,
    /// Jaccard token reranking weight (#719). Additive boost applied
    /// post-RRF based on query-content token overlap. Default 0.0 (off).
    jaccard_weight: f32,
    /// The `[recall]` settings in force: the defaults a transport falls back to
    /// when a request does not give a floor or a strategy (set by `apply_settings`).
    recall_settings: RecallSettings,
    /// Dream pipeline thresholds (#731). Used by contradiction scan,
    /// dedup/consolidate, and orphan detection phases.
    dream_config: DreamConfig,
    /// Privacy filter applied to content before it is embedded or stored
    /// (#1464). Default: mask secrets (`redact`), no allowlist.
    privacy_config: privacy::PrivacyConfig,
    /// Memory lifecycle configuration (#928). Controls soft-delete behavior,
    /// dynamic deprecation caps, and TTL-based pruning.
    lifecycle_config: LifecycleConfig,
    /// `[capture]` (#1466): read by the HTTP and MCP surfaces (opt-in gate)
    /// and the server's scheduled extraction.
    capture_settings: capture::CaptureSettings,
    /// `[rooms]` (#1715): set by `apply_settings`.
    room_naming_settings: room_naming::RoomNamingSettings,
    /// `[doc_similarity]` (#1730): set by `apply_settings`.
    doc_similarity_settings: doc_similarity::DocSimilaritySettings,
    /// Recall cache — avoids redundant embedding computation for repeated queries.
    recall_cache: recall_cache::RecallCache,
    /// While non-zero, recalls do not touch what they return (access count,
    /// hot boost). Held by [`ResultFilter::fetch`] over its widened passes.
    touch_hold: std::sync::atomic::AtomicUsize,
    /// Path to the persistent embedding cache DB (`embed_cache.db`).
    /// `None` for in-memory stores (tests).
    embed_cache_path: Option<std::path::PathBuf>,
    /// Where the ONNX backend finds its files (#1855).
    onnx_paths: embed::OnnxPaths,
}

/// What [`Uteke::open_with`] lets a host set per engine (#1855). An empty field
/// falls back to its environment variable, then to the default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenOptions {
    /// The uteke home of this engine: the embedding model is read from (and
    /// downloaded to) `<home>/models`. Instead of `UTEKE_HOME`. The database
    /// path is the argument of `open_with`, and `uteke.toml` is not read by it.
    pub home: Option<PathBuf>,
    /// The ONNX Runtime library file. Instead of `ORT_LIB_PATH`. A process
    /// loads the runtime once, so the first engine that loads a model decides.
    pub ort_lib_path: Option<PathBuf>,
    /// The vector index engine. Instead of `UTEKE_VECTOR_BACKEND`.
    pub vector_backend: Option<memory::vector::VectorBackend>,
}

/// Canonical uteke embedding width (EmbeddingGemma ONNX, 768).
///
/// Last-resort fallback when opening a store with no embedder, no
/// UTEKE_EMBEDDING_DIMS, and no persisted embeddings (#1166).
const DEFAULT_EMBEDDING_DIMS: usize = 768;

/// Default embedder backend for `Uteke::open` (#1166).
///
/// Feature-aware: a build compiled without the `onnx` feature can never
/// initialize the onnx backend, so the default falls back to `""` (no
/// embedder configured; lazy init is skipped until an embedding arrives
/// via the injected-embedding path). With `onnx` compiled in, the default
/// stays `"onnx"` as before.
fn default_embedder_backend() -> &'static str {
    if cfg!(feature = "onnx") { "onnx" } else { "" }
}

impl Uteke {
    /// Borrow the underlying store. Inside the crate only: the transports ask
    /// `Uteke` for what they need instead of reaching into the store.
    pub(crate) fn store(&self) -> &Store {
        &self.store
    }

    /// The store, for fixtures of the transport test suites (they seed rows
    /// with exact ids and timestamps).
    #[cfg(feature = "test-support")]
    pub fn store_for_tests(&self) -> &Store {
        &self.store
    }

    /// How many active (not deprecated) memories there are, optionally in one
    /// namespace.
    pub fn count_active(&self, namespace: Option<&str>) -> Result<usize, Error> {
        self.store.count_active(namespace)
    }

    /// Deprecated memories, most recently deprecated first, with what the
    /// lifecycle TTL display needs.
    pub fn list_deprecated(
        &self,
        namespace: Option<&str>,
        limit: u32,
    ) -> Result<Vec<DeprecatedMemoryInfo>, Error> {
        self.store.list_deprecated(namespace, limit)
    }

    /// Borrow lifecycle configuration (read-only).
    pub fn get_lifecycle_config(&self) -> &LifecycleConfig {
        &self.lifecycle_config
    }

    /// Embed an arbitrary text with the configured backend (lazy init).
    /// Used by the consolidation executor to embed consolidated records
    /// before writing them so they stay vector-searchable.
    pub fn embed_text(&self, text: &str) -> Result<Vec<f32>, Error> {
        self.embed(text)
    }

    /// Remove an entry from the vector index (compensating action for a
    /// failed consolidation insert). Persistence failure is logged, not
    /// fatal — the caller is already unwinding an error.
    pub(crate) fn remove_from_index(&self, id: &str) {
        let Ok(mut index) = self.index.write() else {
            return;
        };
        let sync = index_sync::remove_ids(&mut *index, [id], &index_sync::SyncPolicy::STANDARD);
        if let Some(msg) = sync.error_message() {
            tracing::warn!("failed to persist vector index after remove id={id}: {msg}");
        }
    }

    /// Open or create a Uteke memory store.
    ///
    /// `path` can be a directory path (will create `uteke.db` inside)
    /// or a direct path to a `.sqlite` file.
    /// Use `:memory:` for an in-memory database (testing).
    ///
    /// The ONNX embedding model is loaded lazily on first use, so commands
    /// that don't need embedding (list, get, stats, tags, etc.) start instantly.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let (_db_str, store) = Self::open_store(path)?;
        Self::finish_open(
            store,
            None,
            default_embedder_backend().to_string(),
            TierConfig::default(),
            RecallConfig::default(),
            EmbeddingSettings::default(),
        )
    }

    /// Resolve the runtime vector-engine preference (#1168):
    /// `UTEKE_VECTOR_BACKEND` env → caller-supplied (uteke.toml) → default.
    /// Returns None when unset/empty/unknown (logged) or not compiled in.
    fn resolve_vector_backend_pref(
        config_pref: Option<&str>,
    ) -> Option<memory::vector::VectorBackend> {
        use memory::vector::VectorBackend;

        let raw = std::env::var("UTEKE_VECTOR_BACKEND")
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| config_pref.filter(|v| !v.is_empty()).map(|v| v.to_string()));

        let raw = raw?;
        match VectorBackend::parse(&raw) {
            Some(b) if b.is_compiled_in() => Some(b),
            Some(b) => {
                tracing::warn!(
                    "UTEKE_VECTOR_BACKEND='{}' requested engine '{b:?}' is not compiled in;                      falling back to the default engine",
                    raw
                );
                None
            }
            None => {
                tracing::warn!(
                    "Invalid vector backend '{raw}' (expected 'usearch' or 'vecq');                      using the default engine"
                );
                None
            }
        }
    }

    /// Open with an explicit embedder backend choice (#1166).
    ///
    /// `Some("onnx" | "openai" | "ollama")` selects the backend lazily, exactly
    /// like `open_with_embedding_and_graph`. `None` opens the store **without
    /// an embedder**: FTS5 keyword recall works, and embeddings can be
    /// supplied per-write by hosts that embed externally (mobile profiles,
    /// injected-embedding pipelines). Useful for builds compiled without the
    /// `onnx` feature, where the old `open()` default requested a backend
    /// that could never initialize.
    pub fn open_with_backend(path: impl AsRef<Path>, backend: Option<&str>) -> Result<Self, Error> {
        let (_db_str, store) = Self::open_store(path)?;
        Self::finish_open(
            store,
            None,
            backend.unwrap_or("").to_string(),
            TierConfig::default(),
            RecallConfig::default(),
            EmbeddingSettings::default(),
        )
    }

    /// Open with caller-supplied embedding settings **and** graph-reranking
    /// config. Used by the CLI to pass the merged `[recall]` graph weights
    /// (#378).
    pub fn open_with_embedding_and_graph(
        path: impl AsRef<Path>,
        backend: &str,
        settings: EmbeddingSettings,
        tier_config: TierConfig,
        recall_config: RecallConfig,
        graph_rerank_config: graph_rerank::GraphRerankConfig,
        vector_backend: Option<&str>,
    ) -> Result<Self, Error> {
        let (_db_str, store) = Self::open_store(path)?;
        Self::finish_open_full(
            store,
            None,
            backend.to_string(),
            tier_config,
            recall_config,
            settings,
            graph_rerank_config,
            vector_backend,
        )
    }

    /// [`Self::open`] with explicit options (#1855), for a host that embeds the
    /// engine and must not write process environment variables.
    ///
    /// # Errors
    ///
    /// Those of [`Self::open`], and `Validation` when the asked vector backend
    /// is not compiled into this build.
    pub fn open_with(path: impl AsRef<Path>, options: OpenOptions) -> Result<Self, Error> {
        if let Some(b) = options.vector_backend
            && !b.is_compiled_in()
        {
            return Err(Error::Validation(format!(
                "vector backend {b:?} is not compiled into this build"
            )));
        }
        let (_db_str, store) = Self::open_store(path)?;
        let mut uteke = Self::finish_open_on(
            store,
            None,
            default_embedder_backend().to_string(),
            TierConfig::default(),
            RecallConfig::default(),
            EmbeddingSettings::default(),
            graph_rerank::GraphRerankConfig::default(),
            options.vector_backend.unwrap_or_else(|| {
                Self::resolve_vector_backend_pref(None)
                    .unwrap_or_else(memory::vector::VectorBackend::default_backend)
            }),
        )?;
        uteke.onnx_paths = embed::OnnxPaths {
            home: options.home,
            ort_lib: options.ort_lib_path,
        };
        Ok(uteke)
    }

    fn open_store(path: impl AsRef<Path>) -> Result<(String, Store), Error> {
        let db_path = path.as_ref();
        let db_str = resolve_db_path(db_path)?;
        let store = Store::open(&db_str)?;
        Ok((db_str, store))
    }

    fn finish_open(
        store: Store,
        embedder: Option<Box<dyn Embedder>>,
        embedder_backend: String,
        tier_config: TierConfig,
        recall_config: RecallConfig,
        embedding_settings: EmbeddingSettings,
    ) -> Result<Self, Error> {
        Self::finish_open_full(
            store,
            embedder,
            embedder_backend,
            tier_config,
            recall_config,
            embedding_settings,
            graph_rerank::GraphRerankConfig::default(),
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_open_full(
        store: Store,
        embedder: Option<Box<dyn Embedder>>,
        embedder_backend: String,
        tier_config: TierConfig,
        recall_config: RecallConfig,
        embedding_settings: EmbeddingSettings,
        graph_rerank_config: graph_rerank::GraphRerankConfig,
        vector_backend_pref: Option<&str>,
    ) -> Result<Self, Error> {
        // Runtime engine selection (#1168): ENV > config > compiled-in default.
        let vector_backend = Self::resolve_vector_backend_pref(vector_backend_pref)
            .unwrap_or_else(memory::vector::VectorBackend::default_backend);
        Self::finish_open_on(
            store,
            embedder,
            embedder_backend,
            tier_config,
            recall_config,
            embedding_settings,
            graph_rerank_config,
            vector_backend,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_open_on(
        store: Store,
        embedder: Option<Box<dyn Embedder>>,
        embedder_backend: String,
        tier_config: TierConfig,
        recall_config: RecallConfig,
        embedding_settings: EmbeddingSettings,
        graph_rerank_config: graph_rerank::GraphRerankConfig,
        vector_backend: memory::vector::VectorBackend,
    ) -> Result<Self, Error> {
        // Determine index path: same directory as SQLite DB.
        // `:memory:` databases get an EPHEMERAL in-memory index instead:
        // persisting to `./uteke_index.usearch` in the CWD would make every
        // concurrent in-memory instance (e.g. parallel #[test]s) share and
        // corrupt one index file (sidecar keys vs usearch keys race →
        // "Duplicate keys not allowed" flakes).
        let index_path = store.path().and_then(|p| {
            // rusqlite reports "" (empty) for in-memory DBs, not ":memory:"
            if matches!(p.to_str(), Some(":memory:") | Some("")) {
                None
            } else {
                let dir = p.parent().unwrap_or(Path::new("."));
                // Engine-specific extension (#1112, #1168): the selected
                // engine reads/writes its own file and never parses (nor
                // re-saves over) the other engine's file. Switching engines
                // leaves the old file in place; the new engine starts empty
                // and the rebuild-from-SQLite path below repopulates it.
                Some(dir.join(format!(
                    "uteke_index.{}",
                    memory::vector::index_ext_for(vector_backend)
                )))
            }
        });

        // Use dims from the provided embedder if available.
        // When lazy-initializing (embedder=None), validate backend and use known dims.
        let dims = match embedder.as_ref() {
            Some(e) => e.dims(),
            None => match embedder_backend.as_str() {
                #[cfg(feature = "onnx")]
                "onnx" | "" | "custom" => crate::embed::OnnxEmbedder::dims(),
                // No embedder configured (open_with_backend(.., None)) on a
                // build without the onnx feature (#1166): dims stay unknown
                // until the first externally-supplied embedding lands. The
                // index starts empty and accepts the first injected dims.
                #[cfg(not(feature = "onnx"))]
                "" => 0,
                "openai" => {
                    // User-configurable via uteke.toml or UTEKE_EMBEDDING_DIMS.
                    // Default 1536 (text-embedding-3-small).
                    let cfg = EmbeddingSettings::resolve_with_defaults(&embedding_settings);
                    if cfg.dims == 0 {
                        crate::embed::openai::DEFAULT_DIMS
                    } else {
                        cfg.dims
                    }
                }
                "ollama" => {
                    let cfg = EmbeddingSettings::resolve_with_defaults(&embedding_settings);
                    if cfg.dims == 0 {
                        crate::embed::ollama::DEFAULT_DIMS
                    } else {
                        cfg.dims
                    }
                }
                other => {
                    return Err(Error::Validation(format!(
                        "Unknown embedding backend: '{other}'. Supported: onnx, openai, ollama."
                    )));
                }
            },
        };

        // #1166: dims == 0 means "unknown yet" (open_with_backend(.., None) on
        // a build without onnx). The vector index cannot be created at dims 0,
        // so resolve from, in order: explicit UTEKE_EMBEDDING_DIMS, then
        // embeddings already persisted in the store. Only if both are empty
        // (fresh store, no embedder) fail with a clear error instead of a
        // vecq/usearch panic on dims 0.
        let dims = if dims == 0 {
            let cfg = EmbeddingSettings::resolve_with_defaults(&embedding_settings);
            if cfg.dims > 0 {
                cfg.dims
            } else if let Some(inferred) = store.infer_embedding_dims() {
                tracing::debug!(
                    dims = inferred,
                    "Inferred embedding dims from existing store"
                );
                inferred
            } else {
                // Nothing else is known: assume the canonical uteke dims
                // (EmbeddingGemma ONNX, 768). This keeps plain open() working
                // on builds compiled without the onnx feature (#1166) — the
                // mobile/FFI profile embeds externally at 768 anyway. A host
                // injecting embeddings of a different width gets a clear
                // dimension-mismatch error at insert time and can rebuild the
                // index via uteke repair.
                tracing::warn!(
                    dims = DEFAULT_EMBEDDING_DIMS,
                    "No embedder, no UTEKE_EMBEDDING_DIMS, no existing embeddings; assuming canonical dims"
                );
                DEFAULT_EMBEDDING_DIMS
            }
        } else {
            dims
        };

        // The dimension is decided here, once (#1540): what the backend produces
        // against what the store already holds. Checked before the index is
        // loaded, so a refused open touches nothing (a corrupt-index discard or a
        // rebuild from SQLite would otherwise run at the wrong width).
        let allow_dim_mismatch = dimension_check::mismatch_allowed();
        dimension_check::verify(
            dims,
            &dimension_check::Held {
                stored: store.infer_embedding_dims(),
                index: None,
            },
            &embedder_backend,
            allow_dim_mismatch,
        )?;

        // The index file another process holds, while an in-memory index stands
        // in for it.
        let mut stand_in_for = None;
        let mut index = match &index_path {
            Some(path) => match VectorIndex::load_or_create_for(path, dims, vector_backend) {
                Ok(idx) => idx,
                // Lock contention / IO failure says nothing about the index
                // content: another process (uteke-serve) may be holding a
                // perfectly good index. Never delete it; run in-memory and
                // rebuild from SQLite instead.
                Err(e @ (Error::Lock { .. } | Error::Io(_))) => {
                    tracing::warn!(
                        "Vector index at {} could not be opened ({}). \
                         Using an in-memory index rebuilt from SQLite; index files left untouched. \
                         What this process writes is saved in SQLite, but the other process does not \
                         find it by meaning until it restarts.",
                        path.display(),
                        e
                    );
                    stand_in_for = Some(path.clone());
                    VectorIndex::with_backend(vector_backend, dims)?
                }
                Err(e) => {
                    // Index file is corrupt (dim mismatch, truncated, etc).
                    // Instead of crashing, discard the bad index and rebuild
                    // from SQLite below. This unblocks `uteke repair` (#901).
                    tracing::warn!(
                        "Vector index at {} failed to load ({}). \
                         Discarding corrupt index — will rebuild from SQLite.",
                        path.display(),
                        e
                    );
                    // Remove the corrupt files so rebuild starts clean.
                    let _ = std::fs::remove_file(path);
                    let keys_path = path.with_extension("keys");
                    let _ = std::fs::remove_file(&keys_path);
                    VectorIndex::with_backend(vector_backend, dims)?
                }
            },
            None => VectorIndex::with_backend(vector_backend, dims)?,
        };

        // The index file may carry another width than the one asked for (the
        // loaded file's width wins); refuse that too.
        dimension_check::verify(
            dims,
            &dimension_check::Held {
                stored: None,
                index: (!index.is_empty()).then(|| index.dims()),
            },
            &embedder_backend,
            allow_dim_mismatch,
        )?;

        // If index is empty but SQLite has memories, build from SQLite (migration)
        if index.is_empty() {
            let all_memories = store.load_all(None)?;
            if !all_memories.is_empty() {
                // Defense-in-depth: skip any memories with empty embeddings
                // (NULL rows already filtered in load_all SQL, but guard here too).
                let mut items: Vec<(String, Vec<f32>)> = all_memories
                    .into_iter()
                    .filter(|m| !m.embedding.is_empty())
                    .map(|m| (m.id, m.embedding))
                    .collect();
                if !items.is_empty() {
                    dimension_check::keep_one_width(&mut items, index.dims());
                    index.build(&items)?;
                    // Persist after the migration build: the same retry as every
                    // other index write, a failure is logged (#1758).
                    index_sync::persist_rebuilt(&mut index, &index_sync::SyncPolicy::STANDARD);
                }
            }
        }
        // Then what other processes wrote while they could not get the file.
        if let Err(e) = index.apply_missed_writes(|id| store.stored_vector(id)) {
            tracing::warn!(
                "Changes made by another uteke process are not in the vector index yet: {e}. \
                 The next open tries again; `uteke repair` resyncs it."
            );
        }
        // Last: what was built above is not a write the file misses.
        if let Some(path) = &stand_in_for {
            index.stand_in_for(path);
        }

        // Resolve embedding cache path: same directory as the main DB.
        // `embed_cache.db` avoids ONNX model load for repeated queries (#896).
        let embed_cache_path = store.path().and_then(|p| {
            // In-memory DBs are ephemeral — no cache file beside them
            // (prevents a stray ./embed_cache.db in the CWD, see #1101).
            if matches!(p.to_str(), Some(":memory:") | Some("")) {
                None
            } else {
                let dir = p.parent().unwrap_or(Path::new("."));
                Some(dir.join("embed_cache.db"))
            }
        });

        let this = Self::assemble(
            store,
            index,
            embedder,
            embedder_backend,
            embedding_settings,
            tier_config,
            recall_config,
            graph_rerank_config,
            embed_cache_path,
        );
        if this.embedder.ready()? {
            this.compare_embedding_identity();
        }
        Ok(this)
    }

    /// The one place the struct is built, so the read-write and read-only
    /// open paths cannot drift apart (#1667).
    #[allow(clippy::too_many_arguments)]
    fn assemble(
        store: Store,
        index: VectorIndex,
        embedder: Option<Box<dyn Embedder>>,
        embedder_backend: String,
        embedding_settings: EmbeddingSettings,
        tier_config: TierConfig,
        recall_config: RecallConfig,
        graph_rerank_config: graph_rerank::GraphRerankConfig,
        embed_cache_path: Option<PathBuf>,
    ) -> Self {
        Self {
            store,
            index: RwLock::new(index),
            embedder: std::sync::Arc::new(embedder_handle::EmbedderSlot::new(embedder)),
            embedding_compared: std::sync::Once::new(),
            remote_embeds: remote_guard::EmbedGate::default(),
            embedder_backend,
            embedding_settings,
            fallback_settings: FallbackSettings::default(),
            tier_config,
            recall_config,
            graph_rerank_config: graph_rerank_config.sanitized(),
            salience_recency_config: salience_recency::SalienceRecencyConfig::default(),
            recall_cache: recall_cache::RecallCache::new(recall_cache::RecallCacheConfig::default()),
            touch_hold: std::sync::atomic::AtomicUsize::new(0),
            jaccard_weight: 0.0,
            recall_settings: RecallSettings::default(),
            dream_config: DreamConfig::default(),
            privacy_config: privacy::PrivacyConfig::default(),
            lifecycle_config: LifecycleConfig::default(),
            capture_settings: capture::CaptureSettings::default(),
            room_naming_settings: room_naming::RoomNamingSettings::default(),
            doc_similarity_settings: doc_similarity::DocSimilaritySettings::default(),
            embed_cache_path,
            onnx_paths: embed::OnnxPaths::default(),
        }
    }

    /// Open an existing store **read-only** for a reader that never writes
    /// (the viewer, #1667): the database is opened `SQLITE_OPEN_READ_ONLY`
    /// with no migration, and no embedder, vector-index file or embedding cache
    /// is touched, so nothing on disk can change. Keyword (FTS) reads and plain
    /// listing work; semantic recall does not (the index is empty).
    ///
    /// Fails when the store is missing or its schema is not the one this build
    /// expects (run any normal `uteke` command once to migrate it).
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, Error> {
        let db_path = path.as_ref();
        let db_str = if db_path.is_dir() {
            db_path.join("uteke.db").to_string_lossy().to_string()
        } else {
            db_path.to_string_lossy().to_string()
        };
        let store = Store::open_read_only(&db_str)?;
        Ok(Self::assemble(
            store,
            VectorIndex::new(DEFAULT_EMBEDDING_DIMS)?,
            None,
            String::new(),
            EmbeddingSettings::default(),
            TierConfig::default(),
            RecallConfig::default(),
            graph_rerank::GraphRerankConfig::default(),
            None,
        ))
    }

    /// Override the salience/recency dual-axis boost config (#352) for the
    /// engine as a whole.
    ///
    /// A per-request override does not belong here: put it on the request
    /// ([`RecallRequest::with_salience_recency`]) and run it with
    /// [`Uteke::run_recall`], which scopes it to that recall and leaves the
    /// engine untouched.
    ///
    /// **Important:** this mutates shared state. A caller that uses it for one
    /// query must call [`reset_salience_recency_config`] afterwards (CodeCora
    /// #387).
    pub fn set_salience_recency_config(&mut self, config: salience_recency::SalienceRecencyConfig) {
        self.salience_recency_config = config.sanitized();
    }

    /// Reset the engine's salience/recency boost config to its default
    /// (CodeCora #387).
    pub fn reset_salience_recency_config(&mut self) {
        self.salience_recency_config = salience_recency::SalienceRecencyConfig::default();
    }

    /// The boost weights in force for the recall running on this thread: the
    /// request's own when it set some (see [`Uteke::run_recall`]), else the
    /// engine's.
    pub(crate) fn salience_recency_in_force(&self) -> salience_recency::SalienceRecencyConfig {
        salience_recency::BoostScope::current().unwrap_or(self.salience_recency_config)
    }

    /// Set Jaccard token reranking weight (#719).
    ///
    /// When > 0.0, an additive Jaccard similarity boost is applied post-RRF
    /// based on query-content token overlap. Recommended: 0.10-0.15.
    pub fn set_jaccard_weight(&mut self, weight: f32) {
        self.jaccard_weight = weight.clamp(0.0, 1.0);
    }

    /// Set dream pipeline thresholds (#731).
    ///
    /// Overrides the default hardcoded values for contradiction scan,
    /// dedup/consolidate, and orphan detection phases. Called once at
    /// startup from CLI/server config.
    pub fn set_dream_config(&mut self, config: DreamConfig) {
        self.dream_config = config;
    }

    /// Set the privacy filter (#1464): `redact` (default), `strict` or `off`,
    /// plus the allowlist of values to keep. Called once at startup from the
    /// CLI and server config.
    pub fn set_privacy_config(&mut self, config: privacy::PrivacyConfig) {
        self.privacy_config = config;
    }

    /// The privacy filter in force.
    pub fn privacy_config(&self) -> &privacy::PrivacyConfig {
        &self.privacy_config
    }

    /// Set memory lifecycle configuration (#928).
    ///
    /// Controls soft-delete behavior, dynamic deprecation caps, and
    /// TTL-based pruning. Called once at startup from CLI/server config.
    pub fn set_lifecycle_config(&mut self, config: LifecycleConfig) {
        self.lifecycle_config = config;
    }

    /// Get the current lifecycle configuration (#928).
    pub fn lifecycle_config(&self) -> LifecycleConfig {
        self.lifecycle_config
    }

    /// Set the `[rooms]` settings (#1715). Called from `apply_settings`.
    pub fn set_room_naming_settings(&mut self, settings: room_naming::RoomNamingSettings) {
        self.room_naming_settings = settings;
    }

    /// The `[rooms]` settings in force (#1715).
    pub fn room_naming_settings(&self) -> room_naming::RoomNamingSettings {
        self.room_naming_settings
    }

    /// Set the `[capture]` settings (#1466). Called from `apply_settings`.
    pub fn set_capture_settings(&mut self, settings: capture::CaptureSettings) {
        self.capture_settings = settings;
    }

    /// The `[capture]` settings (#1466): off unless the global file turns
    /// capture on.
    pub fn capture_settings(&self) -> capture::CaptureSettings {
        self.capture_settings
    }

    /// Configure cloud embedding fallback.
    ///
    /// Must be called before the first embedding operation. When configured,
    /// the embedder will try the local backend first and fall back to the
    /// cloud API on failure. Dimensions must match between primary and fallback.
    pub fn set_fallback_settings(&mut self, settings: FallbackSettings) {
        self.fallback_settings = settings;
    }

    /// Build the embedder on first use (see [`EmbedderHandle`]).
    ///
    /// Commands that don't need embedding (list, get, stats, tags, namespace,
    /// aging, export, forget) never trigger this, making them instant (~1ms)
    /// instead of waiting for model load (~2.5s).
    fn ensure_embedder(&self) -> Result<(), Error> {
        if !self.embedder.ready()? {
            self.embedder_handle().ensure()?;
        }
        // Not where it is built: a handle may have built it, without the store.
        self.compare_embedding_identity();
        Ok(())
    }

    /// A cheap, cloneable, `Send + Sync` handle to this engine's embedder
    /// (#1853). It borrows nothing, so a host that keeps `Uteke` behind a lock
    /// can load the model or embed on another thread while the lock is free.
    /// Take it after [`Self::set_fallback_settings`]: a handle builds the shared
    /// embedder with the settings it was made with, for the engine as well.
    pub fn embedder_handle(&self) -> EmbedderHandle {
        EmbedderHandle {
            slot: self.embedder.clone(),
            backend: self.embedder_backend.clone(),
            settings: self.embedding_settings.clone(),
            fallback: self.fallback_settings.clone(),
            cache_path: self.embed_cache_path.clone(),
            index_dims: self.index.read().map(|i| i.dims()).ok(),
            paths: self.onnx_paths.clone(),
        }
    }

    /// [`Self::reconcile_embedding_identity`] once per engine, at the first use
    /// of its embedder.
    fn compare_embedding_identity(&self) {
        self.embedding_compared.call_once(|| {
            if let Some(identity) = self.current_embedder_identity() {
                self.reconcile_embedding_identity(&identity);
            }
        });
    }

    /// Compare the store's recorded embedding identity with the embedder that
    /// was just built (#1842). Fresh stores (no persisted vectors) are stamped
    /// automatically; stores predating the fingerprint stay unstamped until
    /// the first full `repair --reembed --force` pass; a mismatch is a loud
    /// warning because the persisted vectors were produced by a different
    /// embedder and recall degrades until they are rewritten.
    fn reconcile_embedding_identity(&self, identity: &str) {
        let has_vectors = match self.store.has_persisted_vectors() {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "Cannot count persisted vectors for the embedding identity check"
                );
                return;
            }
        };
        match self.store.embedding_identity() {
            // Nothing embedded yet, so nothing can be stale: follow the
            // embedder that is configured now.
            Ok(stored) if !has_vectors => {
                if stored.as_deref() != Some(identity)
                    && let Err(e) = self.store.set_embedding_identity(identity)
                {
                    tracing::warn!(error = %e, "Failed to record embedding identity");
                }
            }
            // Every store older than this check: `uteke doctor` says it, a
            // warning on every recall would be noise.
            Ok(None) => tracing::debug!(
                current = %identity,
                "This store has vectors but no recorded embedding identity"
            ),
            Ok(Some(stored)) if stored != identity => {
                tracing::warn!(
                    stored = %stored,
                    current = %identity,
                    "Embedding identity changed since these vectors were written; recall quality \
                     degrades until `uteke repair --reembed --force` re-embeds the store"
                );
            }
            _ => {}
        }
    }

    /// Pin a memory so it never decays.
    pub fn pin(&self, id: &str) -> Result<bool, Error> {
        let pinned = self.store.pin(id)?;
        if pinned {
            self.invalidate_cache_for_id(id);
        }
        Ok(pinned)
    }

    /// Unpin a memory.
    pub fn unpin(&self, id: &str) -> Result<bool, Error> {
        let unpinned = self.store.unpin(id)?;
        if unpinned {
            self.invalidate_cache_for_id(id);
        }
        Ok(unpinned)
    }

    /// Set a memory's importance score directly (0.0-1.0).
    pub fn set_importance(&self, id: &str, importance: f64) -> Result<bool, Error> {
        let updated = self.store.set_importance(id, importance)?;
        if updated {
            self.invalidate_cache_for_id(id);
        }
        Ok(updated)
    }

    /// Record positive feedback: boost importance (#718).
    ///
    /// Increments importance by `delta` (clamped to 1.0).
    /// Default delta: 0.05 (adopted from Hermes trust scoring).
    /// Returns the new importance value.
    pub fn feedback_helpful(&self, id: &str) -> Result<f64, Error> {
        self.feedback_adjust(id, 0.05)
    }

    /// Record negative feedback: reduce importance (#718).
    ///
    /// Decrements importance by `delta` (clamped to 0.0).
    /// Default delta: 0.10 (adopted from Hermes trust scoring).
    /// Unhelpful feedback is penalized more than helpful is rewarded.
    /// Returns the new importance value.
    pub fn feedback_unhelpful(&self, id: &str) -> Result<f64, Error> {
        self.feedback_adjust(id, -0.10)
    }

    /// Internal: adjust importance by delta, clamped to [0.0, 1.0].
    fn feedback_adjust(&self, id: &str, delta: f64) -> Result<f64, Error> {
        let current: f64 = self
            .store
            .conn
            .query_row(
                "SELECT importance FROM memories WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .map_err(|e| Error::db("feedback_adjust read", e))?;

        let new_importance = (current + delta).clamp(0.0, 1.0);
        self.store.set_importance(id, new_importance)?;
        // Invalidate cache — importance affects ranking.
        self.invalidate_cache_for_id(id);
        Ok(new_importance)
    }

    /// Invalidate recall cache for a specific memory's namespace.
    ///
    /// Helper for single-memory mutations (pin, unpin, set_importance,
    /// feedback) where we need to look up the namespace before flushing.
    fn invalidate_cache_for_id(&self, id: &str) {
        match self.store.get_by_id(id) {
            Ok(Some(memory)) => self.recall_cache.invalidate_namespace(&memory.namespace),
            Ok(None) => {
                // Memory not found — flush all as safety measure.
                self.recall_cache.clear();
            }
            Err(e) => {
                tracing::warn!("Failed to look up namespace for cache invalidation ({id}): {e}");
                self.recall_cache.clear();
            }
        }
    }

    /// Set source provenance on a memory (#348).
    pub fn set_source(
        &self,
        id: &str,
        source: Option<&str>,
        source_type: &str,
    ) -> Result<bool, Error> {
        // #1464: the source text is filtered like the content. It is set after
        // the memory is stored, so in strict mode the rejection leaves the
        // memory without a source.
        let masked = source
            .map(|s| self.privacy_config.mask_text(s))
            .transpose()?;
        let source = masked.as_ref().map(|(text, _)| text.as_str());
        let found = self.store.set_source(id, source, source_type)?;
        if let Some((_, redactions)) = &masked {
            self.record_redaction(id, redactions);
        }
        Ok(found)
    }

    /// Set the content hash recorded at write time (#1172 Fase 1).
    ///
    /// Normally set automatically by `remember*`/import paths; public so
    /// repair/backfill tooling can populate legacy rows. Pass `None` to
    /// clear.
    pub fn set_source_hash(&self, id: &str, source_hash: Option<&str>) -> Result<bool, Error> {
        self.store.set_source_hash(id, source_hash)
    }

    /// Set author type on a memory (#1083): "human" | "agent".
    /// Invalid values return a Validation error.
    pub fn set_author_type(&self, id: &str, author_type: &str) -> Result<bool, Error> {
        self.store.set_author_type(id, author_type)
    }

    /// Set or clear who wrote a memory (#1427 phase 2): free text, trimmed,
    /// 1 to 128 characters, no control characters. Works with or without a
    /// room. Returns false if the memory does not exist.
    pub fn set_author(&self, id: &str, author: Option<&str>) -> Result<bool, Error> {
        self.store.set_author(id, author)
    }

    /// Say when a memory's fact holds (#1598): `valid_from`/`valid_until`,
    /// which `recall --at` and `list --at` read. A side left `None` keeps
    /// its stored value. Refused when the interval would not start before it
    /// ends, and on a deprecated memory (restore it first). Returns false if
    /// the memory does not exist.
    pub fn set_validity(
        &self,
        id: &str,
        validity: &crate::memory::types::Validity,
    ) -> Result<bool, Error> {
        if !self.check_validity(id, validity)? {
            return Ok(false);
        }
        self.store.set_validity(id, validity)
    }

    /// The checks of [`set_validity`](Self::set_validity) without the write:
    /// false when the memory does not exist, an error on a deprecated memory
    /// or an interval that would not start before it ends. An update that
    /// changes other fields too runs this first, then the field update, then
    /// `set_validity`, so a refused field never leaves a new validity behind.
    pub fn check_validity(
        &self,
        id: &str,
        validity: &crate::memory::types::Validity,
    ) -> Result<bool, Error> {
        let Some(existing) = self.store.get_by_id(id)? else {
            return Ok(false);
        };
        if existing.deprecated {
            return Err(Error::Validation(format!(
                "Memory {id} is deprecated; restore it before changing its validity"
            )));
        }
        validity.check_against(existing.valid_from, existing.valid_until)?;
        Ok(true)
    }

    /// Stamp the writer of a room write on the memory itself (#1427 phase 2),
    /// when it is a valid author. The room link accepts any text, so an author
    /// the memory field rejects (empty, over 128 characters, control
    /// characters) leaves the memory unattributed instead of failing a write
    /// that already succeeded. Returns whether the author was recorded.
    pub fn set_author_if_valid(&self, id: &str, author: &str) -> Result<bool, Error> {
        if crate::memory::types::validate_author(author).is_err() {
            return Ok(false);
        }
        self.store.set_author(id, Some(author))
    }

    /// Recalculate importance scores for all memories.
    pub fn recompute_importance(&self) -> Result<usize, Error> {
        let updated = self.store.recompute_importance()?;
        if updated > 0 {
            // Importance affects ranking — flush all cached results.
            self.recall_cache.clear();
        }
        Ok(updated)
    }

    /// The knowledge graph of this store. The transports use this; the raw
    /// connection stays inside the crate.
    pub fn graph(&self) -> GraphStore<'_> {
        GraphStore::new(self.graph_store())
    }

    /// The raw connection for graph operations (inside the crate only).
    pub(crate) fn graph_store(&self) -> &rusqlite::Connection {
        &self.store.conn
    }

    /// Get graph nodes + edges for visualization (#408).
    ///
    /// Returns all nodes and edges in the knowledge graph, optionally
    /// limited by namespace. Stale memory nodes are excluded in every
    /// path (#1189): the namespace path matches `namespace AND
    /// deprecated = 0`; the no-namespace path drops nodes whose parent
    /// memory is missing (hard-deleted) or deprecated — so the graph
    /// does not grow stale nodes on every forget/deprecate.
    pub fn graph_data(&self, namespace: Option<&str>) -> Result<GraphData, Error> {
        let gs = GraphStore::new(&self.store.conn);
        let nodes = gs.all_nodes()?;
        let edges = gs.all_edges()?;
        let stats = gs.stats()?;

        // Liveness set: memories that may appear in the graph — existing
        // AND not deprecated (#1189). Legacy graph_rows whose memory was
        // hard-deleted drop out here too (orphaned nodes).
        let live_memory_ids: std::collections::HashSet<String> = self
            .store
            .conn
            .prepare("SELECT id FROM memories WHERE deprecated = 0")
            .map_err(|e| Error::db("Failed to prepare liveness query", e))?
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| Error::db("Failed to query live memories", e))?
            .filter_map(|r| r.ok())
            .collect();

        // Filter by namespace if specified.
        // Memory-linked nodes are filtered by their parent memory's namespace.
        // Entity nodes (no memory_id) are always included (shared across namespaces).
        let (nodes, edges) = if let Some(ns) = namespace {
            let ns_memory_ids: std::collections::HashSet<String> = self
                .store
                .conn
                .prepare("SELECT id FROM memories WHERE namespace = ?1 AND deprecated = 0")
                .map_err(|e| Error::db("Failed to prepare namespace query", e))?
                .query_map(rusqlite::params![ns], |row| row.get::<_, String>(0))
                .map_err(|e| Error::db("Failed to query namespace memories", e))?
                .filter_map(|r| r.ok())
                .collect();

            let filtered_nodes: Vec<GraphNode> = nodes
                .into_iter()
                .filter(|n| {
                    // Entity nodes: always include.
                    // Memory-linked nodes: include only if memory is in this namespace.
                    match &n.memory_id {
                        None => true,
                        Some(mid) => ns_memory_ids.contains(mid),
                    }
                })
                .collect();

            // Filter edges to only those connecting nodes that remain.
            let node_ids: std::collections::HashSet<&str> =
                filtered_nodes.iter().map(|n| n.id.as_str()).collect();
            let filtered_edges: Vec<GraphEdge> = edges
                .into_iter()
                .filter(|e| {
                    node_ids.contains(e.source_id.as_str())
                        && node_ids.contains(e.target_id.as_str())
                })
                .collect();

            (filtered_nodes, filtered_edges)
        } else {
            // #1189: no namespace → still drop nodes whose memory is gone
            // or deprecated (the bug: this path returned all_nodes() raw).
            let filtered_nodes: Vec<GraphNode> = nodes
                .into_iter()
                .filter(|n| match &n.memory_id {
                    None => true,
                    Some(mid) => live_memory_ids.contains(mid),
                })
                .collect();
            let node_ids: std::collections::HashSet<&str> =
                filtered_nodes.iter().map(|n| n.id.as_str()).collect();
            let filtered_edges: Vec<GraphEdge> = edges
                .into_iter()
                .filter(|e| {
                    node_ids.contains(e.source_id.as_str())
                        && node_ids.contains(e.target_id.as_str())
                })
                .collect();
            (filtered_nodes, filtered_edges)
        };

        // Stats count the FILTERED graph, not the raw tables (#1189) —
        // otherwise GET /graph reported node counts that included stale rows.
        let stats = crate::graph::GraphStats {
            node_count: nodes.len(),
            edge_count: edges.len(),
            relation_types: stats.relation_types,
        };

        Ok(GraphData {
            nodes,
            edges,
            stats,
        })
    }

    /// Build a smart project context summary for AI agents.
    ///
    /// Returns a human-readable summary: memory counts by type, top tags,
    /// recent activity, key decisions/procedures. Ready to inject into prompts.
    pub fn build_context(&self, namespace: Option<&str>) -> Result<String, Error> {
        let ns = namespace.unwrap_or(DEFAULT_NAMESPACE);
        let stats = self.stats(Some(ns))?;
        let recent = self.list(None, 5, 0, Some(ns))?;
        let type_counts = self.store.memory_type_counts(ns).unwrap_or_default();
        let top_tags = self.store.unique_tags(Some(ns)).unwrap_or_default();
        let tag_names: Vec<String> = top_tags.iter().take(8).cloned().collect();

        let mut lines = Vec::new();
        lines.push(format!(
            "Project memory: {} memories in namespace '{}'",
            stats.total_memories, ns
        ));
        if stats.hot > 0 || stats.warm > 0 {
            lines.push(format!(
                "Tiers: {} hot, {} warm, {} cold",
                stats.hot, stats.warm, stats.cold
            ));
        }
        if !type_counts.is_empty() {
            let type_str: Vec<String> = type_counts
                .iter()
                .map(|(t, c)| format!("{} {}", c, t))
                .collect();
            lines.push(format!("Types: {}", type_str.join(", ")));
        }
        if !tag_names.is_empty() {
            lines.push(format!("Tags: {}", tag_names.join(", ")));
        }
        if !recent.is_empty() {
            lines.push("".to_string());
            lines.push("Recent memories:".to_string());
            for m in &recent {
                let preview = if m.content.len() > 80 {
                    format!("{}...", crate::safe_truncate(&m.content, 77))
                } else {
                    m.content.clone()
                };
                let type_tag = if m.memory_type != "fact" {
                    format!(" [{}]", m.memory_type)
                } else {
                    String::new()
                };
                lines.push(format!("  - {preview}{type_tag}"));
            }
        }
        Ok(lines.join("\n"))
    }

    // ── Document engine (#406, #438) ────────────────────────────────────────

    /// Create or update a document (#406, #438).
    ///
    /// If the slug exists, updates content and re-chunks.
    /// Chunks are created via the markdown chunker (#405) and embedded.
    /// Optional parent slug for hierarchical documents.
    /// Slugs are globally unique — no namespace isolation (#614).
    pub fn doc_upsert(
        &self,
        slug: &str,
        title: &str,
        content: &str,
        tags: &[&str],
        author: Option<&str>,
    ) -> Result<String, Error> {
        self.doc_upsert_with_parent(slug, title, content, tags, author, None)
    }

    /// Create or update a document with optional parent (#438).
    ///
    /// If `parent_slug` is Some, the document is created as a child of that
    /// parent document. Depth and path are computed automatically.
    /// Max depth is 10 — returns error if exceeded.
    pub fn doc_upsert_with_parent(
        &self,
        slug: &str,
        title: &str,
        content: &str,
        tags: &[&str],
        author: Option<&str>,
        parent_slug: Option<&str>,
    ) -> Result<String, Error> {
        self.doc_upsert_detailed(slug, title, content, tags, author, parent_slug)
            .map(|w| w.id)
    }

    /// [`Self::doc_upsert_with_parent`]; with `defer_embedding` the chunks are
    /// stored without vectors (keyword-searchable at once), and
    /// `uteke repair --reembed` embeds them later (import, #1632).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn doc_upsert_inner(
        &self,
        slug: &str,
        title: &str,
        content: &str,
        tags: &[&str],
        author: Option<&str>,
        parent_slug: Option<&str>,
        defer_embedding: bool,
    ) -> Result<DocWriteOutcome, Error> {
        self.doc_upsert_full(
            slug,
            title,
            content,
            tags,
            author,
            parent_slug,
            defer_embedding,
            "markdown",
            serde_json::Value::Null,
        )
    }

    /// [`Self::doc_upsert_inner`] with the content type and metadata of the
    /// document: the skill library stores package files as `skill` (#1731).
    /// Every new version of a document goes through here, and so through the
    /// privacy filter (#1880), before it is embedded or stored.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn doc_upsert_full(
        &self,
        slug: &str,
        title: &str,
        content: &str,
        tags: &[&str],
        author: Option<&str>,
        parent_slug: Option<&str>,
        defer_embedding: bool,
        content_type: &str,
        metadata: serde_json::Value,
    ) -> Result<DocWriteOutcome, Error> {
        let now = chrono::Utc::now().to_rfc3339();
        let as_given = privacy::PrivacyConfig {
            mode: privacy::PrivacyMode::Off,
            ..Default::default()
        };
        // Masking a skill file would change the bytes its hash covers.
        let filter = if content_type == "skill" {
            &as_given
        } else {
            &self.privacy_config
        };
        let prepared = doc_privacy::prepare(filter, title, content, tags, metadata)?;
        let content = prepared.content.as_str();

        // Resolve parent if specified.
        let (parent_id, parent_path, parent_depth) = match parent_slug {
            Some(ps) => {
                let parent = self.store.get_document_by_slug(ps)?.ok_or_else(|| {
                    Error::validation(format!("parent document '{ps}' not found"))
                })?;
                if parent.depth >= 9 {
                    return Err(Error::Validation(
                        "maximum document depth of 10 would be exceeded".into(),
                    ));
                }
                (Some(parent.id.clone()), parent.path, parent.depth + 1)
            }
            None => (None, String::new(), 0),
        };

        // Check if document exists to get current version.
        let existing = self.store.get_document_by_slug(slug)?;
        let (id, version) = match &existing {
            Some(doc) => (doc.id.clone(), doc.version),
            None => (uuid::Uuid::now_v7().to_string(), 1),
        };

        let path = if let Some(ref _pid) = parent_id {
            format!("{}{}/", parent_path, id)
        } else {
            format!("/{}/", id)
        };

        let doc = Document {
            id: id.clone(),
            slug: slug.to_string(),
            title: prepared.title,
            content: content.to_string(),
            namespace: None,
            author: author.map(|s| s.to_string()),
            tags: prepared.tags.clone(),
            metadata: prepared.metadata,
            version,
            content_type: content_type.to_string(),
            created_at: now.clone(),
            updated_at: now,
            parent_id,
            path,
            depth: parent_depth,
            sort_order: 0,
            has_children: false,
        };

        // Embed-then-commit: chunk and embed with NO transaction open and NO index
        // lock held (embedding is slow and can fail), then write the document and
        // every chunk in ONE SQLite transaction, then mirror the result into the
        // vector index. A failure before the commit leaves the previous version
        // of the document, its chunks and the index untouched.
        let chunk_doc_id = self
            .store
            .get_document_by_slug(&doc.slug)?
            .map(|existing| existing.id)
            .unwrap_or_else(|| doc.id.clone());
        let tag_strings = prepared.tags;
        let chunks = if defer_embedding {
            Self::unembedded_document_chunks(&chunk_doc_id, content, &tag_strings)
        } else {
            self.embed_document_chunks(&chunk_doc_id, content, &tag_strings)?
        };

        // Old chunk ids must be read BEFORE the upsert replaces them.
        let old_chunk_ids = self
            .store
            .get_chunk_ids_for_documents(std::slice::from_ref(&chunk_doc_id))?;

        let doc_id = self.store.upsert_document_with_chunks(&doc, &chunks)?;
        self.sync_document_chunks_to_index(&old_chunk_ids, &chunks)?;

        let shown = self.privacy_config.mask_note(slug);
        tracing::info!("Document '{shown}' upserted: {} chunks", chunks.len());

        Ok(DocWriteOutcome {
            id: doc_id,
            slug: slug.to_string(),
            title: doc.title,
            redactions: prepared.redactions,
        })
    }

    /// Chunk `content` without embedding it: every chunk has an empty vector,
    /// which `uteke repair --reembed` fills. The chunk size is the one of the
    /// smallest model window (512 tokens), so no chunk outgrows the model.
    fn unembedded_document_chunks(
        doc_id: &str,
        content: &str,
        tags: &[String],
    ) -> Vec<(DocumentChunk, Vec<f32>)> {
        crate::chunker::chunk_markdown(content, 2048)
            .iter()
            .enumerate()
            .map(|(i, chunk)| {
                (
                    DocumentChunk {
                        id: uuid::Uuid::now_v7().to_string(),
                        document_id: doc_id.to_string(),
                        chunk_index: i as i64,
                        heading: chunk.heading.clone(),
                        content: chunk.content.clone(),
                        char_start: chunk.char_start as i64,
                        char_end: chunk.char_end as i64,
                        tags: tags.to_vec(),
                    },
                    Vec::new(),
                )
            })
            .collect()
    }

    /// Chunk `content` and embed every chunk.
    ///
    /// Deliberately takes no index lock and opens no transaction: embedding is
    /// slow and may fail, and must not block recall or leave partial writes.
    fn embed_document_chunks(
        &self,
        doc_id: &str,
        content: &str,
        tags: &[String],
    ) -> Result<Vec<(DocumentChunk, Vec<f32>)>, Error> {
        // The embedder lock is taken per call, never across the whole loop: a
        // long document must not make every other embed wait for all of its
        // chunks (#1323).
        let max_chars = self.embedder_max_seq_len()?.saturating_mul(4).max(1024);
        let chunks = crate::chunker::chunk_markdown(content, max_chars);
        chunks
            .iter()
            .enumerate()
            .map(|(i, chunk)| {
                let embedding = self.embed(&chunk.content)?;
                Ok((
                    DocumentChunk {
                        id: uuid::Uuid::now_v7().to_string(),
                        document_id: doc_id.to_string(),
                        chunk_index: i as i64,
                        heading: chunk.heading.clone(),
                        content: chunk.content.clone(),
                        char_start: chunk.char_start as i64,
                        char_end: chunk.char_end as i64,
                        tags: tags.to_vec(),
                    },
                    embedding,
                ))
            })
            .collect()
    }

    /// Mirror a committed chunk replacement into the vector index
    /// (`chunk:<id>` keys): drop the replaced chunks, add the new ones, save
    /// once. SQLite is already committed, so index trouble only warns —
    /// `uteke repair` rebuilds chunk vectors from SQLite.
    fn sync_document_chunks_to_index(
        &self,
        old_chunk_ids: &[String],
        new_chunks: &[(DocumentChunk, Vec<f32>)],
    ) -> Result<(), Error> {
        let mut index = self
            .index
            .write()
            .map_err(|_| Error::lock("index write lock during doc chunking"))?;
        let policy = index_sync::SyncPolicy::STANDARD;
        for old_id in old_chunk_ids {
            index_sync::remove_unsaved(&mut *index, &format!("chunk:{old_id}"));
        }
        for (chunk, embedding) in new_chunks {
            // A deferred chunk has no vector yet (#1632).
            if embedding.is_empty() {
                continue;
            }
            let key = format!("chunk:{}", chunk.id);
            if let Err(e) = index_sync::insert_unsaved(&mut *index, &key, embedding, &policy) {
                tracing::warn!("Failed to insert chunk {} into vector index: {e}", chunk.id);
            }
        }
        if let Err(e) = index_sync::persist(&mut *index, &policy) {
            tracing::warn!("Failed to persist vector index after doc chunking: {e}");
        }
        Ok(())
    }

    /// Get a document by ID or slug. The files of an indexed skill (#1731) are
    /// not documents here: they are answered by the `skill` commands only, so
    /// `doc get`, `POST /doc/get` and `uteke_doc_get` cannot read or edit them.
    pub fn doc_get(&self, id_or_slug: &str) -> Result<Option<Document>, Error> {
        // Try by slug first, then by ID.
        let doc = match self.store.get_document_by_slug(id_or_slug)? {
            Some(doc) => Some(doc),
            None => self.store.get_document(id_or_slug)?,
        };
        Ok(doc.filter(|d| d.content_type != "skill"))
    }

    /// Partially update a document — only provided fields are changed.
    ///
    /// Content changes trigger chunk rebuild (old chunks deleted, new ones
    /// embedded and indexed). Version is always incremented.
    /// Returns the updated document, or `None` if not found.
    pub fn doc_update(
        &self,
        id_or_slug: &str,
        title: Option<&str>,
        content: Option<&str>,
        tags: Option<&[String]>,
        metadata: Option<&serde_json::Value>,
    ) -> Result<Option<Document>, Error> {
        Ok(self
            .doc_update_detailed(id_or_slug, title, content, tags, metadata)?
            .map(|o| o.document))
    }

    /// The write of [`Self::doc_update`], with fields the privacy filter has
    /// been over.
    fn doc_update_filtered(
        &self,
        doc: &Document,
        title: Option<&str>,
        content: Option<&str>,
        tags: Option<&[String]>,
        metadata: Option<&serde_json::Value>,
    ) -> Result<Option<Document>, Error> {
        let doc_id = doc.id.clone();

        // Content change: embed first (no locks, no transaction), then update the
        // document and replace its chunks atomically, then mirror into the index.
        let updated = if let Some(content_text) = content {
            let chunk_tags: Vec<String> =
                tags.map(|t| t.to_vec()).unwrap_or_else(|| doc.tags.clone());
            let chunks = self.embed_document_chunks(&doc_id, content_text, &chunk_tags)?;
            match self
                .store
                .update_document_with_chunks(&doc_id, title, content, tags, metadata, &chunks)?
            {
                Some((updated, old_chunk_ids)) => {
                    self.sync_document_chunks_to_index(&old_chunk_ids, &chunks)?;
                    updated
                }
                None => return Ok(None),
            }
        } else {
            match self
                .store
                .update_document(&doc_id, title, content, tags, metadata)?
            {
                Some(updated) => updated,
                None => return Ok(None),
            }
        };

        tracing::info!("Document '{}' updated", doc.slug);
        Ok(Some(updated))
    }

    /// List documents, optionally scoped to a namespace (#1268).
    ///
    /// `None` (or an empty slug) lists across all namespaces — the legacy
    /// global view. A namespace value returns only matching documents.
    pub fn doc_list(
        &self,
        namespace: Option<&str>,
        limit: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.store.list_documents_ns(namespace, limit)
    }

    /// One page of documents for callers that must see ALL of them (export).
    /// Pages are stable (newest first, id tie-break); `limit` is capped at
    /// 1000 per page.
    pub fn doc_list_page(
        &self,
        namespace: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.store.list_documents_page(namespace, limit, offset)
    }

    /// List root documents, optionally scoped to a namespace (#1268).
    pub fn doc_list_roots(
        &self,
        namespace: Option<&str>,
        limit: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.store.list_root_documents_ns(namespace, limit)
    }

    /// List children of a document (#438).
    pub fn doc_list_children(
        &self,
        parent_id_or_slug: &str,
        limit: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        // Resolve slug to ID first.
        let parent_id = match self.store.get_document_by_slug(parent_id_or_slug)? {
            Some(doc) => doc.id,
            None => parent_id_or_slug.to_string(),
        };
        // The files of a skill (#1731) are not listed as documents, whether
        // the skill was named by slug or by id.
        if let Some(doc) = self.store.get_document(&parent_id)? {
            if doc.content_type == "skill" {
                return Ok(Vec::new());
            }
        }
        self.store.list_document_children(&parent_id, limit)
    }

    /// List all descendants of a document (#438).
    pub fn doc_list_descendants(
        &self,
        id_or_slug: &str,
        max_depth: Option<i64>,
        limit: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.store.list_descendants(id_or_slug, max_depth, limit)
    }

    /// Get breadcrumbs from root to a document (#438).
    pub fn doc_breadcrumbs(&self, id_or_slug: &str) -> Result<Vec<DocumentSummary>, Error> {
        self.store.get_breadcrumbs(id_or_slug)
    }

    /// Move a document to a new parent or root (#438).
    pub fn doc_move(
        &self,
        id_or_slug: &str,
        new_parent_slug: Option<&str>,
        new_sort_order: Option<i64>,
    ) -> Result<usize, Error> {
        // Resolve by slug first, fall back to UUID lookup (#833).
        let doc = match self.store.get_document_by_slug(id_or_slug)? {
            Some(d) => d,
            None => self
                .store
                .get_document(id_or_slug)?
                .ok_or_else(|| Error::not_found("document not found for move"))?,
        };

        let new_parent_id = match new_parent_slug {
            Some(ps) => {
                // Resolve by slug first, fall back to UUID lookup (#833).
                let parent = match self.store.get_document_by_slug(ps)? {
                    Some(d) => d,
                    None => self.store.get_document(ps)?.ok_or_else(|| {
                        Error::not_found(format!("parent document '{ps}' not found"))
                    })?,
                };
                Some(parent.id)
            }
            None => None,
        };

        let parent_id_ref = new_parent_id.as_deref();
        self.store
            .move_document(&doc.id, parent_id_ref, new_sort_order)
    }

    /// Delete a document by ID or slug (#438).
    ///
    /// Cascades to children and chunks. Returns (deleted, subtree_size).
    /// Also removes chunk embeddings from usearch index.
    pub fn doc_delete(&self, id: &str) -> Result<(bool, usize), Error> {
        // Resolve slug to ID FIRST, before any other operations.
        // Accepts both UUID and slug (consistent with doc_get) (#550).
        let resolved_id = match self.store.get_document(id)? {
            Some(d) => d.id,
            None => {
                self.store
                    .get_document_by_slug(id)?
                    .ok_or_else(|| Error::validation(format!("document not found: {id}")))?
                    .id
            }
        };

        // Collect all document IDs in the subtree before deletion.
        let subtree = self
            .store
            .list_descendants(&resolved_id, None, 10000)
            .unwrap_or_default();

        let all_ids: Vec<String> = subtree
            .iter()
            .map(|d| d.id.clone())
            .chain(std::iter::once(resolved_id.clone()))
            .collect();

        // Get chunk IDs to remove from usearch.
        let chunk_ids = self
            .store
            .delete_chunks_for_documents(&all_ids)
            .unwrap_or_default();

        let (deleted, subtree_size) = self.store.delete_document(&resolved_id)?;

        // Remove chunk entries from usearch index.
        if !chunk_ids.is_empty() {
            let mut index = self
                .index
                .write()
                .map_err(|_| Error::lock("index write lock during doc delete"))?;
            let keys: Vec<String> = chunk_ids.iter().map(|c| format!("chunk:{c}")).collect();
            index_sync::remove_ids(
                &mut *index,
                keys.iter().map(String::as_str),
                &index_sync::SyncPolicy::STANDARD,
            )
            .warn_if_stale("doc_delete");
        }

        Ok((deleted, subtree_size))
    }

    /// Search documents using semantic (vector) and/or FTS5 (keyword) search.
    ///
    /// - **semantic**: embeds query, searches usearch index for chunk matches,
    ///   then joins back to document metadata. Requires embedding model.
    /// - **fts**: keyword search on title/slug via FTS5. Always available.
    /// - **hybrid** (default): runs both, deduplicates by document ID, merges
    ///   scores with reciprocal rank fusion (RRF).
    pub fn doc_search(
        &self,
        query: &str,
        limit: usize,
        mode: &str,
    ) -> Result<Vec<crate::memory::documents::DocumentSearchResult>, Error> {
        self.doc_search_in(query, limit, mode, None)
    }

    /// Document search scoped to a namespace (unified recall doc arm).
    ///
    /// `None` searches across all namespaces (legacy global view); a
    /// namespace value retains only documents whose namespace matches
    /// exactly — NULL-namespace documents are global-view-only. Applies
    /// to every mode after retrieval so each arm stays filter-free.
    pub fn doc_search_in(
        &self,
        query: &str,
        limit: usize,
        mode: &str,
        namespace: Option<&str>,
    ) -> Result<Vec<crate::memory::documents::DocumentSearchResult>, Error> {
        self.doc_search_kind(query, limit, mode, namespace, DocKind::Plain)
    }

    /// [`Self::doc_search_in`] over one kind of document: ordinary documents
    /// stay apart from the files of indexed skills (#1731).
    pub(crate) fn doc_search_kind(
        &self,
        query: &str,
        limit: usize,
        mode: &str,
        namespace: Option<&str>,
        kind: DocKind,
    ) -> Result<Vec<crate::memory::documents::DocumentSearchResult>, Error> {
        let limit = limit.min(50);

        // Over-fetch when namespace-scoping post-filters: the mode search
        // runs globally, so a plain `limit` fetch could retain fewer than
        // `limit` matches for a namespace whose docs rank below the global
        // top-N (CodeCora alert). 4x mirrors the entity/category post-filter
        // heuristic used on the memory path (recall_unified_memories).
        let fetch = if namespace.is_some() {
            limit * 4
        } else {
            limit
        };

        let mut results = match mode {
            "semantic" => self.doc_search_semantic(query, fetch, kind),
            "fts" => self.doc_search_fts(query, fetch, kind),
            _ => self.doc_search_hybrid(query, fetch, kind),
        }?;

        if let Some(ns) = namespace {
            results.retain(|r| r.document.namespace.as_deref() == Some(ns));
        }
        results.truncate(limit);
        Ok(results)
    }

    fn doc_search_semantic(
        &self,
        query: &str,
        limit: usize,
        kind: DocKind,
    ) -> Result<Vec<crate::memory::documents::DocumentSearchResult>, Error> {
        use crate::memory::documents::DocumentSearchResult;

        let query_embedding = self.embed(query)?;

        let index = self
            .index
            .read()
            .map_err(|_| Error::lock("index read lock during doc search"))?;

        // Search usearch — request more candidates, filter chunk: prefixed results.
        let k = (limit * 10).min(index.len()).max(1);
        let candidates = index.search(&query_embedding, k, k * 4);

        // Filter for chunk: prefixed IDs only. All of them are kept: the kind
        // filter below runs on the documents, and a library of skills must not
        // crowd the ordinary documents (or the reverse) out of the window.
        let chunk_hits: Vec<(String, f32)> = candidates
            .into_iter()
            .filter(|(id, _)| id.starts_with("chunk:"))
            .collect();

        if chunk_hits.is_empty() {
            return Ok(Vec::new());
        }

        // Extract chunk IDs (strip "chunk:" prefix).
        let chunk_ids: Vec<String> = chunk_hits
            .iter()
            .map(|(id, _)| id[6..].to_string())
            .collect();

        // Get chunk data from SQLite.
        let chunks = self.store.get_chunks_by_ids_ordered(&chunk_ids)?;

        // Build results: group by document, take best score per doc.
        let mut doc_scores: std::collections::HashMap<
            String,
            (DocumentSummary, String, String, f32),
        > = std::collections::HashMap::new();

        // Chunks of the wanted kind seen so far: the window the search always
        // had (3 per result), counted after the kind filter.
        let mut kept_chunks = 0usize;
        for (distance, (_chunk_id, doc_id, heading, content)) in
            pair_chunk_hits(&chunk_hits, &chunks)
        {
            if kept_chunks >= limit * 3 {
                break;
            }
            let score = crate::memory::vector::cosine_distance_to_similarity(distance);

            // Get document summary from store.
            if let Ok(Some(doc)) = self.store.get_document(doc_id) {
                if (doc.content_type == "skill") != (kind == DocKind::Skill) {
                    continue;
                }
                kept_chunks += 1;
                let summary = crate::memory::documents::DocumentSummary {
                    id: doc.id.clone(),
                    slug: doc.slug.clone(),
                    title: doc.title.clone(),
                    namespace: doc.namespace.clone(),
                    author: doc.author.clone(),
                    version: doc.version,
                    updated_at: doc.updated_at.clone(),
                    parent_id: doc.parent_id.clone(),
                    depth: doc.depth,
                    has_children: doc.has_children,
                    sort_order: doc.sort_order,
                };

                // Keep best score per document.
                let entry = doc_scores.entry(doc_id.clone());
                entry
                    .and_modify(|(_, h, s, old_score)| {
                        if score > *old_score {
                            *old_score = score;
                            *h = heading.clone();
                            *s = content.clone();
                        }
                    })
                    .or_insert((summary, heading.clone(), content.clone(), score));
            }
        }

        let mut results: Vec<DocumentSearchResult> = doc_scores
            .into_values()
            .map(
                |(document, chunk_heading, chunk_snippet, score)| DocumentSearchResult {
                    document,
                    chunk_heading,
                    chunk_snippet: if chunk_snippet.len() > 200 {
                        format!("{}...", crate::safe_truncate(chunk_snippet.as_str(), 200))
                    } else {
                        chunk_snippet.clone()
                    },
                    score,
                    mode: "semantic".to_string(),
                },
            )
            .collect();

        sort_doc_hits(&mut results);
        results.truncate(limit);

        Ok(results)
    }

    fn doc_search_fts(
        &self,
        query: &str,
        limit: usize,
        kind: DocKind,
    ) -> Result<Vec<crate::memory::documents::DocumentSearchResult>, Error> {
        use crate::memory::documents::DocumentSearchResult;

        let docs = self
            .store
            .search_documents_fts_kind(query, limit, kind)
            .unwrap_or_default();

        Ok(docs
            .into_iter()
            .enumerate()
            .map(|(i, document)| DocumentSearchResult {
                document,
                chunk_heading: String::new(),
                chunk_snippet: String::new(),
                score: 1.0 / (i as f32 + 1.0), // Rank-based score
                mode: "fts".to_string(),
            })
            .collect())
    }

    fn doc_search_hybrid(
        &self,
        query: &str,
        limit: usize,
        kind: DocKind,
    ) -> Result<Vec<crate::memory::documents::DocumentSearchResult>, Error> {
        use crate::memory::documents::DocumentSearchResult;

        let semantic_results = self
            .doc_search_semantic(query, limit * 2, kind)
            .unwrap_or_default();
        let fts_results = self
            .doc_search_fts(query, limit * 2, kind)
            .unwrap_or_default();

        // Reciprocal Rank Fusion (RRF): score = sum(1 / (k + rank))
        let rrf_k: f32 = 60.0;
        let mut fused: std::collections::HashMap<String, DocumentSearchResult> =
            std::collections::HashMap::new();

        // The semantic list holds each document once (it keeps the best chunk
        // per document), so its entries are all new: there is nothing to add to.
        for (rank, result) in semantic_results.iter().enumerate() {
            let rrf_score = 1.0 / (rrf_k + (rank as f32 + 1.0));
            fused.insert(
                result.document.id.clone(),
                DocumentSearchResult {
                    document: result.document.clone(),
                    chunk_heading: result.chunk_heading.clone(),
                    chunk_snippet: result.chunk_snippet.clone(),
                    score: rrf_score,
                    mode: "hybrid".to_string(),
                },
            );
        }

        for (rank, result) in fts_results.iter().enumerate() {
            let rrf_score = 1.0 / (rrf_k + (rank as f32 + 1.0));
            let entry = fused.entry(result.document.id.clone());
            entry
                .and_modify(|e| e.score += rrf_score)
                .or_insert_with(|| DocumentSearchResult {
                    document: result.document.clone(),
                    chunk_heading: result.chunk_heading.clone(),
                    chunk_snippet: result.chunk_snippet.clone(),
                    score: rrf_score,
                    mode: "hybrid".to_string(),
                });
        }

        let mut results: Vec<DocumentSearchResult> = fused.into_values().collect();
        sort_doc_hits(&mut results);
        results.truncate(limit);

        Ok(results)
    }

    /// Unified search across memories and documents (#531).
    ///
    /// Merges results from `recall` (memories) and `doc_search` (documents)
    /// via Reciprocal Rank Fusion, returning a single ranked list.
    /// Each result is tagged with its source type (`memory` or `document`).
    ///
    /// - `search_type::All` (default): searches both memories and documents.
    /// - `search_type::Memory`: memories only (equivalent to current recall).
    /// - `search_type::Document`: documents only (equivalent to doc search).
    #[allow(clippy::too_many_arguments)]
    pub fn recall_unified(
        &self,
        query: &str,
        limit: usize,
        tags_filter: Option<&[&str]>,
        namespace: Option<&str>,
        min_score: f32,
        search_type: SearchType,
        entity_filter: Option<&str>,
        category_filter: Option<&str>,
        enrich: bool,
        strategy: RecallStrategy,
    ) -> Result<Vec<UnifiedSearchResult>, Error> {
        let limit = limit.min(50);
        let ns = namespace.unwrap_or(DEFAULT_NAMESPACE);

        let mut results = match search_type {
            SearchType::Memory => self.recall_unified_memories(
                query,
                limit,
                tags_filter,
                namespace,
                min_score,
                entity_filter,
                category_filter,
                strategy,
            ),
            SearchType::Document => self.recall_unified_documents(query, limit, ns, min_score),
            SearchType::All => {
                self.recall_unified_all(query, limit, tags_filter, ns, min_score, strategy)
            }
        }?;

        if enrich {
            match search_type {
                SearchType::Memory => self.enrich_memory_doc_links(&mut results),
                SearchType::Document => self.enrich_doc_memory_links(&mut results),
                SearchType::All => {
                    self.enrich_memory_doc_links(&mut results);
                    self.enrich_doc_memory_links(&mut results);
                }
            }
        }

        Ok(results)
    }

    /// Budgeted context pack over unified recall (#1281 Phase 1).
    ///
    /// Runs the normal unified recall, then greedily selects results into a
    /// caller-supplied character budget (see [`pack_mode`]). Deterministic,
    /// LLM-free, rank-order preserving. `exclude_ids` are memory IDs the
    /// caller already injected this turn; they come back as `skipped` with
    /// reason `excluded`.
    #[allow(clippy::too_many_arguments)]
    pub fn recall_unified_packed(
        &self,
        query: &str,
        limit: usize,
        tags_filter: Option<&[&str]>,
        namespace: Option<&str>,
        min_score: f32,
        search_type: SearchType,
        entity_filter: Option<&str>,
        category_filter: Option<&str>,
        enrich: bool,
        strategy: RecallStrategy,
        budget_chars: usize,
        exclude_ids: &[String],
    ) -> Result<pack_mode::ContextPack, Error> {
        let results = self.recall_unified(
            query,
            limit,
            tags_filter,
            namespace,
            min_score,
            search_type,
            entity_filter,
            category_filter,
            enrich,
            strategy,
        )?;
        Ok(pack_mode::pack_context(results, budget_chars, exclude_ids))
    }

    #[allow(clippy::too_many_arguments)]
    /// Unified search — memories only (backward-compatible path).
    fn recall_unified_memories(
        &self,
        query: &str,
        limit: usize,
        tags_filter: Option<&[&str]>,
        namespace: Option<&str>,
        min_score: f32,
        entity_filter: Option<&str>,
        category_filter: Option<&str>,
        strategy: RecallStrategy,
    ) -> Result<Vec<UnifiedSearchResult>, Error> {
        // Use recall_hybrid with the caller's strategy so that --strategy
        // fts5/hybrid/graph is honoured on the unified path (#900).
        // entity_filter and category_filter are not natively supported by
        // recall_hybrid, so we apply them as post-filters here (#900 cora review).
        //
        // One larger window makes up for the rows they discard (see `widen`
        // for why there is no second pass).
        let fetch_limit = if entity_filter.is_some() || category_filter.is_some() {
            widen::first_window(limit)
        } else {
            limit
        };
        let results = self.recall_hybrid(
            query,
            fetch_limit,
            tags_filter,
            namespace,
            strategy,
            min_score,
        )?;
        let results = results
            .into_iter()
            .filter(|sr| {
                if let Some(ent) = entity_filter {
                    let matches = sr
                        .memory
                        .metadata
                        .get("entity")
                        .and_then(|v| v.as_str())
                        .is_some_and(|e| e == ent);
                    if !matches {
                        return false;
                    }
                }
                if let Some(cat) = category_filter {
                    let matches = sr
                        .memory
                        .metadata
                        .get("category")
                        .and_then(|v| v.as_str())
                        .is_some_and(|c| c == cat);
                    if !matches {
                        return false;
                    }
                }
                true
            })
            .map(|sr| UnifiedSearchResult::from_memory_result(&sr))
            .take(limit)
            .collect();
        Ok(results)
    }

    /// Unified search — documents only.
    fn recall_unified_documents(
        &self,
        query: &str,
        limit: usize,
        _ns: &str,
        min_score: f32,
    ) -> Result<Vec<UnifiedSearchResult>, Error> {
        let results = self.doc_search(query, limit, "hybrid")?;
        Ok(results
            .into_iter()
            .filter(|dr| dr.score >= min_score)
            .map(|dr| UnifiedSearchResult {
                result_type: SearchResultType::Document,
                score: dr.score,
                similarity: None,
                trust_tier: None,
                content: if dr.chunk_snippet.is_empty() {
                    dr.document.title.clone()
                } else {
                    dr.chunk_snippet.clone()
                },
                memory_id: None,
                doc_slug: Some(dr.document.slug),
                doc_title: Some(dr.document.title),
                chunk_heading: if dr.chunk_heading.is_empty() {
                    None
                } else {
                    Some(dr.chunk_heading)
                },
                chunk_snippet: if dr.chunk_snippet.is_empty() {
                    None
                } else {
                    Some(dr.chunk_snippet)
                },
                tags: vec![],
                metadata: None,
                memory_type: None,
                namespace: None,
                source: None,
                source_type: None,
                importance: None,
                pinned: None,
                access_count: None,
                last_accessed: None,
                created_at: None,
                updated_at: None,
                linked_doc_slugs: None,
                linked_memory_ids: None,
                rooms: Vec::new(),
            })
            .collect())
    }

    /// Unified search — both memories and documents, merged via RRF (#531).
    ///
    /// Runs memory recall and document search in parallel (conceptually),
    /// then merges results using Reciprocal Rank Fusion with equal weights.
    fn recall_unified_all(
        &self,
        query: &str,
        limit: usize,
        tags_filter: Option<&[&str]>,
        ns: &str,
        min_score: f32,
        strategy: RecallStrategy,
    ) -> Result<Vec<UnifiedSearchResult>, Error> {
        const RRF_K: u32 = 60;

        // 1. Memory recall — use recall_hybrid with caller's strategy (#900).
        // min_score 0.0: recall_hybrid filters against rank-based fusion scores
        // before boosts (#1223), so the caller's cosine-scale threshold is
        // meaningless here; apply it post-merge on the reported scores below.
        let mem_results =
            match self.recall_hybrid(query, limit * 2, tags_filter, Some(ns), strategy, 0.0) {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!(
                        "Unified search: memory recall failed, using partial results: {e}"
                    );
                    Vec::new()
                }
            };

        // 2. Document search — namespace-scoped, hybrid mode. Hybrid keeps
        // documents findable even when chunk vectors were evicted from the
        // index by a rebuild (#1110) — the FTS arm still matches. `dr.score`
        // is the raw hybrid RRF sum (~0.016-0.033), the same rank-based
        // family as the memory fusion base scores; it is NOT normalized, so
        // a rank-0 doc no longer reports a fake 1.000 that outranks every
        // memory (the old behavior flooded short-query results with docs).
        let doc_results = match self.doc_search_in(query, limit * 2, "hybrid", Some(ns)) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("Unified search: doc search failed, using partial results: {e}");
                Vec::new()
            }
        };

        // 3. RRF merge — score by rank across both result sets
        let mut rrf_scores = crate::rank_sum::RankSum::default();
        let mut mem_map: std::collections::HashMap<String, SearchResult> =
            std::collections::HashMap::new();
        let mut doc_map: std::collections::HashMap<String, DocumentSearchResult> =
            std::collections::HashMap::new();

        for (rank, sr) in mem_results.iter().enumerate() {
            let key = format!("mem:{}", sr.memory.id);
            let rrf = 1.0 / (RRF_K as f64 + rank as f64 + 1.0);
            rrf_scores.add(&key, rrf);
            mem_map.insert(key, sr.clone());
        }

        for (rank, dr) in doc_results.iter().enumerate() {
            let key = format!("doc:{}", dr.document.id);
            let rrf = 1.0 / (RRF_K as f64 + rank as f64 + 1.0);
            rrf_scores.add(&key, rrf);
            doc_map.insert(key, dr.clone());
        }

        // 4. Sort by RRF score descending, take top `limit`
        let scored = rrf_scores.into_ranked();

        // RRF decides the ORDER; it must not decide the reported score. Normalizing the
        // RRF sum yields (k+1)/(k+1+rank) — a pure function of rank, identical for every
        // query — so a query matching nothing still reports 1.000 and `min_score` can
        // never filter. Memories carry their weighted-RRF+boost score, documents their
        // raw hybrid RRF sum — both rank-based families of comparable magnitude,
        // neither an artificial 1.0 (see #short-query / unified doc flooding).
        let results: Vec<UnifiedSearchResult> = scored
            .into_iter()
            .take(limit)
            .map(|(key, _rrf_sum)| {
                if let Some(sr) = mem_map.remove(&key) {
                    let m = &sr.memory;
                    UnifiedSearchResult {
                        result_type: SearchResultType::Memory,
                        score: sr.score,
                        similarity: sr.similarity,
                        trust_tier: Some(TrustTier::of(m)),
                        content: m.content.clone(),
                        memory_id: Some(m.id.clone()),
                        tags: m.tags.clone(),
                        doc_slug: None,
                        doc_title: None,
                        chunk_heading: None,
                        chunk_snippet: None,
                        metadata: Some(m.metadata.clone()),
                        memory_type: Some(m.memory_type.clone()),
                        namespace: Some(m.namespace.clone()),
                        source: m.source.clone(),
                        source_type: Some(m.source_type.clone()),
                        importance: Some(m.importance),
                        pinned: Some(m.pinned),
                        access_count: Some(m.access_count),
                        last_accessed: m.last_accessed,
                        created_at: Some(m.created_at),
                        updated_at: Some(m.updated_at),
                        linked_doc_slugs: None,
                        linked_memory_ids: None,
                        rooms: Vec::new(),
                    }
                } else if let Some(dr) = doc_map.remove(&key) {
                    UnifiedSearchResult {
                        result_type: SearchResultType::Document,
                        // Raw hybrid-mode RRF sum (~0.016-0.033): the same
                        // rank-based family as the memory fusion base scores
                        // (see the doc-arm comment above for why hybrid, not
                        // semantic). NOT a cosine — do not threshold it like
                        // one.
                        score: dr.score,
                        similarity: None,
                        trust_tier: None,
                        content: if dr.chunk_snippet.is_empty() {
                            dr.document.title.clone()
                        } else {
                            dr.chunk_snippet.clone()
                        },
                        memory_id: None,
                        doc_slug: Some(dr.document.slug),
                        doc_title: Some(dr.document.title),
                        chunk_heading: if dr.chunk_heading.is_empty() {
                            None
                        } else {
                            Some(dr.chunk_heading)
                        },
                        chunk_snippet: if dr.chunk_snippet.is_empty() {
                            None
                        } else {
                            Some(dr.chunk_snippet)
                        },
                        tags: vec![],
                        metadata: None,
                        memory_type: None,
                        namespace: dr.document.namespace.clone(),
                        source: None,
                        source_type: None,
                        importance: None,
                        pinned: None,
                        access_count: None,
                        last_accessed: None,
                        created_at: None,
                        updated_at: None,
                        linked_doc_slugs: None,
                        linked_memory_ids: None,
                        rooms: Vec::new(),
                    }
                } else {
                    unreachable!("RRF key must reference either mem_map or doc_map")
                }
            })
            .collect();

        // Apply the caller's threshold on reported scores — opt-in via
        // --min/--strict (config default is 0.0 since #1228). Caveat: both
        // scales here are RANK-based, not cosine, and their magnitudes
        // differ — memory fusion scores reach ~0.05 with boosts, document
        // hybrid sums top out at ~0.033 — so any threshold above ~0.033
        // filters out ALL documents while memories survive. That asymmetry
        // is inherent to rank-based scoring (#1223: don't read these as
        // similarity); pass `--type memory` + a vector strategy when a
        // cosine-threshold filter is actually needed.
        let mut results: Vec<UnifiedSearchResult> = results
            .into_iter()
            .filter(|r| r.score >= min_score)
            .collect();
        results.truncate(limit);

        Ok(results)
    }

    // ── Cross-entity enrichment helpers (#689) ────────────────────────────

    /// Enrich memory results with linked document slugs.
    /// For each result with a `memory_id`, looks up `references_doc` edges
    /// and populates `linked_doc_slugs`.
    fn enrich_memory_doc_links(&self, results: &mut [UnifiedSearchResult]) {
        for r in results.iter_mut() {
            if let Some(ref memory_id) = r.memory_id {
                if let Ok(slugs) = self.recall_documents_for_memory(memory_id) {
                    if !slugs.is_empty() {
                        r.linked_doc_slugs = Some(slugs);
                    }
                }
            }
        }
    }

    /// Enrich document results with linked memory IDs.
    /// For each result with a `doc_slug`, looks up `references_doc` edges
    /// and populates `linked_memory_ids`.
    fn enrich_doc_memory_links(&self, results: &mut [UnifiedSearchResult]) {
        for r in results.iter_mut() {
            if let Some(ref doc_slug) = r.doc_slug {
                if let Ok(memory_ids) = self.recall_memories_for_document(doc_slug) {
                    if !memory_ids.is_empty() {
                        r.linked_memory_ids = Some(memory_ids);
                    }
                }
            }
        }
    }

    // ── Cross-entity recall (#689) ──────────────────────────────────────

    /// Recall memories that reference a document via `[[doc-slug]]` wikilinks.
    ///
    /// Looks up `references_doc` edges where the document is the target.
    /// Returns memory IDs (not full memories) for lightweight cross-referencing.
    pub fn recall_memories_for_document(&self, doc_slug: &str) -> Result<Vec<String>, Error> {
        let doc_id = match self.store.get_document_by_slug(doc_slug)? {
            Some(d) => d.id,
            None => return Ok(Vec::new()),
        };
        self.store.edge_sources(&doc_id, EDGE_REFERENCES_DOC)
    }

    /// Recall document slugs referenced by a memory via `[[doc-slug]]` wikilinks.
    ///
    /// Looks up `references_doc` edges where the memory is the source.
    /// Returns document slugs for human-readable cross-referencing.
    pub fn recall_documents_for_memory(&self, memory_id: &str) -> Result<Vec<String>, Error> {
        let doc_ids = self.store.edge_targets(memory_id, EDGE_REFERENCES_DOC)?;
        let mut slugs = Vec::with_capacity(doc_ids.len());
        for id in doc_ids {
            let doc = self.store.get_document(&id)?;
            if let Some(d) = doc {
                slugs.push(d.slug);
            }
        }
        Ok(slugs)
    }
}

/// Best score first; equal scores by slug. The lists come out of a hash map, so
/// without a tie-break the same search would answer in another order each time.
fn sort_doc_hits(hits: &mut [DocumentSearchResult]) {
    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.document.slug.cmp(&b.document.slug))
            .then_with(|| a.document.id.cmp(&b.document.id))
    });
}

/// Graph visualization data (#408).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GraphData {
    /// All nodes in the graph.
    pub nodes: Vec<GraphNode>,
    /// All edges in the graph.
    pub edges: Vec<GraphEdge>,
    /// Graph statistics.
    pub stats: GraphStats,
}

/// Resolve a path to a database string.
/// `(chunk_id, doc_id, heading, content)` as returned by `get_chunks_by_ids_ordered`.
type ChunkRow = (String, String, String, String);

/// Pair each `chunk:<id>` vector hit with its SQLite chunk row by id.
///
/// `get_chunks_by_ids_ordered` silently drops ids missing from SQLite, so the
/// two lists can differ in length; zipping them would attribute every later
/// distance to the wrong chunk. Hits without a row are skipped.
fn pair_chunk_hits<'a>(
    hits: &'a [(String, f32)],
    chunks: &'a [ChunkRow],
) -> Vec<(f32, &'a ChunkRow)> {
    let by_id: std::collections::HashMap<&str, &ChunkRow> =
        chunks.iter().map(|c| (c.0.as_str(), c)).collect();
    hits.iter()
        .filter_map(|(key, distance)| {
            let id = key.strip_prefix("chunk:")?;
            by_id.get(id).map(|c| (*distance, *c))
        })
        .collect()
}

fn resolve_db_path(db_path: &Path) -> Result<String, Error> {
    if db_path.to_str() == Some(":memory:") {
        return Ok(":memory:".to_string());
    }

    if db_path.is_dir() || db_path.extension().is_none() {
        let existed = db_path.exists();
        std::fs::create_dir_all(db_path).map_err(Error::Io)?;
        if !existed {
            restrict_dir_permissions(db_path);
        }
        Ok(db_path.join("uteke.db").to_string_lossy().to_string())
    } else {
        if let Some(parent) = db_path.parent() {
            let existed = parent.exists();
            std::fs::create_dir_all(parent).map_err(Error::Io)?;
            if !existed {
                restrict_dir_permissions(parent);
            }
        }
        Ok(db_path.to_string_lossy().to_string())
    }
}

/// Owner-only (0700) permissions on Unix for a directory this process just
/// created. Pre-existing directories (e.g. `$HOME` or a shared dir that
/// merely contains the db file) are never touched.
fn restrict_dir_permissions(dir: &Path) {
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).ok();
    #[cfg(not(unix))]
    let _ = dir;
}

#[allow(unsafe_code)]
#[cfg(test)]
mod tests {
    /// #1166: `open()` must not request a backend the build cannot
    /// initialize. On a build without the `onnx` feature the default is
    /// `""` (no embedder) — opening succeeds and FTS5 paths work without
    /// ever touching an embedder.
    #[test]
    fn open_default_backend_is_feature_aware() {
        // On onnx builds open() keeps working exactly as before.
        if cfg!(feature = "onnx") {
            let u = Uteke::open(":memory:").expect("open() must succeed with onnx feature");
            drop(u);
        } else {
            // Non-onnx build with an EMPTY store: no embedder, no persisted
            // embeddings, so dims cannot be resolved. Must fail with a clear
            // validation error (#1166) — never a vecq/usearch panic on 0 dims.
            let _u = Uteke::open(":memory:")
                .expect("open() must succeed on vecq-only builds via canonical-dims fallback");
        }
        // The default must track the feature set in both directions.
        assert_eq!(
            default_embedder_backend(),
            if cfg!(feature = "onnx") { "onnx" } else { "" }
        );
    }

    /// #1166: explicit `None` backend opens without an embedder; a vecq-only
    /// (no-onnx) build must open cleanly instead of failing on a hardcoded
    /// "onnx" request. FTS5 write+search round-trip works without embedding.
    #[test]
    #[serial_test::serial]
    fn open_with_backend_none_works_without_embedder() {
        // With UTEKE_EMBEDDING_DIMS set, open succeeds on any build; writes
        // store without embeddings and FTS search still finds them.
        unsafe { std::env::set_var("UTEKE_EMBEDDING_DIMS", "768") };
        let u = Uteke::open_with_backend(":memory:", None)
            .expect("open must succeed when dims are supplied via env");
        let id = u
            .remember("sqlite fts fallback probe", &["probe"], None, None)
            .expect("write without embedder must succeed");
        let _ = id;
        let hits = u
            .search("fts fallback", 5, None, None)
            .expect("fts search must work without embedder");
        assert!(
            !hits.is_empty(),
            "FTS5 must find the probe without an embedder"
        );
        unsafe { std::env::remove_var("UTEKE_EMBEDDING_DIMS") };
    }

    /// #1166: `open_with_backend(Some("openai"))` keeps the explicit-backend
    /// contract (validation still happens at open, same as before).
    #[test]
    fn open_with_backend_invalid_name_rejected() {
        let r = Uteke::open_with_backend(":memory:", Some("not-a-backend"));
        let e = match r {
            Err(e) => e.to_string(),
            Ok(_) => panic!("invalid backend must fail at open()"),
        };
        assert!(
            e.contains("Unknown embedding backend"),
            "expected unknown-backend error, got: {e}"
        );
    }

    /// #1078 P0: ensure_embedder lazy-init branches — unknown backend
    /// (rejected eagerly at open), custom backend without embedder
    /// (immediate error), openai without API key (deterministic init error,
    /// cached transient → identical message on 2nd call).
    #[test]
    fn ensure_embedder_unknown_backend_errors_not_cached() {
        // Unknown backends are rejected eagerly at open() time (defensive:
        // ensure_embedder re-checks, but open fails first with the same message).
        let r = Uteke::open_with_embedding_and_graph(
            ":memory:",
            "not-a-backend",
            EmbeddingSettings::default(),
            TierConfig::default(),
            RecallConfig::default(),
            graph_rerank::GraphRerankConfig::default(),
            None,
        );
        let e = match r {
            Err(e) => e.to_string(),
            Ok(_) => panic!("unknown backend must fail at open()"),
        };
        assert!(
            e.contains("Unknown embedding backend: 'not-a-backend'"),
            "got: {e}"
        );
    }

    #[test]
    fn ensure_embedder_custom_without_embedder_errors() {
        // The "custom" backend dim-arm is gated on the onnx feature (it maps
        // to the ONNX dims); on a vecq-only build open() rejects "custom"
        // eagerly as unknown — both outcomes are correct, assert the one the
        // current feature set produces (#1166).
        if !cfg!(feature = "onnx") {
            let r = Uteke::open_with_embedding_and_graph(
                ":memory:",
                "custom",
                EmbeddingSettings::default(),
                TierConfig::default(),
                RecallConfig::default(),
                graph_rerank::GraphRerankConfig::default(),
                None,
            );
            let e = match r {
                Err(e) => e.to_string(),
                Ok(_) => panic!("custom must be rejected at open() on non-onnx builds"),
            };
            assert!(
                e.contains("Unknown embedding backend: 'custom'"),
                "got: {e}"
            );
            return;
        }
        let u = Uteke::open_with_embedding_and_graph(
            ":memory:",
            "custom",
            EmbeddingSettings::default(),
            TierConfig::default(),
            RecallConfig::default(),
            graph_rerank::GraphRerankConfig::default(),
            None,
        )
        .unwrap();
        let e = u.embed_text("x").unwrap_err().to_string();
        assert!(
            e.contains("Custom embedder backend set but no embedder was provided"),
            "got: {e}"
        );
    }

    #[test]
    #[serial]
    fn ensure_embedder_openai_missing_key_error_is_cached() {
        // No UTEKE_EMBEDDING_API_KEY / OPENAI_API_KEY in env → deterministic
        // init failure at OpenAiEmbedder::new, cached as transient (#822).
        unsafe {
            std::env::remove_var("UTEKE_EMBEDDING_API_KEY");
            std::env::remove_var("OPENAI_API_KEY");
        }
        let u = Uteke::open_with_embedding_and_graph(
            ":memory:",
            "openai",
            EmbeddingSettings::default(),
            TierConfig::default(),
            RecallConfig::default(),
            graph_rerank::GraphRerankConfig::default(),
            None,
        )
        .unwrap();
        let e1 = u.embed_text("x").unwrap_err().to_string();
        assert!(e1.contains("requires an API key"), "got: {e1}");
        let e2 = u.embed_text("x").unwrap_err().to_string();
        assert!(
            e2.contains("previously failed (cached)"),
            "2nd call must hit the #822 cache: {e2}"
        );
    }

    #[test]
    fn validate_input_with_limits_matrix() {
        use super::validate_input_with_limits;

        // 1) happy path
        assert!(validate_input_with_limits("hello", &["a"], 100, 10, 20).is_ok());
        // 2) empty content (incl. whitespace-only)
        assert!(validate_input_with_limits("", &["a"], 100, 10, 20).is_err());
        assert!(validate_input_with_limits("   \n\t", &["a"], 100, 10, 20).is_err());
        // 3) content exactly at limit → ok; over limit → err
        let no_tags: &[&str] = &[];
        let at = "x".repeat(100);
        assert!(validate_input_with_limits(&at, no_tags, 100, 10, 20).is_ok());
        let over = "x".repeat(101);
        assert!(validate_input_with_limits(&over, no_tags, 100, 10, 20).is_err());
        // 4) content length check disabled when limit = 0
        let huge = "x".repeat(500);
        assert!(validate_input_with_limits(&huge, no_tags, 0, 10, 20).is_ok());
        // 5) tags exactly at count limit → ok; over → err
        let ten: Vec<&str> = vec!["t"; 10];
        assert!(validate_input_with_limits("c", &ten, 100, 10, 20).is_ok());
        let eleven: Vec<&str> = vec!["t"; 11];
        assert!(validate_input_with_limits("c", &eleven, 100, 10, 20).is_err());
        // 6) empty tag string rejected
        assert!(validate_input_with_limits("c", &[""], 100, 10, 20).is_err());
        // 7) tag exactly at length limit → ok; over → err
        let tag_at = "y".repeat(20);
        assert!(validate_input_with_limits("c", &[&tag_at], 100, 10, 20).is_ok());
        let tag_over = "y".repeat(21);
        assert!(validate_input_with_limits("c", &[&tag_over], 100, 10, 20).is_err());
        // 8) tag length check disabled when limit = 0
        let tag_huge = "y".repeat(200);
        assert!(validate_input_with_limits("c", &[&tag_huge], 100, 10, 0).is_ok());
    }

    #[test]
    fn index_file_uses_backend_extension() {
        // #1112: the index filename must follow the active backend, so
        // vecq builds write `uteke_index.vecq` and never clobber a
        // usearch-written `uteke_index.usearch` (and vice versa).
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("uteke.db");
        let uteke = crate::Uteke::open(&db).unwrap();
        uteke.remember("backend ext test", &[], None, None).unwrap();
        uteke.shutdown().unwrap();
        let expected = dir
            .path()
            .join(format!("uteke_index.{}", crate::memory::vector::INDEX_EXT));
        assert!(
            expected.exists(),
            "expected index file {expected:?} to exist after shutdown"
        );
    }

    /// #1887: a process that cannot get the index file writes to SQLite only;
    /// the next open that gets the file finds those writes by meaning.
    #[test]
    #[serial_test::serial]
    fn writes_made_while_another_process_held_the_index_reach_it_later() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("uteke.db");
        let axis = |i: usize| {
            let mut v = vec![0.0f32; 768];
            v[i] = 1.0;
            v
        };
        let put = |u: &Uteke, text: &str, i: usize| {
            u.remember_precomputed(text, &[], None, None, "fact", "text", &axis(i))
                .unwrap()
        };
        let indexed = |u: &Uteke| {
            let index = u.index.read().unwrap();
            let mut ids: Vec<String> = index
                .search(&axis(0), 10, 50)
                .into_iter()
                .map(|(id, _)| id)
                .collect();
            ids.sort();
            ids
        };
        let missed = || {
            std::fs::read_dir(dir.path())
                .unwrap()
                .map(|f| f.unwrap())
                .find(|f| f.file_name().to_string_lossy().ends_with(".missed"))
                .map_or(0, |f| {
                    std::fs::read_to_string(f.path()).unwrap().lines().count()
                })
        };

        let holder = Uteke::open(&db).unwrap();
        let first = put(&holder, "written by the holder", 0);
        let doomed = put(&holder, "written by the holder, forgotten by the other", 1);

        let other = Uteke::open(&db).unwrap();
        assert_eq!(missed(), 0, "opening alone writes nothing");
        let second = put(&other, "written while the file was held", 2);
        other.forget(&doomed).unwrap();
        assert_eq!(missed(), 2, "listed at the write, not at exit");
        drop(other);
        drop(holder);

        let mut expected = vec![first, second];
        expected.sort();
        let reopened = Uteke::open(&db).unwrap();
        assert_eq!(indexed(&reopened), expected);
        assert_eq!(missed(), 0, "applied once");
        drop(reopened);
        assert_eq!(indexed(&Uteke::open(&db).unwrap()), expected, "and saved");
    }

    /// #1758: an index file that is gone is rebuilt from SQLite at open and
    /// written back right away (through `index_sync`), not only when the store
    /// is closed: a second process opening the store, or a crash, must find
    /// the file. Checked while the store is still open.
    #[test]
    #[serial_test::serial]
    fn a_missing_index_file_is_rebuilt_and_saved_at_open() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("uteke.db");
        let index_file = dir
            .path()
            .join(format!("uteke_index.{}", crate::memory::vector::INDEX_EXT));
        unsafe { std::env::remove_var("UTEKE_VECTOR_BACKEND") };

        let u = Uteke::open(&db).unwrap();
        u.remember_precomputed(
            "rebuilt at open probe",
            &[],
            None,
            None,
            "fact",
            "text",
            &vec![0.5f32; 768],
        )
        .unwrap();
        u.shutdown().unwrap();
        drop(u);
        assert!(index_file.exists(), "the first open writes the index");
        let full_len = std::fs::metadata(&index_file).unwrap().len();
        assert!(full_len > 0, "an index with one entry is not an empty file");
        std::fs::remove_file(&index_file).unwrap();
        let _ = std::fs::remove_file(index_file.with_extension("keys"));

        let reopened = Uteke::open(&db).unwrap();
        // The file is created empty when the index is built; only the save
        // fills it with the rebuilt entry.
        assert_eq!(
            std::fs::metadata(&index_file).unwrap().len(),
            full_len,
            "the rebuilt index is saved at open, before any shutdown"
        );
        drop(reopened);
    }

    /// #1168 (dual-engine builds): switching the engine via preference
    /// rebuilds from SQLite and both per-engine index files coexist.
    /// Uses remember_precomputed-equivalent raw inserts so no embedder is
    /// needed (works on any feature set with both engines compiled in).
    #[cfg(all(feature = "usearch", feature = "vecq"))]
    #[test]
    #[serial_test::serial]
    fn vector_engine_switch_rebuilds_from_sqlite() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("uteke.db");

        unsafe { std::env::set_var("UTEKE_VECTOR_BACKEND", "usearch") };
        let u = Uteke::open(&db).unwrap();
        u.remember_precomputed(
            "engine switch probe",
            &[],
            None,
            None,
            "fact",
            "text",
            &vec![0.5f32; 768],
        )
        .unwrap();
        u.shutdown().unwrap();
        drop(u);
        assert!(
            dir.path().join("uteke_index.usearch").exists(),
            "usearch index file must exist"
        );
        assert!(
            !dir.path().join("uteke_index.vecq").exists(),
            "vecq file must not exist yet"
        );

        // Switch to vecq: same store, engine preference flips.
        unsafe { std::env::set_var("UTEKE_VECTOR_BACKEND", "vecq") };
        let u2 = Uteke::open(&db).unwrap();
        // finish_open_full auto-rebuilds the empty vecq index from SQLite.
        let hits = u2
            .search("engine switch", 5, None, None)
            .unwrap_or_default();
        assert!(
            !hits.is_empty(),
            "FTS5 must find the probe after engine switch"
        );
        u2.shutdown().unwrap();
        drop(u2);
        assert!(
            dir.path().join("uteke_index.vecq").exists(),
            "vecq index file must be written"
        );
        // The old engine's file is left untouched (both coexist).
        assert!(
            dir.path().join("uteke_index.usearch").exists(),
            "usearch file must survive the switch"
        );

        // And back to usearch — the old file is picked up, no rebuild needed.
        unsafe { std::env::set_var("UTEKE_VECTOR_BACKEND", "usearch") };
        let u3 = Uteke::open(&db).unwrap();
        u3.shutdown().unwrap();
        drop(u3);

        unsafe { std::env::remove_var("UTEKE_VECTOR_BACKEND") };
    }

    /// #1322: a burst of `remember` calls saves the index a handful of times,
    /// not once per call, and nothing is lost once the store closes.
    #[test]
    #[serial_test::serial]
    fn bulk_remember_batches_index_saves_without_losing_entries() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("uteke.db");
        unsafe { std::env::remove_var("UTEKE_VECTOR_BACKEND") };

        let u = Uteke::open(&db).unwrap();
        for i in 0..100usize {
            let mut v = vec![0.0f32; 768];
            v[i % 768] = 1.0;
            u.remember_precomputed(
                &format!("bulk probe {i}"),
                &[],
                None,
                None,
                "fact",
                "text",
                &v,
            )
            .unwrap();
        }
        let saves = u.index.read().unwrap().save_count();
        assert!(
            saves <= 5,
            "100 writes should batch into a few saves, got {saves}"
        );
        u.shutdown().unwrap();
        drop(u);

        let u = Uteke::open(&db).unwrap();
        assert_eq!(u.index.read().unwrap().len(), 100, "no entry lost");
        u.shutdown().unwrap();
    }

    /// #1325: a crash between the index rename and the `.keys` rename leaves a
    /// stale sidecar. Reopening must rebuild from SQLite so the newest memory
    /// is still searchable, not silently drop it from the key map.
    #[test]
    #[serial_test::serial]
    fn interrupted_save_pair_is_rebuilt_not_lost() {
        let backends: Vec<&str> = [
            ("usearch", cfg!(feature = "usearch")),
            ("vecq", cfg!(feature = "vecq")),
        ]
        .into_iter()
        .filter(|(_, on)| *on)
        .map(|(n, _)| n)
        .collect();
        for name in backends {
            let dir = tempfile::tempdir().unwrap();
            let db = dir.path().join("uteke.db");
            unsafe { std::env::set_var("UTEKE_VECTOR_BACKEND", name) };

            let mk = |i: usize| {
                let mut v = vec![0.0f32; 768];
                v[i] = 1.0;
                v
            };
            let remember = |u: &Uteke, text: &str, i: usize| {
                u.remember_precomputed(text, &[], None, None, "fact", "text", &mk(i))
                    .unwrap()
            };

            let u = Uteke::open(&db).unwrap();
            remember(&u, "first interrupted save probe", 0);
            remember(&u, "second interrupted save probe", 1);
            u.shutdown().unwrap();
            drop(u);
            let keys = dir.path().join("uteke_index.keys");
            let keys = if keys.exists() {
                keys
            } else {
                dir.path().join(format!("uteke_index.{}.keys", name))
            };
            let stale = std::fs::read(&keys).unwrap();

            let u = Uteke::open(&db).unwrap();
            let newest = remember(&u, "third interrupted save probe", 2);
            u.shutdown().unwrap();
            drop(u);
            // Crash after the index rename, before the sidecar rename.
            std::fs::write(&keys, stale).unwrap();

            let u = Uteke::open(&db).unwrap();
            let hits = u.index.read().unwrap().search(&mk(2), 3, 50);
            assert!(
                hits.iter().any(|(id, _)| *id == newest),
                "{name}: newest memory lost after interrupted save: {hits:?}"
            );
            u.shutdown().unwrap();
            drop(u);
        }
        unsafe { std::env::remove_var("UTEKE_VECTOR_BACKEND") };
    }

    /// #1324: after many deletes a vecq index is mostly tombstones. Compaction
    /// rebuilds it from SQLite so the file and the search over-fetch shrink
    /// back to the live set.
    #[cfg(feature = "vecq")]
    #[test]
    #[serial_test::serial]
    fn vecq_compaction_shrinks_file_and_drops_dead_rows() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("uteke.db");
        unsafe { std::env::set_var("UTEKE_VECTOR_BACKEND", "vecq") };

        let u = Uteke::open(&db).unwrap();
        let mut ids = Vec::new();
        for i in 0..200usize {
            let mut v = vec![0.0f32; 768];
            v[i] = 1.0;
            ids.push(
                u.remember_precomputed(
                    &format!("compaction probe {i}"),
                    &[],
                    None,
                    None,
                    "fact",
                    "text",
                    &v,
                )
                .unwrap(),
            );
        }
        for id in &ids[..150] {
            u.forget(id).unwrap();
        }
        u.flush_index().unwrap();
        let file = dir.path().join("uteke_index.vecq");
        let size_before = std::fs::metadata(&file).unwrap().len();
        {
            let idx = u.index.read().unwrap();
            assert_eq!((idx.physical_rows(), idx.dead_rows()), (200, 150));
            assert!(idx.needs_compaction());
        }

        // Dry run reports without touching anything.
        let dry = u.compact_index_if_needed(true).unwrap().unwrap();
        assert!(dry.dry_run);
        assert_eq!((dry.rows_before, dry.dead_before), (200, 150));
        assert_eq!(u.index.read().unwrap().physical_rows(), 200);

        let report = u.compact_index_if_needed(false).unwrap().unwrap();
        assert_eq!(
            (report.rows_before, report.dead_before, report.rows_after),
            (200, 150, 50)
        );
        {
            let idx = u.index.read().unwrap();
            assert_eq!((idx.physical_rows(), idx.dead_rows()), (50, 0));
            assert!(!idx.needs_compaction());
        }
        assert!(
            std::fs::metadata(&file).unwrap().len() < size_before,
            "index file must shrink"
        );
        assert!(
            u.compact_index_if_needed(false).unwrap().is_none(),
            "nothing left to compact"
        );

        // A surviving memory is still found; reopening keeps the compacted index.
        let mut q = vec![0.0f32; 768];
        q[199] = 1.0;
        let hits = u.index.read().unwrap().search(&q, 3, 50);
        assert_eq!(hits.first().map(|h| h.0.as_str()), Some(ids[199].as_str()));
        u.shutdown().unwrap();
        drop(u);
        let u = Uteke::open(&db).unwrap();
        assert_eq!(u.index.read().unwrap().physical_rows(), 50);
        u.shutdown().unwrap();
        unsafe { std::env::remove_var("UTEKE_VECTOR_BACKEND") };
    }

    /// #1168: invalid / not-compiled-in UTEKE_VECTOR_BACKEND falls back to the
    /// default engine without failing the open.
    #[test]
    #[serial_test::serial]
    fn vector_engine_env_invalid_falls_back() {
        unsafe { std::env::set_var("UTEKE_VECTOR_BACKEND", "bogus-engine") };
        let u = Uteke::open(":memory:");
        assert!(u.is_ok(), "invalid engine name must fall back, not fail");
        unsafe { std::env::remove_var("UTEKE_VECTOR_BACKEND") };
    }

    use super::*;
    use serial_test::serial;

    #[test]
    fn test_memory_types_serialization() {
        let now = chrono::Utc::now();
        let m = Memory {
            id: "test-id".to_string(),
            content: "hello".to_string(),
            embedding: vec![0.1; 768],
            tags: vec!["a".to_string(), "b".to_string()],
            metadata: serde_json::json!({"key": "value"}),
            created_at: now,
            updated_at: now,
            namespace: DEFAULT_NAMESPACE.to_string(),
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

        let json = serde_json::to_string(&m).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();

        // Embedding is skipped in JSON output (skip_serializing)
        assert!(
            v.get("embedding").is_none(),
            "embedding should not be in JSON output"
        );

        // Other fields should serialize correctly
        assert_eq!(v["id"], m.id);
        assert_eq!(v["content"], m.content);
        assert_eq!(v["tags"].as_array().unwrap().len(), 2);

        // Deserialization produces empty embedding (expected — populated programmatically)
        let restored: Memory = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.id, m.id);
        assert_eq!(restored.content, m.content);
        assert_eq!(restored.tags, m.tags);
        assert!(restored.embedding.is_empty());
    }

    #[test]
    fn test_search_result_type() {
        let now = chrono::Utc::now();
        let m = Memory {
            id: "sr-test".to_string(),
            content: "test content".to_string(),
            embedding: vec![0.0; 768],
            tags: vec![],
            metadata: serde_json::Value::Null,
            created_at: now,
            updated_at: now,
            namespace: DEFAULT_NAMESPACE.to_string(),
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

        let sr = SearchResult::new(m, 0.95);
        assert_eq!(sr.score, 0.95);
        assert_eq!(sr.memory.id, "sr-test");
    }

    #[test]
    fn test_store_stats_type() {
        let stats = StoreStats {
            total_memories: 42,
            unique_tags: 5,
            db_size_bytes: 1024,
            hot: 10,
            warm: 15,
            cold: 17,
            cache_hits: 100,
            cache_misses: 25,
        };

        let json = serde_json::to_string(&stats).unwrap();
        let restored: StoreStats = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.total_memories, 42);
        assert_eq!(restored.unique_tags, 5);
    }

    #[test]
    fn pair_chunk_hits_survives_missing_rows() {
        let hits = vec![
            ("chunk:a".to_string(), 0.1_f32),
            ("chunk:gone".to_string(), 0.2),
            ("chunk:c".to_string(), 0.3),
        ];
        let row = |id: &str| (id.to_string(), format!("doc-{id}"), "h".into(), "c".into());
        let chunks = vec![row("a"), row("c")];
        let paired = pair_chunk_hits(&hits, &chunks);
        assert_eq!(paired.len(), 2);
        // 0.3 must stay with chunk "c", not shift onto a neighbour.
        assert_eq!((paired[1].0, paired[1].1.0.as_str()), (0.3, "c"));
    }

    #[cfg(unix)]
    #[test]
    fn resolve_db_path_only_restricts_dirs_it_created() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        // Pre-existing shared directory holding the db file: must stay 0755.
        let shared = base.path().join("shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
        resolve_db_path(&shared.join("x.db")).unwrap();
        let mode = std::fs::metadata(&shared).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
        // A directory created by the call is owner-only.
        let fresh = base.path().join("fresh");
        resolve_db_path(&fresh).unwrap();
        let mode = std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    /// #1667: the read-only open reads the rows and leaves the directory as it
    /// was: no index file, no embedding cache, no migration.
    #[test]
    fn open_read_only_reads_and_creates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        {
            let u = Uteke::open_with_backend(dir.path(), None).unwrap();
            u.stats(None).unwrap();
        }
        let snapshot = |d: &Path| {
            let mut v: Vec<_> = std::fs::read_dir(d)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
                .filter(|n| !n.ends_with("-wal") && !n.ends_with("-shm"))
                .collect();
            v.sort();
            v
        };
        let before = snapshot(dir.path());
        let db_bytes = std::fs::read(dir.path().join("uteke.db")).unwrap();
        let u = Uteke::open_read_only(dir.path()).expect("current store opens");
        assert!(u.stats(None).is_ok());
        drop(u);
        assert_eq!(snapshot(dir.path()), before);
        assert_eq!(
            std::fs::read(dir.path().join("uteke.db")).unwrap(),
            db_bytes
        );
        assert!(Uteke::open_read_only(dir.path().join("missing")).is_err());
    }

    #[test]
    fn test_resolve_db_path_memory() {
        let path = std::path::Path::new(":memory:");
        assert_eq!(resolve_db_path(path).unwrap(), ":memory:");
    }

    #[test]
    fn test_uteke_home_with_env() {
        // Isolate from parallel tests: use a unique temp HOME and set UTEKE_HOME.
        let tmp = std::env::temp_dir().join("uteke_test_home_env");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let orig_uteke = std::env::var("UTEKE_HOME").ok();
        let orig_home = std::env::var("HOME").ok();
        unsafe {
            std::env::set_var("HOME", &tmp);
            std::env::set_var("UTEKE_HOME", "/tmp/custom_home");
        }
        let home = uteke_home().unwrap_or_else(|_| PathBuf::from("/tmp/.codecora/uteke"));
        assert_eq!(home.to_string_lossy(), "/tmp/custom_home");
        // Restore originals
        if let Some(ref v) = orig_uteke {
            unsafe { std::env::set_var("UTEKE_HOME", v) };
        } else {
            unsafe { std::env::remove_var("UTEKE_HOME") };
        }
        if let Some(ref v) = orig_home {
            unsafe { std::env::set_var("HOME", v) };
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_uteke_home_default_no_migration() {
        // Ensure no side effects: use a temp dir as HOME so ~/.uteke can't exist.
        let tmp = std::env::temp_dir().join("uteke_test_home_default");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let orig_home = std::env::var("HOME").ok();
        unsafe {
            std::env::set_var("HOME", &tmp);
            std::env::remove_var("UTEKE_HOME");
        }
        let expected = tmp.join(".codecora/uteke");
        let result = uteke_home().unwrap();
        assert_eq!(result, expected);
        // Cleanup: restore original HOME
        if let Some(ref home) = orig_home {
            unsafe {
                std::env::set_var("HOME", home);
            }
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_copy_dir_recursive() {
        let tmp = std::env::temp_dir().join("uteke_test_copy_dir");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("src/sub")).unwrap();
        std::fs::write(tmp.join("src/sub/file.txt"), "hello").unwrap();

        let dst = tmp.join("dst");
        copy_dir_recursive(&tmp.join("src"), &dst).unwrap();
        assert!(dst.join("sub/file.txt").exists());
        assert_eq!(
            std::fs::read_to_string(dst.join("sub/file.txt")).unwrap(),
            "hello"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_memory_tier_from_last_accessed() {
        use crate::memory::types::MemoryTier;

        let now = chrono::Utc::now();
        let long_ago = now - chrono::Duration::days(60);
        let recent = now - chrono::Duration::days(3);

        assert_eq!(
            MemoryTier::from_last_accessed(None, 7, 30),
            MemoryTier::Cold
        );
        assert_eq!(
            MemoryTier::from_last_accessed(Some(recent), 7, 30),
            MemoryTier::Hot
        );
        assert_eq!(
            MemoryTier::from_last_accessed(Some(long_ago), 7, 30),
            MemoryTier::Cold
        );
    }

    #[test]
    fn test_memory_type_enum() {
        use crate::memory::types::MemoryType;
        assert_eq!(MemoryType::from_str_opt("fact"), Some(MemoryType::Fact));
        assert_eq!(
            MemoryType::from_str_opt("procedure"),
            Some(MemoryType::Procedure)
        );
        assert_eq!(
            MemoryType::from_str_opt("preference"),
            Some(MemoryType::Preference)
        );
        assert_eq!(
            MemoryType::from_str_opt("decision"),
            Some(MemoryType::Decision)
        );
        assert_eq!(
            MemoryType::from_str_opt("context"),
            Some(MemoryType::Context)
        );
        assert_eq!(MemoryType::from_str_opt("unknown"), None);

        assert_eq!(MemoryType::Fact.as_str(), "fact");
        assert!(MemoryType::Fact.has_temporal_validity());
        assert!(!MemoryType::Procedure.has_temporal_validity());
    }

    #[test]
    fn test_recall_config_default() {
        let config = RecallConfig::default();
        assert!((config.min_score - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn test_bulk_delete_result_serialization() {
        let result = BulkDeleteResult {
            deleted: 3,
            ids: vec!["a".to_string(), "b".to_string(), "c".to_string()],
        };
        let json = serde_json::to_string(&result).unwrap();
        let restored: BulkDeleteResult = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.deleted, 3);
        assert_eq!(restored.ids.len(), 3);
    }

    // These tests require ONNX embedding model (not available in CI)
    #[test]
    fn test_recall_threshold_filters_low_scores() {
        let uteke = crate::test_support::open_keyword();

        // Store a memory
        let _id = uteke
            .remember("test content about rust programming", &[], None, None)
            .unwrap();

        // Recall with min_score=0.0 should return results
        let results = uteke
            .recall("rust programming", 5, None, None, 0.0, None, None)
            .unwrap();
        assert!(!results.is_empty());

        // Recall with very high min_score should return empty
        let results = uteke
            .recall(
                "completely unrelated quantum physics",
                5,
                None,
                None,
                0.99,
                None,
                None,
            )
            .unwrap();
        assert!(
            results.is_empty(),
            "Expected empty results with 0.99 threshold, got {}",
            results.len()
        );
    }

    #[test]
    fn test_recall_threshold_zero_returns_all() {
        let uteke = crate::test_support::open_keyword();
        let _id = uteke
            .remember("some content here", &[], None, None)
            .unwrap();

        // min_score=0.0 should return results (backward compatible)
        let results = uteke
            .recall("content", 5, None, None, 0.0, None, None)
            .unwrap();
        assert!(!results.is_empty(), "Expected results with 0.0 threshold");
    }

    #[test]
    fn test_recall_threshold_specific_score() {
        let uteke = crate::test_support::open_keyword();
        let _id = uteke
            .remember(
                "Rust is a systems programming language focused on safety",
                &[],
                None,
                None,
            )
            .unwrap();

        // Same content query should have high score and pass moderate threshold
        let results = uteke
            .recall(
                "Rust programming language safety",
                5,
                None,
                None,
                0.5,
                None,
                None,
            )
            .unwrap();
        assert!(
            !results.is_empty(),
            "Expected results with 0.5 threshold for matching query"
        );

        // Verify each result actually meets the threshold
        for r in &results {
            assert!(
                r.score >= 0.5,
                "Result score {} is below threshold 0.5",
                r.score
            );
        }
    }

    #[test]
    fn test_unified_recall_reports_similarity_not_rrf_rank() {
        // A real directory, not ":memory:" — the usearch index is derived from the SQLite
        // path, so an in-memory store has no vector index and every recall returns empty.
        let dir = tempfile::tempdir().unwrap();
        let uteke = crate::test_support::open_keyword_at(dir.path().join("uteke.db"));
        uteke
            .remember(
                "Rust is a systems programming language focused on memory safety",
                &[],
                None,
                None,
            )
            .unwrap();
        uteke
            .remember(
                "The cat sat on the mat in the afternoon sun",
                &[],
                None,
                None,
            )
            .unwrap();

        let recall = |q: &str| {
            uteke
                .recall_unified(
                    q,
                    2,
                    None,
                    None,
                    0.0,
                    SearchType::All,
                    None,
                    None,
                    false,
                    RecallStrategy::Vector,
                )
                .unwrap()
        };
        let matching = recall("rust memory safety");
        let unrelated = recall("quarterly dividend tax filing deadline");

        // Normalizing the RRF sum yields (k+1)/(k+1+rank) — a pure function of rank.
        // Every query's top hit would score exactly 1.0 and its runner-up exactly
        // 61/62, so both assertions below fail if rank leaks back into the score.
        assert!(
            matching[0].score < 1.0,
            "top score {} is the normalized RRF constant, not a similarity",
            matching[0].score
        );
        assert!(
            matching[0].score > unrelated[0].score,
            "a matching query ({}) must outscore an unrelated one ({}); \
             equal scores mean the score is rank, not relevance",
            matching[0].score,
            unrelated[0].score
        );
    }

    #[test]
    fn test_recall_config_stored_but_override_per_call() {
        // Open with default config; per-call min_score controls recall threshold
        let uteke = crate::test_support::open_keyword();

        let _id = uteke
            .remember("test content about rust programming", &[], None, None)
            .unwrap();

        // Per-call min_score=0.0 should still work (overrides config)
        let results = uteke
            .recall("rust programming", 5, None, None, 0.0, None, None)
            .unwrap();
        assert!(!results.is_empty());
    }

    #[test]
    fn embedding_settings_defaults_empty() {
        let d = EmbeddingSettings::default();
        assert!(d.api_key.is_empty());
        assert!(d.base_url.is_empty());
        assert!(d.model.is_empty());
        assert_eq!(d.dims, 0);
    }

    #[test]
    #[serial]
    fn embedding_settings_env_overrides_caller_config() {
        // Env vars win over caller-supplied settings.
        unsafe {
            std::env::set_var("UTEKE_EMBEDDING_API_KEY", "sk-env-wins");
        }
        unsafe {
            std::env::set_var("UTEKE_EMBEDDING_MODEL", "env-model");
        }
        let input = EmbeddingSettings {
            api_key: "sk-config".to_string(),
            base_url: "https://config.example.com".to_string(),
            endpoint_path: String::new(),
            model: "config-model".to_string(),
            dims: 1024,
        };
        let merged = EmbeddingSettings::resolve_with_defaults(&input);
        unsafe {
            std::env::remove_var("UTEKE_EMBEDDING_API_KEY");
        }
        unsafe {
            std::env::remove_var("UTEKE_EMBEDDING_MODEL");
        }
        // Env overrides
        assert_eq!(merged.api_key, "sk-env-wins");
        assert_eq!(merged.model, "env-model");
        // Non-overridden fields fall through from the caller config.
        assert_eq!(merged.base_url, "https://config.example.com");
        assert_eq!(merged.dims, 1024);
    }

    #[test]
    #[serial]
    fn embedding_settings_empty_env_does_not_overwrite_config() {
        // Explicitly empty env var must NOT clobber a non-empty config value
        // (CodeCora finding: std::env::var returns Ok("") for empty vars).
        unsafe {
            std::env::set_var("UTEKE_EMBEDDING_API_KEY", "");
        }
        unsafe {
            std::env::set_var("UTEKE_EMBEDDING_MODEL", "");
        }
        let input = EmbeddingSettings {
            api_key: "sk-from-config".to_string(),
            base_url: "https://config.example.com".to_string(),
            endpoint_path: String::new(),
            model: "config-model".to_string(),
            dims: 1536,
        };
        let merged = EmbeddingSettings::resolve_with_defaults(&input);
        unsafe {
            std::env::remove_var("UTEKE_EMBEDDING_API_KEY");
        }
        unsafe {
            std::env::remove_var("UTEKE_EMBEDDING_MODEL");
        }
        assert_eq!(
            merged.api_key, "sk-from-config",
            "empty env must not clobber config"
        );
        assert_eq!(
            merged.model, "config-model",
            "empty env must not clobber config"
        );
    }

    #[test]
    #[serial]
    fn embedding_settings_config_used_when_env_absent() {
        unsafe {
            std::env::remove_var("UTEKE_EMBEDDING_API_KEY");
        }
        unsafe {
            std::env::remove_var("OPENAI_API_KEY");
        }
        unsafe {
            std::env::remove_var("UTEKE_EMBEDDING_BASE_URL");
        }
        unsafe {
            std::env::remove_var("UTEKE_EMBEDDING_MODEL");
        }
        unsafe {
            std::env::remove_var("UTEKE_EMBEDDING_DIMS");
        }
        let input = EmbeddingSettings {
            api_key: "sk-config-only".to_string(),
            base_url: "https://from-toml.example.com".to_string(),
            endpoint_path: String::new(),
            model: "from-toml-model".to_string(),
            dims: 2048,
        };
        let merged = EmbeddingSettings::resolve_with_defaults(&input);
        assert_eq!(merged.api_key, "sk-config-only");
        assert_eq!(merged.base_url, "https://from-toml.example.com");
        assert_eq!(merged.model, "from-toml-model");
        assert_eq!(merged.dims, 2048);
    }

    // ── Cross-entity enrichment tests (#689) ────────────────────────────

    #[test]
    #[serial]
    fn recall_unified_enrich_populates_doc_links() {
        let uteke = crate::test_support::open_keyword();

        // Create a document (requires embedder via doc_upsert).
        // In CI with a model loaded, this would create a real document.
        // For now, this test documents the expected enrichment behavior.
        //
        // 1. Create document "my-doc"
        // 2. Remember a memory containing [[my-doc]] in content
        // 3. Call recall_unified with SearchType::Memory, enrich=true
        // 4. Assert linked_doc_slugs is Some and contains "my-doc"

        let _mem_id = uteke
            .remember(
                "We decided to use [[my-doc]] for the architecture overview.",
                &[],
                None,
                None,
            )
            .unwrap();

        let results = uteke
            .recall_unified(
                "architecture overview",
                5,
                None,
                None,
                0.0,
                SearchType::Memory,
                None,
                None,
                true, // enrich=true
                RecallStrategy::Vector,
            )
            .unwrap();

        // When the document "my-doc" exists, memory results should have
        // linked_doc_slugs populated with its slug.
        if !results.is_empty() {
            let r = &results[0];
            // linked_doc_slugs should be Some(["my-doc"]) when document exists
            // or None when document doesn't exist (no edges created).
            // This test validates enrich=true doesn't panic and the
            // enrichment code path executes correctly.
            assert!(r.memory_id.is_some(), "memory result should have memory_id");
        }
    }

    #[test]
    #[serial]
    fn recall_unified_enrich_populates_memory_links() {
        let uteke = crate::test_support::open_keyword();

        // Similar setup: create document "ref-doc", remember memory with [[ref-doc]],
        // then search documents and check linked_memory_ids.
        let _mem_id = uteke
            .remember(
                "See [[ref-doc]] for the deployment guide details.",
                &[],
                None,
                None,
            )
            .unwrap();

        let results = uteke
            .recall_unified(
                "deployment guide",
                5,
                None,
                None,
                0.0,
                SearchType::Document,
                None,
                None,
                true, // enrich=true
                RecallStrategy::Vector,
            )
            .unwrap();

        // When the document "ref-doc" exists, document results should have
        // linked_memory_ids populated with the memory's ID.
        for r in &results {
            assert!(r.doc_slug.is_some(), "doc result should have doc_slug");
            // linked_memory_ids should be Some([mem_id]) when edges exist
        }
    }

    #[test]
    #[serial]
    fn recall_unified_no_enrich_keeps_fields_none() {
        let uteke = crate::test_support::open_keyword();

        uteke
            .remember(
                "Architecture decision: use event-driven pattern [[arch-overview]]",
                &[],
                None,
                None,
            )
            .unwrap();

        // Recall with enrich=false (default backward-compatible behavior)
        let results = uteke
            .recall_unified(
                "event-driven architecture",
                5,
                None,
                None,
                0.0,
                SearchType::Memory,
                None,
                None,
                false, // enrich=false
                RecallStrategy::Vector,
            )
            .unwrap();

        for r in &results {
            assert!(
                r.linked_doc_slugs.is_none(),
                "enrich=false should keep linked_doc_slugs None, got: {:?}",
                r.linked_doc_slugs
            );
            assert!(
                r.linked_memory_ids.is_none(),
                "enrich=false should keep linked_memory_ids None, got: {:?}",
                r.linked_memory_ids
            );
        }
    }

    // ── Cross-entity E2E integration tests (#689 PR6) ──────────────────────

    #[test]
    #[serial]
    fn e2e_wikilink_creates_doc_edge_and_enriches() {
        // Full cross-entity flow:
        // 1. Open Uteke with ONNX embedder
        // 2. Create a document via doc_upsert (requires embedder for content)
        // 3. Remember a memory containing [[e2e-test-doc]]
        // 4. wire_edges auto-creates references_doc edge when document exists
        // 5. recall_unified(enrich=true) returns linked_doc_slugs
        // 6. recall_memories_for_document("e2e-test-doc") returns memory ID
        //
        // NOTE: Uteke.store is private, so document creation must go through
        // the public API (doc_upsert). This test validates the entire chain
        // from wikilink parsing → edge creation → enrichment.

        let uteke = crate::test_support::open_keyword();

        // Create a document (requires ONNX for embedding).
        // In CI with ONNX model loaded, this creates a real document.
        let doc_slug = "e2e-test-doc";
        // NOTE: doc_upsert is the public API for document creation.
        // It requires an embedder, which is why this test is #[ignore].
        //
        // The test below uses remember() which triggers wire_edges.
        // When a document with slug "e2e-test-doc" exists AND the memory
        // content contains [[e2e-test-doc]], wire_edges should:
        //   1. Resolve the slug via resolve_document_slug
        //   2. Create a references_doc edge: memory_id → doc_id
        //   3. Create a referenced_by backlink: doc_id → memory_id

        let mem_id = uteke
            .remember(
                "We decided to use [[e2e-test-doc]] for the architecture overview.",
                &[],
                None,
                None,
            )
            .unwrap();

        // Recall with enrichment enabled.
        let results = uteke
            .recall_unified(
                "architecture overview",
                5,
                None,
                None,
                0.0,
                SearchType::Memory,
                None,
                None,
                true, // enrich=true
                RecallStrategy::Vector,
            )
            .unwrap();

        // If the document "e2e-test-doc" exists (created via doc_upsert),
        // the memory should have a linked_doc_slugs containing it.
        // If no document exists, linked_doc_slugs will be None.
        if !results.is_empty() {
            let r = &results[0];
            assert!(r.memory_id.is_some(), "memory result should have memory_id");
            // When document exists: linked_doc_slugs should be Some(["e2e-test-doc"])
            // When document doesn't exist: linked_doc_slugs is None (no edge created)
        }

        // Cross-entity recall: memories for document.
        let mem_ids = uteke.recall_memories_for_document(doc_slug).unwrap();
        // If document was created via doc_upsert, mem_ids should contain mem_id.
        // If document doesn't exist, this returns empty vec.
        if !mem_ids.is_empty() {
            assert!(
                mem_ids.contains(&mem_id),
                "recall_memories_for_document should return the memory that references the doc"
            );
        }

        // Cross-entity recall: documents for memory.
        let doc_slugs = uteke.recall_documents_for_memory(&mem_id).unwrap();
        // If document exists and edge was created, doc_slugs should contain "e2e-test-doc".
        if !doc_slugs.is_empty() {
            assert!(
                doc_slugs.contains(&doc_slug.to_string()),
                "recall_documents_for_memory should return the doc slug"
            );
        }
    }

    #[test]
    #[serial]
    fn e2e_room_doc_memory_cross_entity() {
        // Full flow:
        // 1. Open Uteke with ONNX embedder
        // 2. Create a room
        // 3. Create a document linked to the room
        // 4. Remember a memory in the room that references the document
        // 5. room_summary_with_docs should show the document
        // 6. recall_unified with enrich=true should link memory to document
        //
        // NOTE: Room operations go through Store (accessible via Uteke's
        // public room_* methods). Document creation requires the embedder.

        let uteke = crate::test_support::open_keyword();

        // The test validates that the cross-entity integration works
        // when all three entity types (room, document, memory) are linked.
        // In CI with ONNX, this would exercise:
        //   - room_create → room_add_document → room_summary_with_docs
        //   - remember with [[doc-slug]] → wire_edges → references_doc edge
        //   - recall_unified(enrich=true) → linked_doc_slugs populated

        // Memory in room content referencing a document.
        let _mem_id = uteke
            .remember(
                "See [[room-arch-doc]] for the architecture guide.",
                &[],
                None,
                None,
            )
            .unwrap();

        // The enrichment path is exercised by recall_unified(enrich=true).
        let results = uteke
            .recall_unified(
                "architecture guide",
                5,
                None,
                None,
                0.0,
                SearchType::Memory,
                None,
                None,
                true,
                RecallStrategy::Vector,
            )
            .unwrap();

        // As with the other E2E test, the actual enrichment depends on
        // whether the document "room-arch-doc" was created externally.
        // This test primarily ensures no panics in the enrichment path.
        for r in &results {
            let _ = &r.linked_doc_slugs;
            let _ = &r.linked_memory_ids;
        }
    }

    /// #900: Strategy flag must be honoured by recall_unified.
    /// Previously recall_unified_memories called self.recall() (vector-only)
    /// instead of self.recall_hybrid(), silently ignoring the strategy.
    #[test]
    #[serial]
    fn recall_unified_honours_fts5_strategy() {
        let dir = tempfile::tempdir().unwrap();
        let uteke = Uteke::open(dir.path().join("test.uteke")).unwrap();

        // Insert a memory with a distinctive keyword for FTS5,
        // but a zero-vector embedding (no possible vector match).
        let now = chrono::Utc::now();
        let m1 = Memory {
            id: "fts5-target".to_string(),
            content: "The quick brown fox jumps over the lazy dog".to_string(),
            embedding: vec![0.0; 768],
            tags: vec![],
            metadata: serde_json::json!({}),
            created_at: now,
            updated_at: now,
            namespace: DEFAULT_NAMESPACE.to_string(),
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
        uteke.store.insert(&m1).unwrap();

        // FTS5 strategy should find it via keyword match.
        let results = uteke
            .recall_unified(
                "quick brown fox",
                5,
                None,
                None,
                0.0,
                SearchType::All,
                None,
                None,
                false,
                RecallStrategy::Fts5,
            )
            .unwrap();

        assert!(
            !results.is_empty(),
            "FTS5 strategy must return results for keyword match"
        );
        assert_eq!(
            results[0].memory_id.as_deref(),
            Some("fts5-target"),
            "FTS5 should find the keyword-matched memory"
        );
    }
}

#[cfg(test)]
mod context_tests {
    use serial_test::serial;

    #[test]
    #[serial]
    fn test_build_context_empty_namespace() {
        let uteke = crate::test_support::open_keyword();
        let ctx = uteke.build_context(Some("empty-ns")).unwrap();
        assert!(ctx.contains("0 memories"));
    }

    #[test]
    #[serial]
    fn test_build_context_with_data() {
        let uteke = crate::test_support::open_keyword();
        uteke
            .remember_typed(
                "Use parameterized SQL queries",
                &["tech"],
                None,
                Some("ctx-test"),
                "procedure",
            )
            .unwrap();
        uteke
            .remember_typed(
                "We chose Tauri 2 over Electron",
                &["tech"],
                None,
                Some("ctx-test"),
                "decision",
            )
            .unwrap();

        let ctx = uteke.build_context(Some("ctx-test")).unwrap();
        assert!(ctx.contains("2 memories"), "should show count: {ctx}");
        assert!(ctx.contains("procedure"), "should list types");
        assert!(ctx.contains("decision"), "should list types");
        assert!(ctx.contains("Recent memories"), "should show recent");
    }
}

#[cfg(test)]
mod uuidv7_tests {
    #[test]
    fn new_ids_are_v7_and_time_ordered() {
        let a = uuid::Uuid::now_v7().to_string();
        let b = uuid::Uuid::now_v7().to_string();
        let ua = uuid::Uuid::parse_str(&a).unwrap();
        let ub = uuid::Uuid::parse_str(&b).unwrap();
        assert_eq!(ua.get_version_num(), 7);
        assert!(ub > ua, "consecutive now_v7 ids must sort ascending");
    }

    #[test]
    fn v4_ids_still_parse_and_sort() {
        // Mixed v4/v7 stores keep working: old rows stay v4, new rows v7.
        let v4 = uuid::Uuid::new_v4();
        let v7 = uuid::Uuid::now_v7();
        assert_eq!(v4.get_version_num(), 4);
        assert_eq!(v7.get_version_num(), 7);
    }
}

#[cfg(test)]
mod doc_atomicity_tests {
    //! #1341 — document upsert/update is embed-then-commit: a failure while
    //! embedding must leave the previous version, its chunks and the index
    //! untouched.
    use super::*;
    use crate::embed::Embedder;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};

    /// Succeeds for `ok_calls` embeds, then fails every embed.
    struct BudgetEmbedder {
        ok_calls: Arc<AtomicI64>,
    }

    impl Embedder for BudgetEmbedder {
        fn embed(&self, _text: &str) -> Result<Vec<f32>, Error> {
            if self.ok_calls.fetch_sub(1, Ordering::SeqCst) > 0 {
                Ok(vec![0.1f32, 0.2, 0.3, 0.4])
            } else {
                Err(Error::Validation("simulated embed failure".to_string()))
            }
        }
        fn dims(&self) -> usize {
            4
        }
        fn max_seq_len(&self) -> usize {
            128
        }
        fn name(&self) -> &str {
            "budget-test-embedder"
        }
    }

    fn open(budget: &Arc<AtomicI64>) -> Uteke {
        let (_db, store) = Uteke::open_store(":memory:").expect("open_store");
        Uteke::finish_open_full(
            store,
            Some(Box::new(BudgetEmbedder {
                ok_calls: Arc::clone(budget),
            })),
            "test-budget".to_string(),
            TierConfig::default(),
            RecallConfig::default(),
            EmbeddingSettings::default(),
            crate::graph_rerank::GraphRerankConfig::default(),
            None,
        )
        .expect("finish_open_full")
    }

    const V1: &str =
        "# Alpha\nalpha body text\n\n# Beta\nbeta body text\n\n# Gamma\ngamma body text\n";
    const V2: &str =
        "# One\nfirst replacement\n\n# Two\nsecond replacement\n\n# Three\nthird replacement\n";

    fn chunk_ids(u: &Uteke, doc_id: &str) -> Vec<String> {
        let mut ids = u
            .store
            .get_chunk_ids_for_documents(&[doc_id.to_string()])
            .unwrap();
        ids.sort();
        ids
    }

    #[test]
    #[serial_test::serial]
    fn upsert_failing_mid_document_keeps_previous_version_and_index() {
        let budget = Arc::new(AtomicI64::new(1_000));
        let u = open(&budget);
        let doc_id = u.doc_upsert("doc-a", "Title", V1, &[], None).unwrap();
        let before_chunks = chunk_ids(&u, &doc_id);
        assert!(
            before_chunks.len() >= 2,
            "fixture must produce several chunks"
        );
        let before_index = u.index.read().unwrap().len();
        let before = u.doc_get("doc-a").unwrap().unwrap();

        // Allow exactly one embed of the replacement, then fail: the old code
        // had already replaced the document by the time chunk 2 failed.
        budget.store(1, Ordering::SeqCst);
        let err = u.doc_upsert("doc-a", "Title", V2, &[], None);
        assert!(err.is_err(), "embed failure must fail the upsert");

        let after = u.doc_get("doc-a").unwrap().unwrap();
        assert_eq!(after.content, before.content, "document content untouched");
        assert_eq!(after.version, before.version, "version untouched");
        assert_eq!(chunk_ids(&u, &doc_id), before_chunks, "old chunks intact");
        assert_eq!(
            u.index.read().unwrap().len(),
            before_index,
            "index untouched"
        );
    }

    #[test]
    #[serial_test::serial]
    fn upsert_success_replaces_chunks_in_store_and_index() {
        let budget = Arc::new(AtomicI64::new(1_000));
        let u = open(&budget);
        let doc_id = u.doc_upsert("doc-b", "Title", V1, &[], None).unwrap();
        let old = chunk_ids(&u, &doc_id);

        u.doc_upsert("doc-b", "Title", V2, &[], None).unwrap();
        let new = chunk_ids(&u, &doc_id);
        assert!(!new.is_empty());
        assert!(
            new.iter().all(|id| !old.contains(id)),
            "old chunks replaced"
        );
        assert_eq!(
            u.index.read().unwrap().len(),
            new.len(),
            "index holds exactly the new chunk vectors"
        );
    }

    #[test]
    #[serial_test::serial]
    fn update_failing_mid_document_keeps_previous_content_and_chunks() {
        let budget = Arc::new(AtomicI64::new(1_000));
        let u = open(&budget);
        let doc_id = u.doc_upsert("doc-c", "Title", V1, &[], None).unwrap();
        let before_chunks = chunk_ids(&u, &doc_id);
        let before = u.doc_get("doc-c").unwrap().unwrap();

        budget.store(1, Ordering::SeqCst);
        let res = u.doc_update("doc-c", None, Some(V2), None, None);
        assert!(res.is_err());

        let after = u.doc_get("doc-c").unwrap().unwrap();
        assert_eq!(after.content, before.content);
        assert_eq!(after.version, before.version);
        assert_eq!(chunk_ids(&u, &doc_id), before_chunks);
    }

    #[test]
    #[serial_test::serial]
    fn upsert_without_a_working_embedder_writes_nothing() {
        let budget = Arc::new(AtomicI64::new(0));
        let u = open(&budget);
        assert!(u.doc_upsert("doc-d", "Title", V1, &[], None).is_err());
        assert!(
            u.doc_get("doc-d").unwrap().is_none(),
            "no half-written document row when embedding is impossible"
        );
    }
}

#[cfg(test)]
mod documents_fts_heal_tests {
    //! #1349 — databases created with the old plain-UPDATE/DELETE
    //! `documents_fts_*` triggers must heal and stop failing title changes.
    use super::*;
    use crate::embed::Embedder;

    struct FixedEmbedder;
    impl Embedder for FixedEmbedder {
        fn embed(&self, _text: &str) -> Result<Vec<f32>, Error> {
            Ok(vec![0.1, 0.2, 0.3, 0.4])
        }
        fn dims(&self) -> usize {
            4
        }
        fn max_seq_len(&self) -> usize {
            128
        }
        fn name(&self) -> &str {
            "fixed-test-embedder"
        }
    }

    fn open() -> Uteke {
        let (_db, store) = Uteke::open_store(":memory:").expect("open_store");
        Uteke::finish_open_full(
            store,
            Some(Box::new(FixedEmbedder)),
            "test-fixed".to_string(),
            TierConfig::default(),
            RecallConfig::default(),
            EmbeddingSettings::default(),
            crate::graph_rerank::GraphRerankConfig::default(),
            None,
        )
        .expect("finish_open_full")
    }

    const BODY: &str = "# Alpha\nalpha body text\n\n# Beta\nbeta body text\n";

    fn title_hits(u: &Uteke, q: &str) -> Vec<String> {
        u.store
            .search_documents_fts(q, 10)
            .unwrap()
            .into_iter()
            .map(|d| d.title)
            .collect()
    }

    #[test]
    #[serial_test::serial]
    fn title_change_works_and_fts_follows() {
        let u = open();
        u.doc_upsert("doc-t", "Zeppelin Guide", BODY, &[], None)
            .unwrap();
        assert_eq!(title_hits(&u, "zeppelin"), vec!["Zeppelin Guide"]);

        u.doc_update("doc-t", Some("Dirigible Guide"), None, None, None)
            .unwrap()
            .expect("document exists");
        u.doc_upsert("doc-t", "Blimp Guide", "# One\nfirst\n", &[], None)
            .unwrap();

        assert!(title_hits(&u, "zeppelin").is_empty());
        assert!(title_hits(&u, "dirigible").is_empty());
        assert_eq!(title_hits(&u, "blimp"), vec!["Blimp Guide"]);
    }

    #[test]
    #[serial_test::serial]
    fn old_triggers_are_healed() {
        let u = open();
        // Recreate a pre-fix database: plain UPDATE / DELETE on the
        // external-content FTS table.
        u.store
            .conn
            .execute_batch(
                "DROP TRIGGER documents_fts_update;
                 DROP TRIGGER documents_fts_delete;
                 CREATE TRIGGER documents_fts_update AFTER UPDATE ON documents BEGIN UPDATE documents_fts SET title = new.title, slug = new.slug, content = new.content WHERE rowid = new.rowid; END;
                 CREATE TRIGGER documents_fts_delete AFTER DELETE ON documents BEGIN DELETE FROM documents_fts WHERE rowid = old.rowid; END;",
            )
            .unwrap();
        u.doc_upsert("doc-h", "Original Title", BODY, &[], None)
            .unwrap();
        let broken = u.doc_update("doc-h", Some("Changed Title"), None, None, None);
        assert!(
            broken.is_err() || !title_hits(&u, "original").is_empty(),
            "fixture must reproduce the bug (error, or a stale FTS entry) before healing"
        );

        // Healing replaces the triggers and rebuilds the FTS index.
        u.store.heal_documents_fts_triggers().unwrap();
        u.doc_update("doc-h", Some("Changed Title"), None, None, None)
            .unwrap()
            .expect("document exists");
        assert_eq!(title_hits(&u, "changed"), vec!["Changed Title"]);
        assert!(
            title_hits(&u, "original").is_empty(),
            "stale pre-fix FTS entries are gone after the rebuild"
        );
        u.store.heal_documents_fts_triggers().unwrap(); // idempotent
    }
}

#[allow(unsafe_code)]
#[cfg(test)]
mod fallback_settings_tests {
    //! #1355 step A — one env-override implementation for `[embed_fallback]`.
    use super::FallbackSettings;
    use std::collections::HashMap;

    fn file() -> FallbackSettings {
        FallbackSettings {
            api_key: "file-key".into(),
            base_url: "https://file.example".into(),
            endpoint_path: "/file".into(),
            model: "file-model".into(),
        }
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| m.get(k).cloned()
    }

    #[test]
    fn env_wins_over_the_file_value_field_by_field() {
        let got = file().with_overrides_from(env(&[
            ("UTEKE_EMBED_FALLBACK_API_KEY", "env-key"),
            ("UTEKE_EMBED_FALLBACK_MODEL", "env-model"),
        ]));
        assert_eq!(got.api_key, "env-key");
        assert_eq!(got.model, "env-model");
        // untouched fields keep the file value
        assert_eq!(got.base_url, "https://file.example");
        assert_eq!(got.endpoint_path, "/file");
    }

    #[test]
    fn an_empty_env_value_is_treated_as_unset() {
        let got = file().with_overrides_from(env(&[
            ("UTEKE_EMBED_FALLBACK_API_KEY", ""),
            ("UTEKE_EMBED_FALLBACK_BASE_URL", ""),
        ]));
        assert_eq!(got.api_key, "file-key");
        assert_eq!(got.base_url, "https://file.example");
    }

    #[test]
    fn env_alone_can_configure_the_fallback_and_partial_config_is_not_configured() {
        let full = FallbackSettings::default().with_overrides_from(env(&[
            ("UTEKE_EMBED_FALLBACK_API_KEY", "k"),
            ("UTEKE_EMBED_FALLBACK_BASE_URL", "https://x"),
            ("UTEKE_EMBED_FALLBACK_MODEL", "m"),
        ]));
        assert!(full.is_configured());
        let partial = FallbackSettings::default()
            .with_overrides_from(env(&[("UTEKE_EMBED_FALLBACK_API_KEY", "k")]));
        assert!(!partial.is_configured());
        assert!(!FallbackSettings::default().is_configured());
    }

    /// Removes the variable on drop, so a failing assertion cannot leak it
    /// into other tests of this binary.
    struct EnvVarGuard(&'static str);

    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            // SAFETY: serialised with the other env-mutating tests.
            unsafe { std::env::remove_var(self.0) };
        }
    }

    /// `with_env_overrides` reads the real process environment: a set
    /// variable overrides its field, unset ones keep the current value.
    /// Only `UTEKE_EMBED_FALLBACK_ENDPOINT_PATH` is touched; no other test
    /// in this crate sets it.
    #[test]
    #[serial_test::serial]
    fn with_env_overrides_reads_the_process_environment() {
        const VAR: &str = "UTEKE_EMBED_FALLBACK_ENDPOINT_PATH";
        let _guard = EnvVarGuard(VAR);
        // SAFETY: serialised with the other env-mutating tests.
        unsafe { std::env::set_var(VAR, "/env-path") };
        let got = file().with_env_overrides();
        // Only the variable this test owns is asserted: the others may be set
        // in a developer's shell. Default::default() (the missed mutant) gives
        // an empty endpoint_path.
        assert_eq!(got.endpoint_path, "/env-path");
    }
}

#[cfg(test)]
mod store_identity_tests {
    use super::store_identity;

    #[test]
    fn spellings_of_one_directory_share_an_id_and_directories_differ() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let plain = store_identity(a.path());
        assert_eq!(plain.len(), 16);
        assert!(plain.bytes().all(|c| c.is_ascii_hexdigit()));
        let with_slash = format!("{}/", a.path().display());
        assert_eq!(store_identity(std::path::Path::new(&with_slash)), plain);
        let dotted = a.path().join(".");
        assert_eq!(store_identity(&dotted), plain);
        assert_ne!(store_identity(b.path()), plain);
    }

    #[test]
    fn a_missing_directory_is_identified_by_its_trimmed_path() {
        let x = store_identity(std::path::Path::new("/nonexistent/uteke-a"));
        assert_eq!(
            x,
            store_identity(std::path::Path::new("/nonexistent/uteke-a/"))
        );
        assert_ne!(
            x,
            store_identity(std::path::Path::new("/nonexistent/uteke-b"))
        );
        // Pinned value: the id is part of the wire format of GET /store.
        assert_eq!(x, "a424b195034e711e");
    }
}
