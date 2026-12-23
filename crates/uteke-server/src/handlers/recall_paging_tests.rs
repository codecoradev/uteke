//! `POST /recall`: cursor continuation and the metadata filter (#1868).
//!
//! Invariants, in the order the issue lists them: deterministic paging
//! across pages (no duplicates, no gaps), a bad or foreign cursor is a 400
//! (never a 500), the metadata filter ANDs its keys, and a call without
//! `cursor`/`metadata` behaves exactly as before.

use std::sync::Mutex;

use tiny_http::{Method, TestRequest};
use uteke_core::Uteke;

use super::route;
use crate::context::ReqCtx;

fn store() -> Mutex<Uteke> {
    let u = uteke_core::test_support::open_keyword();
    // Ten memories sharing vocabulary so one query ranks them all.
    for i in 0..10 {
        let metadata = serde_json::json!({
            "project": if i % 2 == 0 { "uteke" } else { "other" },
            "env": if i % 3 == 0 { "prod" } else { "dev" },
            "n": i,
        });
        u.remember(
            &format!("alpha beta gamma delta memory number {i} notes"),
            &[],
            Some(metadata),
            None,
        )
        .unwrap();
    }
    Mutex::new(u)
}

/// Call `/recall`, returning the status code and the parsed body.
fn recall_status(app: &Mutex<Uteke>, body: serde_json::Value) -> (u16, serde_json::Value) {
    let body: &'static str = Box::leak(body.to_string().into_boxed_str());
    let mut req: tiny_http::Request = TestRequest::new()
        .with_method(Method::Post)
        .with_path("/recall")
        .with_body(body)
        .into();
    let ctx = ReqCtx {
        auth_token_hash: None,
        read_only_token_hash: None,
        cors_origins: Vec::new(),
        recall_config: None,
        extraction_config: None,
        host_guard: Default::default(),
        store_id: String::new(),
        embed_warmer: Default::default(),
        remote_embeds: Default::default(),
    };
    let resp = route(app, &ctx, &mut req);
    let status = resp.status_code().0;
    let parsed = serde_json::from_slice(&resp.into_reader().into_inner()).unwrap();
    (status, parsed)
}

fn recall(app: &Mutex<Uteke>, body: serde_json::Value) -> serde_json::Value {
    let (status, parsed) = recall_status(app, body);
    assert_eq!(status, 200, "expected 200, body: {parsed}");
    parsed
}

fn result_ids(page: &serde_json::Value) -> Vec<String> {
    // Three shapes a page can take: the bare memory-only array (rows wrap the
    // memory object), the unified ranked array (rows carry `memory_id`), and
    // the `{results, next_cursor}` envelope (rows carry `memory_id`).
    let rows = match page.as_array() {
        Some(rows) => rows,
        None => page["results"].as_array().expect("a results array"),
    };
    rows.iter()
        .map(|r| {
            r["memory_id"]
                .as_str()
                .or_else(|| r["memory"]["id"].as_str())
                .or_else(|| r["id"].as_str())
                .unwrap_or_else(|| panic!("no id in row: {r}"))
                .to_string()
        })
        .collect()
}

#[test]
fn three_pages_cover_the_result_set_without_duplicates_or_gaps() {
    let app = store();
    let query = "alpha beta gamma";
    let mut seen: Vec<String> = Vec::new();
    let mut cursor = None;
    for page_no in 0..3 {
        let mut body = serde_json::json!({
            "query": query,
            "namespace": null,
            "limit": 4,
            "strategy": "fusion",
            // An empty metadata object = paged mode with no filter: the
            // request opts into paging, the result set is unfiltered.
            "metadata": {},
        });
        if let Some(c) = &cursor {
            body["cursor"] = serde_json::json!(c);
        }
        let page = recall(&app, body);
        let ids = result_ids(&page);
        // 10 memories at limit 4: pages are 4, 4, 2 - the last page is short
        // and the envelope carries no next_cursor there.
        let expected = [4, 4, 2][page_no];
        assert_eq!(ids.len(), expected, "page {page_no} size");
        for id in &ids {
            assert!(!seen.contains(id), "duplicate {id} on page {page_no}");
            seen.push(id.clone());
        }
        match page.get("next_cursor") {
            Some(c) => cursor = Some(c.as_str().unwrap().to_string()),
            None => {
                assert_eq!(page_no, 2, "the last page is the third");
                cursor = None;
            }
        }
    }
    assert!(cursor.is_none());
    assert_eq!(seen.len(), 10, "every memory was paged exactly once");
}

