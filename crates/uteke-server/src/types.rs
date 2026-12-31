//! Request/response structs, helpers, and constants for the uteke server.

use std::io::Read as IoRead;

use serde::{Deserialize, Serialize};
use tiny_http::Header;

// ── Document Types ──────────────────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct DocCreateRequest {
    pub slug: String,
    pub title: Option<String>,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub parent: Option<String>,
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct DocGetRequest {
    pub id: Option<String>,
    pub slug: Option<String>,
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct DocListParams {
    #[serde(default = "default_doc_limit")]
    pub limit: usize,
    #[serde(default)]
    pub roots_only: bool,
    #[serde(default)]
    pub parent: Option<String>,
    /// Namespace filter (#1268) — None = all namespaces.
    #[serde(default)]
    pub namespace: Option<String>,
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct DocSearchRequest {
    pub query: String,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default = "default_search_mode")]
    pub mode: String,
}

/// `POST /doc/similar` (#1730): documents close to a document or to a draft
/// text, or (with `report`) the near-duplicates of a namespace or subtree.
///
/// Similar documents: give `slug` (or `id`) OR `text`, plus optional
/// `threshold`, `limit`, `namespace`. Duplicate report: `report: true` plus
/// optional `subtree`, `namespace`, `threshold`, `limit`; no `slug`/`text`.
/// Nothing is written either way.
#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocSimilarRequest {
    /// Slug of a stored document (alias of `id`).
    #[serde(default)]
    pub slug: Option<String>,
    /// Id (or slug) of a stored document.
    #[serde(default)]
    pub id: Option<String>,
    /// Candidate text that is not stored: the near-duplicates "before it is
    /// stored". Needs the embedding model.
    #[serde(default)]
    pub text: Option<String>,
    /// `true`: report the near-duplicate pairs and groups of the scope.
    #[serde(default)]
    pub report: bool,
    /// Minimum cosine similarity, 0 to 1. Default: the configured
    /// `similar_to` threshold (0.80), or `possible_duplicate` (0.92) for a report.
    #[serde(default)]
    pub threshold: Option<f32>,
    /// Maximum hits (default 10, at most 100), or pairs for a report
    /// (default 50, at most 500).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Only compare with documents of this namespace (default: all).
    #[serde(default)]
    pub namespace: Option<String>,
    /// Report only: the slug or id of the document whose subtree to scan.
    #[serde(default)]
    pub subtree: Option<String>,
}

/// `POST /skill/search` (#1731): the skills whose files match a query. Read-only.
#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillSearchRequest {
    /// What to look for (at most 2000 characters).
    pub query: String,
    /// `hybrid` (default), `semantic` or `fts`.
    #[serde(default)]
    pub mode: Option<String>,
    /// Maximum skills, 1 to 50 (default 5).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Only skills whose current version is approved.
    #[serde(default)]
    pub approved_only: Option<bool>,
}

/// `POST /skill/list` (#1731): the skills of the library, by slug. Read-only.
#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillListRequest {
    /// `draft` or `approved`: the status of the current version.
    #[serde(default)]
    pub status: Option<String>,
    /// Maximum skills, 1 to 200 (default 50).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// `POST /skill/show` (#1731): one skill with its current version, usage,
/// version history and mutation ledger. Read-only.
#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillShowRequest {
    /// The skill (at most 64 characters).
    pub slug: String,
}

/// `POST /skill/similar` (#1731): skills close to a skill or to a draft text
/// that is not stored. Give `slug` OR `text`. Read-only.
#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillSimilarRequest {
    /// A skill of the library.
    #[serde(default)]
    pub slug: Option<String>,
    /// A draft text that is not stored (at most 32768 characters; 429 when two
    /// embeddings already run); needs the embedding model.
    #[serde(default)]
    pub text: Option<String>,
    /// Minimum cosine similarity, 0 to 1 (default 0.80).
    #[serde(default)]
    pub threshold: Option<f32>,
    /// Maximum hits, 1 to 100 (default 10).
    #[serde(default)]
    pub limit: Option<usize>,
}

impl From<SkillSearchRequest> for uteke_core::skill_remote::SkillRemoteArgs {
    fn from(r: SkillSearchRequest) -> Self {
        Self {
            query: Some(r.query),
            mode: r.mode,
            limit: r.limit,
            approved_only: r.approved_only,
            ..Default::default()
        }
    }
}

impl From<SkillListRequest> for uteke_core::skill_remote::SkillRemoteArgs {
    fn from(r: SkillListRequest) -> Self {
        Self {
            status: r.status,
            limit: r.limit,
            ..Default::default()
        }
    }
}

impl From<SkillShowRequest> for uteke_core::skill_remote::SkillRemoteArgs {
    fn from(r: SkillShowRequest) -> Self {
        Self {
            slug: Some(r.slug),
            ..Default::default()
        }
    }
}

impl From<SkillSimilarRequest> for uteke_core::skill_remote::SkillRemoteArgs {
    fn from(r: SkillSimilarRequest) -> Self {
        Self {
            slug: r.slug,
            text: r.text,
            threshold: r.threshold,
            limit: r.limit,
            ..Default::default()
        }
    }
}

/// The subject of a [`DocSimilarRequest`]; `id` wins over `slug` like on the
/// other document routes.
pub fn resolve_doc_similar(
    req: &DocSimilarRequest,
) -> Result<uteke_core::doc_similarity::DocSimilarQuery<'_>, &'static str> {
    uteke_core::doc_similarity::DocSimilarQuery::resolve(
        req.id.as_deref().or(req.slug.as_deref()),
        req.text.as_deref(),
        req.report,
        req.subtree.as_deref(),
    )
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocMoveRequest {
    pub id: Option<String>,
    pub slug: Option<String>,
    #[serde(default)]
    pub new_parent: Option<String>,
    /// Optional sort order for the moved document (#sort-order).
    #[serde(default)]
    pub new_sort_order: Option<i64>,
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct DocUpdateRequest {
    pub id: Option<String>,
    pub slug: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
}

pub fn default_search_mode() -> String {
    "hybrid".to_string()
}

// ── Document endpoint helpers ─────────────────────────────────────────

pub fn resolve_doc_id(req: &DocGetRequest) -> Result<&str, &'static str> {
    match (&req.id, &req.slug) {
        (Some(id), _) => Ok(id),
        (_, Some(slug)) => Ok(slug),
        _ => Err("provide either 'id' or 'slug'"),
    }
}

pub fn resolve_doc_id_move(req: &DocMoveRequest) -> Result<&str, &'static str> {
    match (&req.id, &req.slug) {
        (Some(id), _) => Ok(id),
        (_, Some(slug)) => Ok(slug),
        _ => Err("provide either 'id' or 'slug'"),
    }
}

pub fn resolve_doc_id_update(req: &DocUpdateRequest) -> Result<&str, &'static str> {
    match (&req.id, &req.slug) {
        (Some(id), _) => Ok(id),
        (_, Some(slug)) => Ok(slug),
        _ => Err("provide either 'id' or 'slug'"),
    }
}

