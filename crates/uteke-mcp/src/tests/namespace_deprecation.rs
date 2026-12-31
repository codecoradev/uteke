use super::*;
use uteke_core::namespace_deprecation::NAMESPACE_DEPRECATION_WARNING;

fn text(r: ToolResult) -> String {
    match &r.content[0] {
        McpContent::Text { text, .. } => text.clone(),
    }
}

fn store() -> Uteke {
    Uteke::open_with_backend(":memory:", None).expect("open without embedder")
}

#[test]
fn remember_non_default_namespace_appends_warning() {
    let u = store();
    let t = text(
        exec_remember(
            &u,
            &serde_json::json!({"content": "x", "namespace": "ns-mcp-a"}),
        )
        .unwrap(),
    );
    assert!(t.starts_with("✓ Stored memory with ID: "), "{t}");
    assert!(
        t.ends_with(&format!("\n⚠ {NAMESPACE_DEPRECATION_WARNING}")),
        "{t}"
    );
}

#[test]
fn remember_default_or_omitted_is_unchanged() {
    let u = store();
    for args in [
        serde_json::json!({"content": "a"}),
        serde_json::json!({"content": "b", "namespace": "default"}),
    ] {
        let t = text(exec_remember(&u, &args).unwrap());
        assert!(!t.contains("deprecated"), "{t}");
        assert!(!t.contains('\n'), "{t}");
    }
}

#[test]
fn recall_has_the_same_rules_as_http_for_limit_blank_query_and_empty_tags() {
    // Blank query: rejected (#1439).
    for q in ["", "   \t"] {
        let e = decode_recall_args(&serde_json::json!({"query": q})).unwrap_err();
        assert_eq!(e, "Query must not be empty or whitespace-only");
    }
    // Limit: capped at 100, an invalid value is an error, not a default.
    let r = decode_recall_args(&serde_json::json!({"query": "q", "limit": 5000})).unwrap();
    assert_eq!(r.limit, 100);
    for bad in [
        serde_json::json!("ten"),
        serde_json::json!(-1),
        serde_json::json!(2.5),
    ] {
        let e = decode_recall_args(&serde_json::json!({"query": "q", "limit": bad})).unwrap_err();
        assert!(e.starts_with("Invalid 'limit'"), "{e}");
    }
    assert_eq!(
        decode_recall_args(&serde_json::json!({"query": "q"}))
            .unwrap()
            .limit,
        10
    );
    // `tags: []` is no filter.
    let r = decode_recall_args(&serde_json::json!({"query": "q", "tags": []})).unwrap();
    assert_eq!(r.tag_filter(), None);
}

#[test]
fn recall_refuses_an_argument_the_tool_does_not_declare() {
    let u = store();
    let e = exec_recall(&u, &serde_json::json!({"query": "q", "limt": 5}))
        .err()
        .expect("must fail");
    assert!(e.starts_with("Unknown argument 'limt'. Supported: "), "{e}");
    for name in [
        "limit", "entity", "category", "at", "after", "before", "strict", "enrich", "full_ids",
    ] {
        assert!(e.contains(name), "{name} missing from {e}");
    }
    // The declared names, including the new ones, are accepted.
    let ok = decode_recall_args(&serde_json::json!({
        "query": "q", "entity": "e", "category": "c", "strict": true, "enrich": true,
        "at": "2026-01-01T00:00:00Z", "after": "2025-01-01T00:00:00Z", "before": "2027-01-01T00:00:00Z"
    }))
    .unwrap();
    assert_eq!(ok.entity.as_deref(), Some("e"));
    assert!(ok.strict && ok.enrich && ok.at.is_some() && ok.after.is_some() && ok.before.is_some());
}

#[test]
fn recall_honours_entity_and_time_filters_over_mcp() {
    let u = store();
    u.remember(
        "rust gives memory safety",
        &[],
        Some(serde_json::json!({"entity": "rust"})),
        None,
    )
    .unwrap();
    let find = |extra: serde_json::Value| {
        let mut a =
            serde_json::json!({"query": "memory safety", "type": "memory", "strategy": "fts5"});
        for (k, v) in extra.as_object().unwrap() {
            a[k] = v.clone();
        }
        text(exec_recall(&u, &a).unwrap())
    };
    assert!(find(serde_json::json!({})).contains("rust gives memory safety"));
    assert!(find(serde_json::json!({"entity": "rust"})).contains("rust gives memory safety"));
    assert_eq!(
        find(serde_json::json!({"entity": "go"})),
        "No results found."
    );
    assert_eq!(
        find(serde_json::json!({"after": "2999-01-01T00:00:00Z"})),
        "No results found."
    );
    // Combinations the HTTP rules refuse.
    let e = exec_recall(
        &u,
        &serde_json::json!({"query": "q", "pack": true, "at": "2026-01-01T00:00:00Z"}),
    )
    .err()
    .unwrap();
    assert!(
        e.starts_with("pack is not supported with at/after/before"),
        "{e}"
    );
    let e = exec_recall(
        &u,
        &serde_json::json!({"query": "q", "explain": true, "entity": "x"}),
    )
    .err()
    .unwrap();
    assert_eq!(e, "explain cannot be combined with entity/category/enrich");
}

