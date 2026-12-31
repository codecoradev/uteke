//! `uteke_capture` (#1466): opt-in, queues a turn, a repeat is a no-op.

use super::*;
use uteke_core::{EngineSettings, Uteke};

fn store(enabled: bool) -> Uteke {
    let mut u = Uteke::open_with_backend(":memory:", None).expect("open without embedder");
    let mut e = EngineSettings::default();
    e.capture.enabled = enabled;
    u.apply_settings(&e);
    u
}

fn text(r: &ToolResult) -> String {
    match &r.content[0] {
        McpContent::Text { text, .. } => text.clone(),
    }
}

#[test]
fn capture_is_refused_while_it_is_off() {
    let u = store(false);
    let args = serde_json::json!({"session_id": "s", "role": "user", "content": "hi"});
    let Err(err) = exec_capture(&u, &args) else {
        panic!("capture accepted while off")
    };
    assert!(err.contains("[capture]"), "{err}");
    assert_eq!(u.capture_status().unwrap().pending, 0);
}

#[test]
fn a_turn_is_queued_once_and_a_bad_role_is_refused() {
    let u = store(true);
    let args = serde_json::json!({"session_id": "s", "role": "user", "content": "I use zsh"});
    assert!(text(&exec_capture(&u, &args).unwrap()).starts_with("✓ Captured:"));
    assert!(text(&exec_capture(&u, &args).unwrap()).starts_with("Already captured:"));
    assert_eq!(u.capture_status().unwrap().pending, 1);

    let bad = serde_json::json!({"session_id": "s", "role": "system", "content": "x"});
    assert!(exec_capture(&u, &bad).is_err());
    let missing = serde_json::json!({"role": "user", "content": "x"});
    let Err(err) = exec_capture(&u, &missing) else {
        panic!("capture accepted without a session")
    };
    assert!(err.contains("session_id"), "{err}");
}

#[test]
fn the_tool_is_listed_and_not_offered_to_a_read_only_caller() {
    assert!(!READ_ONLY_TOOLS.contains(&"uteke_capture"));
    assert!(find("uteke_capture").is_some());
}