// ── API Versioning (#737) ────────────────────────────────────────────────────

/// Supported API versions. Routes prefixed with `/api/vN/` are dispatched
/// according to this version. Unversioned routes alias to `Latest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiVersion {
    /// v0.7.x compatible format (flat recall results).
    V1,
    /// Current format (v0.8.x+, wrapped UnifiedSearchResult).
    V2,
}

impl ApiVersion {
    /// Parse `/api/vN/` prefix from a path. Returns `(version, stripped_path)` on match,
    /// or `None` if the path is not versioned.
    pub fn from_path(path: &str) -> Option<(Self, &str)> {
        // The original strip_prefix("/api/v1/") removed the trailing slash,
        // producing "recall" (no leading /) which never matched route patterns
        // like "/recall". Fix: strip "/api/v1" without trailing slash, keeping
        // the "/" in the remainder: "/api/v1/recall" → rest = "/recall" ✅.
        if let Some(rest) = path.strip_prefix("/api/v1") {
            Some((Self::V1, rest))
        } else if let Some(rest) = path.strip_prefix("/api/v2") {
            Some((Self::V2, rest))
        } else {
            None
        }
    }
}

/// Convert a `UnifiedSearchResult` (v2) to the v1 flat format.
/// v1 consumers expect: `[{id, content, score, namespace, tags, ...}]`
/// instead of the v2 wrapped structure.
pub fn to_v1_flat(result: &uteke_core::memory::types::UnifiedSearchResult) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    map.insert(
        "content".into(),
        serde_json::Value::String(result.content.clone()),
    );
    map.insert("score".into(), serde_json::json!(result.score));
    map.insert("similarity".into(), serde_json::json!(result.similarity));
    if let Some(tier) = result.trust_tier {
        map.insert("trust_tier".into(), serde_json::json!(tier));
    }
    if let Some(id) = &result.memory_id {
        map.insert("id".into(), serde_json::Value::String(id.clone()));
    }
    if let Some(ns) = &result.namespace {
        map.insert("namespace".into(), serde_json::Value::String(ns.clone()));
    }
    if let Some(source) = &result.source {
        map.insert("source".into(), serde_json::Value::String(source.clone()));
    }
    if !result.tags.is_empty() {
        map.insert("tags".into(), serde_json::json!(result.tags));
    }
    if let Some(meta) = &result.metadata {
        map.insert("metadata".into(), meta.clone());
    }
    if let Some(mt) = &result.memory_type {
        map.insert("type".into(), serde_json::Value::String(mt.clone()));
    }
    if let Some(imp) = result.importance {
        map.insert("importance".into(), serde_json::json!(imp));
    }
    if let Some(pin) = result.pinned {
        map.insert("pinned".into(), serde_json::json!(pin));
    }
    serde_json::Value::Object(map)
}

// ── Types ───────────────────────────────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)] // #1251: unknown keys (e.g. v1-style `ns`) must 400, not vanish
pub struct RememberRequest {
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub namespace: Option<String>,
    /// Memory type — validated against the MemoryType vocabulary and stored
    /// as-is (no silent normalization, #1302). Unknown values are rejected
    /// with 400 listing the valid types. Omit to let auto-inference decide.
    #[serde(default)]
    pub r#type: Option<String>,
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_until: Option<String>,
    #[serde(default)]
    pub detect_contradiction: bool,
    /// Entity name — stored as metadata key "entity".
    #[serde(default)]
    pub entity: Option<String>,
    /// Category — stored as metadata key "category".
    #[serde(default)]
    pub category: Option<String>,
    /// Extra metadata key=value pairs, merged into the metadata map.
    /// Accepts an object (e.g. {"project": "uteke"}).
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
    /// Source provenance — set via set_source() after storage.
    #[serde(default)]
    pub source: Option<String>,
    /// Source type (defaults to "user").
    #[serde(default)]
    pub source_type: Option<String>,
    /// Author type: "human" | "agent" (#1083). Defaults to "agent" when omitted.
    #[serde(default)]
    pub author_type: Option<String>,
    /// Who wrote the memory (#1427 phase 2): free text, trimmed, 1 to 128
    /// characters. Optional, with or without a room; returned on the memory.
    #[serde(default)]
    pub author: Option<String>,
}

impl RememberRequest {
    /// Hand the wire fields to the typed request shared with MCP and the CLI
    /// (#1343) without validating anything.
    pub fn to_input(&self) -> uteke_core::RememberInput {
        uteke_core::RememberInput {
            content: self.content.clone(),
            tags: self.tags.clone(),
            namespace: self.namespace.clone(),
            memory_type: self.r#type.clone(),
            valid_from: self.valid_from.clone(),
            valid_until: self.valid_until.clone(),
            detect_contradiction: self.detect_contradiction,
            entity: self.entity.clone(),
            category: self.category.clone(),
            metadata: self.metadata.clone(),
            source: self.source.clone(),
            source_type: self.source_type.clone(),
            author_type: self.author_type.clone(),
            room: None,
            author: self.author.clone(),
        }
    }

