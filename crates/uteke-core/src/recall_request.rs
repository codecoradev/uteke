//! Typed `recall` request shared by the HTTP server, the MCP server and the
//! CLI-via-server client (#1343, first slice).
//!
//! Each surface used to parse, default, clamp and validate its own recall
//! arguments. This module owns that logic once: a surface decodes its wire
//! format into a [`RecallInput`] (raw, every field optional) and calls
//! [`RecallRequest::decode`]. All surfaces follow the HTTP rules (#1439); the
//! table lists what each surface sends:
//!
//! | aspect                  | HTTP `/recall`      | MCP `uteke_recall`        | CLI via server        |
//! |-------------------------|---------------------|---------------------------|-----------------------|
//! | limit default           | 5                   | 5                         | 5 (clap), always sent |
//! | limit cap               | 100 (#903)          | 100 (#1439)               | none (server caps)    |
//! | blank query             | rejected            | rejected (#1439)          | accepted (server 400) |
//! | empty `tags: []`        | no filter           | no filter (#1439)         | sent, so no filter    |
//! | namespace omitted       | all namespaces      | all namespaces            | `"default"` only      |
//! | `strict`, config floor  | honoured            | honoured (#1650)          | `--strict` forwarded  |
//! | `min_trust`             | honoured (#1651)    | honoured (#1651)          | `--min-trust` forwarded |
//! | entity/category/enrich  | honoured            | not accepted              | forwarded             |
//! | at/after/before         | honoured            | not accepted              | `--at` forwarded      |
//!
//! `namespace: None` means "search every namespace" (core, #448); the CLI
//! resolves its own namespace to `Some("default")` before encoding.

use crate::memory::types::{RecallStrategy, SearchType};
use crate::provenance::TrustTier;
use chrono::{DateTime, Utc};
use std::fmt;

/// Result count when the caller gives no `limit`.
pub const RECALL_DEFAULT_LIMIT: usize = 10;
/// Cap the HTTP surface puts on `limit` (#903, DoS guard).
pub const RECALL_HTTP_MAX_LIMIT: usize = 100;
/// Character budget of a `pack` recall when the caller gives none.
pub const RECALL_DEFAULT_BUDGET_CHARS: usize = 4000;
/// Similarity floor when neither the request nor `[recall]` sets one.
pub const RECALL_DEFAULT_MIN_SCORE: f32 = 0.0;
/// Floor of `strict` when `[recall] min_score_strict` is unset. It applies to
/// the result's `similarity` (the vector-leg cosine), not to `score` (#1650).
pub const RECALL_STRICT_MIN_SCORE: f32 = 0.5;

/// Raw, undecoded recall arguments as a surface read them.
#[derive(Debug, Clone, Default)]
pub struct RecallInput {
    pub query: String,
    pub limit: Option<usize>,
    pub tags: Option<Vec<String>>,
    pub namespace: Option<String>,
    pub entity: Option<String>,
    pub category: Option<String>,
    pub min_score: Option<f32>,
    pub strict: bool,
    /// Lowest provenance tier to return: `human` | `agent` | `external` |
    /// `untrusted` (#1651). Validated by [`RecallRequest::decode`].
    pub min_trust: Option<String>,
    /// RFC3339 point-in-time.
    pub at: Option<String>,
    /// RFC3339 lower bound on creation time.
    pub after: Option<String>,
    /// RFC3339 upper bound on creation time.
    pub before: Option<String>,
    /// `all` | `memory` | `doc`.
    pub search_type: Option<String>,
    pub enrich: bool,
    pub pack: bool,
    pub budget_chars: Option<usize>,
    pub exclude_ids: Vec<String>,
    /// `vector` | `fts5` | `hybrid` | `graph` | `fusion`.
    pub strategy: Option<String>,
    pub explain: bool,
    /// Opaque continuation token of a previous page (#1868). `None` = first
    /// page, the response is exactly the pre-#1868 one.
    pub cursor: Option<String>,
    /// Top-level AND-combined equality filter on the stored metadata map
    /// (#1868). `None` = no filter. An object; an empty object is no filter.
    pub metadata: Option<serde_json::Value>,
}

