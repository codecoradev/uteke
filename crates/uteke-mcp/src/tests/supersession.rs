use super::*;
use uteke_core::Uteke;

#[test]
fn exec_supersede_via_short_ids() {
    let dir = std::env::temp_dir().join(format!(
        "ssmcp-{}-{}",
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
            namespace: "ssmcp-ns".to_string(),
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
    let old = mk("old auth decision");
    let new = mk("new auth decision");
    let old_short: String = old.chars().take(8).collect();
    let new_short: String = new.chars().take(8).collect();

    let result = exec_supersede(
        &uteke,
        &serde_json::json!({"old_id": old_short, "new_id": new_short, "reason": "pivot"}),
    )
    .unwrap();
    assert!(!result.is_error);

    // Edge + deprecation landed.
    assert_eq!(
        uteke.supersession_of(&old).unwrap().as_deref(),
        Some(new.as_str())
    );
    assert!(uteke.get_by_id(&old).unwrap().unwrap().deprecated);

    // Self-supersession refused loudly.
    let err = exec_supersede(
        &uteke,
        &serde_json::json!({"old_id": &old_short, "new_id": &old_short}),
    );
    assert!(err.is_err());

    drop(uteke);
    std::fs::remove_dir_all(&dir).ok();
}