    /// Decode under the HTTP policy: content/tags, `author_type`, `author` and `type`
    /// validated before any write, `type` mirrored into metadata.
    pub fn decode(&self) -> Result<uteke_core::RememberRequest, uteke_core::RememberRequestError> {
        uteke_core::RememberRequest::decode(self.to_input())
    }
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct RecallRequest {
    pub query: String,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub namespace: Option<String>,
    /// Filter by entity metadata.
    #[serde(default)]
    pub entity: Option<String>,
    /// Filter by category metadata.
    #[serde(default)]
    pub category: Option<String>,
    /// Minimum similarity score (0.0-1.0). Results below are filtered.
    /// Default: 0.0 (no filtering). Compares against `score`; `strict` compares against `similarity`.
    #[serde(default)]
    pub min_score: Option<f32>,
    /// Confident matches only (#1650): keep a hit when its `similarity` (the
    /// vector-leg cosine) reaches `[recall] min_score_strict` (default 0.5).
    /// Hits without a similarity (found by full-text search only) are
    /// dropped. `score` and `min_score` keep their meaning.
    #[serde(default)]
    pub strict: bool,
    /// Lowest provenance tier to return (#1651): `human`, `agent`, `external`
    /// or `untrusted` (lowercase). Filters the tier (author_type +
    /// source_type) only, before the limit is applied. author_type is
    /// self-declared, so this is a convenience filter, not a security
    /// boundary, and it is not a trust state.
    #[serde(default)]
    pub min_trust: Option<String>,
    /// Time-travel: query memories that existed at this RFC3339 timestamp.
    #[serde(default)]
    pub at: Option<String>,
    /// Search type filter: "all" (default, unified), "memory", or "doc" (#531).
    #[serde(default)]
    pub search_type: Option<String>,
    /// Enrich results with cross-entity links (doc↔memory) (#689).
    /// When true, populates `linked_doc_slugs` on memory results and
    /// `linked_memory_ids` on document results.
    #[serde(default)]
    pub enrich: bool,
    /// Budgeted context pack (#1281 Phase 1): return a ContextPack
    /// (selected/skipped/budget_used) instead of a bare ranked list.
    /// Deterministic, LLM-free, rank-order preserving.
    #[serde(default)]
    pub pack: bool,
    /// Character budget for `pack` (default 4000).
    #[serde(default)]
    pub budget_chars: Option<usize>,
    /// Memory IDs already injected this turn; excluded from pack results
    /// (reported as `skipped` with reason `excluded`).
    #[serde(default)]
    pub exclude_ids: Option<Vec<String>>,
    /// Recall strategy: "fusion" (default since 0.16.0), "vector", "fts5",
    /// "hybrid", or "graph" (#900, #1034, #1123).
    /// When absent, the server falls back to `[recall] default_strategy` from
    /// uteke.toml, then to "fusion" — matching the CLI default.
    /// Invalid values return HTTP 400.
    #[serde(default)]
    pub strategy: Option<String>,
    /// Explain mode (#1160): return per-result ranking signals alongside
    /// each memory. Memory-only recall — rejected (400) together with
    /// search_type/unified, at, before/after.
    #[serde(default)]
    pub explain: bool,
    /// Temporal range filter: only return memories created at or after this
    /// RFC3339 timestamp (#902).
    #[serde(default)]
    pub after: Option<String>,
    /// Temporal range filter: only return memories created at or before this
    /// RFC3339 timestamp (#902).
    #[serde(default)]
    pub before: Option<String>,
    /// Cursor continuation (#1868): the opaque `next_cursor` of a previous
    /// page. Absent = first page, and the response is exactly the
    /// pre-#1868 one. Rejected (400) together with explain, pack, at and
    /// strict.
    #[serde(default)]
    pub cursor: Option<String>,
    /// Metadata equality filter (#1868): a JSON object of key/value pairs;
    /// a result matches when its stored metadata equals every pair (strings
    /// as strings, numbers via f64). Must be an object when present.
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
}

impl RecallRequest {
    /// Hand the wire fields to the typed request shared with MCP and the CLI
    /// (#1343) without validating anything.
    pub fn to_input(&self) -> uteke_core::RecallInput {
        uteke_core::RecallInput {
            query: self.query.clone(),
            limit: Some(self.limit),
            tags: Some(self.tags.clone()),
            namespace: self.namespace.clone(),
            entity: self.entity.clone(),
            category: self.category.clone(),
            min_score: self.min_score,
            strict: self.strict,
            min_trust: self.min_trust.clone(),
            at: self.at.clone(),
            after: self.after.clone(),
            before: self.before.clone(),
            search_type: self.search_type.clone(),
            enrich: self.enrich,
            pack: self.pack,
            budget_chars: self.budget_chars,
            exclude_ids: self.exclude_ids.clone().unwrap_or_default(),
            strategy: self.strategy.clone(),
            explain: self.explain,
            cursor: self.cursor.clone(),
            metadata: self.metadata.clone(),
        }
    }

    /// Decode under the HTTP policy: limit cap, blank-query rejection, empty
    /// `tags` meaning "no filter", RFC3339 parsing of at/after/before.
    pub fn decode(&self) -> Result<uteke_core::RecallRequest, uteke_core::RecallRequestError> {
        uteke_core::RecallRequest::decode(self.to_input())
    }
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct SearchRequest {
    pub query: String,
    #[serde(default = "default_limit_search")]
    pub limit: usize,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub namespace: Option<String>,
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct ListParams {
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub namespace: Option<String>,
    /// Time-travel: list memories that existed at this RFC3339 timestamp.
    #[serde(default)]
    pub at: Option<String>,
    /// Pagination metadata (#1188): when true, respond with an envelope
    /// `{memories, total, has_more, next_offset}` instead of the bare array.
    /// Default false — the bare-array shape is unchanged for existing
    /// clients. Not supported with `at` (point-in-time listing returns the
    /// bare array regardless).
    #[serde(default)]
    pub include_meta: bool,
}

impl ListParams {
    /// Raw input for the typed list request shared with MCP and the CLI (#1343).
    pub fn to_input(&self) -> uteke_core::ListInput {
        uteke_core::ListInput {
            tag: self.tag.clone(),
            limit: Some(self.limit),
            offset: Some(self.offset),
            namespace: self.namespace.clone(),
            at: self.at.clone(),
            include_meta: self.include_meta,
        }
    }

    /// Decode under the HTTP policy (cap [`MAX_LIST_LIMIT`]).
    pub fn decode(&self) -> Result<uteke_core::ListRequest, uteke_core::ListRequestError> {
        uteke_core::ListRequest::decode(self.to_input())
    }
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    /// Server version (uteke-server crate version), so HTTP clients can gate
    /// features on the actual server capability rather than a local CLI probe.
    pub version: &'static str,
    pub memories: usize,
    pub namespaces: usize,
    /// Supported API versions (#737).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_versions: Option<Vec<&'static str>>,
    /// Latest API version (#737).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_latest: Option<&'static str>,
    /// Latest version available on GitHub, if newer than current.
    /// Populated from cache (24h TTL) — may be `None` if cache is stale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_available: Option<String>,
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Serialize)]
pub struct ErrorResponse {
    pub error: String,
}

pub fn default_limit() -> usize {
    uteke_core::RECALL_DEFAULT_LIMIT
}

/// Document listings are not paginated like memories — callers (e.g. the Corin
/// doc tree) need the full set to build the hierarchy client-side. Default high
/// so omitting `limit` does not silently cap the tree at 5 docs.
pub fn default_doc_limit() -> usize {
    1000
}
#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct RoomRecallRequest {
    pub room_id: String,
    /// Semantic search query. When `None` or empty, falls back to
    /// chronological recall (equivalent to `GET /room/memories`) (#785).
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub min_score: Option<f32>,
    /// Time-travel: recall room state as of this RFC3339 timestamp (#1082).
    /// Memories created after `at` (or invalidated before it) are excluded.
    #[serde(default)]
    pub at: Option<String>,
}

pub fn default_limit_search() -> usize {
    10
}

// ── Helpers ─────────────────────────────────────────────────────────────────

pub fn json_header() -> Header {
    Header::from_bytes("Content-Type", "application/json").unwrap()
}

thread_local! {
    /// The request body when the router read it ahead of the handler (#1518).
    /// One thread serves one request, so the slot cannot cross requests.
    static PREREAD: std::cell::RefCell<Option<Result<String, String>>> =
        const { std::cell::RefCell::new(None) };
}

/// Read the body text, at most `MAX_PAYLOAD_SIZE` bytes, whatever the transfer
/// encoding.
fn read_body_text(reader: &mut dyn IoRead) -> Result<String, String> {
    // Enforce payload size limit at the reader level — works regardless of
    // Content-Length header presence (handles chunked transfer, missing header, etc.)
    let mut limited = reader.take(uteke_core::MAX_PAYLOAD_SIZE as u64 + 1);
    let mut body = String::new();
    limited
        .read_to_string(&mut body)
        .map_err(|e| format!("Failed to read body: {e}"))?;
    if body.len() > uteke_core::MAX_PAYLOAD_SIZE {
        return Err(format!(
            "Payload too large: {} bytes (max {})",
            body.len(),
            uteke_core::MAX_PAYLOAD_SIZE
        ));
    }
    Ok(body)
}

/// Body limit of `POST /import` when `UTEKE_MAX_IMPORT_SIZE` is not set
/// (#1632): 64 MiB, the `/import` limit of Uteke Cloud, so a Cloud export
/// fits in one call. Every other route keeps `MAX_PAYLOAD_SIZE` (10 MB).
pub const DEFAULT_MAX_IMPORT_SIZE: usize = 64 * 1024 * 1024;

/// The body limit of `POST /import`: `UTEKE_MAX_IMPORT_SIZE` (bytes), read
/// once, or [`DEFAULT_MAX_IMPORT_SIZE`].
pub fn max_import_size() -> usize {
    static LIMIT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| import_limit_from(std::env::var("UTEKE_MAX_IMPORT_SIZE").ok().as_deref()))
}

