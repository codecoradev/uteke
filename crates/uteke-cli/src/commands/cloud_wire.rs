//! The two dialects a cloud-mode remote can speak (#1791).
//!
//! `uteke-serve` and Uteke Cloud answer the same routes, but not the same way:
//! Cloud wraps its lists (`{"results": [...]}`), names a hit's id `id` and
//! serves some reads with another method. This module owns the API base every
//! path is added to, the switch to the other method, and the translation of a
//! Cloud answer into the shape the `uteke-serve` parsing expects. An answer
//! that already has that shape passes through unchanged.

use super::parse_json_value;
use reqwest::StatusCode;
use reqwest::blocking::{Client, RequestBuilder, Response};
use serde_json::{Value, json};

/// The path both servers mount the API under.
const API_PREFIX: &str = "/api/v2";

/// The remote without the API prefix: `https://host` for `https://host/` and
/// for `https://host/api/v2`. `/health` lives here on both servers.
pub(crate) fn root(base: &str) -> &str {
    let base = base.trim_end_matches('/');
    base.strip_suffix(API_PREFIX)
        .unwrap_or(base)
        .trim_end_matches('/')
}

/// The base every API path is added to, whether or not the configured URL
/// already ends in `/api/v2`.
pub(crate) fn api_base(base: &str) -> String {
    format!("{}{API_PREFIX}", root(base))
}

pub(crate) fn send(request: RequestBuilder) -> Result<Response, String> {
    request.send().map_err(|e| format!("Cloud error: {e}"))
}

/// Send `request`; when the remote has the route under another method only
/// (405), ask `other` instead. Any other failure is final, so a write that may
/// have happened is never sent twice.
pub(crate) fn send_or_other_method(
    request: RequestBuilder,
    other: impl FnOnce() -> Result<Response, String>,
) -> Result<Value, String> {
    let resp = send(request)?;
    if resp.status() == StatusCode::METHOD_NOT_ALLOWED {
        parse_json_value(other()?)
    } else {
        parse_json_value(resp)
    }
}

/// Whether the remote is Uteke Cloud. Asked only when the answer would be
/// wrong or ambiguous without knowing: Cloud ignores fields it does not have.
/// `POST /stats` is a read on `uteke-serve`; Cloud has `GET /stats` only.
pub(crate) fn is_cloud(client: &Client, base_url: &str) -> Result<bool, String> {
    let resp = send(client.post(format!("{base_url}/stats")).json(&json!({})))?;
    Ok(resp.status() == StatusCode::METHOD_NOT_ALLOWED)
}

/// Refuse `flags` when the remote is Uteke Cloud, which would drop them
/// silently and answer something else than what was asked (#1332).
pub(crate) fn refuse_on_cloud(
    client: &Client,
    base_url: &str,
    command: &str,
    flags: &[&str],
) -> Result<(), String> {
    if flags.is_empty() || !is_cloud(client, base_url)? {
        return Ok(());
    }
    Err(format!(
        "{command}: Uteke Cloud does not support {}; leave it out, or unset {} for the local store",
        flags.join(", "),
        super::BASE_URL_ENV,
    ))
}

/// The items of a list answer: `{"<key>": [...]}` or the bare array.
pub(crate) fn list(mut data: Value, key: &str) -> Value {
    match data.get_mut(key) {
        Some(items) => items.take(),
        None => data,
    }
}

fn map_items(mut items: Value, f: fn(Value) -> Value) -> Value {
    if let Some(items) = items.as_array_mut() {
        for item in items {
            *item = f(item.take());
        }
    }
    items
}

/// Ranked memories as `SearchResult`: Cloud puts `score` and `similarity`
/// between the memory's own fields, `uteke-serve` beside a `memory` object.
pub(crate) fn search_results(data: Value) -> Value {
    map_items(list(data, "results"), |mut hit| {
        if hit.get("memory").is_some() {
            return hit;
        }
        json!({
            // Keyword search has no score on Cloud; 1.0 is what a local one says.
            "score": hit.get("score").cloned().unwrap_or(json!(1.0)),
            "similarity": hit["similarity"],
            "rooms": hit.get_mut("rooms").map_or(json!([]), Value::take),
            "memory": hit,
        })
    })
}

/// Ranked memories as `UnifiedSearchResult`.
fn unified_results(items: Value) -> Value {
    map_items(items, |mut hit| {
        if hit.get("result_type").is_none() {
            hit["result_type"] = json!("memory");
            hit["memory_id"] = hit["id"].take();
        }
        hit
    })
}

