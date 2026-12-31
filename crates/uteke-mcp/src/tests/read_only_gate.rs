use super::*;

fn store() -> Uteke {
    Uteke::open_with_backend(":memory:", None).expect("open without embedder")
}

fn call(u: &Uteke, access: Access, tool: &str, args: serde_json::Value) -> serde_json::Value {
    let raw = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args}
    })
    .to_string();
    let out = handle_jsonrpc_as(u, &raw, access).expect("request, not notification");
    serde_json::from_str(&out).unwrap()
}

fn listed_tools(u: &Uteke) -> Vec<String> {
    let raw = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let out: serde_json::Value = serde_json::from_str(&handle_jsonrpc(u, raw).unwrap()).unwrap();
    out["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn every_read_only_tool_exists() {
    let u = store();
    let listed = listed_tools(&u);
    for t in READ_ONLY_TOOLS {
        // uteke_room_document is a dispatch alias of uteke_room_summary_document.
        if *t == "uteke_room_document" {
            continue;
        }
        assert!(listed.iter().any(|l| l == t), "{t} is not a listed tool");
    }
}

#[test]
fn read_only_refuses_a_write_tool_and_writes_nothing() {
    let u = store();
    let resp = call(
        &u,
        Access::ReadOnly,
        "uteke_remember",
        serde_json::json!({"content": "x"}),
    );
    assert!(resp.get("error").is_none(), "{resp}");
    assert_eq!(resp["result"]["isError"], true);
    assert_eq!(
        resp["result"]["content"][0]["text"],
        "Read-only token cannot use uteke_remember"
    );
    assert_eq!(u.count(None).unwrap(), 0);
}

#[test]
fn read_only_tool_set_is_the_reviewed_one() {
    // Adding a name to READ_ONLY_TOOLS opens a tool to read-only tokens:
    // it must be a deliberate edit of this test too.
    let expected: std::collections::BTreeSet<&str> = [
        "uteke_recall",
        "uteke_search",
        "uteke_list",
        "uteke_get",
        "uteke_provenance",
        "uteke_timeline",
        "uteke_contradictions",
        "uteke_stats",
        "uteke_doc_get",
        "uteke_doc_list",
        "uteke_doc_search",
        "uteke_doc_similar",
        "uteke_skill_search",
        "uteke_skill_list",
        "uteke_skill_show",
        "uteke_skill_similar",
        "uteke_doc_list_rooms",
        "uteke_graph",
        "uteke_room_list",
        "uteke_room_recall",
        "uteke_room_memories",
        "uteke_room_stats",
        "uteke_room_search",
        "uteke_room_summary",
        "uteke_room_summary_document",
        "uteke_room_document",
        "uteke_room_list_documents",
        "uteke_tags_list",
    ]
    .into_iter()
    .collect();
    let actual: std::collections::BTreeSet<&str> = READ_ONLY_TOOLS.iter().copied().collect();
    assert_eq!(actual, expected);
    assert_eq!(READ_ONLY_TOOLS.len(), expected.len(), "duplicate entry");
}

#[test]
fn read_only_room_document_alias_does_not_write() {
    let u = store();
    let resp = call(
        &u,
        Access::ReadOnly,
        "uteke_room_document",
        serde_json::json!({"room_id": "nope"}),
    );
    assert!(
        !resp.to_string().contains("Read-only token cannot use"),
        "{resp}"
    );
    assert_eq!(u.count(None).unwrap(), 0);
}

#[test]
fn read_only_notification_on_write_tool_runs_nothing() {
    let u = store();
    let raw = serde_json::json!({
        "jsonrpc": "2.0", "method": "tools/call",
        "params": {"name": "uteke_remember", "arguments": {"content": "x"}}
    })
    .to_string();
    assert!(handle_jsonrpc_as(&u, &raw, Access::ReadOnly).is_none());
    assert_eq!(u.count(None).unwrap(), 0);
}

#[test]
fn read_only_allows_a_read_tool() {
    let u = store();
    let resp = call(&u, Access::ReadOnly, "uteke_stats", serde_json::json!({}));
    assert!(resp.get("error").is_none(), "{resp}");
}

#[test]
fn full_access_is_unchanged() {
    let u = store();
    let resp = call(
        &u,
        Access::Full,
        "uteke_remember",
        serde_json::json!({"content": "x"}),
    );
    assert!(resp.get("error").is_none(), "{resp}");
    assert_eq!(u.count(None).unwrap(), 1);
}