/// `UTEKE_MAX_IMPORT_SIZE` as a limit: a positive byte count, anything else
/// is the default.
pub fn import_limit_from(value: Option<&str>) -> usize {
    value
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_MAX_IMPORT_SIZE)
}

/// Why an import body could not be read.
pub enum ImportBodyError {
    /// Longer than the limit (the size declared or read so far).
    TooLarge(usize),
    Read(String),
}

/// Read the body of `POST /import`, at most `limit` bytes (#1632). A declared
/// `Content-Length` over the limit is refused before anything is read.
pub fn read_import_body(
    content_length: Option<usize>,
    reader: &mut dyn IoRead,
    limit: usize,
) -> Result<String, ImportBodyError> {
    if let Some(n) = content_length.filter(|n| *n > limit) {
        return Err(ImportBodyError::TooLarge(n));
    }
    let mut body = String::new();
    reader
        .take(limit as u64 + 1)
        .read_to_string(&mut body)
        .map_err(|e| ImportBodyError::Read(format!("Failed to read body: {e}")))?;
    if body.len() > limit {
        return Err(ImportBodyError::TooLarge(body.len()));
    }
    Ok(body)
}

/// Read the body now and keep it for the handler's [`read_body`], returning it
/// parsed as JSON for a peek. The router uses this to embed the text of a
/// recall or a remember before it takes the store lock (#1518); the handler
/// then sees exactly the bytes and errors it would have seen itself.
pub fn preread_body(reader: &mut dyn IoRead) -> Option<serde_json::Value> {
    let text = read_body_text(reader);
    let peek = text
        .as_ref()
        .ok()
        .and_then(|t| serde_json::from_str(t).ok());
    PREREAD.with(|p| *p.borrow_mut() = Some(text));
    peek
}

/// Forget a pre-read body no handler consumed.
pub fn clear_preread_body() {
    PREREAD.with(|p| *p.borrow_mut() = None);
}

pub fn read_body<T: serde::de::DeserializeOwned>(reader: &mut dyn IoRead) -> Result<T, String> {
    let body = match PREREAD.with(|p| p.borrow_mut().take()) {
        Some(text) => text?,
        None => read_body_text(reader)?,
    };
    serde_json::from_str(&body).map_err(|e| format!("Invalid JSON: {e}"))
}

/// Decode percent-encoded URL query values (e.g. `%20` → space, `+` → space).
/// Handles multi-byte UTF-8 sequences correctly.
pub fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                decoded.push(b' ');
            }
            b'%' if i + 3 <= bytes.len() => {
                // Parse hex pair directly from raw bytes to avoid UTF-8 issues.
                let h1 = (bytes[i + 1] as char).to_digit(16);
                let h2 = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h1), Some(h2)) = (h1, h2) {
                    decoded.push((h1 * 16 + h2) as u8);
                    i += 2;
                } else {
                    decoded.push(b'%');
                }
            }
            c => decoded.push(c),
        }
        i += 1;
    }
    String::from_utf8(decoded).unwrap_or_else(|_| s.to_string())
}

/// Parse a query parameter value from a query string like `"namespace=foo&bar=1"`.
pub fn parse_query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let mut kv = pair.splitn(2, '=');
        if kv.next()? == key {
            Some(url_decode(kv.next()?))
        } else {
            None
        }
    })
}

/// Extract `?namespace=` from a full path like `"/room/list?namespace=foo"`.
pub fn parse_query_namespace(path: &str) -> Option<String> {
    let query = path.split('?').nth(1)?;
    parse_query_param(query, "namespace")
}

pub fn default_namespace() -> String {
    "default".to_string()
}

pub fn ns(ns: &Option<String>) -> Option<&str> {
    ns.as_deref()
}

// ── Config Types (shared across modules) ─────────────────────────────────────

// ── Constants ────────────────────────────────────────────────────────────────

/// Hard cap on `limit` for list-style endpoints (`/list`, `/recent`,
/// `/contradictions`, `/doc/list`, deprecated listing). Callers page with `offset`.
pub const MAX_LIST_LIMIT: usize = uteke_core::LIST_HTTP_MAX_LIMIT;
/// Hard cap on request-controlled `max_facts` for `/extract` (bounds LLM cost).
pub const MAX_EXTRACT_FACTS: usize = 100;
/// Default minimum score for server recall.
/// Used as fallback when [recall] min_score is not configured.
pub const DEFAULT_MIN_SCORE: f32 = uteke_core::RECALL_DEFAULT_MIN_SCORE;

// ── Tag Management Types ─────────────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct TagRenameRequest {
    pub old: String,
    #[serde(default)]
    pub namespace: Option<String>,
    pub new: String,
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct TagDeleteRequest {
    pub tag: String,
    #[serde(default)]
    pub namespace: Option<String>,
}

// ── Memory Update Types (#659) ─────────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct MemoryUpdateRequest {
    /// UUID of the memory to update (required).
    pub id: String,
    /// New content. Triggers embedding regeneration.
    #[serde(default)]
    pub content: Option<String>,
    /// Replace tags entirely with this list.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Replace metadata entirely with this object.
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
    /// Set importance score (0.0–1.0).
    #[serde(default)]
    pub importance: Option<f64>,
    /// Set pinned state.
    #[serde(default)]
    pub pinned: Option<bool>,
    /// Set memory type (fact, procedure, preference, decision, context, note, insight, reference, event).
    #[serde(default)]
    pub memory_type: Option<String>,
    /// Move the memory to this namespace (#1181). Plain column update — no re-embed.
    #[serde(default)]
    pub namespace: Option<String>,
    /// When the fact starts to hold (RFC 3339, #1598). Stored in the
    /// `valid_from` column that `at` reads. Must be before `valid_until`.
    #[serde(default)]
    pub valid_from: Option<String>,
    /// When the fact stops holding (RFC 3339, #1598). Stored in the
    /// `valid_until` column. Refused on a deprecated memory.
    #[serde(default)]
    pub valid_until: Option<String>,
}