/// A `POST /recall` answer in the shape `uteke-serve` gives for the same
/// request.
pub(crate) fn recall(mut data: Value, input: &uteke_core::RecallInput) -> Value {
    if input.pack {
        data["selected"] = unified_results(data["selected"].take());
        data
    } else if input.search_type.is_some() {
        unified_results(list(data, "results"))
    } else if data.get("threshold").is_some() || input.explain {
        data
    } else {
        search_results(data)
    }
}

/// Whether a unified recall was answered by Uteke Cloud, which searches
/// memories only. `None` when the answer does not tell: an empty pack looks
/// the same on both.
pub(crate) fn recall_is_memories_only(data: &Value) -> Option<bool> {
    match data.get("selected") {
        None => Some(data.is_object()),
        Some(selected) => Some(selected.get(0)?.get("result_type").is_none()),
    }
}

/// `Room` rows: Cloud calls the id `room_id` and keeps no `updated_at`.
pub(crate) fn rooms(data: Value) -> Value {
    map_items(list(data, "rooms"), |mut room| {
        if room.get("id").is_none() {
            room["id"] = room["room_id"].take();
            room["updated_at"] = json!("");
        }
        room
    })
}

/// `RoomSearchHit` rows.
pub(crate) fn room_hits(data: Value) -> Value {
    map_items(list(data, "rooms"), |mut hit| {
        if hit.get("memory_count").is_none() {
            hit["memory_count"] = hit["memories"].take();
            hit["updated_at"] = json!(hit["updated_at"].as_str().unwrap_or_default());
            hit["matches"] = map_items(
                hit["matches"].take(),
                |m| json!({ "memory_id": m["id"], "snippet": m["content"] }),
            );
        }
        hit
    })
}

/// A `Document`: Cloud stores Markdown only and does not say so.
pub(crate) fn document(mut doc: Value) -> Value {
    if doc.get("slug").is_some() && doc.get("content_type").is_none() {
        doc["content_type"] = json!("markdown");
    }
    doc
}

#[cfg(test)]
mod tests {
    use super::*;
    use uteke_core::{
        Document, Memory, RecallInput, Room, RoomSearchHit, SearchResult, UnifiedSearchResult,
    };

    const ID: &str = "01a2cd38-655a-76a4-90be-645904c19f32";

    /// A hit as Uteke Cloud answers `/recall` (captured, content invented).
    fn cloud_hit() -> Value {
        json!({
            "access_count": 0, "author": "claude", "author_type": "agent",
            "content": "Deploys run on tags", "content_type": "text",
            "created_at": "2026-12-31T17:49:14.963848Z", "deprecated": false,
            "deprecated_at": null, "id": ID, "importance": 0.5, "last_accessed": null,
            "memory_type": "decision", "metadata": {"entity": "gateway"},
            "namespace": "default", "pinned": false, "recall_count": 1,
            "rooms": [{"room_id": "demo:wire", "room_name": "Wire"}],
            "score": 0.044, "similarity": 0.603, "slug": null, "source": null,
            "source_type": "user", "tags": ["ops"], "trust_tier": "agent",
            "updated_at": "2026-12-31T17:49:14.963848Z", "valid_from": null, "valid_until": null
        })
    }

    fn unified_input() -> RecallInput {
        RecallInput {
            search_type: Some("all".to_string()),
            ..RecallInput::default()
        }
    }

    #[test]
    fn every_spelling_of_the_base_joins_to_one_url() {
        for base in [
            "https://uteke.app",
            "https://uteke.app/",
            "https://uteke.app/api/v2",
            "https://uteke.app/api/v2/",
        ] {
            assert_eq!(api_base(base), "https://uteke.app/api/v2", "{base}");
            assert_eq!(root(base), "https://uteke.app", "{base}");
        }
        assert_eq!(api_base("http://h:1/uteke"), "http://h:1/uteke/api/v2");
    }

    #[test]
    fn a_list_is_unwrapped_and_a_bare_array_is_kept() {
        assert_eq!(list(json!({"memories": [1]}), "memories"), json!([1]));
        assert_eq!(list(json!([1]), "memories"), json!([1]));
        let mut row = cloud_hit();
        row.as_object_mut().unwrap().remove("score");
        let parsed: Vec<Memory> =
            serde_json::from_value(list(json!({"memories": [row]}), "memories")).unwrap();
        assert_eq!(parsed[0].id, ID);
    }