#[test]
fn a_page_without_a_cursor_is_the_full_first_page_as_before() {
    let app = store();
    let body = serde_json::json!({
        "query": "alpha beta gamma",
        "namespace": null,
        "limit": 10,
        "strategy": "fusion",
    });
    let first = recall(&app, body.clone());
    // No cursor/metadata: the bare ranked array, exactly the pre-#1868
    // response (no wrapper object).
    assert!(
        first.is_array(),
        "no cursor and no metadata keeps the bare array"
    );
    assert_eq!(first.as_array().unwrap().len(), 10);

    // With a metadata filter the envelope appears, and page one is the
    // same rows the filter admits.
    let mut filtered = body.clone();
    filtered["metadata"] = serde_json::json!({"project": "uteke"});
    let page = recall(&app, filtered);
    assert!(page["results"].is_array());
    assert_eq!(page["results"].as_array().unwrap().len(), 5);
}

#[test]
fn a_bad_or_foreign_cursor_is_a_400_not_a_500() {
    let app = store();
    let base = serde_json::json!({
        "query": "alpha beta gamma",
        "namespace": null,
        "limit": 4,
        "strategy": "fusion",
    });

    // Malformed token.
    let mut body = base.clone();
    body["cursor"] = serde_json::json!("!!!not-a-cursor!!!");
    let (status, parsed) = recall_status(&app, body);
    assert_eq!(status, 400, "malformed cursor: {parsed}");
    assert!(
        parsed.to_string().contains("Invalid cursor"),
        "the message names the cursor: {parsed}"
    );

    // A cursor issued for a different query.
    let other = recall(
        &app,
        serde_json::json!({
            "query": "delta memory notes",
            "namespace": null,
            "limit": 4,
            "strategy": "fusion",
            "metadata": {"project": "uteke"},
        }),
    );
    let foreign = other["next_cursor"].as_str().unwrap();
    let mut body = base.clone();
    body["metadata"] = serde_json::json!({"project": "uteke"});
    body["cursor"] = serde_json::json!(foreign);
    let (status, parsed) = recall_status(&app, body);
    assert_eq!(status, 400, "foreign cursor: {parsed}");
    assert!(
        parsed.to_string().contains("different query"),
        "the message says what mismatched: {parsed}"
    );
}

#[test]
fn the_metadata_filter_ands_its_keys() {
    let app = store();
    let body = |metadata: serde_json::Value| {
        recall(
            &app,
            serde_json::json!({
                "query": "alpha beta gamma",
                "namespace": null,
                "limit": 10,
                "strategy": "fusion",
                "metadata": metadata,
            }),
        )
    };
    let n = |page: &serde_json::Value| page["results"].as_array().unwrap().len();
    // project=uteke AND env=prod: i % 2 == 0 AND i % 3 == 0 → i in {0, 6}.
    let both = body(serde_json::json!({"project": "uteke", "env": "prod"}));
    assert_eq!(n(&both), 2, "two keys AND: {both}");
    let one = body(serde_json::json!({"project": "uteke"}));
    assert_eq!(n(&one), 5);
    let none = body(serde_json::json!({"project": "uteke", "env": "staging"}));
    assert_eq!(n(&none), 0);
    // Numbers compare via f64, including against a string filter value.
    let numeric = body(serde_json::json!({"n": 6}));
    assert_eq!(n(&numeric), 1);
    let numeric_str = body(serde_json::json!({"n": "6"}));
    assert_eq!(n(&numeric_str), 1);
    // A non-object metadata is a 400.
    let (status, _) = recall_status(
        &app,
        serde_json::json!({
            "query": "alpha",
            "namespace": null,
            "metadata": "not-an-object",
        }),
    );
    assert_eq!(status, 400);
}

#[test]
fn cursor_conflicts_with_pack_at_and_strict() {
    let app = store();
    for (field, value) in [
        ("pack", serde_json::json!(true)),
        ("at", serde_json::json!("2026-06-01T12:00:00Z")),
        ("strict", serde_json::json!(true)),
        ("explain", serde_json::json!(true)),
    ] {
        let mut body = serde_json::json!({
            "query": "alpha beta gamma",
            "namespace": null,
            "limit": 4,
            "cursor": "whatever",
        });
        body[field] = value;
        let (status, parsed) = recall_status(&app, body);
        assert_eq!(status, 400, "{field} conflicts with cursor: {parsed}");
        assert!(
            parsed.to_string().contains("cannot be combined"),
            "{field} conflict message: {parsed}"
        );
    }
}

#[test]
fn filtered_paging_covers_the_filtered_set_exactly() {
    let app = store();
    let mut seen: Vec<String> = Vec::new();
    let mut cursor = None;
    loop {
        let mut body = serde_json::json!({
            "query": "alpha beta gamma",
            "namespace": null,
            "limit": 2,
            "strategy": "fusion",
            "metadata": {"project": "uteke"},
        });
        if let Some(c) = &cursor {
            body["cursor"] = serde_json::json!(c);
        }
        let page = recall(&app, body);
        for id in result_ids(&page) {
            assert!(!seen.contains(&id), "duplicate {id}");
            seen.push(id);
        }
        match page.get("next_cursor") {
            Some(c) => cursor = Some(c.as_str().unwrap().to_string()),
            None => break,
        }
    }
    assert_eq!(seen.len(), 5, "the filtered set is five memories");
}