// ── Namespace Management Types (#1181) ─────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct NamespaceRenameRequest {
    /// Current namespace name.
    pub from: String,
    /// New namespace name. If it already exists, this is a merge.
    pub to: String,
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct NamespaceDeleteRequest {
    /// Namespace to delete.
    pub name: String,
    /// What happens to its memories: `refuse` (default — 409-style error while
    /// any memory references the name), `merge` (move all memories to `target`),
    /// or `deprecate` (soft-delete all memories — restorable, never hard-deleted).
    #[serde(default = "default_namespace_delete_strategy")]
    pub strategy: String,
    /// Target namespace when strategy is `merge`.
    #[serde(default)]
    pub target: Option<String>,
}

fn default_namespace_delete_strategy() -> String {
    "refuse".to_string()
}

// ── Pin Types ─────────────────────────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct PinRequest {
    pub id: String,
}

// ── Memory Mutation Types (#660) ───────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct MemoryPinRequest {
    pub id: String,
    pub pinned: bool,
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct MemoryImportanceRequest {
    pub id: String,
    pub importance: f64,
}

/// Request for memory feedback / trust scoring (#718).
#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct MemoryFeedbackRequest {
    pub id: String,
    /// "helpful" or "unhelpful"
    pub feedback: String,
}

// ── Graph Types ────────────────────────────────────────────────────────────

/// What the `target` of a [`GraphEdgeRequest`] names (#1846).
#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraphEdgeTargetKind {
    /// A memory, or a graph node: an explicit graph edge. The default.
    #[default]
    Memory,
    /// A document id or slug: a provenance edge from the memory to the
    /// document it came from.
    Document,
}

impl GraphEdgeTargetKind {
    /// Read the `target_kind` query parameter of `DELETE /graph/edge`: the
    /// names the request body accepts, `None` for any other value.
    pub fn parse(value: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(value.to_string())).ok()
    }
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct GraphEdgeRequest {
    pub source: String,
    pub target: String,
    /// What `target` names: `memory` (the default) or `document`.
    #[serde(default)]
    pub target_kind: GraphEdgeTargetKind,
    #[serde(default)]
    pub edge_type: Option<String>,
    #[serde(default)]
    pub weight: Option<f64>,
}

// ── Capture Types (#1466) ──────────────────────────────────────────────────

/// One turn for the capture queue (`POST /capture`, LAB).
#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct CaptureRequest {
    /// Conversation the turn belongs to; its turns are extracted together.
    pub session_id: String,
    /// `user`, `assistant` or `tool` (a tool output keeps its first 2000 characters).
    pub role: String,
    pub content: String,
    /// Optional source label (e.g. the client name).
    #[serde(default)]
    pub source: Option<String>,
    /// Namespace the extracted facts are stored in.
    #[serde(default)]
    pub namespace: Option<String>,
}

// ── Extract Types ──────────────────────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct ExtractRequest {
    pub content: String,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub r#type: Option<String>,
    /// Override extraction model (else config default).
    #[serde(default)]
    pub model: Option<String>,
    /// Override max facts per document.
    #[serde(default)]
    pub max_facts: Option<usize>,
}

// ── Import Types ──────────────────────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct ImportRequest {
    /// JSONL content to import.
    pub content: String,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default)]
    #[allow(dead_code)] // not yet merged into JSONL entries on import
    pub tags: Vec<String>,
    /// Store the rows without a vector and return at once (#1634, default
    /// false). The rows are keyword-searchable (`/search`) immediately and
    /// found by `/recall` after `uteke repair --reembed` adds the vectors.
    /// Duplicates are caught by exact content only, not by the cosine check.
    /// The response then carries `deferred_embedding`: the rows waiting for
    /// a vector. Use it for bulk imports, which otherwise embed every row
    /// before the request returns.
    #[serde(default)]
    pub defer_embedding: bool,
    /// Skip a live row whose content matches only a deprecated copy (forgotten,
    /// superseded, consolidated or pruned) instead of importing it as a new live
    /// memory (#1716, default false). A skipped row counts in
    /// `duplicates_skipped`. Rows that carry the id of a deprecated memory are
    /// skipped either way.
    #[serde(default)]
    pub skip_deprecated_copies: bool,
}

// ── Room Remember Types (#762) ────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)] // #1251: same strictness as /remember
pub struct RoomRememberRequest {
    pub room_id: String,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default)]
    pub r#type: Option<String>,
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
    /// Author — stored as participant role in room link.
    #[serde(default)]
    pub author: Option<String>,
}

// ── Maintenance Types (#607) ──────────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct PruneRequest {
    #[serde(default = "default_prune_ttl")]
    pub ttl_days: u32,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub namespace: Option<String>,
}

fn default_prune_ttl() -> u32 {
    30
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct ConsolidateRequest {
    #[serde(
        default = "default_consolidate_threshold",
        deserialize_with = "flex_f32"
    )]
    pub threshold: f32,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub namespace: Option<String>,
}

fn default_consolidate_threshold() -> f32 {
    0.9
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct ConsolidatePairRequest {
    /// Memory to keep untouched.
    pub id_keep: String,
    /// Memory to deprecate (or hard-delete when `hard` is true).
    pub id_remove: String,
    /// Hard-delete instead of soft-delete (deprecate). Default false.
    #[serde(default)]
    pub hard: bool,
}

/// Deserialize an `f32` from either a number or a JSON string.
/// Some MCP layers (e.g. Hermes) serialize all parameters as strings,
/// so accepting `"0.95"` in addition to `0.95` avoids 400 errors
/// from downstream integrations.
fn flex_f32<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    use serde::de::{self, Visitor};
    use std::fmt;

    struct FlexF32;

    impl Visitor<'_> for FlexF32 {
        type Value = f32;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an f32 or a string representation of an f32")
        }

        fn visit_f32<E: de::Error>(self, v: f32) -> Result<f32, E> {
            Ok(v)
        }

        fn visit_f64<E: de::Error>(self, v: f64) -> Result<f32, E> {
            Ok(v as f32)
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<f32, E> {
            v.parse::<f32>()
                .map_err(|_| de::Error::custom(format!("cannot parse \"{v}\" as f32")))
        }
    }

    d.deserialize_any(FlexF32)
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct AgingRequest {
    #[serde(default = "default_aging_action")]
    pub action: String,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub namespace: Option<String>,
    /// Days threshold for preview/cleanup (default: warm_days from config, fallback 90).
    #[serde(default)]
    pub older_than_days: Option<u32>,
    /// Max access count threshold for preview/cleanup (default: 1).
    #[serde(default)]
    pub max_access_count: Option<u32>,
}

fn default_aging_action() -> String {
    "status".to_string()
}

