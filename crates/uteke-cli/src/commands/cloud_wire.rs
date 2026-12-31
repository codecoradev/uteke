//! The two wire shapes of cloud mode, read as one.
//!
//! `UTEKE_BASE_URL` may name Uteke Cloud or a self-hosted `uteke-serve`. Both
//! serve the same operations, but the answers differ: Cloud wraps lists in an
//! object (`{"results": [...]}`), sends a memory hit as one flat object
//! (`{"id", "content", "score", ...}`) and serves some reads as `GET` only.
//! `uteke-serve` answers bare arrays, `{"memory": {...}, "score"}` and `POST`.
//! The functions here turn a Cloud answer into the `uteke-serve` shape the
//! typed code parses, and leave a `uteke-serve` answer as it is.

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

/// Whether the remote is Uteke Cloud. Asked only when the answer would be
/// wrong or ambiguous without knowing. `POST /stats` is a read on
/// `uteke-serve`; Cloud has `GET /stats` only.
pub(super) fn is_cloud(client: &Client, base_url: &str) -> Result<bool, String> {
    let resp = client
        .post(format!("{base_url}/stats"))
        .json(&json!({}))
        .send()
        .map_err(|e| format!("Cloud error: {e}"))?;
    Ok(resp.status() == StatusCode::METHOD_NOT_ALLOWED)
}

/// Refuse `flags` when the remote is Uteke Cloud, which would drop them
/// silently and whose answer does not show it (#1332). For a filter the hits
/// themselves can be checked against, see [`Filters`].
pub(super) fn refuse_on_cloud(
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

/// Whether a unified recall was answered by Uteke Cloud, which searches
/// memories only. `None` when the answer does not tell: an empty pack looks
/// the same on both.
pub(super) fn recall_is_memories_only(data: &Value) -> Option<bool> {
    match data.get("selected") {
        None => Some(data.is_object()),
        Some(selected) => Some(selected.get(0)?.get("result_type").is_none()),
    }
}

/// Send `first`; when the remote does not serve that method (405), send
/// `other`, the form the other server uses for the same operation.
pub(super) fn send_or(first: RequestBuilder, other: RequestBuilder) -> Result<Response, String> {
    let send = |r: RequestBuilder| r.send().map_err(|e| format!("Cloud error: {e}"));
    let resp = send(first)?;
    if resp.status() == StatusCode::METHOD_NOT_ALLOWED {
        return send(other);
    }
    Ok(resp)
}

/// The list inside a `{key: [...]}` envelope; any other answer unchanged.
pub(super) fn unwrap_list(mut data: Value, key: &str) -> Value {
    match data.get_mut(key) {
        Some(list) if list.is_array() => list.take(),
        _ => data,
    }
}

/// A flat memory hit (Cloud), as opposed to `{"memory": {...}}` or a unified
/// result, which always says its `result_type`.
fn is_flat_hit(hit: &Value) -> bool {
    hit.get("id").is_some() && hit.get("memory").is_none() && hit.get("result_type").is_none()
}

fn hit_to_unified(mut hit: Value) -> Value {
    if is_flat_hit(&hit) {
        hit["result_type"] = json!("memory");
        hit["memory_id"] = hit["id"].clone();
    }
    hit
}

fn hit_to_search_result(hit: Value) -> Value {
    if !is_flat_hit(&hit) {
        return hit;
    }
    json!({
        // Cloud's keyword search ranks its hits but gives them no score.
        "score": hit["score"].as_f64().unwrap_or(0.0),
        "similarity": hit["similarity"],
        "rooms": hit.get("rooms").cloned().unwrap_or_else(|| json!([])),
        "memory": hit,
    })
}

fn map_list(data: Value, f: fn(Value) -> Value) -> Value {
    match data {
        Value::Array(items) => Value::Array(items.into_iter().map(f).collect()),
        other => other,
    }
}

/// `/search` and `/room/recall` hits as `SearchResult`s.
pub(super) fn search_results(data: Value) -> Value {
    map_list(unwrap_list(data, "results"), hit_to_search_result)
}

/// A `/recall` answer in the shape `req` is parsed as.
pub(super) fn recall_answer(mut data: Value, req: &uteke_core::RecallInput) -> Value {
    if req.pack {
        if let Some(selected) = data.get_mut("selected") {
            *selected = map_list(selected.take(), hit_to_unified);
        }
        data
    } else if req.search_type.is_some() {
        map_list(unwrap_list(data, "results"), hit_to_unified)
    } else if data.get("threshold").is_some() {
        // `uteke-serve`: nothing reached the floor; the object carries it.
        data
    } else {
        search_results(data)
    }
}

/// `/room/list` rows: Cloud names the id `room_id` and may leave out
/// `updated_at`, which the listing does not print.
pub(super) fn rooms(data: Value) -> Value {
    map_list(unwrap_list(data, "rooms"), |mut room| {
        fill(&mut room, "id", |r| r["room_id"].clone());
        fill(&mut room, "updated_at", |_| json!(""));
        room
    })
}

/// `/room/search` hits: Cloud calls the count `memories`.
pub(super) fn room_hits(data: Value) -> Value {
    map_list(unwrap_list(data, "rooms"), |mut hit| {
        fill(&mut hit, "memory_count", |h| h["memories"].clone());
        fill(&mut hit, "room_name", |h| h["room_id"].clone());
        fill(&mut hit, "updated_at", |_| json!(""));
        for m in hit["matches"].as_array_mut().into_iter().flatten() {
            fill(m, "memory_id", |m| m["id"].clone());
            fill(m, "snippet", |m| m["content"].clone());
        }
        hit
    })
}

/// A `/doc/get` answer: Cloud does not say the content type; its documents
/// are Markdown.
pub(super) fn document(mut doc: Value) -> Value {
    fill(&mut doc, "content_type", |_| json!("markdown"));
    doc
}

fn fill(object: &mut Value, key: &str, value: impl Fn(&Value) -> Value) {
    if object.is_object() && object[key].is_null() {
        object[key] = value(object);
    }
}

/// Filters the caller asked for, checked against what came back. Cloud
/// accepts fields it does not implement and ignores them, so without this
/// `--tags x` would print hits that do not carry `x` as if they matched.
#[derive(Default)]
pub(super) struct Filters<'a> {
    pub(super) tags: &'a [String],
    pub(super) author: Option<&'a str>,
    pub(super) entity: Option<&'a str>,
    pub(super) category: Option<&'a str>,
    pub(super) documents_only: bool,
}