impl RecallInput {
    /// The `POST /recall` body, for clients that call the server (CLI via
    /// server). Nothing is validated or rewritten here: the server owns that.
    /// `limit`, `tags` and `namespace` are always present; the other fields
    /// only when set, and `strict`, `enrich` and `pack` only when true. A
    /// `pack` body always carries `budget_chars`. `after`, `before` and
    /// `strategy` are sent when set and `explain` when true. Nothing else is
    /// part of the wire: the per-request salience/recency weights, `related` and
    /// `where` live on [`RecallRequest`] only, so the CLI falls back to the local
    /// store when those flags are used.
    pub fn to_http_body(&self) -> serde_json::Value {
        let mut body = serde_json::json!({
            "query": self.query,
            "limit": self.limit.unwrap_or(RECALL_DEFAULT_LIMIT),
            "tags": self.tags.clone().unwrap_or_default(),
            "namespace": self.namespace,
        });
        if let Some(e) = &self.entity {
            body["entity"] = serde_json::json!(e);
        }
        if let Some(c) = &self.category {
            body["category"] = serde_json::json!(c);
        }
        if let Some(m) = self.min_score {
            body["min_score"] = serde_json::json!(m);
        }
        if self.strict {
            body["strict"] = serde_json::json!(true);
        }
        if let Some(t) = &self.min_trust {
            body["min_trust"] = serde_json::json!(t);
        }
        if let Some(a) = &self.at {
            body["at"] = serde_json::json!(a);
        }
        if let Some(a) = &self.after {
            body["after"] = serde_json::json!(a);
        }
        if let Some(b) = &self.before {
            body["before"] = serde_json::json!(b);
        }
        if let Some(t) = &self.search_type {
            body["search_type"] = serde_json::json!(t);
        }
        if let Some(s) = &self.strategy {
            body["strategy"] = serde_json::json!(s);
        }
        if self.explain {
            body["explain"] = serde_json::json!(true);
        }
        if self.enrich {
            body["enrich"] = serde_json::json!(true);
        }
        if self.pack {
            body["pack"] = serde_json::json!(true);
            body["budget_chars"] =
                serde_json::json!(self.budget_chars.unwrap_or(RECALL_DEFAULT_BUDGET_CHARS));
            if !self.exclude_ids.is_empty() {
                body["exclude_ids"] = serde_json::json!(self.exclude_ids);
            }
        }
        body
    }
}

/// A validation failure. The text is the exact message the surfaces return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecallRequestError(String);