// ── Monitoring Types (#608) ──────────────────────────────────────────────

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct ImportanceRequest {
    #[serde(default)]
    #[allow(dead_code)] // recompute_importance is global (no namespace filter)
    pub namespace: Option<String>,
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct OrphansRequest {
    #[serde(default = "default_orphan_threshold")]
    pub threshold: f64,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub namespace: Option<String>,
}

fn default_orphan_threshold() -> f64 {
    0.3
}

#[cfg_attr(feature = "docgen", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct RebuildBacklinksRequest {
    #[serde(default)]
    #[allow(dead_code)] // reserved for future verbose mode
    pub quiet: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_url_decode_basic() {
        assert_eq!(url_decode("hello"), "hello");
        assert_eq!(url_decode("hello%20world"), "hello world");
        assert_eq!(url_decode("hello+world"), "hello world");
        assert_eq!(url_decode("%41%42%43"), "ABC");
    }

    /// #1251: v2 write payloads must reject unknown keys instead of silently
    /// dropping them — a v1-style `ns` key used to be accepted with 200 and
    /// the memory silently landed in the default namespace.
    #[test]
    fn test_remember_request_rejects_unknown_fields() {
        let payload = r#"{"content": "hello", "ns": "repo-vetio"}"#;
        let mut cursor = payload.as_bytes();
        let err = match read_body::<RememberRequest>(&mut cursor) {
            Err(e) => e,
            Ok(_) => panic!("unknown key `ns` must be rejected"),
        };
        assert!(
            err.contains("`ns`"),
            "error must name the offending key: {err}"
        );
    }

    #[test]
    fn test_room_remember_request_rejects_unknown_fields() {
        let payload = r#"{"room_id": "r1", "content": "hello", "room": "r1"}"#;
        let mut cursor = payload.as_bytes();
        let err = match read_body::<RoomRememberRequest>(&mut cursor) {
            Err(e) => e,
            Ok(_) => panic!("unknown key `room` must be rejected"),
        };
        assert!(
            err.contains("`room`"),
            "error must name the offending key: {err}"
        );
    }

    #[test]
    fn test_remember_request_still_accepts_valid_payload() {
        let payload =
            r#"{"content": "hello", "tags": ["t"], "namespace": "n1", "metadata": {"k": "v"}}"#;
        let mut cursor = payload.as_bytes();
        let req = read_body::<RememberRequest>(&mut cursor).unwrap();
        assert_eq!(req.content, "hello");
        assert_eq!(req.namespace.as_deref(), Some("n1"));
    }

    #[test]
    fn test_url_decode_trailing_percent() {
        // Truncated percent-encoding at end of string — should not panic.
        assert_eq!(url_decode("hello%4"), "hello%4");
        assert_eq!(url_decode("hello%"), "hello%");
        // Valid %XX at exact end of string.
        assert_eq!(url_decode("hello%21"), "hello!");
    }

    #[test]
    fn test_url_decode_utf8() {
        // %C3%A9 = é (2-byte UTF-8).
        assert_eq!(url_decode("caf%C3%A9"), "café");
    }
}

/// #1343: the HTTP and MCP surfaces decode `recall` through the one typed
/// request in uteke-core. Where they agree today the typed requests are equal;
/// where they disagree the difference is pinned here so a later unification is
/// a visible, deliberate change.
#[cfg(test)]
mod recall_request_cross_surface_tests {
    use super::*;
    use serde_json::json;
    use uteke_core::RecallRequest as Typed;

    fn http(body: serde_json::Value) -> Result<Typed, String> {
        let wire: RecallRequest = serde_json::from_value(body).unwrap();
        wire.decode().map_err(|e| e.to_string())
    }

    fn mcp(args: serde_json::Value) -> Result<Typed, String> {
        uteke_mcp::decode_recall_args(&args)
    }

    #[test]
    fn same_request_decodes_to_the_same_typed_request() {
        // `type` is the MCP spelling of the HTTP `search_type`.
        let http_req = http(json!({
            "query": "deploy steps",
            "limit": 12,
            "namespace": "work",
            "tags": ["ops", "prod"],
            "min_score": 0.3,
            "search_type": "memory",
            "strategy": "vector",
            "pack": true,
            "budget_chars": 800,
            "exclude_ids": ["a", "b"],
            "explain": false,
        }))
        .unwrap();
        let mcp_req = mcp(json!({
            "query": "deploy steps",
            "limit": 12,
            "namespace": "work",
            "tags": ["ops", "prod"],
            "min_score": 0.3,
            "type": "memory",
            "strategy": "vector",
            "pack": true,
            "budget_chars": 800,
            "exclude_ids": ["a", "b"],
            "explain": false,
        }))
        .unwrap();
        assert_eq!(http_req, mcp_req);
    }

    #[test]
    fn minimal_request_agrees_on_limit_namespace_and_defaults() {
        let h = http(json!({"query": "q"})).unwrap();
        let m = mcp(json!({"query": "q"})).unwrap();
        assert_eq!(h, m);
        assert_eq!(h.limit, 10);
        // Omitted namespace is "every namespace" on both, not "default".
        assert_eq!(h.namespace, None);
        assert_eq!(h.tags, None);
        assert_eq!(h.budget_chars_or_default(), 4000);
    }

    #[test]
    fn http_limit_cap_and_default_come_from_the_typed_module() {
        assert_eq!(uteke_core::RECALL_DEFAULT_LIMIT, default_limit());
        assert_eq!(uteke_core::RECALL_HTTP_MAX_LIMIT, 100);
    }

    // ── One behaviour on both surfaces (#1439, owner decisions of 2026-10-13) ──

    #[test]
    fn limit_cap_is_100_on_both() {
        assert_eq!(
            http(json!({"query": "q", "limit": 5000})).unwrap().limit,
            100
        );
        assert_eq!(
            mcp(json!({"query": "q", "limit": 5000})).unwrap().limit,
            100
        );
    }

    #[test]
    fn blank_query_is_rejected_on_both() {
        for q in ["", "  "] {
            let msg = "Query must not be empty or whitespace-only";
            assert_eq!(http(json!({"query": q})).unwrap_err(), msg);
            assert_eq!(mcp(json!({"query": q})).unwrap_err(), msg);
        }
    }

    #[test]
    fn empty_tags_mean_no_filter_on_both() {
        assert_eq!(http(json!({"query": "q", "tags": []})).unwrap().tags, None);
        assert_eq!(mcp(json!({"query": "q", "tags": []})).unwrap().tags, None);
    }

    #[test]
    fn an_invalid_limit_is_an_error_on_both() {
        for bad in [json!("ten"), json!(-1), json!(2.5)] {
            assert!(
                serde_json::from_value::<RecallRequest>(
                    json!({"query": "q", "limit": bad.clone()})
                )
                .is_err(),
                "HTTP: {bad}"
            );
            assert!(
                mcp(json!({"query": "q", "limit": bad.clone()})).is_err(),
                "MCP: {bad}"
            );
        }
    }

    #[test]
    fn mcp_query_is_required() {
        assert_eq!(mcp(json!({})).unwrap_err(), "Missing 'query'");
    }

