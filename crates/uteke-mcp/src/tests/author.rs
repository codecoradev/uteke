//! `author` over MCP (#1427 phase 2): `uteke_remember` records it on the memory
//! with or without a room, and rejects an invalid one before writing.

use super::*;
use serde_json::{Value, json};

fn remember(u: &Uteke, args: Value) -> (bool, String) {
    let raw = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "uteke_remember", "arguments": args}
    })
    .to_string();
    let resp: Value = serde_json::from_str(&handle_jsonrpc(u, &raw).unwrap()).unwrap();
    let result = &resp["result"];
    let is_error = result["isError"].as_bool().unwrap_or(false) || resp.get("error").is_some();
    // A tool error comes back either as an error result or as a JSON-RPC error.
    let text = result["content"][0]["text"]
        .as_str()
        .or_else(|| resp["error"]["message"].as_str())
        .unwrap_or_default();
    (is_error, text.to_string())
}

fn stored_id(text: &str) -> String {
    text.split("ID: ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

#[test]
fn remember_records_the_author_with_or_without_a_room() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    let author_of = |text: &str| u.get_by_id(&stored_id(text)).unwrap().unwrap().author;

    let (err, text) = remember(&u, json!({"content": "no room", "author": " hermes "}));
    assert!(!err, "{text}");
    assert_eq!(author_of(&text).as_deref(), Some("hermes"));

    let (err, text) = remember(
        &u,
        json!({"content": "in a room", "room": "r1", "author": "alice"}),
    );
    assert!(!err, "{text}");
    assert_eq!(author_of(&text).as_deref(), Some("alice"));

    // A room write that names no author leaves the memory unattributed.
    let (err, text) = remember(&u, json!({"content": "unnamed", "room": "r1"}));
    assert!(!err, "{text}");
    assert_eq!(author_of(&text), None);
}

#[test]
fn the_stored_type_is_inferred_explicit_or_fact_on_every_write_path() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    let type_of = |text: &str| {
        u.get_by_id(&stored_id(text))
            .unwrap()
            .unwrap()
            .memory_type
            .as_str()
            .to_string()
    };
    let cases = [
        (json!({"content": "We decided to use SQLite"}), "decision"),
        (json!({"content": "plain words"}), "fact"),
        (
            json!({"content": "We decided to use SQLite", "type": "note"}),
            "note",
        ),
        (
            json!({"content": "We decided to use SQLite", "room": "r"}),
            "decision",
        ),
        (json!({"content": "plain words", "room": "r"}), "fact"),
    ];
    for (args, want) in cases {
        let (err, text) = remember(&u, args.clone());
        assert!(!err, "{args}: {text}");
        assert_eq!(type_of(&text), want, "{args}");
    }
}

#[test]
fn remember_records_source_and_author_type_and_refuses_bad_ones() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    let (err, text) = remember(
        &u,
        json!({"content": "from the web", "source": "https://example.com",
               "source_type": "url", "author_type": "human"}),
    );
    assert!(!err, "{text}");
    let m = u.get_by_id(&stored_id(&text)).unwrap().unwrap();
    assert_eq!(m.source.as_deref(), Some("https://example.com"));
    assert_eq!(
        (m.source_type.as_str(), m.author_type.as_str()),
        ("url", "human")
    );

    let (err, text) = remember(&u, json!({"content": "bad", "author_type": "robot"}));
    assert!(err && text.contains("author_type"), "{text}");
    assert_eq!(u.count(None).unwrap(), 1, "nothing stored for the bad one");
}

#[test]
fn room_link_memory_adds_an_existing_memory_once() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    u.create_room("team", None, "default").unwrap();
    let (_, text) = remember(&u, json!({"content": "link me"}));
    let id = stored_id(&text);
    let call = |args: Value| {
        let raw = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "uteke_room_link_memory", "arguments": args}
        })
        .to_string();
        let resp: Value = serde_json::from_str(&handle_jsonrpc(&u, &raw).unwrap()).unwrap();
        let is_error =
            resp["result"]["isError"].as_bool().unwrap_or(false) || resp.get("error").is_some();
        let text = resp["result"]["content"][0]["text"]
            .as_str()
            .or_else(|| resp["error"]["message"].as_str())
            .unwrap_or_default()
            .to_string();
        (is_error, text)
    };
    let (err, text) = call(json!({"memory_id": &id[..8], "room_id": "team"}));
    assert!(!err && text.contains("added to room 'team'"), "{text}");
    let (err, text) = call(json!({"memory_id": id, "room_id": "team"}));
    assert!(!err && text.contains("already in room"), "{text}");
    assert_eq!(u.recall_room("team", None, 0).unwrap().len(), 1);
    let (err, text) = call(json!({"memory_id": id, "room_id": "nope"}));
    assert!(err && text.contains("Room not found: nope"), "{text}");
    let (err, text) = call(json!({"memory_id": id, "room_id": "team", "bogus": 1}));
    assert!(err && text.contains("Unknown argument 'bogus'"), "{text}");
}

#[test]
fn an_invalid_author_is_refused_before_anything_is_stored() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    for bad in ["", "  ", "line\nbreak", &"y".repeat(129)] {
        let (err, text) = remember(&u, json!({"content": "must not be stored", "author": bad}));
        assert!(err, "{bad:?} was accepted: {text}");
        assert!(text.contains("author"), "{text}");
    }
    assert_eq!(u.count(None).unwrap(), 0, "nothing is stored");
}