impl RecallRequestError {
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RecallRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RecallRequestError {}

/// A decoded, defaulted and clamped recall request.
#[derive(Debug, Clone, PartialEq)]
pub struct RecallRequest {
    pub query: String,
    /// Already defaulted and clamped by the policy.
    pub limit: usize,
    /// `None` = no tag filter.
    pub tags: Option<Vec<String>>,
    /// `None` = every namespace.
    pub namespace: Option<String>,
    pub entity: Option<String>,
    pub category: Option<String>,
    pub min_score: Option<f32>,
    pub strict: bool,
    /// Opaque continuation token of a previous page (#1868). `None` = first
    /// page, the response is exactly the pre-#1868 one.
    pub cursor: Option<String>,
    /// Top-level AND-combined equality filter on the stored metadata map
    /// (#1868). `None` = no filter. An object; an empty object is no filter.
    pub metadata: Option<serde_json::Value>,
    /// `None` = no provenance filter (#1651).
    pub min_trust: Option<TrustTier>,
    pub at: Option<DateTime<Utc>>,
    pub after: Option<DateTime<Utc>>,
    pub before: Option<DateTime<Utc>>,
    pub enrich: bool,
    pub pack: bool,
    pub budget_chars: Option<usize>,
    pub exclude_ids: Vec<String>,
    pub explain: bool,
    /// Per-request salience boost: `Some(true)` the configured weight
    /// ([`crate::recall_exec::RecallDefaults::salience_weight`]), `Some(false)`
    /// off, `None` the engine's. Not a wire field: set with
    /// [`Self::with_salience_recency`].
    pub salience: Option<bool>,
    /// Per-request recency boost, like [`Self::salience`].
    pub recency: Option<bool>,
    /// Graph-expand the memory recall by this many hops (`--related --depth`).
    /// Memory-only. Not a wire field: set with [`Self::with_related`].
    pub related_depth: Option<usize>,
    /// Keep only JSON memories whose top-level `key` equals `value`
    /// (`--where key=value`). Memory-only. Not a wire field: set with
    /// [`Self::with_where`].
    pub where_eq: Option<(String, String)>,
    // Kept raw: each is validated at the point the surface first needs it,
    // which is later than the fields above and not at all on some paths
    // (an invalid `search_type` is ignored next to `at`).
    search_type: Option<String>,
    strategy: Option<String>,
}

fn parse_ts(
    field: &str,
    value: Option<String>,
    example: &str,
) -> Result<Option<DateTime<Utc>>, RecallRequestError> {
    match value {
        None => Ok(None),
        Some(ts) => DateTime::parse_from_rfc3339(&ts)
            .map(|dt| Some(dt.with_timezone(&Utc)))
            .map_err(|_| {
                RecallRequestError(format!(
                    "Invalid '{field}' timestamp: {ts}. Use RFC3339 format (e.g. {example})"
                ))
            }),
    }
}

impl RecallRequest {
    /// Decode `input`. Errors surface in the order the HTTP handler always
    /// reported them: query, `at`, `after`, `before`.
    pub fn decode(input: RecallInput) -> Result<Self, RecallRequestError> {
        if input.query.trim().is_empty() {
            return Err(RecallRequestError(
                "Query must not be empty or whitespace-only".to_string(),
            ));
        }
        let limit = input.limit.unwrap_or(RECALL_DEFAULT_LIMIT);
        // Clamp to at least 1 (#1868 cora finding): limit 0 produced an
        // empty page whose next_cursor kept the same offset, looping a
        // paging client forever.
        let limit = limit.clamp(1, RECALL_HTTP_MAX_LIMIT);
        // #1868: `metadata` must be a JSON object when present; `cursor`
        // conflicts with the modes that cannot page are validated where the
        // decision tree runs.
        if let Some(m) = &input.metadata {
            if !m.is_object() {
                return Err(RecallRequestError(
                    "Invalid metadata: expected a JSON object of key/value equality filters"
                        .to_string(),
                ));
            }
        }

        let tags = match input.tags {
            Some(t) if t.is_empty() => None,
            other => other,
        };
        let min_trust = match input.min_trust {
            None => None,
            Some(t) => Some(TrustTier::parse(&t).ok_or_else(|| {
                RecallRequestError(format!(
                    "Invalid min_trust: '{t}'. Use 'human', 'agent', 'external', or 'untrusted'."
                ))
            })?),
        };
        let at = parse_ts("at", input.at, "2026-06-01T12:00:00Z")?;
        let after = parse_ts("after", input.after, "2026-01-01T00:00:00Z")?;
        let before = parse_ts("before", input.before, "2026-01-01T00:00:00Z")?;

        Ok(Self {
            query: input.query,
            limit,
            tags,
            namespace: input.namespace,
            entity: input.entity,
            category: input.category,
            min_score: input.min_score,
            strict: input.strict,
            min_trust,
            at,
            after,
            before,
            enrich: input.enrich,
            pack: input.pack,
            budget_chars: input.budget_chars,
            exclude_ids: input.exclude_ids,
            explain: input.explain,
            cursor: input.cursor,
            metadata: input.metadata,
            salience: None,
            recency: None,
            related_depth: None,
            where_eq: None,
            search_type: input.search_type,
            strategy: input.strategy,
        })
    }

    /// Use `search_type` when the caller gave none. A surface whose documented
    /// default is "memories and documents" (MCP) names it here instead of
    /// leaving the choice to the memory-only path of [`crate::Uteke::run_recall`].
    #[must_use]
    pub fn with_default_search_type(mut self, search_type: &str) -> Self {
        if self.search_type.is_none() {
            self.search_type = Some(search_type.to_string());
        }
        self
    }

    /// Boost salience and/or recency for this request only (`--salience`,
    /// `--recency`). The weights are scoped to the recall that runs it
    /// ([`crate::Uteke::run_recall`]); nothing is written to the engine.
    #[must_use]
    pub fn with_salience_recency(mut self, salience: Option<bool>, recency: Option<bool>) -> Self {
        self.salience = salience;
        self.recency = recency;
        self
    }

    /// Expand the memory recall through the relationship graph (`--related`).
    #[must_use]
    pub fn with_related(mut self, depth: usize) -> Self {
        self.related_depth = Some(depth);
        self
    }

    /// Keep only JSON memories whose `key` field equals `value` (`--where`).
    #[must_use]
    pub fn with_where(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.where_eq = Some((key.into(), value.into()));
        self
    }

    /// The raw `search_type` the caller gave, if any.
    pub fn search_type_raw(&self) -> Option<&str> {
        self.search_type.as_deref()
    }