    /// The request `uteke recall` builds (#1750) decodes to the same typed
    /// request through its own path, through the HTTP body it sends to a server
    /// and through the MCP arguments, and all three give the same hits from the
    /// same store.
    #[test]
    fn the_cli_http_and_mcp_run_one_request_to_one_result() {
        use uteke_core::recall_exec::{RecallDefaults, RecallOutput};
        let u = uteke_core::test_support::open_keyword();
        u.remember(
            "rust gives memory safety without a garbage collector",
            &["lang"],
            Some(json!({"entity": "rust"})),
            None,
        )
        .unwrap();
        u.remember("rust memory safety also helps concurrency", &[], None, None)
            .unwrap();
        u.remember("cooking pasta takes salt", &[], None, None)
            .unwrap();

        // What the CLI builds from `recall "memory safety" --strategy fts5 --limit 1`.
        let cli_input = uteke_core::RecallInput {
            query: "memory safety".into(),
            limit: Some(1),
            tags: Some(vec![]),
            namespace: None,
            search_type: Some("all".into()),
            strategy: Some("fts5".into()),
            ..uteke_core::RecallInput::default()
        };
        let local = Typed::decode(cli_input.clone()).unwrap();
        let over_http = http(cli_input.to_http_body()).unwrap();
        let over_mcp = mcp(json!({
            "query": "memory safety", "limit": 1, "tags": [],
            "type": "all", "strategy": "fts5",
        }))
        .unwrap();
        assert_eq!(local, over_http);
        assert_eq!(local, over_mcp);

        let ids = |req: &Typed| match u.run_recall(req, RecallDefaults::default()).unwrap() {
            RecallOutput::Unified(r) => r.iter().map(|h| h.memory_id.clone()).collect::<Vec<_>>(),
            other => panic!("unified expected: {other:?}"),
        };
        let want = ids(&local);
        assert_eq!(want.len(), 1);
        assert_eq!(ids(&over_http), want);
        assert_eq!(ids(&over_mcp), want);
    }

    /// Every field the CLI sends survives the body: `explain`, `strategy`,
    /// `after` and `before` are no longer dropped on the way to the server.
    #[test]
    fn cli_via_server_body_carries_strategy_explain_and_the_time_range() {
        let input = uteke_core::RecallInput {
            query: "q".into(),
            strategy: Some("graph".into()),
            explain: true,
            after: Some("2026-01-01T00:00:00Z".into()),
            before: Some("2026-02-01T00:00:00Z".into()),
            ..uteke_core::RecallInput::default()
        };
        let t = http(input.to_http_body()).unwrap();
        assert!(t.explain);
        assert!(t.after.is_some() && t.before.is_some());
        assert_eq!(t.strategy(None).unwrap(), uteke_core::RecallStrategy::Graph);
    }

    #[test]
    fn cli_via_server_body_decodes_under_the_http_policy() {
        let body = uteke_core::RecallInput {
            query: "q".into(),
            limit: Some(500),
            tags: Some(vec![]),
            namespace: Some("default".into()),
            pack: true,
            budget_chars: Some(4000),
            ..uteke_core::RecallInput::default()
        }
        .to_http_body();
        let t = http(body).unwrap();
        assert_eq!(t.limit, 100);
        assert_eq!(t.namespace.as_deref(), Some("default"));
        assert_eq!(t.tags, None);
        assert!(t.pack);
    }
}

/// #1343: the HTTP and MCP surfaces decode `remember` through the one typed
/// request in uteke-core. Where they agree today the typed fields are equal;
/// where they disagree the difference is pinned here so a later unification is
/// a visible, deliberate change.
#[cfg(test)]
mod remember_request_cross_surface_tests {
    use super::*;
    use serde_json::json;
    use uteke_core::RememberRequest as Typed;

    fn http(body: serde_json::Value) -> Result<Typed, String> {
        let wire: RememberRequest = serde_json::from_value(body).map_err(|e| e.to_string())?;
        wire.decode().map_err(|e| e.to_string())
    }

    fn mcp(args: serde_json::Value) -> Result<Typed, String> {
        uteke_mcp::decode_remember_args(&args)
    }

    #[test]
    fn same_request_agrees_on_content_tags_namespace_and_type() {
        let h = http(json!({
            "content": "ship it", "tags": ["ops", "prod"], "namespace": "work", "type": "decision"
        }))
        .unwrap();
        let m = mcp(json!({
            "content": "ship it", "tags": ["ops", "prod"], "namespace": "work", "type": "decision"
        }))
        .unwrap();
        assert_eq!(h.content, m.content);
        assert_eq!(h.tags, m.tags);
        assert_eq!(h.namespace, m.namespace);
        assert_eq!(h.memory_type, m.memory_type);
        assert_eq!(h.memory_type.as_deref(), Some("decision"));
        assert_eq!(h.namespace.as_deref(), Some("work"));
        assert!(!h.detect_contradiction && !m.detect_contradiction);
        assert_eq!((h.source, h.author_type), (m.source, m.author_type));
    }

    #[test]
    fn omitted_namespace_is_none_on_both() {
        assert_eq!(http(json!({"content": "x"})).unwrap().namespace, None);
        assert_eq!(mcp(json!({"content": "x"})).unwrap().namespace, None);
    }

    // ── One behaviour (#1439): MCP follows the HTTP rules ──

    #[test]
    fn an_omitted_type_is_inferred_on_both() {
        assert_eq!(http(json!({"content": "x"})).unwrap().memory_type, None);
        assert_eq!(mcp(json!({"content": "x"})).unwrap().memory_type, None);
    }

    #[test]
    fn the_type_is_copied_to_metadata_on_both() {
        let t = json!({"content": "x", "type": "note"});
        let want = Some(json!({"type": "note"}));
        assert_eq!(http(t.clone()).unwrap().metadata, want);
        assert_eq!(mcp(t).unwrap().metadata, want);
    }

    #[test]
    fn content_and_type_are_validated_at_decode_on_both() {
        for f in [http, mcp] {
            assert_eq!(
                f(json!({"content": " "})).unwrap_err(),
                "Validation error: Content must not be empty"
            );
            assert!(
                f(json!({"content": "x", "type": "bogus"}))
                    .unwrap_err()
                    .starts_with("Unknown memory type 'bogus'")
            );
        }
    }

    #[test]
    fn wrong_shaped_tags_are_an_error_on_both() {
        assert!(http(json!({"content": "x", "tags": ["a", 1]})).is_err());
        assert_eq!(
            mcp(json!({"content": "x", "tags": ["a", 1, "b"]})).unwrap_err(),
            "Invalid 'tags': expected an array of strings"
        );
        assert!(mcp(json!({"content": "x", "tags": "a"})).is_err());
    }

    #[test]
    fn an_unknown_argument_is_refused_on_both() {
        assert!(http(json!({"content": "x", "bogus": 1})).is_err());
        let e = mcp(json!({"content": "x", "bogus": 1})).unwrap_err();
        assert!(e.starts_with("Unknown argument 'bogus'. Supported:"), "{e}");
    }

