use super::*;
use uteke_core::Uteke;
use uteke_core::memory::types::Memory;

fn scratch() -> (Uteke, std::path::PathBuf) {
    // Unique per call (tests run in parallel threads; shared names hit
    // "database busy" on WAL setup).
    let dir = std::env::temp_dir().join(format!(
        "mcp-id-{}-{}-{}",
        module_path!().len(), // stable per test module
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let uteke = Uteke::open(dir.join("t.db").to_str().unwrap()).unwrap();
    (uteke, dir)
}

fn seed(uteke: &Uteke) -> String {
    // Direct store insert (remember_precomputed is pub(crate)); the MCP
    // executor under test only reads/resolves/updates, which is the
    // behavior under test here.
    let id = uuid::Uuid::new_v4().to_string();
    let m = Memory {
        id: id.clone(),
        content: "id resolution probe content".to_string(),
        embedding: vec![0.21; 768],
        tags: vec!["probe".to_string()],
        metadata: serde_json::json!({}),
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
        namespace: "mcp-id-ns".to_string(),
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
    };
    uteke.store_for_tests().insert(&m).unwrap();
    id
}

#[test]
fn resolve_id_accepts_prefix_and_full() {
    let (uteke, dir) = scratch();
    let id = seed(&uteke);
    let short: String = id.chars().take(8).collect();

    assert_eq!(resolve_id(&uteke, &id).unwrap(), id);
    assert_eq!(resolve_id(&uteke, &short).unwrap(), id);
    assert!(
        resolve_id(&uteke, "00000000").is_err(),
        "unknown prefix errors"
    );
    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn exec_get_returns_full_record() {
    let (uteke, dir) = scratch();
    let id = seed(&uteke);
    let short: String = id.chars().take(8).collect();

    let result = exec_get(&uteke, &serde_json::json!({"id": short})).unwrap();
    assert!(!result.is_error);
    let text = match &result.content[0] {
        McpContent::Text { text, .. } => text.clone(),
    };
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["id"].as_str().unwrap(), id);
    assert_eq!(
        v["content"].as_str().unwrap(),
        "id resolution probe content"
    );
    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn resolve_id_rejects_malformed_ids() {
    let (uteke, dir) = scratch();
    // 36 chars but not a UUID: must not be passed through as a full id.
    let fake = "z".repeat(36);
    assert!(resolve_id(&uteke, &fake).unwrap_err().contains("Invalid"));
    // LIKE wildcards never reach the prefix scan.
    assert!(resolve_id(&uteke, "%").is_err());
    assert!(resolve_id(&uteke, "ab_").is_err());
    assert!(resolve_id(&uteke, "").is_err());
    // 36 hex/dash chars that are not a UUID shape fall to the prefix path.
    let almost = "0".repeat(36);
    assert!(
        resolve_id(&uteke, &almost)
            .unwrap_err()
            .contains("Memory not found")
    );
    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn display_id_prefix_or_full() {
    let id = "01a115a7-aaaa-7bbb-8ccc-0123456789ab";
    assert_eq!(display_id(id, false), "01a115a7");
    assert_eq!(display_id(id, true), id);
    assert_eq!(display_id("abc", false), "abc");
}

#[test]
fn list_and_room_memories_full_ids_round_trip() {
    let (uteke, dir) = scratch();
    let id = seed(&uteke);
    let short = &id[..8];

    let text = |r: ToolResult| match &r.content[0] {
        McpContent::Text { text, .. } => text.clone(),
        #[allow(unreachable_patterns)]
        _ => String::new(),
    };

    let default = text(exec_list(&uteke, &serde_json::json!({})).unwrap());
    assert!(default.contains(&format!("[{short}]")), "{default}");
    assert!(!default.contains(&id));

    let full = text(exec_list(&uteke, &serde_json::json!({"full_ids": true})).unwrap());
    assert!(full.contains(&format!("[{id}]")), "{full}");

    // The full id printed by the tool is accepted by resolve_id as-is.
    assert_eq!(resolve_id(&uteke, &id).unwrap(), id);
    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn exec_pin_accepts_short_id() {
    let (uteke, dir) = scratch();
    let id = seed(&uteke);
    let short: String = id.chars().take(8).collect();

    let result = exec_pin(&uteke, &serde_json::json!({"id": short})).unwrap();
    assert!(!result.is_error, "short id must pin");
    let m = uteke.get_by_id(&id).unwrap().unwrap();
    assert!(m.pinned);
    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn exec_forget_short_id_no_longer_silent_noop() {
    let (uteke, dir) = scratch();
    let id = seed(&uteke);
    let short: String = id.chars().take(8).collect();

    // Happy path: short id resolves and forgets.
    let result = exec_forget(&uteke, &serde_json::json!({"id": short})).unwrap();
    assert!(!result.is_error);

    // Bogus prefix must now ERROR (was: silent "not found" no-op pre-fix).
    let err = exec_forget(&uteke, &serde_json::json!({"id": "ffffffff"}));
    assert!(err.is_err(), "unknown prefix must error loudly");
    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}

// #1343: the typed forget request keeps the MCP texts and policy.
#[test]
fn exec_forget_errors_keep_their_texts() {
    let (uteke, dir) = scratch();
    let id = seed(&uteke);
    let err = |args: serde_json::Value| exec_forget(&uteke, &args).err().unwrap();

    assert_eq!(err(serde_json::json!({})), "Missing 'id'");
    assert_eq!(err(serde_json::json!({"id": 7})), "Missing 'id'");
    assert_eq!(
        err(serde_json::json!({"id": "%"})),
        "Invalid memory id '%' (expected a UUID or hex prefix)"
    );
    assert_eq!(
        err(serde_json::json!({"id": ""})),
        "Invalid memory id '' (expected a UUID or hex prefix)"
    );
    assert_eq!(
        err(serde_json::json!({"id": "ffffffff"})),
        "Memory not found: ffffffff"
    );
    // A full UUID that is not stored is refused too (#762), not a silent no-op.
    let absent = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        err(serde_json::json!({"id": absent})),
        format!("Memory not found: {absent}")
    );
    // The tool has no tag or namespace: extra keys are refused and never
    // widen the target.
    assert_eq!(
        err(serde_json::json!({"tag": "probe", "namespace": "mcp-id-ns"})),
        "Unknown argument 'namespace'. Supported: id, reason"
    );
    assert_eq!(
        err(serde_json::json!({"id": "ffffffff", "tag": "probe"})),
        "Unknown argument 'tag'. Supported: id, reason"
    );
    assert!(uteke.get_by_id(&id).unwrap().is_some());
    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn exec_forget_normalises_full_uuid_forms() {
    let (uteke, dir) = scratch();
    let id = seed(&uteke);
    let upper = id.to_uppercase();
    let result = exec_forget(&uteke, &serde_json::json!({"id": upper})).unwrap();
    let McpContent::Text { text, .. } = &result.content[0];
    assert_eq!(text, &format!("✓ Forgotten: {id}"));
    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn exec_update_partial_fields() {
    let (uteke, dir) = scratch();
    let id = seed(&uteke);
    let short: String = id.chars().take(8).collect();

    // metadata-only update: content unchanged
    let result = exec_update(
        &uteke,
        &serde_json::json!({"id": short, "importance": 0.9, "pinned": true}),
    )
    .unwrap();
    assert!(!result.is_error);
    let m = uteke.get_by_id(&id).unwrap().unwrap();
    assert!((m.importance - 0.9).abs() < 1e-9);
    assert!(m.pinned);
    assert_eq!(
        m.content, "id resolution probe content",
        "content untouched"
    );
    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}

/// #1598: validity on `uteke_remember` and `uteke_update` lands in the
/// columns; a bad interval is an error and writes nothing.
#[test]
fn remember_and_update_take_validity() {
    let (uteke, dir) = scratch();
    let req = decode_remember_args(&serde_json::json!({
        "content": "validity probe",
        "valid_from": "2025-01-01T00:00:00Z",
        "valid_until": "2026-01-01T00:00:00Z",
    }))
    .unwrap();
    let id = uteke.run_remember(&req).unwrap().outcome.id;
    let m = uteke.get_by_id(&id).unwrap().unwrap();
    assert_eq!(
        m.valid_from.unwrap().to_rfc3339(),
        "2025-01-01T00:00:00+00:00"
    );
    assert_eq!(
        m.valid_until.unwrap().to_rfc3339(),
        "2026-01-01T00:00:00+00:00"
    );

    for bad in [
        serde_json::json!({"content": "x", "valid_from": "soon"}),
        serde_json::json!({"content": "x", "valid_from": 5}),
        serde_json::json!({"content": "x", "valid_from": "2027-01-01T00:00:00Z", "valid_until": "2026-01-01T00:00:00Z"}),
    ] {
        assert!(decode_remember_args(&bad).is_err(), "{bad}");
    }

    let r = exec_update(
        &uteke,
        &serde_json::json!({"id": id, "valid_until": "2027-01-01T00:00:00Z"}),
    )
    .unwrap();
    assert!(!r.is_error);
    let m = uteke.get_by_id(&id).unwrap().unwrap();
    assert_eq!(
        m.valid_until.unwrap().to_rfc3339(),
        "2027-01-01T00:00:00+00:00"
    );
    assert!(
        exec_update(
            &uteke,
            &serde_json::json!({"id": id, "valid_until": "2020-01-01T00:00:00Z"})
        )
        .is_err()
    );
    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}