    /// Resolve `search_type`; absent means [`SearchType::All`].
    pub fn search_type(&self) -> Result<SearchType, RecallRequestError> {
        match self.search_type.as_deref() {
            Some("memory") => Ok(SearchType::Memory),
            Some("doc") => Ok(SearchType::Document),
            Some("all") | None => Ok(SearchType::All),
            Some(other) => Err(RecallRequestError(format!(
                "Invalid search_type: '{other}'. Use 'all', 'memory', or 'doc'."
            ))),
        }
    }

    /// Resolve the strategy: the request's, else `config_default`
    /// (`[recall] default_strategy`), else fusion (#1034, #1123).
    pub fn strategy(
        &self,
        config_default: Option<&str>,
    ) -> Result<RecallStrategy, RecallRequestError> {
        match self.strategy.as_deref().or(config_default) {
            Some(name) => RecallStrategy::from_str_opt(name).ok_or_else(|| {
                RecallRequestError(format!(
                    "Invalid strategy: '{name}'. Use 'vector', 'fts5', 'hybrid', 'graph', or 'fusion'."
                ))
            }),
            None => Ok(RecallStrategy::Fusion),
        }
    }

    /// Floor on `score`: `min_score`, else `[recall] min_score`, else the
    /// built-in default. `strict` does not change it: `strict` filters on
    /// `similarity` instead (see [`Self::resolve_min_similarity`], #1650).
    pub fn resolve_min_score(
        &self,
        config_min_score: Option<f64>,
        _config_min_score_strict: Option<f64>,
    ) -> f32 {
        self.min_score
            .unwrap_or_else(|| config_min_score.unwrap_or(RECALL_DEFAULT_MIN_SCORE as f64) as f32)
    }

    /// Floor on `similarity` (the vector-leg cosine) when `strict` is set:
    /// `[recall] min_score_strict`, else the built-in
    /// [`RECALL_STRICT_MIN_SCORE`]. `None` when `strict` is off. Hits without
    /// a similarity are dropped under strict.
    pub fn resolve_min_similarity(&self, config_min_score_strict: Option<f64>) -> Option<f32> {
        self.strict
            .then(|| config_min_score_strict.unwrap_or(RECALL_STRICT_MIN_SCORE as f64) as f32)
    }

    /// The result filters of this request (`strict` and `min_trust`).
    pub fn result_filter(
        &self,
        config_min_score_strict: Option<f64>,
    ) -> crate::recall_filter::ResultFilter {
        crate::recall_filter::ResultFilter {
            min_similarity: self.resolve_min_similarity(config_min_score_strict),
            min_trust: self.min_trust,
        }
    }

    /// Character budget for `pack`.
    pub fn budget_chars_or_default(&self) -> usize {
        self.budget_chars.unwrap_or(RECALL_DEFAULT_BUDGET_CHARS)
    }

    /// Tag filter as the core recall functions take it.
    pub fn tag_filter(&self) -> Option<Vec<&str>> {
        self.tags
            .as_ref()
            .map(|t| t.iter().map(String::as_str).collect())
    }

    /// The effective `metadata` filter (`None` when absent or an empty
    /// object, both of which mean "no filter", #1868).
    pub fn metadata_filter(&self) -> Option<&serde_json::Value> {
        match &self.metadata {
            Some(m) if !m.as_object().is_some_and(|o| o.is_empty()) => Some(m),
            _ => None,
        }
    }

