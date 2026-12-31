//! `uteke_forget` with reason `wrong` records a tombstone, and a later write
//! of the value is a `rejected_value` tool error (#1597).

use super::*;

fn text(r: &ToolResult) -> String {
    match &r.content[0] {
        McpContent::Text { text, .. } => text.clone(),
    }
}

#[test]
fn forget_wrong_then_remember_is_refused() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    let ok = exec_remember(&u, &serde_json::json!({"content": "Build uses node 16"})).unwrap();
    let id = text(&ok).rsplit(' ').next().unwrap().trim().to_string();
    let forgot = exec_forget(
        &u,
        &serde_json::json!({"id": id, "reason": "wrong: node 22"}),
    )
    .unwrap();
    assert!(
        text(&forgot).contains("rejected as wrong"),
        "{}",
        text(&forgot)
    );

    let err = exec_remember(&u, &serde_json::json!({"content": "build uses Node 16"}))
        .err()
        .expect("refused");
    assert!(err.starts_with("rejected_value:"), "{err}");
    assert!(err.contains("wrong: node 22"), "{err}");
}