#[test]
fn list_over_mcp_has_the_http_options_and_refuses_unknown_arguments() {
    let u = store();
    for i in 0..5 {
        u.remember(&format!("note number {i}"), &["t"], None, None)
            .unwrap();
    }
    // include_meta appends the pagination footer.
    let t = text(exec_list(&u, &serde_json::json!({"limit": 2, "include_meta": true})).unwrap());
    assert!(
        t.ends_with("-- total 5, has_more true, next_offset 2"),
        "{t}"
    );
    let t = text(
        exec_list(
            &u,
            &serde_json::json!({"limit": 2, "offset": 4, "include_meta": true}),
        )
        .unwrap(),
    );
    assert!(
        t.ends_with("-- total 5, has_more false, next_offset none"),
        "{t}"
    );
    // A point in time before everything lists nothing.
    let t = text(exec_list(&u, &serde_json::json!({"at": "2000-01-01T00:00:00Z"})).unwrap());
    assert_eq!(t, "No memories found.");
    let e = exec_list(&u, &serde_json::json!({"at": "yesterday"}))
        .err()
        .unwrap();
    assert!(e.starts_with("Invalid 'at' timestamp: yesterday"), "{e}");
    // Wrong types and unknown arguments are errors.
    assert!(exec_list(&u, &serde_json::json!({"limit": "x"})).is_err());
    let e = exec_list(&u, &serde_json::json!({"limt": 3}))
        .err()
        .unwrap();
    assert!(e.starts_with("Unknown argument 'limt'. Supported: "), "{e}");
}

#[test]
fn explain_with_any_type_is_refused_like_http() {
    let u = store();
    let err = exec_recall(
        &u,
        &serde_json::json!({"query": "q", "explain": true, "type": "memory"}),
    )
    .err()
    .expect("must fail");
    assert_eq!(err, "explain is memory-only: omit type");
    // Without `type` the explain guard does not fire (the store here has no
    // embedder, so the call may still fail later, but not on that rule).
    if let Err(e) = exec_recall(&u, &serde_json::json!({"query": "q", "explain": true})) {
        assert!(!e.contains("memory-only"), "{e}");
    }
}

#[test]
fn room_delete_says_the_memories_are_retained_and_how_to_delete_them() {
    let u = store();
    u.create_room("gone", None, "default").unwrap();
    let t = text(exec_room_delete(&u, &serde_json::json!({"room_id": "gone"})).unwrap());
    assert!(t.contains("unregistered"), "{t}");
    assert!(t.contains("retained"), "{t}");
    assert!(t.contains("uteke_forget"), "{t}");
    assert!(!t.contains("deleted"), "{t}");
}

#[test]
fn room_create_warns_only_for_non_default() {
    let u = store();
    let t = text(exec_room_create(&u, &serde_json::json!({"room_id": "project:r1"})).unwrap());
    assert_eq!(t, "Room created: project:r1 (namespace: default)");
    let t = text(
        exec_room_create(
            &u,
            &serde_json::json!({"room_id": "project:r2", "namespace": "ns-mcp-r"}),
        )
        .unwrap(),
    );
    assert!(t.contains(NAMESPACE_DEPRECATION_WARNING), "{t}");
}

