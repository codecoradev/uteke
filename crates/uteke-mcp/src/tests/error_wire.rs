use super::*;
use serde_json::json;
use uteke_core::{Error, ErrorClass};

/// #1752: every error variant has one MCP shape, a tool error text; the
/// match fails to compile when an `ErrorClass` is added.
#[test]
fn every_error_variant_has_one_mcp_text() {
    for e in Error::samples() {
        let shown = e.to_string();
        let want = match e.class() {
            ErrorClass::SecretDetected => format!("secret_detected: {shown}"),
            ErrorClass::RejectedValue => format!("rejected_value: {shown}"),
            ErrorClass::InvalidRoomId => format!("invalid_room_id: {shown}"),
            ErrorClass::BadRequest | ErrorClass::NotFound | ErrorClass::Busy => shown.clone(),
            ErrorClass::Embedding | ErrorClass::Internal => format!("Failed: {shown}"),
        };
        assert_eq!(core_failure(e), want, "{shown}");
    }
}

fn rpc(u: &Uteke, tool: &str, args: Value) -> Value {
    let raw = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args}})
    .to_string();
    serde_json::from_str(&handle_jsonrpc(u, &raw).expect("a response")).unwrap()
}

/// Bad arguments and a missing target are tool errors; only a malformed
/// request is a protocol error.
#[test]
fn tool_failures_are_tool_errors_and_protocol_problems_are_rpc_errors() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    for (tool, args) in [
        ("uteke_get", json!({})),
        ("uteke_get", json!({"id": "no-such-memory"})),
        ("uteke_remember", json!({"content": ""})),
        ("uteke_room_delete", json!({"room_id": "ghost"})),
    ] {
        let resp = rpc(&u, tool, args.clone());
        assert!(resp.get("error").is_none(), "{tool} {args}: {resp}");
        assert_eq!(resp["result"]["isError"], true, "{tool} {args}: {resp}");
        assert!(
            resp["result"]["content"][0]["text"]
                .as_str()
                .is_some_and(|t| !t.is_empty()),
            "{resp}"
        );
    }
    let resp = rpc(&u, "uteke_no_such_tool", json!({}));
    assert_eq!(resp["error"]["code"], -32603, "{resp}");
    let raw = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call"}).to_string();
    let resp: Value = serde_json::from_str(&handle_jsonrpc(&u, &raw).unwrap()).unwrap();
    assert!(resp.get("error").is_some(), "{resp}");
    let raw = json!({"jsonrpc": "2.0", "id": 1, "method": "no/such"}).to_string();
    let resp: Value = serde_json::from_str(&handle_jsonrpc(&u, &raw).unwrap()).unwrap();
    assert!(resp.get("error").is_some(), "{resp}");
}

#[test]
fn wrong_typed_cursor_and_metadata_are_errors_not_silent_nones_1868() {
    // Parity with the HTTP surface (#1868): a wrong-typed cursor or
    // metadata must be an error, never a silent drop into unfiltered,
    // non-paged results (which can loop a paging client forever).
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    for args in [
        json!({"query": "q", "cursor": 12}),
        json!({"query": "q", "cursor": true}),
        json!({"query": "q", "metadata": "x"}),
        json!({"query": "q", "metadata": [1, 2]}),
    ] {
        let resp = rpc(&u, "uteke_recall", args.clone());
        assert_eq!(
            resp["result"]["isError"], true,
            "wrong type must be a tool error: {args}"
        );
    }
}