    /// Whether this request pages (carries a `cursor` or a `metadata`
    /// filter, #1868). A present-but-empty `metadata` object also pages:
    /// it opts the request into the paged path with no filter, so a client
    /// can page the unfiltered set - the bare non-paged response stays the
    /// default for calls that send neither field.
    pub fn is_paged(&self) -> bool {
        self.cursor.is_some() || self.metadata.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(query: &str) -> RecallInput {
        RecallInput {
            query: query.to_string(),
            ..RecallInput::default()
        }
    }

    #[test]
    fn default_limit_is_10() {
        assert_eq!(RecallRequest::decode(input("q")).unwrap().limit, 10);
    }

    #[test]
    fn limit_cap_is_100() {
        let mut i = input("q");
        i.limit = Some(100_000);
        assert_eq!(RecallRequest::decode(i).unwrap().limit, 100);
    }

    #[test]
    fn limit_at_and_below_cap_is_untouched() {
        for l in [1, 99, 100] {
            let mut i = input("q");
            i.limit = Some(l);
            assert_eq!(RecallRequest::decode(i).unwrap().limit, l);
        }
    }

    #[test]
    fn zero_limit_clamps_to_one_no_infinite_page_loop_1868() {
        let mut i = input("q");
        i.limit = Some(0);
        assert_eq!(RecallRequest::decode(i).unwrap().limit, 1);
    }

    #[test]
    fn limit_above_the_cap_clamps_to_the_cap() {
        let mut i = input("q");
        i.limit = Some(101);
        assert_eq!(RecallRequest::decode(i).unwrap().limit, 100);
    }

    #[test]
    fn a_blank_query_is_rejected() {
        for q in ["  \t", ""] {
            let err = RecallRequest::decode(input(q)).unwrap_err();
            assert_eq!(err.message(), "Query must not be empty or whitespace-only");
        }
    }

    #[test]
    fn empty_tags_are_no_filter() {
        let mut i = input("q");
        i.tags = Some(vec![]);
        let r = RecallRequest::decode(i).unwrap();
        assert_eq!(r.tag_filter(), None, "`tags: []` is no filter");

        let mut i = input("q");
        i.tags = Some(vec!["a".into(), "b".into()]);
        let r = RecallRequest::decode(i).unwrap();
        assert_eq!(r.tag_filter(), Some(vec!["a", "b"]));
        assert_eq!(
            RecallRequest::decode(input("q")).unwrap().tag_filter(),
            None
        );
    }

    #[test]
    fn namespace_is_passed_through_and_absent_means_all() {
        let r = RecallRequest::decode(input("q")).unwrap();
        assert_eq!(r.namespace, None);
        let mut i = input("q");
        i.namespace = Some("work".into());
        let r = RecallRequest::decode(i).unwrap();
        assert_eq!(r.namespace.as_deref(), Some("work"));
    }

    #[test]
    fn timestamp_errors_keep_their_exact_text_and_order() {
        let mut i = input("q");
        i.at = Some("nope".into());
        i.after = Some("also-bad".into());
        let err = RecallRequest::decode(i).unwrap_err();
        assert_eq!(
            err.message(),
            "Invalid 'at' timestamp: nope. Use RFC3339 format (e.g. 2026-06-01T12:00:00Z)"
        );

        let mut i = input("q");
        i.after = Some("x".into());
        assert_eq!(
            RecallRequest::decode(i).unwrap_err().message(),
            "Invalid 'after' timestamp: x. Use RFC3339 format (e.g. 2026-01-01T00:00:00Z)"
        );
        let mut i = input("q");
        i.before = Some("y".into());
        assert_eq!(
            RecallRequest::decode(i).unwrap_err().message(),
            "Invalid 'before' timestamp: y. Use RFC3339 format (e.g. 2026-01-01T00:00:00Z)"
        );
    }

    #[test]
    fn timestamps_are_normalised_to_utc() {
        let mut i = input("q");
        i.at = Some("2026-06-01T14:00:00+02:00".into());
        let r = RecallRequest::decode(i).unwrap();
        assert_eq!(
            r.at.unwrap().to_rfc3339(),
            "2026-06-01T12:00:00+00:00".to_string()
        );
    }

    #[test]
    fn invalid_search_type_is_lazy() {
        let mut i = input("q");
        i.search_type = Some("bogus".into());
        let r = RecallRequest::decode(i).unwrap();
        assert_eq!(
            r.search_type().unwrap_err().message(),
            "Invalid search_type: 'bogus'. Use 'all', 'memory', or 'doc'."
        );
        assert_eq!(r.search_type_raw(), Some("bogus"));
    }

    #[test]
    fn search_type_mapping() {
        for (raw, want) in [
            (None, SearchType::All),
            (Some("all"), SearchType::All),
            (Some("memory"), SearchType::Memory),
            (Some("doc"), SearchType::Document),
        ] {
            let mut i = input("q");
            i.search_type = raw.map(String::from);
            let r = RecallRequest::decode(i).unwrap();
            assert_eq!(r.search_type().unwrap(), want);
        }
    }

    #[test]
    fn strategy_precedence_request_then_config_then_fusion() {
        let r = RecallRequest::decode(input("q")).unwrap();
        assert_eq!(r.strategy(None).unwrap(), RecallStrategy::Fusion);
        assert_eq!(r.strategy(Some("vector")).unwrap(), RecallStrategy::Vector);

        let mut i = input("q");
        i.strategy = Some("fts5".into());
        let r = RecallRequest::decode(i).unwrap();
        assert_eq!(r.strategy(Some("vector")).unwrap(), RecallStrategy::Fts5);

        let mut i = input("q");
        i.strategy = Some("nope".into());
        let r = RecallRequest::decode(i).unwrap();
        assert_eq!(
            r.strategy(None).unwrap_err().message(),
            "Invalid strategy: 'nope'. Use 'vector', 'fts5', 'hybrid', 'graph', or 'fusion'."
        );
        // A bad config default is reported the same way.
        let r = RecallRequest::decode(input("q")).unwrap();
        assert!(r.strategy(Some("zzz")).is_err());
    }

    #[test]
    fn min_score_resolution() {
        let plain = RecallRequest::decode(input("q")).unwrap();
        assert_eq!(plain.resolve_min_score(None, None), 0.0);
        assert_eq!(plain.resolve_min_score(Some(0.25), Some(0.8)), 0.25);

        let mut i = input("q");
        i.strict = true;
        let strict = RecallRequest::decode(i).unwrap();
        assert_eq!(
            strict.resolve_min_score(None, None),
            0.0,
            "strict no longer sets a score floor"
        );
        assert_eq!(strict.resolve_min_similarity(None), Some(0.5));
        assert_eq!(strict.resolve_min_score(Some(0.25), Some(0.8)), 0.25);
        assert_eq!(strict.resolve_min_similarity(Some(0.8)), Some(0.8));
        assert_eq!(plain.resolve_min_similarity(Some(0.8)), None);

        let mut i = input("q");
        i.strict = true;
        i.min_score = Some(0.3);
        let explicit = RecallRequest::decode(i).unwrap();
        assert_eq!(explicit.resolve_min_score(Some(0.9), Some(0.9)), 0.3);
    }

    #[test]
    fn budget_default() {
        let r = RecallRequest::decode(input("q")).unwrap();
        assert_eq!(r.budget_chars_or_default(), 4000);
        let mut i = input("q");
        i.budget_chars = Some(10);
        let r = RecallRequest::decode(i).unwrap();
        assert_eq!(r.budget_chars_or_default(), 10);
    }

    #[test]
    fn http_body_minimal_matches_the_old_cli_body() {
        let mut i = input("hello");
        i.limit = Some(5);
        i.namespace = Some("default".into());
        assert_eq!(
            i.to_http_body(),
            serde_json::json!({
                "query": "hello",
                "limit": 5,
                "tags": [],
                "namespace": "default",
            })
        );
    }

    #[test]
    fn http_body_full_matches_the_old_cli_body() {
        let i = RecallInput {
            query: "q".into(),
            limit: Some(7),
            tags: Some(vec!["a".into()]),
            namespace: Some("ns".into()),
            entity: Some("e".into()),
            category: Some("c".into()),
            min_score: Some(0.25),
            strict: true,
            at: Some("2026-06-01T12:00:00Z".into()),
            search_type: Some("memory".into()),
            enrich: true,
            pack: true,
            budget_chars: Some(900),
            exclude_ids: vec!["x".into(), "y".into()],
            ..RecallInput::default()
        };
        assert_eq!(
            i.to_http_body(),
            serde_json::json!({
                "query": "q",
                "limit": 7,
                "tags": ["a"],
                "namespace": "ns",
                "entity": "e",
                "category": "c",
                "min_score": 0.25,
                "strict": true,
                "at": "2026-06-01T12:00:00Z",
                "search_type": "memory",
                "enrich": true,
                "pack": true,
                "budget_chars": 900,
                "exclude_ids": ["x", "y"],
            })
        );
    }

    #[test]
    fn http_body_carries_strategy_explain_and_the_time_range_only_when_set() {
        let mut i = input("q");
        let plain = i.to_http_body();
        for k in ["strategy", "explain", "after", "before"] {
            assert!(plain.get(k).is_none(), "{k}");
        }
        i.strategy = Some("fts5".into());
        i.explain = true;
        i.after = Some("2026-01-01T00:00:00Z".into());
        i.before = Some("2026-02-01T00:00:00Z".into());
        let body = i.to_http_body();
        assert_eq!(body["strategy"], "fts5");
        assert_eq!(body["explain"], true);
        assert_eq!(body["after"], "2026-01-01T00:00:00Z");
        assert_eq!(body["before"], "2026-02-01T00:00:00Z");
    }

    #[test]
    fn http_body_pack_without_excludes_omits_them() {
        let mut i = input("q");
        i.pack = true;
        i.budget_chars = Some(4000);
        let body = i.to_http_body();
        assert_eq!(body["pack"], serde_json::json!(true));
        assert_eq!(body["budget_chars"], serde_json::json!(4000));
        assert!(body.get("exclude_ids").is_none());
        assert!(body.get("strict").is_none());
        assert!(body.get("enrich").is_none());
    }
}
