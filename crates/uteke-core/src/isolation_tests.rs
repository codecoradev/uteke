//! Scope-isolation regression gate (#1467).
//!
//! A store with two namespaces (`alpha`, `beta`) and two project tags whose
//! memories share the SAME vocabulary, so every retrieval surface has hits in
//! both scopes for the same query. Each surface is then called scoped to one
//! namespace and must return nothing from the other. The server, MCP and CLI
//! suites repeat the check over their transports; `docs/isolation-suite.md`
//! lists which surface each one covers.
//!
//! Documents are global by design (NULL namespace, #1271): a namespace-scoped
//! unified recall never returns them.

use crate::Uteke;
use crate::memory::types::{RecallStrategy, SearchType};

use crate::test_support::{ISOLATION_QUERY as QUERY, ISOLATION_SCOPES as SCOPES, seed_two_scopes};

struct Seeded {
    u: Uteke,
}

fn other(scope: &str) -> &'static str {
    if scope == "alpha" { "beta" } else { "alpha" }
}

fn seed() -> Seeded {
    Seeded {
        u: seed_two_scopes(),
    }
}

/// Every returned namespace must be `scope`; `what` names the surface.
fn only_scope<'a>(what: &str, scope: &str, namespaces: impl Iterator<Item = &'a str>) -> usize {
    let mut n = 0;
    for ns in namespaces {
        assert_eq!(ns, scope, "{what} scoped to {scope} returned a {ns} record");
        n += 1;
    }
    n
}

const STRATEGIES: [RecallStrategy; 5] = [
    RecallStrategy::Hybrid,
    RecallStrategy::Vector,
    RecallStrategy::Fts5,
    RecallStrategy::Graph,
    RecallStrategy::Fusion,
];

#[test]
fn recall_never_crosses_namespaces() {
    let s = seed();
    for scope in SCOPES {
        let hits =
            s.u.recall(QUERY, 20, None, Some(scope), 0.0, None, None)
                .unwrap();
        let n = only_scope(
            "recall",
            scope,
            hits.iter().map(|h| h.memory.namespace.as_str()),
        );
        assert!(
            n > 0,
            "recall scoped to {scope} found nothing: the check would be vacuous"
        );
        for strategy in STRATEGIES {
            let hits =
                s.u.recall_hybrid(QUERY, 20, None, Some(scope), strategy, 0.0)
                    .unwrap();
            let what = format!("recall_hybrid({strategy:?})");
            let n = only_scope(
                &what,
                scope,
                hits.iter().map(|h| h.memory.namespace.as_str()),
            );
            assert!(n > 0, "{what} scoped to {scope} found nothing");
        }
    }
}

#[test]
fn tag_filters_do_not_widen_the_scope() {
    let s = seed();
    for scope in SCOPES {
        // `shared` exists in both namespaces; the other scope's project tag
        // matches nothing in this one.
        let hits =
            s.u.recall(QUERY, 20, Some(&["shared"]), Some(scope), 0.0, None, None)
                .unwrap();
        let n = only_scope(
            "recall+tag",
            scope,
            hits.iter().map(|h| h.memory.namespace.as_str()),
        );
        assert!(n > 0);
        let foreign = format!("project:{}", other(scope));
        let hits =
            s.u.recall(
                QUERY,
                20,
                Some(&[foreign.as_str()]),
                Some(scope),
                0.0,
                None,
                None,
            )
            .unwrap();
        assert!(
            hits.is_empty(),
            "{foreign} tag leaked into {scope}: {}",
            hits.len()
        );
    }
}

#[test]
fn unified_recall_never_crosses_namespaces() {
    let s = seed();
    for scope in SCOPES {
        for strategy in STRATEGIES {
            // Mixed and memory-only recall: memories stay in scope and the
            // global documents are not returned (#1271).
            for search_type in [SearchType::All, SearchType::Memory] {
                let hits =
                    s.u.recall_unified(
                        QUERY,
                        20,
                        None,
                        Some(scope),
                        0.0,
                        search_type,
                        None,
                        None,
                        false,
                        strategy,
                    )
                    .unwrap();
                let what = format!("recall_unified({strategy:?},{search_type:?}) in {scope}");
                for h in &hits {
                    assert!(
                        h.doc_slug.is_none(),
                        "{what} returned the global document {:?}",
                        h.doc_slug
                    );
                    assert_eq!(h.namespace.as_deref(), Some(scope), "{what}: {h:?}");
                }
            }
        }
    }
}

