//! Cursor continuation and the metadata equality filter on recall (#1868,
//! OSS port of the cloud PR #933).
//!
//! A recall page is identified by a *seed*: a sha256 over the query, the
//! caller's `limit` and the `metadata` filter, so a cursor only ever pages
//! through one logical query. The cursor itself is opaque to the client: the
//! base64url of a JSON object `{"o": <offset>, "s": "<seed>"}` (the cloud
//! shape, kontrak 0.41.0 §3.2), so OSS and cloud cursors are conceptually
//! interchangeable.
//!
//! Ordering is deterministic on three keys — `score` DESC, `created_at` ASC,
//! `id` ASC — applied where the OSS recall sorts, only on the paged path (a
//! request without `cursor`/`metadata` keeps today's order and response
//! byte-for-byte).
//!
//! `metadata_matches` is a top-level AND-combined equality filter on the
//! stored metadata map: strings compare as strings, numbers via f64, and a
//! string filter value matches a numeric stored value when they print the
//! same. It is applied after the fusion, before the page is cut.

use crate::error::Error;
use crate::memory::types::{SearchResult, UnifiedSearchResult};
use sha2::{Digest, Sha256};

/// Byte prefix of the seed format. Bumping it invalidates every issued
/// cursor (the seed is part of the token, so old tokens stop matching).
const SEED_VERSION: u8 = 1;
/// A cursor whose offset lands this far past the result set is rejected as
/// malformed rather than paged (guards a hand-crafted huge offset).
const CURSOR_MAX_OFFSET: usize = 1_000_000;

/// The deterministic ordering seed of one logical paged query: sha256 over
/// the version, the query, the page size and the metadata filter. Two
/// requests with the same seed page through the same result set.
pub fn cursor_seed(query: &str, limit: usize, metadata: Option<&serde_json::Value>) -> String {
    let mut hasher = Sha256::new();
    hasher.update([SEED_VERSION]);
    hasher.update(limit.to_string().as_bytes());
    hasher.update(b"\x1f");
    hasher.update(query.as_bytes());
    hasher.update(b"\x1f");
    match metadata {
        Some(m) => hasher.update(m.to_string().as_bytes()),
        None => hasher.update(b"\x00"),
    }
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// One decoded cursor: the absolute offset of the next row in the seeded
/// ordering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedCursor {
    pub offset: usize,
}

/// Encode a cursor for `offset` under `seed` as base64url JSON `{"o","s"}`.
pub fn encode_cursor(offset: usize, seed: &str) -> String {
    use base64::Engine;
    let json = serde_json::json!({ "o": offset, "s": seed });
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json.to_string().as_bytes())
}

fn bad(msg: &str) -> Error {
    Error::Validation(msg.to_string())
}

/// Decode and validate a cursor token against the seed of the request that
/// presented it. Any failure is a [`Error::Validation`] (HTTP 400 on every
/// surface), never a 500.
pub fn decode_cursor(token: &str, seed: &str) -> Result<DecodedCursor, Error> {
    use base64::Engine;
    let trimmed = token.trim_end_matches('=');
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(trimmed)
        .map_err(|_| bad("Invalid cursor: malformed continuation token"))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| bad("Invalid cursor: malformed continuation token"))?;
    let offset = value["o"].as_u64().ok_or_else(|| {
        bad("Invalid cursor: malformed continuation token (missing or non-integer 'o')")
    })? as usize;
    let token_seed = value["s"]
        .as_str()
        .ok_or_else(|| bad("Invalid cursor: malformed continuation token (missing 's')"))?;
    if token_seed != seed {
        return Err(bad(
            "Invalid cursor: it was issued for a different query, limit or metadata filter",
        ));
    }
    if offset > CURSOR_MAX_OFFSET {
        return Err(bad("Invalid cursor: offset is out of range"));
    }
    Ok(DecodedCursor { offset })
}

/// Top-level AND-combined equality filter on a stored metadata map. An empty
/// filter object matches everything; a non-object filter matches nothing
/// (decode rejects non-object filters before this is reached).
pub fn metadata_matches(stored: &serde_json::Value, filter: &serde_json::Value) -> bool {
    let Some(f) = filter.as_object() else {
        return false;
    };
    if f.is_empty() {
        return true;
    }
    let Some(s) = stored.as_object() else {
        return false;
    };
    f.iter().all(|(k, want)| match s.get(k) {
        None => false,
        Some(got) => value_equals(got, want),
    })
}

/// Scalar equality: strings as strings, numbers via f64 (a numeric string
/// matches its number, both as a stored value and as a filter value: "2.5"
/// matches 2.5), booleans and null structurally.
fn value_equals(got: &serde_json::Value, want: &serde_json::Value) -> bool {
    let g = got
        .as_f64()
        .or_else(|| got.as_str().and_then(|s| s.parse::<f64>().ok()));
    let w = want
        .as_f64()
        .or_else(|| want.as_str().and_then(|s| s.parse::<f64>().ok()));
    if let (Some(g), Some(w)) = (g, w) {
        return g == w;
    }
    got == want
}

/// Deterministic three-key order for memory results: `score` DESC, then
/// `created_at` ASC, then `id` ASC (#1868).
pub fn sort_memories(results: &mut [SearchResult]) {
    results.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.memory.created_at.cmp(&b.memory.created_at))
            .then_with(|| a.memory.id.cmp(&b.memory.id))
    });
}

