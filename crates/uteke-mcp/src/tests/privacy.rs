//! The privacy filter over MCP (#1464): masked writes say so, strict mode is a
//! tool error that starts with `secret_detected` and names kinds, not values.

use super::*;
use crate::tools::documents::{exec_doc_create, exec_doc_update};
use uteke_core::Uteke;
use uteke_core::privacy::{PrivacyConfig, PrivacyMode};
use uteke_core::test_support::open_keyword;

fn store(mode: PrivacyMode) -> Uteke {
    filtered(
        Uteke::open_with_backend(":memory:", None).expect("open without embedder"),
        mode,
    )
}

fn filtered(mut u: Uteke, mode: PrivacyMode) -> Uteke {
    u.set_privacy_config(PrivacyConfig {
        mode,
        allowlist: Vec::new(),
        ..Default::default()
    });
    u
}

fn token() -> String {
    format!("{}{}", "ghp_", "aB3dE5gH7jK9mN1pQ3rS5tU7vW9xY1zA3bC5")
}

fn text(r: &ToolResult) -> String {
    match &r.content[0] {
        McpContent::Text { text, .. } => text.clone(),
    }
}

#[test]
fn remember_says_when_a_secret_was_masked() {
    let u = store(PrivacyMode::Redact);
    let r = exec_remember(
        &u,
        &serde_json::json!({"content": format!("key {}", token())}),
    )
    .unwrap();
    let t = text(&r);
    assert!(
        t.contains("Secrets masked") && t.contains("github-token x1"),
        "{t}"
    );
    assert!(!t.contains("aB3dE5gH7jK9"), "{t}");

    let clean = exec_remember(&u, &serde_json::json!({"content": "nothing secret"})).unwrap();
    assert!(!text(&clean).contains("Secrets masked"));
}

#[test]
fn update_says_when_a_secret_was_masked() {
    let u = store(PrivacyMode::Redact);
    let ok = exec_remember(&u, &serde_json::json!({"content": "plain"})).unwrap();
    let id = text(&ok).rsplit(' ').next().unwrap().trim().to_string();
    let r = exec_update(&u, &serde_json::json!({"id": id, "tags": [token()]})).unwrap();
    let t = text(&r);
    assert!(
        t.contains("Secrets masked") && t.contains("github-token x1"),
        "{t}"
    );
    let r = exec_update(&u, &serde_json::json!({"id": id, "importance": 0.9})).unwrap();
    assert!(!text(&r).contains("Secrets masked"));
}

#[test]
fn strict_mode_is_a_secret_detected_tool_error_for_remember_and_update() {
    let u = store(PrivacyMode::Strict);
    let err = exec_remember(
        &u,
        &serde_json::json!({"content": format!("key {}", token())}),
    )
    .err()
    .expect("strict rejects");
    assert!(err.starts_with("secret_detected:"), "{err}");
    assert!(
        err.contains("github-token") && !err.contains("aB3dE5gH7jK9"),
        "{err}"
    );

    let ok = exec_remember(&u, &serde_json::json!({"content": "plain"})).unwrap();
    let id = text(&ok).rsplit(' ').next().unwrap().trim().to_string();
    let err = exec_update(
        &u,
        &serde_json::json!({"id": id, "content": format!("now {}", token())}),
    )
    .err()
    .expect("strict rejects the update");
    assert!(err.starts_with("secret_detected:"), "{err}");
}

#[test]
fn document_writes_are_filtered_too() {
    let u = filtered(open_keyword(), PrivacyMode::Redact);
    let secret = serde_json::json!({"slug": "d", "id": "d", "content": token()});
    for r in [exec_doc_create(&u, &secret), exec_doc_update(&u, &secret)] {
        let t = text(&r.unwrap());
        assert!(t.contains("Secrets masked") && !t.contains(&token()), "{t}");
    }
    let clean = serde_json::json!({"slug": "c", "content": "clean"});
    assert!(!text(&exec_doc_create(&u, &clean).unwrap()).contains("masked"));

    let u = filtered(open_keyword(), PrivacyMode::Strict);
    exec_doc_create(&u, &serde_json::json!({"slug": "d", "content": "clean"})).unwrap();
    let err = exec_doc_create(&u, &secret).err().expect("strict refuses");
    assert!(err.starts_with("secret_detected:"), "{err}");
    let r = exec_doc_update(&u, &secret).unwrap();
    assert!(r.is_error && text(&r).contains("secret_detected:"));
}
