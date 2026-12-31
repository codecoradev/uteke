//! `uteke_graph_add_edge` / `uteke_graph_remove_edge` with a document target
//! (#1846), and the memory-to-memory behaviour they keep by default.

use super::*;
use serde_json::json;
use uteke_core::test_support::doc_upsert_unembedded;

const BAD_KIND: &str = "Invalid 'target_kind': expected 'memory' or 'document'";

fn text(r: &ToolResult) -> String {
    match &r.content[0] {
        McpContent::Text { text, .. } => text.clone(),
    }
}

/// The error of a call that must fail.
fn error_text(r: Result<ToolResult, String>) -> String {
    match r {
        Err(text) => text,
        Ok(ok) => panic!("expected an error, got {}", text(&ok)),
    }
}

#[test]
fn add_edge_links_a_memory_to_a_document_by_id_or_slug() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    let id = u
        .remember("staging-2 is the deploy target", &[], None, None)
        .unwrap();
    let doc = doc_upsert_unembedded(&u, "deploy-guide", "# Deploy");

    let by_id = exec_graph_add_edge(
        &u,
        &json!({"source": id, "target": doc, "target_kind": "document"}),
    )
    .unwrap();
    let by_slug = exec_graph_add_edge(
        &u,
        &json!({"source": id, "target": "deploy-guide", "target_kind": "document",
                "edge_type": "extracted_from"}),
    )
    .unwrap();
    assert!(!by_id.is_error && !by_slug.is_error);
    assert!(text(&by_id).contains(&doc), "the text names the document");

    let edges = u.memory_document_edges(&id).unwrap();
    let mut types: Vec<&str> = edges.iter().map(|e| e.edge_type.as_str()).collect();
    types.sort_unstable();
    assert_eq!(types, ["derived_from", "extracted_from"]);
}

#[test]
fn an_unknown_end_or_target_kind_is_an_error() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    let id = u.remember("known memory", &[], None, None).unwrap();
    let ghost = "00000000-0000-4000-8000-000000000000";

    let unknown_document = error_text(exec_graph_add_edge(
        &u,
        &json!({"source": id, "target": "no-such-doc", "target_kind": "document"}),
    ));
    assert_eq!(unknown_document, "document not found: no-such-doc");
    let unknown_memory = error_text(exec_graph_add_edge(
        &u,
        &json!({"source": ghost, "target": "no-such-doc", "target_kind": "document"}),
    ));
    assert_eq!(unknown_memory, format!("Memory not found: {ghost}"));

    let bad_kind = error_text(exec_graph_add_edge(
        &u,
        &json!({"source": id, "target": "deploy-guide", "target_kind": "banana"}),
    ));
    assert_eq!(bad_kind, BAD_KIND);
    let not_a_string = error_text(exec_graph_remove_edge(
        &u,
        &json!({"source": id, "target": "deploy-guide", "target_kind": 1}),
    ));
    assert_eq!(not_a_string, BAD_KIND);
}

#[test]
fn without_target_kind_the_tools_still_join_and_separate_memories() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    let a = u.remember("memory a", &[], None, None).unwrap();
    let b = u.remember("memory b", &[], None, None).unwrap();

    let added = exec_graph_add_edge(&u, &json!({"source": a, "target": b})).unwrap();
    assert!(!added.is_error);
    // An explicit graph edge, not a provenance one.
    assert!(u.graph().remove_edge_between(&a, &b).unwrap());
    assert!(u.memory_document_edges(&a).unwrap().is_empty());

    exec_graph_add_edge(&u, &json!({"source": a, "target": b})).unwrap();
    let removed = exec_graph_remove_edge(&u, &json!({"source": a, "target": b})).unwrap();
    assert!(!removed.is_error);
    assert!(
        !u.graph().remove_edge_between(&a, &b).unwrap(),
        "it is gone"
    );
}

#[test]
fn remove_edge_removes_a_provenance_edge_only_when_asked() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    let id = u
        .remember("provenance remove probe", &[], None, None)
        .unwrap();
    let doc = doc_upsert_unembedded(&u, "gone-doc", "# Gone");
    exec_graph_add_edge(
        &u,
        &json!({"source": id, "target": "gone-doc", "target_kind": "document"}),
    )
    .unwrap();

    // The memory path reads the document id as a memory id, refuses it as
    // unknown, and leaves the provenance edge alone.
    let untouched = error_text(exec_graph_remove_edge(
        &u,
        &json!({"source": id, "target": doc}),
    ));
    assert!(untouched.starts_with("Memory not found"), "{untouched}");
    assert_eq!(u.memory_document_edges(&id).unwrap().len(), 1);

    let removed = exec_graph_remove_edge(
        &u,
        &json!({"source": id, "target": "gone-doc", "target_kind": "document"}),
    )
    .unwrap();
    assert!(!removed.is_error);
    assert!(u.memory_document_edges(&id).unwrap().is_empty());
    let again = exec_graph_remove_edge(
        &u,
        &json!({"source": id, "target": doc, "target_kind": "document"}),
    )
    .unwrap();
    assert!(again.is_error, "nothing left to remove");
}
