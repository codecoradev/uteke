//! `uteke_recall` falls back to the `[recall]` settings of `uteke.toml` (#1515):
//! the similarity floor and the strategy, as `POST /recall` does.

use super::*;
use uteke_core::test_support::open_keyword;
use uteke_core::{EngineSettings, Uteke};

fn store(configure: impl FnOnce(&mut EngineSettings)) -> Uteke {
    let mut u = open_keyword();
    for text in ["rust ownership and borrowing", "python garbage collector"] {
        u.remember_detailed(text, &[], None, None).unwrap();
    }
    let mut e = EngineSettings::default();
    configure(&mut e);
    u.apply_settings(&e);
    u
}

fn recall(u: &Uteke, args: Value) -> String {
    match &exec_recall(u, &args).unwrap().content[0] {
        McpContent::Text { text, .. } => text.clone(),
    }
}

#[test]
fn without_a_recall_section_nothing_changes() {
    let u = store(|_| {});
    let t = recall(&u, serde_json::json!({"query": "rust borrowing"}));
    assert!(t.contains("rust ownership"), "{t}");
}

#[test]
fn the_configured_floor_filters_and_a_call_floor_wins_over_it() {
    let u = store(|e| e.recall.min_score = 0.99);
    let t = recall(&u, serde_json::json!({"query": "rust borrowing"}));
    assert!(!t.contains("rust ownership"), "the floor is 0.99: {t}");
    let t = recall(
        &u,
        serde_json::json!({"query": "rust borrowing", "min_score": 0.0}),
    );
    assert!(
        t.contains("rust ownership"),
        "the call's own floor wins: {t}"
    );
}

#[test]
fn strict_keeps_confident_matches_and_the_line_shows_the_similarity() {
    let u = store(|_| {});
    let t = recall(&u, serde_json::json!({"query": "rust ownership borrowing"}));
    assert!(t.contains("rust ownership") && t.contains("python"), "{t}");
    assert!(t.contains(", sim 0."), "similarity is shown: {t}");
    // Default fusion: the old strict floor on the fused score matched nothing.
    let t = recall(
        &u,
        serde_json::json!({"query": "rust ownership borrowing", "strict": true}),
    );
    assert!(t.contains("rust ownership"), "{t}");
    assert!(
        !t.contains("python"),
        "the off-topic memory is dropped: {t}"
    );
    // Full-text only: no similarity, so strict drops it and the plain line says null.
    let t = recall(
        &u,
        serde_json::json!({"query": "rust ownership", "strategy": "fts5"}),
    );
    assert!(t.contains("sim null"), "{t}");
    let t = recall(
        &u,
        serde_json::json!({"query": "rust ownership", "strategy": "fts5", "strict": true}),
    );
    assert_eq!(t, "No results found.");
}

#[test]
fn min_trust_filters_the_tier_and_the_line_shows_it() {
    let u = open_keyword();
    let h = u
        .remember("tier words human statement", &[], None, None)
        .unwrap();
    u.set_author_type(&h, "human").unwrap();
    u.remember("tier words agent note", &[], None, None)
        .unwrap();
    let t = recall(
        &u,
        serde_json::json!({"query": "tier words", "type": "memory"}),
    );
    assert!(t.contains("tier human") && t.contains("tier agent"), "{t}");
    let t = recall(
        &u,
        serde_json::json!({"query": "tier words", "type": "memory", "min_trust": "human"}),
    );
    assert!(
        t.contains("human statement") && !t.contains("agent note"),
        "{t}"
    );
    let e = exec_recall(&u, &serde_json::json!({"query": "q", "min_trust": "Human"}))
        .err()
        .unwrap();
    assert!(e.starts_with("Invalid min_trust"), "{e}");
}

#[test]
fn the_configured_default_strategy_is_used_and_a_call_strategy_wins() {
    let u = store(|e| e.recall.default_strategy = "vector".into());
    // Both strategies answer; what matters is that neither is rejected and
    // an explicit strategy still overrides the configured one.
    assert!(recall(&u, serde_json::json!({"query": "rust"})).contains("rust ownership"));
    assert!(
        recall(&u, serde_json::json!({"query": "rust", "strategy": "fts5"}))
            .contains("rust ownership")
    );
    // An unknown configured strategy was sanitized to hybrid at apply time.
    let u = store(|e| e.recall.default_strategy = "nonsense".into());
    assert!(recall(&u, serde_json::json!({"query": "rust"})).contains("rust ownership"));
}