    #[test]
    fn a_flat_hit_becomes_a_search_result() {
        let hits = search_results(json!({"results": [cloud_hit()]}));
        let parsed: Vec<SearchResult> = serde_json::from_value(hits.clone()).unwrap();
        assert_eq!(parsed[0].memory.id, ID);
        assert_eq!(parsed[0].similarity, Some(0.603));
        assert_eq!(parsed[0].rooms[0].room_id, "demo:wire");
        // What `uteke-serve` answers (the bare array) is left alone.
        assert_eq!(search_results(hits.clone()), hits);
    }

    #[test]
    fn a_keyword_hit_without_a_score_still_parses() {
        let mut hit = cloud_hit();
        for key in ["score", "similarity", "rooms"] {
            hit.as_object_mut().unwrap().remove(key);
        }
        let hits = search_results(json!({"results": [hit]}));
        let parsed: Vec<SearchResult> = serde_json::from_value(hits).unwrap();
        assert_eq!((parsed[0].score, parsed[0].similarity), (1.0, None));
    }

    #[test]
    fn a_unified_recall_and_a_pack_carry_memory_ids() {
        let results = recall(json!({"results": [cloud_hit()]}), &unified_input());
        let parsed: Vec<UnifiedSearchResult> = serde_json::from_value(results.clone()).unwrap();
        assert_eq!(parsed[0].memory_id.as_deref(), Some(ID));
        assert_eq!(recall(results.clone(), &unified_input()), results);

        let input = RecallInput {
            pack: true,
            ..unified_input()
        };
        let pack = json!({
            "budget_chars": 1500, "budget_used": 43, "selected": [cloud_hit()],
            "skipped": [{"content": "old", "memory_id": "x", "reason": "excluded"}]
        });
        let pack = recall(pack, &input);
        assert_eq!(pack["selected"][0]["memory_id"], ID);
        let parsed: uteke_core::pack_mode::ContextPack =
            serde_json::from_value(pack.clone()).unwrap();
        assert_eq!(parsed.skipped.len(), 1);
        assert_eq!(recall(pack.clone(), &input), pack);
    }

    #[test]
    fn a_memory_recall_keeps_the_threshold_object() {
        let empty = json!({"results": [], "total": 0, "threshold": 0.5});
        let input = RecallInput::default();
        assert_eq!(recall(empty.clone(), &input), empty);
        let hits = recall(json!({"results": [cloud_hit()]}), &input);
        assert_eq!(hits[0]["memory"]["id"], ID);
    }

    #[test]
    fn the_answer_tells_whether_documents_were_searched() {
        let served = json!({"result_type": "memory", "memory_id": ID});
        for (data, expected) in [
            (json!({"results": []}), Some(true)),
            (json!([]), Some(false)),
            (json!({"selected": [cloud_hit()]}), Some(true)),
            (json!({"selected": [served]}), Some(false)),
            (json!({"selected": []}), None),
        ] {
            assert_eq!(recall_is_memories_only(&data), expected, "{data}");
        }
    }

    #[test]
    fn rooms_and_room_hits_parse() {
        let listed = rooms(json!({"rooms": [{
            "created_at": "2026-12-31T17:49:14Z", "namespace": "default",
            "room_id": "demo:wire", "title": "Wire"
        }]}));
        let parsed: Vec<Room> = serde_json::from_value(listed.clone()).unwrap();
        assert_eq!(parsed[0].id, "demo:wire");
        assert_eq!(rooms(listed.clone()), listed);

        let hits = room_hits(json!({"rooms": [{
            "description": null, "memories": 2, "room_id": "demo:wire", "room_name": "Wire",
            "score": 0.016, "updated_at": null,
            "matches": [{"content": "Deploys run on tags", "id": ID, "score": 0.04}]
        }]}));
        let parsed: Vec<RoomSearchHit> = serde_json::from_value(hits.clone()).unwrap();
        assert_eq!(parsed[0].memory_count, 2);
        assert_eq!(parsed[0].matches[0].memory_id, ID);
        assert_eq!(room_hits(hits.clone()), hits);
    }

    #[test]
    fn a_cloud_document_parses() {
        let doc = document(json!({
            "chunks": [], "content": "# Wire", "created_at": "t", "depth": 0,
            "has_children": false, "id": ID, "metadata": {}, "namespace": "default",
            "parent_id": null, "path": "/x/", "slug": "wire-guide", "sort_order": 0,
            "tags": [], "title": "Wire", "updated_at": "t", "version": 1
        }));
        let parsed: Document = serde_json::from_value(doc).unwrap();
        assert_eq!(parsed.content_type, "markdown");
        // An error object is not dressed up as a document.
        assert_eq!(document(json!({"error": "x"})), json!({"error": "x"}));
    }
}