/// Deterministic three-key order for unified results: `score` DESC, then
/// `created_at` ASC, then the row key (`memory_id`, else `doc_slug`) ASC.
pub fn sort_unified(results: &mut [UnifiedSearchResult]) {
    results.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| unified_key(a).cmp(&unified_key(b)))
    });
}

fn unified_key(r: &UnifiedSearchResult) -> String {
    r.memory_id
        .clone()
        .or_else(|| r.doc_slug.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cursor_round_trips() {
        let seed = cursor_seed("q", 10, None);
        let token = encode_cursor(20, &seed);
        assert_eq!(decode_cursor(&token, &seed).unwrap().offset, 20);
        // Padding added by a client is tolerated.
        assert_eq!(
            decode_cursor(&format!("{token}=="), &seed).unwrap().offset,
            20
        );
    }

    #[test]
    fn the_seed_covers_query_limit_and_metadata() {
        let base = cursor_seed("q", 10, None);
        assert_ne!(cursor_seed("q2", 10, None), base);
        assert_ne!(cursor_seed("q", 20, None), base);
        assert_ne!(
            cursor_seed("q", 10, Some(&json!({"project": "uteke"}))),
            base
        );
        assert_eq!(
            cursor_seed("q", 10, Some(&json!({"project": "uteke"}))),
            cursor_seed("q", 10, Some(&json!({"project": "uteke"})))
        );
    }

    #[test]
    fn a_foreign_cursor_is_rejected_with_its_message() {
        let other = cursor_seed("other", 10, None);
        let token = encode_cursor(0, &other);
        let seed = cursor_seed("q", 10, None);
        assert_eq!(
            decode_cursor(&token, &seed).unwrap_err().to_string(),
            "Validation error: Invalid cursor: it was issued for a different query, limit or metadata filter"
        );
    }

    #[test]
    fn malformed_cursors_are_rejected_not_panicked() {
        let seed = cursor_seed("q", 10, None);
        for bad_token in [
            "",
            "not-a-cursor",
            "!!!!",
            &encode_cursor(usize::MAX / 2, seed.as_str()),
        ] {
            if bad_token.is_empty() {
                continue;
            }
            assert!(decode_cursor(bad_token, &seed).is_err());
        }
        // An empty token means "first page" and is handled by the caller,
        // not here.
    }

    #[test]
    fn metadata_filter_ands_top_level_keys() {
        let stored = json!({"project": "uteke", "env": "prod", "n": 2});
        assert!(metadata_matches(&stored, &json!({})));
        assert!(metadata_matches(&stored, &json!({"project": "uteke"})));
        assert!(metadata_matches(
            &stored,
            &json!({"project": "uteke", "env": "prod"})
        ));
        assert!(!metadata_matches(
            &stored,
            &json!({"project": "uteke", "env": "dev"})
        ));
        assert!(!metadata_matches(&stored, &json!({"missing": "x"})));
    }

    #[test]
    fn metadata_values_compare_numbers_via_f64() {
        assert!(metadata_matches(&json!({"n": 2}), &json!({"n": 2})));
        assert!(metadata_matches(&json!({"n": 2}), &json!({"n": 2.0})));
        assert!(metadata_matches(&json!({"n": 2.5}), &json!({"n": "2.5"})));
        assert!(!metadata_matches(&json!({"n": 2}), &json!({"n": 3})));
        assert!(metadata_matches(&json!({"b": true}), &json!({"b": true})));
        assert!(!metadata_matches(
            &json!({"b": true}),
            &json!({"b": "true"})
        ));
        assert!(metadata_matches(&json!({"x": null}), &json!({"x": null})));
    }

    #[test]
    fn a_non_object_stored_map_matches_nothing() {
        assert!(!metadata_matches(&json!("scalar"), &json!({"a": "b"})));
        assert!(!metadata_matches(&json!(null), &json!({"a": "b"})));
    }

    #[test]
    fn sorts_are_deterministic_on_the_three_keys() {
        let t = chrono::Utc::now();
        let mem = |id: &str, score: f32, created: chrono::DateTime<chrono::Utc>| {
            let mut memory = serde_json::from_value::<crate::Memory>(serde_json::json!({
                "id": id,
                "content": "",
                "tags": [],
                "metadata": {},
                "created_at": created.to_rfc3339(),
                "updated_at": created.to_rfc3339(),
            }))
            .expect("memory fixture");
            memory.created_at = created;
            memory.updated_at = created;
            SearchResult::new(memory, score)
        };
        // score DESC first
        let mut results = vec![mem("a", 0.1, t), mem("b", 0.9, t), mem("c", 0.5, t)];
        sort_memories(&mut results);
        assert_eq!(
            results
                .iter()
                .map(|r| r.memory.id.as_str())
                .collect::<Vec<_>>(),
            vec!["b", "c", "a"]
        );
        // then created_at ASC, then id ASC
        let t2 = t + chrono::Duration::seconds(10);
        let mut results = vec![mem("z", 0.5, t2), mem("y", 0.5, t), mem("x", 0.5, t)];
        sort_memories(&mut results);
        assert_eq!(
            results
                .iter()
                .map(|r| r.memory.id.as_str())
                .collect::<Vec<_>>(),
            vec!["x", "y", "z"]
        );
    }
}