/// `SearchType::Document` is the global document view by design (documents
/// have no namespace, #1271): it returns documents only, never a memory of
/// any namespace. Pinned so a change to that design is a deliberate one.
#[test]
fn document_only_recall_is_the_global_document_view_and_returns_no_memories() {
    let s = seed();
    for scope in SCOPES {
        let hits =
            s.u.recall_unified(
                QUERY,
                20,
                None,
                Some(scope),
                0.0,
                SearchType::Document,
                None,
                None,
                false,
                RecallStrategy::Hybrid,
            )
            .unwrap();
        assert!(
            !hits.is_empty(),
            "the document view found nothing: the check would be vacuous"
        );
        for h in &hits {
            assert!(
                h.memory_id.is_none(),
                "document-only recall returned a memory in {scope}"
            );
            assert_eq!(h.doc_slug.as_deref(), Some("shared-doc"));
            assert_eq!(h.namespace, None, "documents carry no namespace");
        }
    }
}

#[test]
fn keyword_search_list_tags_and_export_stay_in_scope() {
    let s = seed();
    for scope in SCOPES {
        let hits = s.u.search(QUERY, 20, None, Some(scope)).unwrap();
        let n = only_scope(
            "search",
            scope,
            hits.iter().map(|h| h.memory.namespace.as_str()),
        );
        assert!(n > 0, "search scoped to {scope} found nothing");

        let listed = s.u.list(None, 50, 0, Some(scope)).unwrap();
        let n = only_scope("list", scope, listed.iter().map(|m| m.namespace.as_str()));
        assert_eq!(n, 4, "list in {scope}");

        let by_tag = s.u.list(Some("shared"), 50, 0, Some(scope)).unwrap();
        only_scope(
            "list(tag)",
            scope,
            by_tag.iter().map(|m| m.namespace.as_str()),
        );

        let tags = s.u.tags_with_counts(Some(scope)).unwrap();
        let foreign = format!("project:{}", other(scope));
        assert!(
            tags.iter().all(|t| t.name != foreign),
            "tags in {scope} list the {foreign} tag"
        );
        let shared = tags.iter().find(|t| t.name == "shared").unwrap();
        assert_eq!(
            shared.count, 4,
            "tag count must not include the other namespace"
        );

        let exported = s.u.export(Some(scope)).unwrap();
        assert!(exported.contains(&format!("of {scope}")));
        assert!(
            !exported.contains(&format!("of {}", other(scope))),
            "export in {scope} contains {} records",
            other(scope)
        );
        assert_eq!(s.u.count(Some(scope)).unwrap(), 4);
    }
}

#[test]
fn room_surfaces_stay_in_scope() {
    let s = seed();
    for scope in SCOPES {
        let own = format!("room-{scope}");
        let foreign = format!("room-{}", other(scope));
        // The room's own memories come back.
        let mine = s.u.recall_room_scoped(&own, None, Some(scope), 20).unwrap();
        assert_eq!(
            only_scope(
                "room memories",
                scope,
                mine.iter().map(|m| m.namespace.as_str())
            ),
            1
        );
        // Another namespace's room asked for under this scope yields nothing.
        let theirs =
            s.u.recall_room_scoped(&foreign, None, Some(scope), 20)
                .unwrap();
        assert!(
            theirs.is_empty(),
            "{foreign} leaked into {scope}: {}",
            theirs.len()
        );
        // Room listing is namespace-scoped too.
        let rooms = s.u.list_rooms(Some(scope)).unwrap();
        assert!(
            rooms.iter().all(|r| r.id != foreign),
            "{foreign} listed in {scope}"
        );
    }
}

#[test]
fn graph_views_and_listings_of_namespaces_stay_in_scope() {
    let s = seed();
    for scope in SCOPES {
        let data = s.u.graph_data(Some(scope)).unwrap();
        let foreign_ids: Vec<String> =
            s.u.list(None, 50, 0, Some(other(scope)))
                .unwrap()
                .into_iter()
                .map(|m| m.id)
                .collect();
        for node in &data.nodes {
            assert!(
                !foreign_ids.contains(&node.id),
                "graph_data in {scope} contains {} node {}",
                other(scope),
                node.id
            );
        }
        let view = s.u.graph_view(Some(scope), None, 100).unwrap();
        for node in &view.nodes {
            assert!(
                !foreign_ids.contains(&node.id),
                "graph_view in {scope} contains {} node {}",
                other(scope),
                node.id
            );
        }
    }
}