    #[test]
    fn disagreement_http_only_fields_and_mcp_only_fields() {
        let h = http(json!({"content": "x", "entity": "e", "source": "s"})).unwrap();
        assert_eq!(h.metadata, Some(json!({"entity": "e"})));
        assert_eq!(h.source.as_deref(), Some("s"));
        // `room` is MCP-only (HTTP: unknown key); `author` is accepted by both
        // (#1427 phase 2). The MCP tool does not take entity/source yet.
        let m = mcp(json!({"content": "x", "room": "r", "author": "a"})).unwrap();
        assert_eq!(m.metadata, None);
        assert_eq!(m.room.as_deref(), Some("r"));
        assert_eq!(m.author.as_deref(), Some("a"));
        assert_eq!(
            http(json!({"content": "x", "author": " a "}))
                .unwrap()
                .author
                .as_deref(),
            Some("a"),
            "HTTP trims the author"
        );
        assert!(http(json!({"content": "x", "room": "r"})).is_err());
    }

    #[test]
    fn mcp_content_is_required() {
        assert_eq!(mcp(json!({})).unwrap_err(), "Missing 'content'");
    }

    #[test]
    fn cli_via_server_body_decodes_under_the_http_policy() {
        let body = uteke_core::RememberInput {
            content: "note".into(),
            tags: vec!["a".into()],
            namespace: Some("default".into()),
            memory_type: Some("procedure".into()),
            detect_contradiction: true,
            metadata: Some(json!({"entity": "e"})),
            source: Some("s".into()),
            ..uteke_core::RememberInput::default()
        }
        .to_http_body();
        let t = http(body).unwrap();
        assert_eq!(t.content, "note");
        assert_eq!(t.namespace.as_deref(), Some("default"));
        assert_eq!(t.memory_type.as_deref(), Some("procedure"));
        assert!(t.detect_contradiction);
        assert_eq!(
            t.metadata,
            Some(json!({"type": "procedure", "entity": "e"}))
        );
    }

    #[test]
    fn the_cli_body_never_carries_a_room_the_server_would_reject() {
        let body = uteke_core::RememberInput {
            content: "x".into(),
            room: Some("r".into()),
            ..uteke_core::RememberInput::default()
        }
        .to_http_body();
        assert!(body.get("room").is_none() && body.get("timestamp").is_none());
        assert!(http(body).is_ok());
        // A raw `room` key is still an unknown key for the server.
        assert!(http(json!({"content": "x", "room": "r"})).is_err());
    }

    /// #1427 phase 2: the CLI forwards `--author` and the server accepts it.
    #[test]
    fn cli_author_is_accepted_by_the_server() {
        let input = uteke_core::RememberInput {
            content: "x".into(),
            author: Some("claude-code".into()),
            ..uteke_core::RememberInput::default()
        };
        assert_eq!(
            http(input.to_http_body()).unwrap().author.as_deref(),
            Some("claude-code")
        );
    }
}

/// #1343 (`list` slice): the HTTP and MCP surfaces decode `list` through the
/// one typed request in uteke-core. Where they agree the typed requests are
/// equal; where they disagree the difference is pinned here.
#[cfg(test)]
mod list_request_cross_surface_tests {
    use super::*;
    use serde_json::json;
    use uteke_core::ListRequest as Typed;

    fn http(body: serde_json::Value) -> Result<Typed, String> {
        let wire: ListParams = serde_json::from_value(body).unwrap();
        wire.decode().map_err(|e| e.to_string())
    }

    fn mcp(args: serde_json::Value) -> Result<Typed, String> {
        uteke_mcp::decode_list_args(&args)
    }

    #[test]
    fn same_request_decodes_to_the_same_typed_request() {
        let body = json!({"tag": "ops", "limit": 12, "offset": 4, "namespace": "work"});
        let h = http(body.clone()).unwrap();
        assert_eq!(h, mcp(body).unwrap());
        assert_eq!(h.limit, 12);
        assert_eq!(h.offset, 4);
        assert_eq!(h.tag.as_deref(), Some("ops"));
        assert_eq!(h.namespace.as_deref(), Some("work"));
    }

    #[test]
    fn omitted_namespace_and_tag_mean_unfiltered_on_both() {
        let h = http(json!({"limit": 3})).unwrap();
        assert_eq!(h, mcp(json!({"limit": 3})).unwrap());
        assert_eq!((h.tag, h.namespace), (None, None));
    }

    #[test]
    fn http_default_and_cap_come_from_the_typed_module() {
        assert_eq!(uteke_core::LIST_HTTP_MAX_LIMIT, MAX_LIST_LIMIT);
        assert_eq!(uteke_core::LIST_HTTP_DEFAULT_LIMIT, default_limit());
        assert_eq!(MAX_LIST_LIMIT, 1000);
    }

    // -- Disagreements pinned as they are today (owner decision pending) --

    #[test]
    fn the_default_limit_is_10_on_both() {
        assert_eq!(http(json!({})).unwrap().limit, 10);
        assert_eq!(mcp(json!({})).unwrap().limit, 10);
    }

    #[test]
    fn the_limit_cap_is_1000_on_both() {
        assert_eq!(http(json!({"limit": 5000})).unwrap().limit, 1000);
        assert_eq!(mcp(json!({"limit": 5000})).unwrap().limit, 1000);
        assert_eq!(http(json!({"limit": 0})).unwrap().limit, 0);
        assert_eq!(mcp(json!({"limit": 0})).unwrap().limit, 0);
    }

    #[test]
    fn a_field_of_the_wrong_type_is_an_error_on_both() {
        for bad in [
            json!({"limit": "x"}),
            json!({"limit": -1}),
            json!({"offset": "x"}),
        ] {
            assert!(
                serde_json::from_value::<ListParams>(bad.clone()).is_err(),
                "HTTP: {bad}"
            );
            assert!(mcp(bad.clone()).is_err(), "MCP: {bad}");
        }
        assert!(mcp(json!({"tag": 5})).is_err());
        assert!(mcp(json!({"include_meta": "yes"})).is_err());
    }

    #[test]
    fn at_and_include_meta_are_honoured_on_both() {
        let h = http(json!({"at": "2026-06-01T14:00:00+02:00", "include_meta": true})).unwrap();
        assert_eq!(h.at.unwrap().to_rfc3339(), "2026-06-01T12:00:00+00:00");
        assert!(h.include_meta);
        assert!(!h.wants_envelope());
        let m = mcp(json!({"at": "2026-06-01T12:00:00Z", "include_meta": true})).unwrap();
        assert_eq!(m.at.unwrap().to_rfc3339(), "2026-06-01T12:00:00+00:00");
        assert!(m.include_meta);
        assert_eq!(
            http(json!({"at": "bad"})).unwrap_err(),
            "Invalid 'at' timestamp: bad. Use RFC3339 format (e.g. 2026-06-01T12:00:00Z)"
        );
    }

    #[test]
    fn cli_via_server_body_decodes_under_the_http_policy() {
        let body = uteke_core::ListInput {
            tag: Some("t".into()),
            limit: Some(5000),
            offset: Some(2),
            namespace: Some("default".into()),
            at: Some("2026-06-01T12:00:00Z".into()),
            ..uteke_core::ListInput::default()
        }
        .to_http_body();
        let t = http(body).unwrap();
        assert_eq!(t.limit, 1000);
        assert_eq!(t.offset, 2);
        assert_eq!(t.namespace.as_deref(), Some("default"));
        assert!(t.at.is_some());
    }
}
