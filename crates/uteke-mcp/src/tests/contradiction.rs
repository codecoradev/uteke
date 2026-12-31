use super::*;
use uteke_core::Uteke;

#[test]
fn exec_contradictions_list_and_undo_roundtrip() {
    let dir = std::env::temp_dir().join(format!(
        "scmcp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let uteke = Uteke::open(dir.join("t.db").to_str().unwrap()).unwrap();

    let mk = |content: &str| -> String {
        use uteke_core::memory::types::Memory;
        let id = uuid::Uuid::new_v4().to_string();
        let m = Memory {
            id: id.clone(),
            content: content.to_string(),
            embedding: vec![0.5; 768],
            tags: vec![],
            metadata: serde_json::json!({}),
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            namespace: "scmcp-ns".to_string(),
            access_count: 0,
            recall_count: 0,
            last_accessed: None,
            deprecated: false,
            deprecated_at: None,
            valid_from: None,
            valid_until: None,
            memory_type: "decision".to_string(),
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
    };
    let old = mk("old decision");
    let new = mk("new decision");
    uteke.supersede(&old, &new, Some("pivot")).unwrap();

    // Ledger lists the superseded memory.
    let result = exec_contradictions(
        &uteke,
        &serde_json::json!({"namespace": "scmcp-ns", "limit": 50}),
    )
    .unwrap();
    assert!(!result.is_error);
    let text = match &result.content[0] {
        McpContent::Text { text, .. } => text.clone(),
        #[allow(unreachable_patterns)]
        _ => panic!("expected text content"),
    };
    let ledger: serde_json::Value = serde_json::from_str(&text).unwrap();
    let entries = ledger.as_array().unwrap();
    assert_eq!(entries.len(), 1, "one entry expected: {text}");
    assert_eq!(entries[0]["id"], serde_json::json!(old));

    // Undo via short id (resolution contract).
    let old_short: String = old.chars().take(8).collect();
    let undone = exec_contradictions_undo(&uteke, &serde_json::json!({"id": old_short})).unwrap();
    assert!(!undone.is_error);

    // Ledger empty after undo; the memory is active again.
    let result = exec_contradictions(&uteke, &serde_json::json!({})).unwrap();
    let text = match &result.content[0] {
        McpContent::Text { text, .. } => text.clone(),
        #[allow(unreachable_patterns)]
        _ => panic!("expected text content"),
    };
    assert_eq!(text.trim(), "[]", "ledger must be empty after undo: {text}");
    assert!(!uteke.get_by_id(&old).unwrap().unwrap().deprecated);

    // Undo again → loud error (no supersession left).
    let err = exec_contradictions_undo(&uteke, &serde_json::json!({"id": &old}));
    assert!(err.is_err(), "second undo must error loudly");

    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}
