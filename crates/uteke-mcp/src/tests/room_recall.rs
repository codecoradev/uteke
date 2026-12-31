//! #1335 — `uteke_room_recall` parity with `uteke_recall`.
use super::*;
use uteke_core::SearchResult;
use uteke_core::memory::types::Memory;

fn sr(id: &str, content: &str, score: f32) -> SearchResult {
    SearchResult {
        memory: Memory {
            id: id.to_string(),
            content: content.to_string(),
            embedding: vec![],
            tags: vec![],
            metadata: serde_json::json!({}),
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            namespace: "ns".to_string(),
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
        },
        score,
        similarity: None,
        rooms: Vec::new(),
    }
}

#[test]
fn defaults_are_unchanged() {
    let a = parse_room_recall_args(&serde_json::json!({"room_id": "r", "query": "q"}));
    assert_eq!(
        a,
        RoomRecallArgs {
            limit: 5,
            min_score: 0.0,
            tags: vec![],
            pack: false,
            budget_chars: 4000,
            exclude_ids: vec![],
            full_ids: false,
        }
    );
}

#[test]
fn all_new_parameters_are_parsed() {
    let a = parse_room_recall_args(&serde_json::json!({
        "room_id": "r", "query": "q", "limit": 3, "min_score": 0.25,
        "tags": ["a", "b"], "pack": true, "budget_chars": 900,
        "exclude_ids": ["x", "y"], "full_ids": true
    }));
    assert_eq!(a.limit, 3);
    assert!((a.min_score - 0.25).abs() < 1e-6);
    assert_eq!(a.tags, ["a", "b"]);
    assert!(a.pack && a.full_ids);
    assert_eq!(a.budget_chars, 900);
    assert_eq!(a.exclude_ids, ["x", "y"]);
    // negative min_score is clamped, non-string array items ignored
    let a = parse_room_recall_args(&serde_json::json!({"min_score": -1.0, "tags": ["a", 7]}));
    assert_eq!(a.min_score, 0.0);
    assert_eq!(a.tags, ["a"]);
}

#[test]
fn schema_advertises_every_new_parameter() {
    let tool = tool_room_recall();
    let props = tool["inputSchema"]["properties"].as_object().unwrap();
    for k in [
        "room_id",
        "query",
        "limit",
        "min_score",
        "tags",
        "pack",
        "budget_chars",
        "exclude_ids",
        "full_ids",
    ] {
        assert!(props.contains_key(k), "missing {k}");
    }
    // required fields did not change
    assert_eq!(
        tool["inputSchema"]["required"],
        serde_json::json!(["room_id", "query"])
    );
}

#[test]
fn every_result_carries_its_memory_id_and_the_score_line_is_unchanged() {
    let id = "01a11a97-1814-747a-bff1-98db63fb137f";
    let lines = format_room_recall_lines(&[sr(id, "hello world", 0.8123)], false);
    assert_eq!(lines[0], "[0.81] hello world", "historical first line");
    assert_eq!(lines[1], "       (id: 01a11a97)");
    let full = format_room_recall_lines(&[sr(id, "hello world", 0.5)], true);
    assert_eq!(full[1], format!("       (id: {id})"));
    assert!(format_room_recall_lines(&[], false).is_empty());
}