/// #1703: the rooms a hit reports are the rooms of that memory, so a scoped
/// search or recall never shows the room of the other namespace.
#[test]
fn rooms_on_hits_stay_in_scope() {
    let s = seed();
    for scope in SCOPES {
        let own_room = format!("room-{scope}");
        let foreign_room = format!("room-{}", other(scope));
        let mut hits = s.u.search(QUERY, 20, None, Some(scope)).unwrap();
        let req = crate::RecallRequest::decode(crate::RecallInput {
            query: QUERY.into(),
            namespace: Some(scope.into()),
            strategy: Some("fts5".into()),
            ..Default::default()
        })
        .unwrap();
        let crate::recall_exec::RecallOutput::Memories { results, .. } =
            s.u.run_recall(&req, Default::default()).unwrap()
        else {
            panic!("memory-only recall expected")
        };
        hits.extend(results);
        assert!(!hits.is_empty(), "search/recall scoped to {scope} has hits");
        let mut roomed = 0;
        for hit in &hits {
            for room in &hit.rooms {
                assert_ne!(room.room_id, foreign_room, "{scope} saw {foreign_room}");
                assert_eq!(room.room_id, own_room);
                roomed += 1;
            }
        }
        assert!(roomed > 0, "the {scope} room memory reports its room");
    }
}

/// #1704: room search scoped to a namespace never returns the other
/// namespace's room, through either arm.
#[test]
fn room_search_stays_in_scope() {
    let s = seed();
    for scope in SCOPES {
        let hits = s.u.search_rooms(QUERY, 20, Some(scope)).unwrap();
        assert!(!hits.is_empty(), "room search scoped to {scope} has hits");
        for hit in &hits {
            assert_eq!(hit.room_id, format!("room-{scope}"));
            assert!(
                hit.matches.iter().all(|m| {
                    s.u.get(&m.memory_id)
                        .ok()
                        .is_some_and(|mem| mem.namespace == scope)
                }),
                "a match shown for {scope} is another scope's memory"
            );
        }
        // A title/id match for the other scope's room is not returned either.
        let by_name =
            s.u.search_rooms(&format!("room-{}", other(scope)), 20, Some(scope));
        assert!(
            by_name
                .unwrap()
                .iter()
                .all(|h| h.room_id != format!("room-{}", other(scope)))
        );
    }
}

/// #1879: the vector index holds every namespace, so the same text in two of
/// them came back as a duplicate pair and a scoped dedup could retire the
/// other scope's copy.
#[test]
fn dedup_never_pairs_memories_of_two_namespaces() {
    let u = crate::test_support::open_keyword();
    let same = "the billing service retries three times";
    let alpha = u.remember(same, &[], None, Some("alpha")).unwrap();
    let beta = u.remember(same, &[], None, Some("beta")).unwrap();
    // More foreign copies than a small search window holds.
    for i in 0..40 {
        u.remember(same, &[], None, Some(&format!("other-{i}")))
            .unwrap();
    }
    for scope in [Some("alpha"), Some("beta"), None] {
        assert!(u.find_duplicates(scope, 0.9).unwrap().is_empty());
        assert_eq!(u.consolidate(scope, 0.9, false).unwrap().merged, 0);
    }
    for id in [&alpha, &beta] {
        assert!(!u.get_by_id(id).unwrap().unwrap().deprecated);
    }
    // Two copies in one namespace are still merged, and only there.
    let mut second = u.get_by_id(&alpha).unwrap().unwrap();
    second.id = uuid::Uuid::now_v7().to_string();
    u.store.insert(&second).unwrap();
    u.index
        .write()
        .unwrap()
        .insert(&second.id, &second.embedding)
        .unwrap();
    let merged = u.consolidate(Some("alpha"), 0.9, false).unwrap();
    assert_eq!(merged.merged, 1);
    assert!([&alpha, &second.id].contains(&&merged.removed_ids[0]));
    assert!(!u.get_by_id(&beta).unwrap().unwrap().deprecated);
}