/// #1715 stage 1: an id outside `category:title` is created, with a warning;
/// a custom category of the right shape is not warned.
#[test]
fn room_create_and_rename_warn_about_an_id_outside_category_title() {
    let u = store();
    let t = text(exec_room_create(&u, &serde_json::json!({"room_id": "plain"})).unwrap());
    assert!(
        t.starts_with("Room created: plain (namespace: default)"),
        "{t}"
    );
    assert!(
        t.contains("Warning: Room id 'plain' is not of the form category:title"),
        "{t}"
    );
    assert!(u.get_room("plain").unwrap().is_some());

    let t = text(exec_room_create(&u, &serde_json::json!({"room_id": "lab:custom"})).unwrap());
    assert_eq!(t, "Room created: lab:custom (namespace: default)");

    let t = text(
        exec_room_rename(
            &u,
            &serde_json::json!({"from": "plain", "to": "still-plain"}),
        )
        .unwrap(),
    );
    assert!(t.contains("'plain' still works as an alias"), "{t}");
    assert!(t.contains("Warning: Room id 'still-plain'"), "{t}");
    let t = text(
        exec_room_rename(
            &u,
            &serde_json::json!({"from": "still-plain", "to": "ops:plain"}),
        )
        .unwrap(),
    );
    assert!(!t.contains("Warning"), "{t}");
}

/// #1715 stage 1: `uteke_remember` into a room it creates outside
/// `category:title` appends the naming warning; an existing room does not.
#[test]
fn remember_warns_about_a_room_it_creates_outside_category_title() {
    let u = store();
    let t = text(
        exec_remember(
            &u,
            &serde_json::json!({"content": "note in a fresh room", "room": "fresh-room"}),
        )
        .unwrap(),
    );
    assert!(
        t.ends_with(&format!(
            "\nWarning: {}",
            uteke_core::room_naming::room_id_warning("fresh-room").unwrap()
        )),
        "{t}"
    );
    let t = text(
        exec_remember(
            &u,
            &serde_json::json!({"content": "second note in that room", "room": "fresh-room"}),
        )
        .unwrap(),
    );
    assert!(!t.contains("Warning"), "{t}");
    let t = text(
        exec_remember(
            &u,
            &serde_json::json!({"content": "note in a conventional room", "room": "team:fresh"}),
        )
        .unwrap(),
    );
    assert!(!t.contains("Warning"), "{t}");
}

/// #1715 stage 3 (off by default): with `[rooms] require_category_title`
/// on, MCP refuses a new room id outside `category:title` with the
/// `invalid_room_id` code the HTTP API uses.
#[test]
fn required_room_id_shape_is_refused_with_invalid_room_id() {
    let mut u = store();
    u.create_room("legacy", None, "default").unwrap();
    u.set_room_naming_settings(uteke_core::room_naming::RoomNamingSettings {
        require_category_title: true,
    });
    for err in [
        exec_room_create(&u, &serde_json::json!({"room_id": "plain"})).err(),
        exec_room_rename(&u, &serde_json::json!({"from": "legacy", "to": "plain"})).err(),
        exec_remember(
            &u,
            &serde_json::json!({"content": "refused note", "room": "fresh-plain"}),
        )
        .err(),
    ] {
        let err = err.expect("refused");
        assert!(err.starts_with("invalid_room_id: Room id '"), "{err}");
    }
    let t = text(exec_room_create(&u, &serde_json::json!({"room_id": "team:ok"})).unwrap());
    assert_eq!(t, "Room created: team:ok (namespace: default)");
}

#[test]
fn read_only_tools_list_is_exactly_the_read_tools() {
    let u = store();
    let names = |access| -> std::collections::BTreeSet<String> {
        handle_request(&u, "tools/list", None, access).unwrap()["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    };
    let read_only = names(Access::ReadOnly);
    // `uteke_room_document` is a dispatch alias that tools/list never advertises.
    let expected: std::collections::BTreeSet<String> = READ_ONLY_TOOLS
        .iter()
        .filter(|n| **n != "uteke_room_document")
        .map(|n| n.to_string())
        .collect();
    assert_eq!(read_only, expected);
    let full = names(Access::Full);
    assert!(read_only.is_subset(&full));
    assert_eq!(
        full.len(),
        57,
        "full catalog changed: 53 plus the four read-only uteke_skill_* tools (#1731); a new tool is a deliberate edit of this pin"
    );
    for write in ["uteke_remember", "uteke_forget", "uteke_doc_create"] {
        assert!(
            full.contains(write) && !read_only.contains(write),
            "{write}"
        );
    }
}

#[test]
fn every_tool_with_a_namespace_argument_says_deprecated() {
    let mut checked = 0;
    let list = handle_request(&store(), "tools/list", None, Access::Full).unwrap();
    for t in list["tools"].as_array().unwrap() {
        let name = t["name"].as_str().unwrap().to_string();
        if let Some(arg) = t["inputSchema"]["properties"]["namespace"]["description"].as_str() {
            assert!(arg.contains("DEPRECATED"), "{name}: {arg}");
            checked += 1;
        }
    }
    assert!(checked >= 10, "only {checked} namespace args found");
}