impl Filters<'_> {
    /// `hits` is a normalized list: search results, unified results or
    /// memories. An error names the first filter the remote ignored.
    pub(super) fn check(&self, hits: &Value) -> Result<(), String> {
        let ignored = hits.as_array().into_iter().flatten().find_map(|hit| {
            let memory = hit.get("memory").unwrap_or(hit);
            let is_document = hit["result_type"] == "document";
            let metadata = |key: &str, want: Option<&str>| {
                want.is_some_and(|w| memory["metadata"][key].as_str() != Some(w))
            };
            let tagged = memory["tags"].as_array().is_some_and(|have| {
                have.iter()
                    .any(|t| self.tags.iter().any(|w| t.as_str() == Some(w)))
            });
            if !self.tags.is_empty() && !tagged {
                Some("--tags")
            } else if self
                .author
                .is_some_and(|a| memory["author"].as_str() != Some(a))
            {
                Some("--author")
            } else if metadata("entity", self.entity) {
                Some("--entity")
            } else if metadata("category", self.category) {
                Some("--category")
            } else if self.documents_only && !is_document {
                Some("--type doc")
            } else {
                None
            }
        });
        match ignored {
            Some(flag) => Err(format!(
                "the remote ignored {flag}: it returned hits that do not match. \
                 Run the command without {flag}, or unset {} for the local store",
                super::BASE_URL_ENV
            )),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uteke_core::recall_exec::RecallOutput;

    /// A hit as Uteke Cloud 0.29.2 answers it.
    fn cloud_hit() -> Value {
        json!({
            "access_count": 0, "author": null, "author_type": "agent",
            "content": "The deploy runs from a tag.", "content_type": "text",
            "created_at": "2026-12-31T17:41:14.225025Z",
            "created_by_key_id": "01a2cd30-504f-70ea-b335-fae2e9291a7c",
            "deprecated": false, "deprecated_at": null,
            "id": "01a2cd31-0f72-7157-9146-6fb010790256", "importance": 0.5,
            "last_accessed": null, "memory_type": "fact", "metadata": {},
            "namespace": "default", "pinned": false, "recall_count": 0,
            "rooms": [{"room_id": "project:x", "room_name": "X"}],
            "score": 0.5, "similarity": 0.75, "slug": null, "source": null,
            "source_hash": "50ad", "source_type": "user", "tags": ["ops"],
            "trust_tier": "agent", "updated_at": "2026-12-31T17:41:14.225025Z",
            "valid_from": null, "valid_until": null
        })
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
    fn the_answer_tells_whether_documents_were_searched() {
        let served = json!({"result_type": "memory", "memory_id": "m"});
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

    fn request(search_type: Option<&str>, pack: bool) -> uteke_core::RecallInput {
        uteke_core::RecallInput {
            query: "deploy".into(),
            search_type: search_type.map(str::to_string),
            pack,
            ..uteke_core::RecallInput::default()
        }
    }

    fn parse(data: Value, req: &uteke_core::RecallInput) -> RecallOutput {
        crate::commands::server::shared_recall_output(recall_answer(data, req), req)
            .expect("the normalized answer parses")
    }

    #[test]
    fn a_cloud_pack_keeps_the_memory_id_the_hooks_read() {
        let req = request(Some("all"), true);
        let data = json!({"budget_chars": 1500, "budget_used": 27,
            "selected": [cloud_hit()],
            "skipped": [{"content": "x", "memory_id": "m", "reason": "excluded"}]});
        let RecallOutput::Packed(pack) = parse(data, &req) else {
            panic!("a pack request gives a pack");
        };
        assert_eq!(
            pack.selected[0].memory_id.as_deref(),
            Some("01a2cd31-0f72-7157-9146-6fb010790256")
        );
        assert_eq!(pack.selected[0].similarity, Some(0.75));
        assert_eq!(pack.skipped[0].memory_id.as_deref(), Some("m"));
    }

    #[test]
    fn a_cloud_envelope_reads_as_unified_and_as_memory_results() {
        let data = json!({"results": [cloud_hit()], "next_cursor": "abc"});
        let RecallOutput::Unified(hits) = parse(data.clone(), &request(Some("all"), false)) else {
            panic!("a typed search gives unified results");
        };
        assert_eq!(hits[0].rooms[0].room_id, "project:x");

        let RecallOutput::Memories { results, .. } = parse(data, &request(None, false)) else {
            panic!("a memory-only recall gives memories");
        };
        assert_eq!(results[0].memory.tags, ["ops"]);
        assert_eq!(results[0].score, 0.5);
        assert_eq!(results[0].rooms[0].room_id, "project:x");
    }

    #[test]
    fn a_self_hosted_answer_is_left_alone() {
        let wrapped = json!([{"memory": cloud_hit(), "score": 0.5, "similarity": null}]);
        assert_eq!(search_results(wrapped.clone()), wrapped);
        let unified = json!([{"result_type": "document", "score": 0.5, "content": "c"}]);
        assert_eq!(
            recall_answer(unified.clone(), &request(Some("all"), false)),
            unified
        );
        let floor = json!({"results": [], "threshold": 0.3});
        let RecallOutput::Memories { min_score, .. } = parse(floor, &request(None, false)) else {
            panic!("a memory-only recall gives memories");
        };
        assert!((min_score - 0.3).abs() < 1e-6);
    }

    #[test]
    fn cloud_rooms_read_as_rooms() {
        let list = rooms(json!({"rooms": [{"created_at": "2026-12-31T17:41:14Z",
            "namespace": "default", "room_id": "project:x", "title": "T"}]}));
        let list: Vec<uteke_core::Room> = serde_json::from_value(list).unwrap();
        assert_eq!(list[0].id, "project:x");

        let hits = room_hits(json!({"rooms": [{"description": null,
            "matches": [{"content": "c", "id": "m1", "score": 0.01}],
            "memories": 3, "room_id": "project:x", "room_name": null, "score": 0.1,
            "updated_at": null}]}));
        let hits: Vec<uteke_core::RoomSearchHit> = serde_json::from_value(hits).unwrap();
        assert_eq!(
            (hits[0].memory_count, hits[0].room_name.as_str()),
            (3, "project:x")
        );
        assert_eq!(hits[0].matches[0].memory_id, "m1");
    }

    #[test]
    fn a_filter_the_remote_ignored_is_an_error() {
        let hits = search_results(json!({"results": [cloud_hit()]}));
        let tags = |t: &str| vec![t.to_string()];
        let (ops, zoo) = (tags("ops"), tags("zoo"));
        let ok = Filters {
            tags: &ops,
            ..Filters::default()
        };
        assert_eq!(ok.check(&hits), Ok(()));
        for (filters, flag) in [
            (
                Filters {
                    tags: &zoo,
                    ..Filters::default()
                },
                "--tags",
            ),
            (
                Filters {
                    author: Some("cto"),
                    ..Filters::default()
                },
                "--author",
            ),
            (
                Filters {
                    entity: Some("e"),
                    ..Filters::default()
                },
                "--entity",
            ),
            (
                Filters {
                    category: Some("c"),
                    ..Filters::default()
                },
                "--category",
            ),
            (
                Filters {
                    documents_only: true,
                    ..Filters::default()
                },
                "--type doc",
            ),
        ] {
            let err = filters.check(&hits).unwrap_err();
            assert!(err.contains(flag), "{err}");
        }
        assert_eq!(
            Filters {
                tags: &zoo,
                ..Filters::default()
            }
            .check(&json!([])),
            Ok(())
        );
    }
}
