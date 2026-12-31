//! #1395 — `initialize` carries the conventions-first rule.
use super::*;

#[test]
fn instructions_carry_the_rule_and_point_to_the_full_guide() {
    let text = initialize_instructions();
    // the recall cue comes first: it is what a client with only the MCP tools lacks
    assert!(text.starts_with("Recall before you answer."));
    assert!(text.contains(uteke_core::guide::RECALL_WHEN));
    assert!(text.contains("Conventions first."));
    assert!(text.contains("no secrets"));
    assert!(text.contains("uteke guide"));
    // short on purpose: the whole guide is not injected into every client
    assert!(text.len() < 1600, "{} chars", text.len());
}
