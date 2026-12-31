//! Route dispatcher — all HTTP endpoint handlers.
//!
//! [`route`] runs the shared preflight (API version prefix, Host guard, CORS
//! preflight, auth, read-only gate, registry 404), locks the store, packs the
//! per-request state into a [`Call`] and dispatches through the [`HANDLERS`] table to one
//! named handler function per route. The handlers live in domain submodules
//! (`health`, `memory`, `namespaces`, `tags`, `rooms`, `docs`, `graph`,
//! `maintenance`, `mcp`); helpers shared by several handlers stay here.

use std::io::{Cursor, Read as IoRead};
use std::sync::Mutex;

use serde::Deserialize;
use tiny_http::{Header, Method, Request, Response, StatusCode};
use tracing::{error, warn};

use uteke_core::Uteke;

use crate::api_registry;
use crate::context::{self, ApiRole, AuthResult, ReqCtx};
use crate::types::*;

/// Current API version constant — used by health and versioned routes.
const API_LATEST: &str = "v2";
const API_VERSIONS: &[&str] = &["v1", "v2"];

#[cfg(test)]
mod author_tests;
mod capture;
#[cfg(test)]
mod capture_tests;
#[cfg(test)]
mod doc_similar_tests;
mod docs;
#[cfg(test)]
mod error_tests;
mod graph;
mod health;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod isolation_tests;
mod maintenance;
mod mcp;
mod memory;
mod namespaces;
#[cfg(test)]
mod privacy_tests;
#[cfg(test)]
mod recall_paging_tests;
#[cfg(test)]
mod recall_similarity_tests;
#[cfg(test)]
mod room_link_tests;
mod rooms;
#[cfg(test)]
mod rooms_contract_tests;
#[cfg(test)]
mod skill_remote_tests;
mod skills;
mod tags;
#[cfg(test)]
mod warmup_tests;

/// Per-request state handed to a route handler: the locked store plus what
/// the preflight in [`route`] derived from the request.
pub(crate) struct Call<'a, 'r> {
    /// The locked Uteke instance.
    pub uteke: &'a Uteke,
    pub ctx: &'a ReqCtx,
    pub req: &'r mut Request,
    /// Path with the `/api/vN` prefix stripped, query string intact.
    pub path: &'a str,
    pub api_version: Option<ApiVersion>,
    /// A tokenless `GET /health` probe (#1252).
    pub health_anonymous: bool,
    /// The caller holds a read-only token (#409).
    pub read_only: bool,
}

/// A route handler: one named function per (method, path) row.
type Handler = fn(&mut Call<'_, '_>) -> Response<Cursor<Vec<u8>>>;

/// The dispatch table (#1344): one row per route, naming its handler. It is
/// the bin-side half of the route table: `api_registry::ENDPOINTS` carries the
/// tier and the `writes` flag and is also compiled into the lib for docgen, so
/// it cannot hold the handler fn; the `handler_table_equals_the_registry`
/// test keeps the two row sets identical.
const HANDLERS: &[(&str, &str, Handler)] = &[
    // ── Health ──────────────────────────────────────────────────────
    ("GET", "/health", health::get_health),
    // ── Memory Tools Guide (#1010) ──────────────────────────────────
    ("GET", "/guide", health::get_guide),
    // ── Route Introspection (#1289) ─────────────────────────────────
    ("GET", "/routes", health::get_routes),
    // ── Served store identity (#1445) ───────────────────────────────
    ("GET", "/store", health::get_store),
    // ── Remember ───────────────────────────────────────────────────
    ("POST", "/remember", memory::post_remember),
    // ── Recall (semantic search) ────────────────────────────────────
    ("POST", "/recall", memory::post_recall),
    // ── Search (keyword) ────────────────────────────────────────────
    ("POST", "/search", memory::post_search),
    // ── List ────────────────────────────────────────────────────────
    ("POST", "/list", memory::post_list),
    // ── Forget by ID or tag (DELETE /forget?id=xxx or ?tag=xxx) ────
    ("DELETE", "/forget", memory::delete_forget),
    // ── Stats (GET = all or ?namespace=<name>) ───────────────────
    ("GET", "/stats", memory::get_stats),
    ("POST", "/stats", memory::post_stats),
    // ── Lifecycle (#936): status, cycle, promote ──────────────────
    (
        "GET",
        "/lifecycle/status",
        maintenance::get_lifecycle_status,
    ),
    (
        "GET",
        "/lifecycle/deprecated",
        maintenance::get_lifecycle_deprecated,
    ),
    (
        "POST",
        "/lifecycle/cycle",
        maintenance::post_lifecycle_cycle,
    ),
    (
        "POST",
        "/lifecycle/promote",
        maintenance::post_lifecycle_promote,
    ),
    // ── Namespaces ──────────────────────────────────────────────────
    ("GET", "/namespaces", namespaces::get_namespaces),
    // ── Namespace Rename/Merge (#1181) ──────────────────────────────
    (
        "POST",
        "/namespaces/rename",
        namespaces::post_namespaces_rename,
    ),
    // ── Namespace Delete with explicit strategy (#1181) ─────────────
    (
        "POST",
        "/namespaces/delete",
        namespaces::post_namespaces_delete,
    ),
    // ── Recent (#528) ──────────────────────────────────────────────
    ("GET", "/recent", memory::get_recent),
    // ── Graph Visualization (#408) ───────────────────────────────────
    ("GET", "/graph", graph::get_graph),
    // ── Graph Mutation: Add Edge (#542) ──────────────────────────────
    ("POST", "/graph/edge", graph::post_graph_edge),
    // ── Graph Mutation: Remove Edge (#542) ────────────────────────────
    ("DELETE", "/graph/edge", graph::delete_graph_edge),
    // ── Room Summary ────────────────────────────────────────────────
    ("POST", "/room/summary", rooms::post_room_summary),
    // ── Room Summary Document ────────────────────────────────────────
    (
        "POST",
        "/room/summary-document",
        rooms::post_room_summary_document,
    ),
    // ── Room Consolidation (#1088) ───────────────────────────────────
    ("POST", "/room/consolidate", rooms::post_room_consolidate),
    // ── DEPRECATED: POST /room/document → /room/summary-document (#735)
    ("POST", "/room/document", rooms::post_room_document),
    // ── Get memory by ID ──────────────────────────────────────────
    ("GET", "/memory", memory::get_memory),
    // ── Memory Pin/Unpin (#660) ──────────────────────────────────────
    ("POST", "/memory/pin", memory::post_memory_pin),
    // ── Memory Set Importance (#660) ──────────────────────────────────
    ("POST", "/memory/importance", memory::post_memory_importance),
    // ── Memory Feedback (Trust Scoring) (#718) ────────────────────
    ("POST", "/memory/feedback", memory::post_memory_feedback),
    // ── Update memory by ID (PUT /memory, #659) ──────────────────
    ("PUT", "/memory", memory::put_memory),
    // ── Room Memories (chronological listing — GET /room/memories) ────
    ("GET", "/room/memories", rooms::get_room_memories),
    // ── Room Recall (semantic with optional fallback to chronological) ──
    ("POST", "/room/recall", rooms::post_room_recall),
    // ── Room management endpoints (#395) ────────────────────────────
    ("POST", "/room/create", rooms::post_room_create),
    ("POST", "/room/rename", rooms::post_room_rename),
    ("POST", "/room/update", rooms::post_room_update),
    ("POST", "/room/memory", rooms::post_room_memory),
    ("POST", "/room/memory/move", rooms::post_room_memory_move),
    ("POST", "/room/remember", rooms::post_room_remember),
    ("GET", "/room/list", rooms::get_room_list),
    ("POST", "/room/stats", rooms::post_room_stats),
    // ── Room search (#1704, LAB) ─────────────────────────────────────
    ("POST", "/room/search", rooms::post_room_search),
    // ── Room ↔ Document junction (#689) ──────────────────────────────
    (
        "POST",
        "/room/document/list",
        rooms::post_room_document_list,
    ),
    ("PUT", "/room/document/add", rooms::put_room_document_add),
    (
        "DELETE",
        "/room/document/remove",
        rooms::delete_room_document_remove,
    ),
    ("POST", "/doc/room/list", rooms::post_doc_room_list),
    ("DELETE", "/room/delete", rooms::delete_room_delete),
    // ── Context Summary (#442) ───────────────────────────────────────
    ("POST", "/context", maintenance::post_context),
    // ── Dream Cycle (#442) ─────────────────────────────────────────────
    ("POST", "/dream", maintenance::post_dream),
    // ── Capture queue (#1466) ────────────────────────────────────────
    ("POST", "/capture", capture::post_capture),
    ("GET", "/capture/status", capture::get_capture_status),
    ("POST", "/mcp", mcp::post_mcp),
    // ── Document: Create / Upsert ────────────────────────────────────
    ("POST", "/doc/create", docs::post_doc_create),
    // ── Document: Get ───────────────────────────────────────────────
    ("POST", "/doc/get", docs::post_doc_get),
    // ── Document: Update (partial) ────────────────────────────────
    ("POST", "/doc/update", docs::post_doc_update),
    // ── Document: List ─────────────────────────────────────────────
    ("POST", "/doc/list", docs::post_doc_list),
    // ── Document: Search ────────────────────────────────────────────
    ("POST", "/doc/search", docs::post_doc_search),
    // ── Document: Similar / near-duplicates (#1730, LAB) ─────────────
    ("POST", "/doc/similar", docs::post_doc_similar),
    // ── Skill library: read-only (#1731, LAB) ────────────────────────
    ("POST", "/skill/search", skills::post_skill_search),
    ("POST", "/skill/list", skills::post_skill_list),
    ("POST", "/skill/show", skills::post_skill_show),
    ("POST", "/skill/similar", skills::post_skill_similar),
    // ── Document: Move ───────────────────────────────────────────────
    ("POST", "/doc/move", docs::post_doc_move),
    // ── Document: Delete ─────────────────────────────────────────────
    ("DELETE", "/doc/delete", docs::delete_doc_delete),
    // ── Cross-entity references (#689) ───────────────────────────────
    ("POST", "/memory/doc-refs", memory::post_memory_doc_refs),
    ("POST", "/doc/mem-refs", docs::post_doc_mem_refs),
    // ── Tags: List with counts ───────────────────────────────────────
    ("GET", "/tags", tags::get_tags),
    // ── Tags: Rename ─────────────────────────────────────────────────
    ("POST", "/tags/rename", tags::post_tags_rename),
    // ── Tags: Delete ─────────────────────────────────────────────────
    ("POST", "/tags/delete", tags::post_tags_delete),
    // ── Pin ───────────────────────────────────────────────────────────
    ("POST", "/pin", memory::post_pin),
    // ── Unpin ─────────────────────────────────────────────────────────
    ("POST", "/unpin", memory::post_unpin),
    // ── Provenance chain (#1172) ─────────────────────────────────────
    ("GET", "/provenance", graph::get_provenance),
    // ── Contradiction resolutions ledger (#1172) ────────────────────
    ("GET", "/contradictions", graph::get_contradictions),
    // ── Undo a contradiction resolution (#1172) ─────────────────────
    (
        "POST",
        "/contradictions/undo",
        graph::post_contradictions_undo,
    ),
    // ── Timeline ─────────────────────────────────────────────────────
    ("GET", "/timeline", graph::get_timeline),
    // ── Edges ────────────────────────────────────────────────────────
    ("GET", "/edges", graph::get_edges),
    // ── Extract (LLM fact extraction → store) ────────────────────────
    ("POST", "/extract", maintenance::post_extract),
    // ── Import (JSONL) ──────────────────────────────────────────────
    ("POST", "/import", maintenance::post_import),
    // ── Export (JSONL) ──────────────────────────────────────────────
    ("GET", "/export", maintenance::get_export),
    // ── Prune (maintenance) ───────────────────────────────────────────
    // ── Verify / Repair (index consistency, #1266) ───────────────────
    ("POST", "/verify", maintenance::post_verify),
    ("POST", "/repair", maintenance::post_repair),
    ("POST", "/prune", maintenance::post_prune),
    // ── Consolidate (maintenance) ────────────────────────────────────
    ("POST", "/consolidate", maintenance::post_consolidate),
    (
        "POST",
        "/consolidate/pair",
        maintenance::post_consolidate_pair,
    ),
    // ── Aging (maintenance) ─────────────────────────────────────────
    ("POST", "/aging", maintenance::post_aging),
    // ── Importance (monitoring) ────────────────────────────────────────
    ("POST", "/importance", maintenance::post_importance),
    // ── Orphans (monitoring — read-only) ─────────────────────────────
    ("POST", "/orphans", maintenance::post_orphans),
    // ── Rebuild Backlinks (monitoring) ────────────────────────────────
    (
        "POST",
        "/rebuild-backlinks",
        maintenance::post_rebuild_backlinks,
    ),
];

/// The handler registered for `(method, path)`, if any.
fn handler_for(method: &str, path: &str) -> Option<Handler> {
    HANDLERS
        .iter()
        .find(|(m, p, _)| *m == method && *p == path)
        .map(|(_, _, h)| *h)
}

/// Take the slot a request needs, if it embeds a client string. The body is
/// decoded into the typed request of its route and the CORE answers: the same
/// `DocSimilarQuery::resolve`, `SkillRemoteArgs` and search-mode rules that
/// decide the request give the [`EmbedNeed`](uteke_core::remote_guard::EmbedNeed),
/// so there is no second copy of "which requests embed" here (#1753). A body
/// that does not decode embeds nothing: its handler answers the 400.
///
/// Only LAB routes and the skill read routes are listed: the skill reads were
/// gated before they became CORE (Amendment 5), so their 429 is part of their
/// contract; the memory recall routes are CORE, and a new 429 there would
/// change the CORE contract.
///
/// # Errors
///
/// `Validation` for an oversized draft, `Busy` when the slots are taken.
fn admit_remote_embed(
    gate: &uteke_core::remote_guard::EmbedGate,
    route_path: &str,
    body: &serde_json::Value,
) -> Result<Option<uteke_core::remote_guard::EmbedPermit>, uteke_core::Error> {
    use serde::Deserialize;
    use uteke_core::remote_guard::EmbedNeed;
    use uteke_core::skill_remote::{SkillRemoteArgs, SkillRemoteOp};
    fn skill<'a, R>(body: &'a serde_json::Value) -> Option<SkillRemoteArgs>
    where
        R: Deserialize<'a> + Into<SkillRemoteArgs>,
    {
        R::deserialize(body).ok().map(Into::into)
    }
    match route_path {
        "/doc/similar" => {
            let Ok(req) = DocSimilarRequest::deserialize(body) else {
                return Ok(None);
            };
            match resolve_doc_similar(&req) {
                Ok(query) => gate.admit(query.embed_need()),
                Err(_) => Ok(None),
            }
        }
        "/doc/search" => match DocSearchRequest::deserialize(body) {
            Ok(req) => gate.admit(EmbedNeed::for_doc_search(&req.query, &req.mode)?),
            Err(_) => Ok(None),
        },
        "/skill/search" => match skill::<SkillSearchRequest>(body) {
            Some(args) => gate.admit(args.embed_need(SkillRemoteOp::Search)),
            None => Ok(None),
        },
        "/skill/similar" => match skill::<SkillSimilarRequest>(body) {
            Some(args) => gate.admit(args.embed_need(SkillRemoteOp::Similar)),
            None => Ok(None),
        },
        _ => Ok(None),
    }
}

pub fn route(uteke: &Mutex<Uteke>, ctx: &ReqCtx, req: &mut Request) -> Response<Cursor<Vec<u8>>> {
    let method = req.method().clone();
    let raw_path = req.url().to_string();

    // ── API Versioning (#737): parse /api/vN/ prefix ────────────────────
    let (api_version, path) = match ApiVersion::from_path(&raw_path) {
        Some((ver, stripped)) => (Some(ver), stripped.to_string()),
        None => (None, raw_path.clone()),
    };

    // Route matching uses path-only (without query string).
    // Handler functions still receive the full `path` with query params intact.
    let route_path = path.split('?').next().unwrap_or(&path);

    // DNS-rebinding guard (#1326): runs before everything else, preflight and
    // health included, since a rebinding page can hit any route.
    let host_header = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Host"))
        .map(|h| h.value.as_str().to_string());
    if !ctx.host_guard.allows(host_header.as_deref()) {
        return ctx.error_response_for(req, 403, "Host not allowed");
    }

    // CORS preflight — no auth required
    if method == Method::Options {
        return Response::new(
            StatusCode::from(204),
            ctx.preflight_headers(req),
            Cursor::new(Vec::new()),
            None,
            None,
        );
    }

    // Health endpoint — reachable WITHOUT a token (load balancers, uptime
    // probes), but anonymous callers get a minimal body: version, memory
    // counts, and update info leak the instance fingerprint to scanners (#1252).
    let is_health = matches!((&method, route_path), (Method::Get, "/health"));

    // Authenticate every request; a tokenless health probe degrades to the
    // Anonymous role instead of a 401 so uptime checks keep working.
    let mut health_anonymous = false;
    let auth_role = if !is_health {
        match context::check_auth(req, ctx) {
            Ok(role) => role,
            Err(resp) => return resp,
        }
    } else {
        match context::check_auth(req, ctx) {
            Ok(role) => role,
            Err(_) => {
                health_anonymous = true;
                AuthResult::Anonymous
            }
        }
    };

    // Enforce read-only restriction (#409, #524):
    // ReadOnly tokens can use GET endpoints + read-only POST endpoints.
    // Write operations (POST /remember, POST /forget, etc.) are blocked.
    let read_only = matches!(auth_role, AuthResult::Authenticated(ApiRole::ReadOnly));
    if read_only {
        // The gate is derived from the registry's `writes` flag (#1344): GET
        // plus the POST rows that do not write (semantic search, list,
        // stats). Exact path match avoids prefix-based bypass (/recallfoo).
        if !api_registry::read_only_allows(method.as_str(), &path) {
            return ctx.error_response_for(
                req,
                403,
                "Read-only token cannot perform write operations",
            );
        }
    }

    // The registry is the route table (#1344): a (method, path) without a row
    // is a 404 whatever arms the match below still carries, so a handler
    // cannot be reachable while unregistered (or ungated).
    if api_registry::find(method.as_str(), route_path).is_none() {
        return ctx.error_response_for(req, 404, "Not found");
    }

    // The body of a route that needs a look before the store lock is read ONCE
    // here and kept for its handler (`preread_body`).
    clear_preread_body();
    let peek = if method == Method::Post
        && matches!(
            route_path,
            "/recall"
                | "/remember"
                | "/doc/search"
                | "/doc/similar"
                | "/skill/search"
                | "/skill/similar"
        ) {
        preread_body(req.as_reader())
    } else {
        None
    };

    // #1518: embed the text of a recall or a remember BEFORE the store lock.
    // The embedding is the slow part (a network round trip for a remote
    // backend) and needs no store; it lands in the embedder's cache, so the
    // call under the lock finds it there instead of every request queueing
    // behind one embedding at a time.
    let warmer = ctx
        .embed_warmer
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let (Some(warmer), Some(body)) = (warmer, &peek) {
        // Only text the real call would embed: a recall query as sent, a
        // content after the same validation and privacy filter as a write.
        match route_path {
            "/recall" => {
                if let Some(q) = body.get("query").and_then(|v| v.as_str()) {
                    warmer.warm_query(q);
                }
            }
            "/remember" => {
                if let Some(c) = body.get("content").and_then(|v| v.as_str()) {
                    warmer.warm_content(c);
                }
            }
            _ => {}
        }
    }

    // The LAB routes that embed a client string take their slot BEFORE the
    // store lock (see `ReqCtx::remote_embeds`): a third concurrent one is a
    // 429 at once instead of queueing behind the lock. Whether a request
    // embeds is the core's answer (`admit_remote_embed`); an oversized draft is
    // a 400 first, busy or not. Held until the response is built. The CORE
    // memory routes (`/recall`, `/context`, ...) take no slot: a new 429 there
    // would change the CORE contract.
    let _embed_slot = match peek
        .as_ref()
        .map(|body| admit_remote_embed(&ctx.remote_embeds, route_path, body))
    {
        Some(Err(e)) => {
            let status = if e.class() == uteke_core::ErrorClass::Busy {
                429
            } else {
                400
            };
            return ctx.error_response_for(req, status, e.to_string());
        }
        Some(Ok(slot)) => slot,
        None => None,
    };

    // Lock the Uteke instance for the duration of this request.
    // This serializes requests but prevents data races on the SQLite connection.
    // Future: use rwlock for read-heavy workloads.
    // A handler panic poisons the mutex; recover the guard instead of failing
    // every later request. SQLite transactions roll back on unwind, so the
    // underlying state stays consistent.
    let uteke = uteke.lock().unwrap_or_else(|e| e.into_inner());

    let mut call = Call {
        uteke: &uteke,
        ctx,
        req: &mut *req,
        path: &path,
        api_version,
        health_anonymous,
        read_only,
    };

    let response = match handler_for(method.as_str(), route_path) {
        Some(handler) => handler(&mut call),
        // Unreachable while every registry row has a table row (enforced by the
        // `every_registry_row_has_a_handler` test); kept as a safe fallback.
        None => {
            #[cfg(test)]
            UNHANDLED_ROW.with(|c| c.set(true));
            ctx.error_response_for(req, 404, "Not found")
        }
    };

    // Hand the warm-up handle to the later requests (#1518). It is rebuilt on
    // every request, while the store lock is held, so it never outlives a
    // change of the privacy config or of the embedder.
    *ctx.embed_warmer.lock().unwrap_or_else(|e| e.into_inner()) = uteke.embedding_warmer();
    response
}

// Test probe: set when a registry row reached the match fallback, i.e. it
// has no handler row.
#[cfg(test)]
thread_local! {
    static UNHANDLED_ROW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Helper: validate content for extract/import to prevent abuse.
fn validate_content_size(content: &str, max_bytes: usize) -> Result<(), &'static str> {
    if content.len() > max_bytes {
        Err("Content too large")
    } else {
        Ok(())
    }
}

/// Helper: resolve extraction config with per-request overrides.
fn resolve_extraction_config(
    ctx: &ReqCtx,
    req_model: Option<&str>,
    req_max_facts: Option<usize>,
    req_api_key: Option<&str>,
) -> uteke_core::extraction::ExtractionConfig {
    let base = ctx.extraction_config.clone().unwrap_or_default();
    uteke_core::extraction::ExtractionConfig {
        mode: base.mode,
        model: req_model.map(String::from).unwrap_or(base.model),
        api_key: req_api_key.map(String::from).unwrap_or(base.api_key),
        base_url: base.base_url,
        endpoint_path: base.endpoint_path,
        max_facts: req_max_facts
            .unwrap_or(base.max_facts)
            .min(MAX_EXTRACT_FACTS),
    }
}

/// Add the namespace deprecation `warning` (#1427) to a write response that
/// has no warning field of its own. Nothing is added for the default
/// namespace, so those responses stay byte-identical.
fn with_namespace_warning(
    mut body: serde_json::Value,
    namespace: Option<&str>,
) -> serde_json::Value {
    if let Some(w) = uteke_core::namespace_deprecation::namespace_write_warning(namespace)
        && let Some(obj) = body.as_object_mut()
    {
        obj.insert("warning".into(), serde_json::Value::String(w.to_string()));
    }
    body
}

#[cfg(test)]
mod room_memories_namespace_tests {
    use super::*;
    use tiny_http::TestRequest;

    /// Minimal harness mirroring ContradictionApp: no embedder (CI-safe),
    /// route() called directly (#1288).
    struct RoomMemoriesApp {
        uteke: Mutex<Uteke>,
    }

    impl RoomMemoriesApp {
        fn new() -> Self {
            Self {
                uteke: Mutex::new(
                    Uteke::open_with_backend(":memory:", None)
                        .expect("open in-memory uteke without embedder"),
                ),
            }
        }

        fn call(
            &self,
            method: Method,
            url: &str,
            body: Option<String>,
        ) -> (u16, serde_json::Value) {
            let mut req = match body {
                Some(b) => {
                    let leaked: &'static str = Box::leak(b.into_boxed_str());
                    TestRequest::new()
                        .with_method(method)
                        .with_path(url)
                        .with_body(leaked)
                        .into()
                }
                None => TestRequest::new().with_method(method).with_path(url).into(),
            };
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
            let resp = route(&self.uteke, &ctx, &mut req);
            let status = resp.status_code().0;
            let bytes = resp.into_reader().into_inner();
            let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
            (status, json)
        }
    }

    #[test]
    fn room_memories_namespace_filter_and_param_observable() {
        let app = RoomMemoriesApp::new();

        let body = serde_json::json!({ "room_id": "ns-room", "namespace": "default" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/create", Some(body));
        assert_eq!(status, 200, "{resp}");

        let mut ids: Vec<String> = Vec::new();
        for (ns, author) in [("cmo", "cmo-agent"), ("hermes", "hermes-agent")] {
            let body = serde_json::json!({
                "room_id": "ns-room",
                "content": format!("note from {ns}"),
                "namespace": ns,
                "author": author
            })
            .to_string();
            let (status, resp) = app.call(Method::Post, "/room/remember", Some(body));
            assert_eq!(status, 200, "{resp}");
            ids.push(resp["id"].as_str().expect("memory id").to_string());
        }

        // URL constants for the query-string URLs used below.
        const URL_ALL: &str = "/room/memories?room_id=ns-room";
        const URL_CMO: &str = "/room/memories?room_id=ns-room&namespace=cmo";
        const URL_CMO_OTHER_AUTHOR: &str =
            "/room/memories?room_id=ns-room&namespace=cmo&author=hermes-agent";

        // Unfiltered: cross-namespace default — both entries.
        let (status, resp) = app.call(Method::Get, URL_ALL, None);
        assert_eq!(status, 200, "{resp}");
        let arr = resp.as_array().expect("bare JSON array response");
        assert_eq!(
            arr.len(),
            2,
            "cross-namespace default must return both: {resp}"
        );

        // namespace=cmo → exactly the cmo entry (#1288 — was silently ignored).
        let (status, resp) = app.call(Method::Get, URL_CMO, None);
        assert_eq!(status, 200, "{resp}");
        let arr = resp.as_array().expect("bare JSON array response");
        assert_eq!(arr.len(), 1, "namespace filter must narrow results: {resp}");
        assert_eq!(arr[0]["namespace"], serde_json::json!("cmo"));
        assert_eq!(arr[0]["content"], serde_json::json!("note from cmo"));

        // namespace + author combined.
        let (status, resp) = app.call(Method::Get, URL_CMO_OTHER_AUTHOR, None);
        assert_eq!(status, 200, "{resp}");
        let arr = resp.as_array().expect("bare JSON array response");
        assert!(
            arr.is_empty(),
            "conflicting filters must yield empty: {resp}"
        );
    }
}

#[cfg(test)]
mod room_recall_at_tests {
    use super::*;

    #[test]
    fn room_recall_request_deserializes_at() {
        // Regression for #1082: `at` must be a recognized field, not silently dropped.
        let req: RoomRecallRequest =
            serde_json::from_str(r#"{"room_id":"r1","limit":3,"at":"2020-01-01T00:00:00Z"}"#)
                .expect("at field must deserialize");
        assert_eq!(req.at.as_deref(), Some("2020-01-01T00:00:00Z"));
        assert_eq!(req.room_id, "r1");
        // Omitted → None (backwards compatible)
        let req: RoomRecallRequest =
            serde_json::from_str(r#"{"room_id":"r1"}"#).expect("no-at body must parse");
        assert!(req.at.is_none());
    }

    /// #1076: ConsolidatePairRequest deserialization — happy path + defaults.
    #[test]
    fn consolidate_pair_request_parses() {
        let req: ConsolidatePairRequest =
            serde_json::from_str(r#"{"id_keep":"abc","id_remove":"def","hard":true}"#)
                .expect("pair body must parse");
        assert_eq!(req.id_keep, "abc");
        assert_eq!(req.id_remove, "def");
        assert!(req.hard);

        // hard defaults to false
        let req: ConsolidatePairRequest =
            serde_json::from_str(r#"{"id_keep":"abc","id_remove":"def"}"#).unwrap();
        assert!(!req.hard);

        // missing id_remove → 400 at deserialize
        assert!(serde_json::from_str::<ConsolidatePairRequest>(r#"{"id_keep":"abc"}"#).is_err());
    }

    // ── /graph/edge memory-ID contract (#1180) ─────────────────────────

    use tiny_http::TestRequest;

    struct GraphEdgeApp {
        uteke: Mutex<Uteke>,
    }

    impl GraphEdgeApp {
        fn new() -> Self {
            // No embedder: these endpoints are storage-only, and tests must
            // run in CI builds without the ONNX runtime lib.
            Self {
                uteke: Mutex::new(
                    Uteke::open_with_backend(":memory:", None)
                        .expect("open in-memory uteke without embedder"),
                ),
            }
        }

        fn call(
            &self,
            method: Method,
            url: &str,
            body: Option<String>,
        ) -> (u16, serde_json::Value) {
            let mut req = match body {
                Some(b) => {
                    let leaked: &'static str = Box::leak(b.into_boxed_str());
                    TestRequest::new()
                        .with_method(method)
                        .with_path(url)
                        .with_body(leaked)
                        .into()
                }
                None => TestRequest::new().with_method(method).with_path(url).into(),
            };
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
            let resp = route(&self.uteke, &ctx, &mut req);
            let status = resp.status_code().0;
            let bytes = resp.into_reader().into_inner();
            let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
            (status, json)
        }

        fn remember(&self, content: &str) -> String {
            let body = serde_json::json!({ "content": content }).to_string();
            let (status, resp) = self.call(Method::Post, "/remember", Some(body));
            assert_eq!(status, 200, "remember must succeed: {resp}");
            resp["id"]
                .as_str()
                .unwrap_or_else(|| panic!("remember response must carry id: {resp}"))
                .to_string()
        }

        fn add_edge(&self, source: &str, target: &str) -> (u16, serde_json::Value) {
            let body = serde_json::json!({ "source": source, "target": target }).to_string();
            self.call(Method::Post, "/graph/edge", Some(body))
        }

        fn delete_edge(&self, source: &str, target: &str) -> (u16, serde_json::Value) {
            let url = format!("/graph/edge?source={source}&target={target}");
            self.call(Method::Delete, &url, None)
        }
    }

    #[test]
    fn graph_edge_post_with_memory_ids_returns_ok() {
        let app = GraphEdgeApp::new();
        let id1 = app.remember("Uteke is a local-first memory engine");
        let id2 = app.remember("Corin renders the memory graph");

        let (status, resp) = app.add_edge(&id1, &id2);
        assert_eq!(
            status, 200,
            "valid memory IDs must not 500 (FK mismatch #1180): {resp}"
        );
        assert_eq!(resp["ok"], serde_json::json!(true));
    }

    #[test]
    fn graph_edge_post_resolves_memory_ids_to_nodes() {
        let app = GraphEdgeApp::new();
        let id1 = app.remember("alpha memory");
        let id2 = app.remember("beta memory");

        let (status, resp) = app.add_edge(&id1, &id2);
        assert_eq!(status, 200, "{resp}");

        // POST still reports the graph-node ids it created (#1180)...
        assert!(resp["source_node"].as_str().is_some());
        assert!(resp["target_node"].as_str().is_some());

        // ...but GET /graph keys nodes by MEMORY id (#1366) so a viewer can
        // open them, and keeps `memory_id` for clients that map back.
        let (_, graph) = app.call(Method::Get, "/graph", None);
        let nodes = graph["nodes"].as_array().expect("nodes array");
        for (id, text) in [(&id1, "alpha memory"), (&id2, "beta memory")] {
            assert!(
                nodes.iter().any(|n| n["id"] == serde_json::json!(id)
                    && n["memory_id"] == serde_json::json!(id)
                    && n["label"].as_str().is_some_and(|l| l.starts_with(text))),
                "node for memory {id} missing: {graph}"
            );
        }

        // The edge is visible with both long and short endpoint names.
        let edges = graph["edges"].as_array().expect("edges array");
        assert!(
            edges
                .iter()
                .any(|e| e["source_id"] == serde_json::json!(id1)
                    && e["target_id"] == serde_json::json!(id2)
                    && e["source"] == serde_json::json!(id1)
                    && e["target"] == serde_json::json!(id2)
                    && e["relation"] == serde_json::json!("related")),
            "edge must appear in GET /graph: {graph}"
        );
        assert_eq!(graph["truncated"], serde_json::json!(false));
    }

    #[test]
    fn graph_node_id_and_limit_query_params() {
        let app = GraphEdgeApp::new();
        let a = app.remember("hub memory");
        let b = app.remember("spoke one");
        let c = app.remember("spoke two");
        let d = app.remember("elsewhere one");
        let e = app.remember("elsewhere two");
        for (s, t) in [(&a, &b), (&a, &c), (&d, &e)] {
            let (status, resp) = app.add_edge(s, t);
            assert_eq!(status, 200, "{resp}");
        }

        let hood_url = format!("/graph?node_id={a}");
        let (_, hood) = app.call(Method::Get, &hood_url, None);
        let touching: Vec<&serde_json::Value> = hood["edges"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["relation"] == serde_json::json!("related"))
            .collect();
        assert!(
            touching
                .iter()
                .all(|e| e["source"] == serde_json::json!(a) || e["target"] == serde_json::json!(a)),
            "node_id must restrict to that memory's edges: {hood}"
        );
        assert!(touching.len() >= 2, "{hood}");

        let capped_url = "/graph?limit=1";
        let (_, capped) = app.call(Method::Get, capped_url, None);
        assert_eq!(capped["edges"].as_array().unwrap().len(), 1, "{capped}");
        assert_eq!(capped["truncated"], serde_json::json!(true));
    }

    #[test]
    fn graph_edge_post_accepts_graph_node_ids_too() {
        let app = GraphEdgeApp::new();
        let id1 = app.remember("source memory");
        let id2 = app.remember("target memory");

        let (_, first) = app.add_edge(&id1, &id2);
        let src_node = first["source_node"].as_str().unwrap().to_string();

        // A client holding IDs from GET /graph must still be able to link a
        // graph node directly (e.g. entity nodes without a memory link).
        let (status, resp) = app.add_edge(&src_node, &id2);
        assert_eq!(status, 200, "node IDs must stay accepted: {resp}");
    }

    #[test]
    fn graph_edge_post_with_unknown_memory_returns_404() {
        let app = GraphEdgeApp::new();
        let ghost1 = "00000000-0000-4000-8000-000000000000";
        let ghost2 = "11111111-1111-4111-8111-111111111111";

        let (status, resp) = app.add_edge(ghost1, ghost2);
        assert_eq!(status, 404, "unknown source must 404: {resp}");
    }

    #[test]
    fn graph_edge_post_self_loop_rejected() {
        let app = GraphEdgeApp::new();
        let id1 = app.remember("self loop probe");

        let (status, _) = app.add_edge(&id1, &id1);
        assert_eq!(status, 400, "self-loop must stay rejected");
    }

    #[test]
    fn graph_edge_delete_accepts_memory_ids() {
        let app = GraphEdgeApp::new();
        let id1 = app.remember("edge delete probe a");
        let id2 = app.remember("edge delete probe b");

        let (status, resp) = app.add_edge(&id1, &id2);
        assert_eq!(status, 200, "{resp}");

        // DELETE with the same memory IDs must resolve back to the nodes.
        let (status, resp) = app.delete_edge(&id1, &id2);
        assert_eq!(status, 200, "delete by memory IDs: {resp}");
        assert_eq!(resp["ok"], serde_json::json!(true));

        // Second delete: edge gone → 404, not 500.
        let (status, resp) = app.delete_edge(&id1, &id2);
        assert_eq!(status, 404, "deleting a removed edge must 404: {resp}");
    }

    #[test]
    fn graph_edge_delete_accepts_node_ids_and_unknown_ids() {
        let app = GraphEdgeApp::new();
        let id1 = app.remember("node id delete probe a");
        let id2 = app.remember("node id delete probe b");

        let (_, resp) = app.add_edge(&id1, &id2);
        let src_node = resp["source_node"].as_str().unwrap().to_string();
        let tgt_node = resp["target_node"].as_str().unwrap().to_string();

        // Node IDs (from GET /graph payloads) must keep working.
        let (status, resp) = app.delete_edge(&src_node, &tgt_node);
        assert_eq!(status, 200, "delete by node IDs: {resp}");

        // Fully unknown IDs must 404 — never 500.
        let (status, resp) = app.delete_edge("ghost-a", "ghost-b");
        assert_eq!(status, 404, "unknown IDs must 404: {resp}");
    }

    #[test]
    fn graph_edge_delete_requires_both_params() {
        let app = GraphEdgeApp::new();
        let url = "/graph/edge?source=only-one";
        let (status, _) = app.call(Method::Delete, url, None);
        assert_eq!(status, 400, "missing target param must 400");
    }

    // ── /graph/edge provenance target (#1846) ─────────────────────────

    impl GraphEdgeApp {
        /// A stored document (no embedder needed); returns its id.
        fn doc(&self, slug: &str) -> String {
            let uteke = self.uteke.lock().unwrap();
            uteke_core::test_support::doc_upsert_unembedded(&uteke, slug, "document body")
        }

        fn post_edge(&self, body: serde_json::Value) -> (u16, serde_json::Value) {
            self.call(Method::Post, "/graph/edge", Some(body.to_string()))
        }

        /// `DELETE /graph/edge` with more query parameters appended.
        fn delete_edge_with(
            &self,
            source: &str,
            target: &str,
            extra: &str,
        ) -> (u16, serde_json::Value) {
            let url = format!("/graph/edge?source={source}&target={target}{extra}");
            self.call(Method::Delete, &url, None)
        }

        fn provenance_edges(&self, memory: &str) -> usize {
            self.uteke
                .lock()
                .unwrap()
                .memory_document_edges(memory)
                .unwrap()
                .len()
        }
    }

    #[test]
    fn graph_edge_post_with_document_target_persists_and_names_it() {
        let app = GraphEdgeApp::new();
        let id = app.remember("staging-2 is the deploy target");
        let doc = app.doc("deploy-guide");

        let (status, resp) = app.post_edge(serde_json::json!({
            "source": id, "target": doc, "target_kind": "document"
        }));
        assert_eq!(status, 200, "{resp}");
        assert_eq!(
            resp,
            serde_json::json!({
                "ok": true,
                "target_kind": "document",
                "memory_id": id,
                "document_id": doc,
                "edge_type": "derived_from",
            })
        );
        let stored = app
            .uteke
            .lock()
            .unwrap()
            .memory_document_edges(&id)
            .unwrap();
        assert_eq!(stored.len(), 1, "persisted exactly once");
        assert_eq!(stored[0].document_id, doc);
        assert_eq!(stored[0].edge_type, "derived_from");

        // A second POST of the same edge is a no-op that still answers 200.
        let (status, again) = app.post_edge(serde_json::json!({
            "source": id, "target": doc, "target_kind": "document"
        }));
        assert_eq!(status, 200, "{again}");
        assert_eq!(again, resp);
        assert_eq!(app.provenance_edges(&id), 1);
    }

    #[test]
    fn graph_edge_post_accepts_a_document_slug_and_shows_it_in_the_graph() {
        let app = GraphEdgeApp::new();
        let id = app.remember("linked through a slug");
        let doc = app.doc("by-slug-doc");

        let (status, resp) = app.post_edge(serde_json::json!({
            "source": id,
            "target": "by-slug-doc",
            "target_kind": "document",
            "edge_type": "extracted_from",
        }));
        assert_eq!(status, 200, "{resp}");
        // The response names the id the slug resolved to.
        assert_eq!(resp["document_id"], serde_json::json!(doc));
        assert_eq!(resp["edge_type"], serde_json::json!("extracted_from"));

        let (_, graph) = app.call(Method::Get, "/graph", None);
        assert!(
            graph["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["id"] == serde_json::json!(doc)
                    && n["entity_type"] == serde_json::json!("document")
                    && n["memory_id"].is_null()),
            "the document is a node: {graph}"
        );
        assert!(
            graph["edges"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["source_id"] == serde_json::json!(id)
                    && e["target_id"] == serde_json::json!(doc)
                    && e["relation"] == serde_json::json!("extracted_from")),
            "the provenance edge is drawn: {graph}"
        );
    }

    #[test]
    fn graph_edge_post_with_document_target_returns_404_for_unknown_ends() {
        let app = GraphEdgeApp::new();
        let id = app.remember("known memory");
        let doc = app.doc("known-doc");
        let ghost = "00000000-0000-4000-8000-000000000000";

        let (status, resp) = app.post_edge(serde_json::json!({
            "source": id, "target": "no-such-doc", "target_kind": "document"
        }));
        assert_eq!(status, 404, "unknown document: {resp}");
        let (status, resp) = app.post_edge(serde_json::json!({
            "source": ghost, "target": doc, "target_kind": "document"
        }));
        assert_eq!(status, 404, "unknown memory: {resp}");
        assert_eq!(
            app.provenance_edges(&id),
            0,
            "a refused POST writes nothing"
        );
    }

    #[test]
    fn graph_edge_post_rejects_an_unknown_target_kind() {
        let app = GraphEdgeApp::new();
        let id = app.remember("target kind probe");
        let (status, resp) = app.post_edge(serde_json::json!({
            "source": id, "target": id, "target_kind": "banana"
        }));
        assert_eq!(status, 400, "{resp}");
    }

    /// #1846 keeps the memory-to-memory contract: without `target_kind`, or
    /// with `memory`, the request and the response are what they were, and a
    /// document id is never taken for one.
    #[test]
    fn graph_edge_post_memory_target_is_unchanged() {
        let app = GraphEdgeApp::new();
        let id1 = app.remember("unchanged a");
        let id2 = app.remember("unchanged b");

        let (status, omitted) = app.post_edge(serde_json::json!({ "source": id1, "target": id2 }));
        assert_eq!(status, 200, "{omitted}");
        let (status, explicit) = app.post_edge(serde_json::json!({
            "source": id1, "target": id2, "target_kind": "memory"
        }));
        assert_eq!(status, 200, "{explicit}");
        assert_eq!(
            omitted, explicit,
            "an explicit `memory` is the same request as an omitted kind"
        );
        let keys: std::collections::BTreeSet<String> =
            omitted.as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            keys.into_iter().collect::<Vec<_>>(),
            ["ok", "source_node", "target_node"],
            "no new field in the memory-to-memory response"
        );

        let doc = app.doc("not-inferred-doc");
        let (status, resp) = app.post_edge(serde_json::json!({ "source": id1, "target": doc }));
        assert_eq!(status, 404, "a document id is not inferred: {resp}");
        assert_eq!(app.provenance_edges(&id1), 0);
    }

    #[test]
    fn graph_edge_delete_removes_a_provenance_edge() {
        let app = GraphEdgeApp::new();
        let id = app.remember("provenance delete probe");
        let doc = app.doc("delete-me-doc");
        let (_, resp) = app.post_edge(serde_json::json!({
            "source": id, "target": doc, "target_kind": "document"
        }));
        assert_eq!(resp["ok"], serde_json::json!(true));

        // Without target_kind the pair is looked up among the graph edges only.
        let (status, _) = app.delete_edge(&id, &doc);
        assert_eq!(
            status, 404,
            "the memory path leaves a provenance edge alone"
        );
        assert_eq!(app.provenance_edges(&id), 1);

        // With it the edge goes, by document id or by slug; then it is gone.
        let (status, resp) = app.delete_edge_with(&id, &doc, "&target_kind=document");
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp, serde_json::json!({"ok": true}));
        assert_eq!(app.provenance_edges(&id), 0);
        let (status, _) = app.delete_edge_with(&id, "delete-me-doc", "&target_kind=document");
        assert_eq!(status, 404, "deleting a removed edge must 404");

        let (status, _) = app.delete_edge_with(&id, &doc, "&target_kind=banana");
        assert_eq!(status, 400, "an unknown target_kind must 400");
    }

    #[test]
    fn deleting_the_document_removes_its_provenance_edges() {
        let app = GraphEdgeApp::new();
        let id = app.remember("cascade probe");
        let doc = app.doc("vanishing-doc");
        let (status, resp) = app.post_edge(serde_json::json!({
            "source": id, "target": doc, "target_kind": "document"
        }));
        assert_eq!(status, 200, "{resp}");

        let (status, resp) = app.call(Method::Delete, "/doc/delete?slug=vanishing-doc", None);
        assert_eq!(status, 200, "{resp}");
        assert_eq!(app.provenance_edges(&id), 0, "no orphan rows");
        let (_, graph) = app.call(Method::Get, "/graph", None);
        assert!(
            !graph["edges"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["target_id"] == serde_json::json!(doc)),
            "the edge to the deleted document is gone: {graph}"
        );
    }

    // ── Namespace management API (#1181) ───────────────────────────────

    struct NamespaceApp {
        uteke: Mutex<Uteke>,
    }

    impl NamespaceApp {
        fn new() -> Self {
            Self {
                uteke: Mutex::new(
                    Uteke::open_with_backend(":memory:", None)
                        .expect("open in-memory uteke without embedder"),
                ),
            }
        }

        fn call(
            &self,
            method: Method,
            url: &str,
            body: Option<String>,
        ) -> (u16, serde_json::Value) {
            let mut req = match body {
                Some(b) => {
                    let leaked: &'static str = Box::leak(b.into_boxed_str());
                    TestRequest::new()
                        .with_method(method)
                        .with_path(url)
                        .with_body(leaked)
                        .into()
                }
                None => TestRequest::new().with_method(method).with_path(url).into(),
            };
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
            let resp = route(&self.uteke, &ctx, &mut req);
            let status = resp.status_code().0;
            let bytes = resp.into_reader().into_inner();
            let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
            (status, json)
        }

        fn remember_in(&self, content: &str, namespace: &str) -> String {
            let body =
                serde_json::json!({ "content": content, "namespace": namespace }).to_string();
            let (status, resp) = self.call(Method::Post, "/remember", Some(body));
            assert_eq!(status, 200, "remember must succeed: {resp}");
            resp["id"].as_str().expect("id").to_string()
        }
    }

    #[test]
    fn namespace_put_memory_moves_namespace() {
        let app = NamespaceApp::new();
        let id = app.remember_in("to be moved", "alpha");

        let body = serde_json::json!({ "id": id, "namespace": "beta" }).to_string();
        let (status, resp) = app.call(Method::Put, "/memory", Some(body));
        assert_eq!(status, 200, "PUT with namespace must succeed: {resp}");

        // The move is visible via GET /memory.
        let get_url = format!("/memory?id={id}");
        let (status, resp) = app.call(Method::Get, &get_url, None);
        assert_eq!(status, 200);
        assert_eq!(resp["namespace"], serde_json::json!("beta"));

        // The old name vanishes from listings (derived view).
        let (_, list) = app.call(Method::Get, "/namespaces", None);
        let names: Vec<&str> = list
            .as_array()
            .expect("namespaces array")
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert!(!names.contains(&"alpha"), "old namespace gone: {list:?}");
        assert!(names.contains(&"beta"), "{list:?}");
    }

    #[test]
    fn namespace_rename_and_merge_endpoint() {
        let app = NamespaceApp::new();
        app.remember_in("one", "old");
        app.remember_in("two", "old");
        app.remember_in("three", "existing");

        let body = serde_json::json!({ "from": "old", "to": "existing" }).to_string();
        let (status, resp) = app.call(Method::Post, "/namespaces/rename", Some(body));
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["moved"], serde_json::json!(2));
        assert_eq!(resp["target_existed"], serde_json::json!(true));
        assert_eq!(resp["from"], serde_json::json!("old"));
        assert_eq!(resp["to"], serde_json::json!("existing"));
    }

    #[test]
    fn namespace_delete_refuse_returns_409() {
        let app = NamespaceApp::new();
        app.remember_in("keep me", "busy");

        let body = serde_json::json!({ "name": "busy" }).to_string();
        let (status, resp) = app.call(Method::Post, "/namespaces/delete", Some(body));
        assert_eq!(
            status, 409,
            "refuse on non-empty namespace must 409: {resp}"
        );
        assert!(
            resp["error"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase()
                .contains("refus")
        );
    }

    #[test]
    fn room_rename_update_move_endpoints_roundtrip() {
        let app = NamespaceApp::new();

        // Create rooms + one room memory.
        let body = serde_json::json!({ "room_id": "ws", "namespace": "default" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/create", Some(body));
        assert_eq!(status, 200, "{resp}");
        let body = serde_json::json!({ "room_id": "ws-3", "namespace": "default" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/create", Some(body));
        assert_eq!(status, 200, "{resp}");

        let body = serde_json::json!({
            "content": "room note",
            "tags": [],
            "room_id": "ws",
            "author": "tester"
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/room/remember", Some(body));
        assert_eq!(status, 200, "{resp}");
        let memory_id = resp["id"].as_str().expect("memory id").to_string();

        // Rename ws → ws-2.
        let body = serde_json::json!({ "from": "ws", "to": "ws-2" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/rename", Some(body));
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["renamed"], serde_json::json!("ws"));
        assert_eq!(resp["room"]["id"], serde_json::json!("ws-2"));

        // Update title/description on ws-2.
        let body = serde_json::json!({
            "room_id": "ws-2",
            "title": "Workspace",
            "description": "Renamed workspace"
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/room/update", Some(body));
        assert_eq!(status, 200, "{resp}");
        assert_eq!(
            resp["room"]["description"],
            serde_json::json!("Renamed workspace")
        );

        // Move the memory ws-2 → ws-3.
        let body = serde_json::json!({
            "memory_id": memory_id,
            "from_room": "ws-2",
            "to_room": "ws-3"
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/room/memory/move", Some(body.clone()));
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["moved"], serde_json::json!(memory_id));

        // Moving again → 404 (no link left in source).
        let (status, resp) = app.call(Method::Post, "/room/memory/move", Some(body));
        assert_eq!(status, 404, "{resp}");
        assert!(
            resp["error"]
                .as_str()
                .unwrap_or_default()
                .contains("no link")
        );
    }

    /// #1714: the id a room had before a rename keeps working over HTTP, and
    /// the responses name the canonical room.
    #[test]
    fn a_renamed_rooms_old_id_still_works_and_answers_with_the_canonical_id() {
        let app = NamespaceApp::new();
        let body = serde_json::json!({ "room_id": "old-name", "namespace": "default" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/create", Some(body));
        assert_eq!(status, 200, "{resp}");
        let body = serde_json::json!({ "from": "old-name", "to": "new-name" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/rename", Some(body));
        assert_eq!(status, 200, "{resp}");

        // A write through the old id lands in the renamed room and says so.
        let body = serde_json::json!({
            "content": "written through the old id",
            "tags": [],
            "room_id": "old-name",
            "author": "tester"
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/room/remember", Some(body));
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["room_id"], serde_json::json!("new-name"), "{resp}");

        // The room listing shows the renamed room once; stats work by either id.
        for id in ["old-name", "new-name"] {
            let body = serde_json::json!({ "room_id": id }).to_string();
            let (status, resp) = app.call(Method::Post, "/room/stats", Some(body));
            assert_eq!(status, 200, "{id}: {resp}");
            assert_eq!(
                resp["room_id"],
                serde_json::json!("new-name"),
                "{id}: {resp}"
            );
            assert_eq!(resp["memory_count"], serde_json::json!(1), "{id}: {resp}");
        }

        // A new room cannot take the old id.
        let body = serde_json::json!({ "room_id": "old-name", "namespace": "default" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/create", Some(body));
        assert_ne!(status, 200, "{resp}");
    }

    /// #1715 stage 1: an id outside `category:title` is accepted with a warning
    /// on create and rename; a conventional id, any custom category included, is
    /// not warned, and reads never warn.
    #[test]
    fn room_create_and_rename_warn_about_an_id_outside_category_title() {
        let app = NamespaceApp::new();
        let create = |id: &str| {
            let body = serde_json::json!({ "room_id": id, "namespace": "default" }).to_string();
            app.call(Method::Post, "/room/create", Some(body))
        };
        let (status, resp) = create("plain-room");
        assert_eq!(status, 200, "{resp}");
        let warnings = resp["warnings"].as_array().expect("warnings array");
        assert_eq!(warnings.len(), 1, "{resp}");
        assert!(
            warnings[0].as_str().unwrap().contains("category:title"),
            "{resp}"
        );
        assert_eq!(resp["created"], serde_json::json!("plain-room"));

        for id in ["project:uteke", "lab:custom"] {
            let (status, resp) = create(id);
            assert_eq!(status, 200, "{resp}");
            assert!(resp.get("warnings").is_none(), "{id}: {resp}");
        }

        // Renaming to a non-conventional id warns; to a conventional one does not.
        let body = serde_json::json!({ "from": "project:uteke", "to": "uteke-main" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/rename", Some(body));
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["warnings"].as_array().map(Vec::len), Some(1), "{resp}");
        let body =
            serde_json::json!({ "from": "uteke-main", "to": "project:uteke-main" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/rename", Some(body));
        assert_eq!(status, 200, "{resp}");
        assert!(resp.get("warnings").is_none(), "{resp}");

        // Reads and existing rooms are never warned.
        let body = serde_json::json!({ "room_id": "plain-room" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/stats", Some(body));
        assert_eq!(status, 200, "{resp}");
        assert!(resp.get("warnings").is_none(), "{resp}");
    }

    /// #1715 stage 1: a room auto-created by `POST /room/remember` outside
    /// `category:title` carries the same `warnings` entry as `POST /room/create`;
    /// an existing room and a conventional new id carry none.
    #[test]
    fn a_room_auto_created_by_a_write_warns_outside_category_title() {
        let app = NamespaceApp::new();
        let room_remember = |room: &str, content: &str| {
            let body =
                serde_json::json!({ "content": content, "tags": [], "room_id": room }).to_string();
            app.call(Method::Post, "/room/remember", Some(body))
        };
        let (status, resp) = room_remember("auto-room", "first note in auto room");
        assert_eq!(status, 200, "{resp}");
        assert_eq!(
            resp["warnings"],
            serde_json::json!([uteke_core::room_naming::room_id_warning("auto-room").unwrap()]),
            "{resp}"
        );
        let (status, resp) = room_remember("auto-room", "second note in auto room");
        assert_eq!(status, 200, "{resp}");
        assert!(resp.get("warnings").is_none(), "existing room: {resp}");
        let (status, resp) = room_remember("project:auto", "note in conventional room");
        assert_eq!(status, 200, "{resp}");
        assert!(resp.get("warnings").is_none(), "{resp}");
    }

    /// #1715 stage 3 (off by default): with `[rooms] require_category_title`
    /// on, a new room id outside `category:title` is a 400 `invalid_room_id`
    /// on create, rename and room remember; a legacy room still takes writes.
    #[test]
    fn required_room_id_shape_is_a_400_invalid_room_id() {
        let app = NamespaceApp::new();
        let call = |path: &str, body: serde_json::Value| {
            app.call(Method::Post, path, Some(body.to_string()))
        };
        let (status, _) = call("/room/create", serde_json::json!({ "room_id": "legacy" }));
        assert_eq!(status, 200);
        app.uteke.lock().unwrap().set_room_naming_settings(
            uteke_core::room_naming::RoomNamingSettings {
                require_category_title: true,
            },
        );
        let expect_invalid = |(status, resp): (u16, serde_json::Value), id: &str| {
            assert_eq!(status, 400, "{resp}");
            assert_eq!(resp["error"], "invalid_room_id", "{resp}");
            assert_eq!(resp["room_id"], id, "{resp}");
            assert!(
                resp["message"].as_str().unwrap().contains("category:title"),
                "{resp}"
            );
        };
        expect_invalid(
            call("/room/create", serde_json::json!({ "room_id": "plain" })),
            "plain",
        );
        expect_invalid(
            call(
                "/room/rename",
                serde_json::json!({ "from": "legacy", "to": "still-plain" }),
            ),
            "still-plain",
        );
        expect_invalid(
            call(
                "/room/remember",
                serde_json::json!({ "room_id": "fresh-plain", "content": "refused note" }),
            ),
            "fresh-plain",
        );
        let (status, resp) = call(
            "/room/remember",
            serde_json::json!({ "room_id": "legacy", "content": "legacy note" }),
        );
        assert_eq!(status, 200, "{resp}");
        let (status, resp) = call("/room/create", serde_json::json!({ "room_id": "ops:ok" }));
        assert_eq!(status, 200, "{resp}");
        assert!(resp.get("warnings").is_none(), "{resp}");
    }

    #[test]
    fn room_update_missing_room_returns_404() {
        let app = NamespaceApp::new();
        let body = serde_json::json!({ "room_id": "ghost", "title": "x" }).to_string();
        let (status, resp) = app.call(Method::Post, "/room/update", Some(body));
        assert_eq!(status, 404, "{resp}");
    }

    #[test]
    fn namespace_delete_merge_removes_namespace() {
        let app = NamespaceApp::new();
        app.remember_in("m one", "doomed");
        app.remember_in("m two", "doomed");

        let body = serde_json::json!({ "name": "doomed", "strategy": "merge", "target": "safe" })
            .to_string();
        let (status, resp) = app.call(Method::Post, "/namespaces/delete", Some(body));
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["affected"], serde_json::json!(2));
        assert_eq!(resp["empty"], serde_json::json!(true));

        let (_, list) = app.call(Method::Get, "/namespaces", None);
        let names: Vec<&str> = list
            .as_array()
            .expect("namespaces array")
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert!(!names.contains(&"doomed"), "{list:?}");
        assert!(names.contains(&"safe"), "{list:?}");
    }

    #[test]
    fn namespace_with_counts_reports_lifecycle_split() {
        let app = NamespaceApp::new();
        let id = app.remember_in("ghost food", "ghosted");
        let _ = id;
        let body = serde_json::json!({ "name": "ghosted", "strategy": "deprecate" }).to_string();
        let (status, resp) = app.call(Method::Post, "/namespaces/delete", Some(body));
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["affected"], serde_json::json!(1));
        assert_eq!(resp["empty"], serde_json::json!(false));

        let counts_url = "/namespaces?with_counts=true";
        let (_, counts) = app.call(Method::Get, counts_url, None);
        let arr = counts.as_array().expect("counts array");
        let ghost = arr
            .iter()
            .find(|n| n["name"] == serde_json::json!("ghosted"))
            .expect("ghost namespace stays listed");
        assert_eq!(ghost["active"], serde_json::json!(0));
        assert_eq!(ghost["deprecated"], serde_json::json!(1));
        assert_eq!(ghost["count"], serde_json::json!(1));
    }

    // ── Provenance API (#1172) ─────────────────────────────────────────

    #[test]
    fn provenance_endpoint_reports_chain_and_hash() {
        let app = NamespaceApp::new();
        let id = app.remember_in("provenance surface probe", "audit");

        let get_url = format!("/provenance?id={id}");
        let (status, report) = app.call(Method::Get, &get_url, None);
        assert_eq!(status, 200, "{report}");
        assert_eq!(report["id"], serde_json::json!(id));
        assert_eq!(report["namespace"], serde_json::json!("audit"));
        assert_eq!(report["author_type"], serde_json::json!("agent"));
        assert_eq!(report["trust_tier"], serde_json::json!("agent"));
        assert_eq!(report["source_hash"], report["content_hash_now"]);
        let events = report["events"].as_array().expect("events array");
        assert!(
            events
                .iter()
                .any(|e| e["event_type"] == serde_json::json!("created")),
            "created event must be in the chain: {report}"
        );

        // Unknown ID → 404.
        let (status, _) = app.call(
            Method::Get,
            "/provenance?id=00000000-0000-4000-8000-000000000000",
            None,
        );
        assert_eq!(status, 404);

        // Missing param → 400.
        let (status, _) = app.call(Method::Get, "/provenance", None);
        assert_eq!(status, 400);
    }
}

// ── Contradiction ledger API (#1172 Fase 2) ─────────────────────────

#[cfg(test)]
mod contradiction_api_tests {
    use super::*;
    use tiny_http::TestRequest;

    struct ContradictionApp {
        uteke: Mutex<Uteke>,
    }

    impl ContradictionApp {
        fn new() -> Self {
            // No embedder: storage-only endpoints, CI-safe without ONNX.
            Self {
                uteke: Mutex::new(
                    Uteke::open_with_backend(":memory:", None)
                        .expect("open in-memory uteke without embedder"),
                ),
            }
        }

        fn call(
            &self,
            method: Method,
            url: &str,
            body: Option<String>,
        ) -> (u16, serde_json::Value) {
            let mut req = match body {
                Some(b) => {
                    let leaked: &'static str = Box::leak(b.into_boxed_str());
                    TestRequest::new()
                        .with_method(method)
                        .with_path(url)
                        .with_body(leaked)
                        .into()
                }
                None => TestRequest::new().with_method(method).with_path(url).into(),
            };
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
            let resp = route(&self.uteke, &ctx, &mut req);
            let status = resp.status_code().0;
            let bytes = resp.into_reader().into_inner();
            let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
            (status, json)
        }

        fn remember_in(&self, content: &str, namespace: &str) -> String {
            let body =
                serde_json::json!({ "content": content, "namespace": namespace }).to_string();
            let (status, resp) = self.call(Method::Post, "/remember", Some(body));
            assert_eq!(status, 200, "remember must succeed: {resp}");
            resp["id"]
                .as_str()
                .unwrap_or_else(|| panic!("remember response must carry id: {resp}"))
                .to_string()
        }

        fn supersede(&self, old: &str, new: &str) {
            // Setup via the core API — the server has no supersede route;
            // the surfaces under test are the ledger + undo endpoints.
            self.uteke
                .lock()
                .expect("poisoned mutex")
                .supersede(old, new, None)
                .expect("supersede must succeed");
        }
    }

    #[test]
    fn ledger_lists_superseded_and_undo_restores() {
        let app = ContradictionApp::new();
        let old = app.remember_in("deploy target is VM-1", "ops");
        let new = app.remember_in("deploy target is VM-2", "ops");
        app.supersede(&old, &new);

        let list_url = "/contradictions?namespace=ops";
        let (status, ledger) = app.call(Method::Get, list_url, None);
        assert_eq!(status, 200, "{ledger}");
        let entries = ledger.as_array().expect("ledger array");
        assert_eq!(
            entries.len(),
            1,
            "one supersession must be listed: {ledger}"
        );
        assert_eq!(entries[0]["id"], serde_json::json!(old));
        let reason = entries[0]["deprecate_reason"].as_str().unwrap_or("");
        assert!(
            reason.contains("superseded"),
            "reason must mention superseded: {reason}"
        );

        // Undo via POST body.
        let undo_body = serde_json::json!({ "id": old }).to_string();
        let (status, resp) = app.call(Method::Post, "/contradictions/undo", Some(undo_body));
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["undone"], serde_json::json!(true));
        assert_eq!(resp["restored"], serde_json::json!(old));
        assert_eq!(resp["was_superseded_by"], serde_json::json!(new));

        // Ledger is clean after the undo.
        let (status, ledger) = app.call(Method::Get, list_url, None);
        assert_eq!(status, 200);
        assert_eq!(
            ledger.as_array().expect("ledger array").len(),
            0,
            "undo must clear the ledger: {ledger}"
        );
    }

    #[test]
    fn undo_unknown_supersession_is_404() {
        let app = ContradictionApp::new();
        let id = app.remember_in("never superseded", "ops");

        let body = serde_json::json!({ "id": id }).to_string();
        let (status, resp) = app.call(Method::Post, "/contradictions/undo", Some(body));
        assert_eq!(status, 404, "undo without a supersession must 404: {resp}");

        // Malformed body → 400.
        let (status, _) = app.call(
            Method::Post,
            "/contradictions/undo",
            Some("not-json".into()),
        );
        assert_eq!(status, 400);
    }
}

// ── Explain recall API (#1160) ──────────────────────────────────────

#[cfg(test)]
mod pack_recall_api_tests {
    //! #1281 Phase 1: `pack` recall returns a budgeted ContextPack envelope.
    use super::*;
    use tiny_http::TestRequest;

    struct PackApp {
        uteke: Mutex<Uteke>,
    }

    impl PackApp {
        fn new() -> Self {
            // No embedder: tests use the fts5 strategy, which needs no
            // query embedding (CI-safe without ONNX).
            Self {
                uteke: Mutex::new(
                    Uteke::open_with_backend(":memory:", None)
                        .expect("open in-memory uteke without embedder"),
                ),
            }
        }

        fn call(
            &self,
            method: Method,
            url: &str,
            body: Option<String>,
        ) -> (u16, serde_json::Value) {
            let mut req = match body {
                Some(b) => {
                    let leaked: &'static str = Box::leak(b.into_boxed_str());
                    TestRequest::new()
                        .with_method(method)
                        .with_path(url)
                        .with_body(leaked)
                        .into()
                }
                None => TestRequest::new().with_method(method).with_path(url).into(),
            };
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
            let resp = route(&self.uteke, &ctx, &mut req);
            let status = resp.status_code().0;
            let bytes = resp.into_reader().into_inner();
            let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
            (status, json)
        }

        fn remember_in(&self, content: &str, namespace: &str) -> String {
            let body =
                serde_json::json!({ "content": content, "namespace": namespace }).to_string();
            let (status, resp) = self.call(Method::Post, "/remember", Some(body));
            assert_eq!(status, 200, "remember must succeed: {resp}");
            resp["id"]
                .as_str()
                .unwrap_or_else(|| panic!("remember response must carry id: {resp}"))
                .to_string()
        }
    }

    #[test]
    fn pack_returns_envelope_honours_budget_and_excludes() {
        let app = PackApp::new();
        let fox_id = app.remember_in("The quick brown fox jumps over the lazy dog", "pack-ns");
        app.remember_in(
            "Completely unrelated content about gardening tools",
            "pack-ns",
        );

        // Normal pack: envelope shape with a generous budget.
        let body = serde_json::json!({
            "query": "quick brown fox",
            "limit": 5,
            "namespace": "pack-ns",
            "strategy": "fts5",
            "pack": true,
            "budget_chars": 10000
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/recall", Some(body));
        assert_eq!(status, 200, "{resp}");
        assert!(
            resp["selected"].is_array(),
            "pack must carry selected: {resp}"
        );
        assert!(
            !resp["selected"].as_array().unwrap().is_empty(),
            "fts5 must find the fox"
        );
        assert_eq!(resp["budget_chars"], serde_json::json!(10000));
        assert!(resp["budget_used"].as_u64().unwrap() > 0, "{resp}");
        assert!(resp["skipped"].is_array(), "{resp}");

        // exclude_ids: the fox is already injected → skipped, reason excluded.
        let body2 = serde_json::json!({
            "query": "quick brown fox",
            "limit": 5,
            "namespace": "pack-ns",
            "strategy": "fts5",
            "pack": true,
            "budget_chars": 10000,
            "exclude_ids": [fox_id]
        })
        .to_string();
        let (status, resp2) = app.call(Method::Post, "/recall", Some(body2));
        assert_eq!(status, 200, "{resp2}");
        let skipped = resp2["skipped"].as_array().unwrap();
        assert!(
            skipped
                .iter()
                .any(|s| s["memory_id"] == serde_json::json!(fox_id)
                    && s["reason"] == serde_json::json!("excluded")),
            "excluded fox must be reported: {resp2}"
        );

        // Impossible budget → nothing selected, everything skipped as budget.
        let body3 = serde_json::json!({
            "query": "quick brown fox",
            "limit": 5,
            "namespace": "pack-ns",
            "strategy": "fts5",
            "pack": true,
            "budget_chars": 1
        })
        .to_string();
        let (status, resp3) = app.call(Method::Post, "/recall", Some(body3));
        assert_eq!(status, 200, "{resp3}");
        assert!(resp3["selected"].as_array().unwrap().is_empty());
        assert_eq!(resp3["budget_used"], serde_json::json!(0));
        assert!(
            !resp3["skipped"].as_array().unwrap().is_empty(),
            "oversized items must be reported: {resp3}"
        );

        // pack + time filters → 400 (loud, same contract as the CLI).
        let body4 = serde_json::json!({
            "query": "quick brown fox",
            "namespace": "pack-ns",
            "strategy": "fts5",
            "pack": true,
            "budget_chars": 10000,
            "at": "2026-01-01T00:00:00Z"
        })
        .to_string();
        let (status, resp4) = app.call(Method::Post, "/recall", Some(body4));
        assert_eq!(status, 400, "{resp4}");
        assert!(
            resp4["error"]
                .as_str()
                .unwrap_or_default()
                .contains("pack is not supported"),
            "{resp4}"
        );
    }
}

#[cfg(test)]
mod explain_recall_api_tests {
    use super::*;
    use tiny_http::TestRequest;

    struct ExplainApp {
        uteke: Mutex<Uteke>,
    }

    impl ExplainApp {
        fn new() -> Self {
            // No embedder: tests use the fts5 strategy, which needs no
            // query embedding (CI-safe without ONNX).
            Self {
                uteke: Mutex::new(
                    Uteke::open_with_backend(":memory:", None)
                        .expect("open in-memory uteke without embedder"),
                ),
            }
        }

        fn call(
            &self,
            method: Method,
            url: &str,
            body: Option<String>,
        ) -> (u16, serde_json::Value) {
            let mut req = match body {
                Some(b) => {
                    let leaked: &'static str = Box::leak(b.into_boxed_str());
                    TestRequest::new()
                        .with_method(method)
                        .with_path(url)
                        .with_body(leaked)
                        .into()
                }
                None => TestRequest::new().with_method(method).with_path(url).into(),
            };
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
            let resp = route(&self.uteke, &ctx, &mut req);
            let status = resp.status_code().0;
            let bytes = resp.into_reader().into_inner();
            let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
            (status, json)
        }

        fn remember_in(&self, content: &str, namespace: &str) -> String {
            let body =
                serde_json::json!({ "content": content, "namespace": namespace }).to_string();
            let (status, resp) = self.call(Method::Post, "/remember", Some(body));
            assert_eq!(status, 200, "remember must succeed: {resp}");
            resp["id"]
                .as_str()
                .unwrap_or_else(|| panic!("remember response must carry id: {resp}"))
                .to_string()
        }
    }

    #[test]
    fn explain_fts5_returns_signals_and_guards() {
        let app = ExplainApp::new();
        let fox_id = app.remember_in("The quick brown fox jumps over the lazy dog", "explain-ns");
        app.remember_in(
            "Completely unrelated content about gardening tools",
            "explain-ns",
        );

        let body = serde_json::json!({
            "query": "quick brown fox",
            "limit": 5,
            "namespace": "explain-ns",
            "strategy": "fts5",
            "explain": true
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/recall", Some(body));
        assert_eq!(status, 200, "{resp}");
        let arr = resp.as_array().expect("explained results array");
        assert!(!arr.is_empty(), "fts5 must find the fox");
        let first = &arr[0];
        assert_eq!(first["memory"]["id"], serde_json::json!(fox_id));
        let ex = &first["explanation"];
        assert_eq!(ex["strategy"], serde_json::json!("fts5"));
        assert_eq!(ex["fts_rank"], serde_json::json!(1));
        assert!(ex["final_score"].is_number(), "final_score must exist");

        // explain + search_type → 400 (memory-only feature).
        let bad = serde_json::json!({
            "query": "quick brown fox",
            "search_type": "all",
            "explain": true
        })
        .to_string();
        let (status, _) = app.call(Method::Post, "/recall", Some(bad));
        assert_eq!(status, 400, "explain + search_type must 400");

        // explain + at → 400.
        let bad = serde_json::json!({
            "query": "quick brown fox",
            "at": "2026-01-01T00:00:00Z",
            "explain": true
        })
        .to_string();
        let (status, _) = app.call(Method::Post, "/recall", Some(bad));
        assert_eq!(status, 400, "explain + at must 400");

        // explain + entity → 400 (filter would be silently dropped).
        let bad = serde_json::json!({
            "query": "quick brown fox",
            "entity": "staging",
            "explain": true
        })
        .to_string();
        let (status, _) = app.call(Method::Post, "/recall", Some(bad));
        assert_eq!(status, 400, "explain + entity must 400");
    }
}

// ── /list pagination metadata (#1188) ───────────────────────────────

#[cfg(test)]
mod list_pagination_tests {
    use super::*;
    use tiny_http::TestRequest;

    struct ListApp {
        uteke: Mutex<Uteke>,
    }

    impl ListApp {
        fn new() -> Self {
            Self {
                uteke: Mutex::new(
                    Uteke::open_with_backend(":memory:", None)
                        .expect("open in-memory uteke without embedder"),
                ),
            }
        }

        fn call(
            &self,
            method: Method,
            url: &str,
            body: Option<String>,
        ) -> (u16, serde_json::Value) {
            let mut req = match body {
                Some(b) => {
                    let leaked: &'static str = Box::leak(b.into_boxed_str());
                    TestRequest::new()
                        .with_method(method)
                        .with_path(url)
                        .with_body(leaked)
                        .into()
                }
                None => TestRequest::new().with_method(method).with_path(url).into(),
            };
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
            let resp = route(&self.uteke, &ctx, &mut req);
            let status = resp.status_code().0;
            let bytes = resp.into_reader().into_inner();
            let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
            (status, json)
        }

        fn remember_in(&self, content: &str, namespace: &str) {
            let body =
                serde_json::json!({ "content": content, "namespace": namespace }).to_string();
            let (status, resp) = self.call(Method::Post, "/remember", Some(body));
            assert_eq!(status, 200, "seed remember must succeed: {resp}");
        }
    }

    #[test]
    fn list_meta_envelope_and_bare_default() {
        let app = ListApp::new();
        for i in 0..7 {
            app.remember_in(&format!("pagination probe {i}"), "pg");
        }

        // Default (no include_meta): bare array — unchanged shape.
        let body = serde_json::json!({ "namespace": "pg", "limit": 100 }).to_string();
        let (status, resp) = app.call(Method::Post, "/list", Some(body));
        assert_eq!(status, 200);
        assert!(resp.is_array(), "default must stay a bare array: {resp}");
        assert_eq!(resp.as_array().unwrap().len(), 7);

        // include_meta: envelope with total/has_more/next_offset.
        let body = serde_json::json!({
            "namespace": "pg",
            "limit": 3,
            "offset": 0,
            "include_meta": true
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/list", Some(body));
        assert_eq!(status, 200);
        assert!(resp.is_object(), "envelope expected: {resp}");
        assert_eq!(resp["total"], serde_json::json!(7));
        assert_eq!(resp["has_more"], serde_json::json!(true));
        assert_eq!(resp["next_offset"], serde_json::json!(3));
        assert_eq!(resp["memories"].as_array().expect("page rows").len(), 3);

        // Last page: has_more false, next_offset null.
        let body = serde_json::json!({
            "namespace": "pg",
            "limit": 10,
            "offset": 6,
            "include_meta": true
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/list", Some(body));
        assert_eq!(status, 200);
        assert_eq!(resp["has_more"], serde_json::json!(false));
        assert!(resp["next_offset"].is_null());
        assert_eq!(
            resp["memories"].as_array().expect("page rows").len(),
            1,
            "offset 6 of 7 rows returns the last row"
        );

        // include_meta + at: `at` wins — bare array (documented).
        let body = serde_json::json!({
            "namespace": "pg",
            "include_meta": true,
            "at": "2100-01-01T00:00:00Z"
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/list", Some(body));
        assert_eq!(status, 200);
        assert!(resp.is_array(), "at-mode stays a bare array: {resp}");
    }
}

#[cfg(test)]
mod payload_conformance_tests {
    use super::*;
    use std::io::Read as IoRead;

    // ── #1233: raw-payload conformance — recall responses carry the FULL
    // payload on every surface (HTTP route tested here; CLI --json prints
    // the same serde SearchResult; MCP unified path reuses these types) ──
    #[test]
    fn recall_http_payload_conformance() {
        use uteke_core::Uteke;

        // No embedder: these tests are payload-shape conformance and must run
        // in CI builds without the ONNX runtime lib (same pattern as the
        // graph-edge tests). Keyword (fts5) recall needs no vectors.
        let uteke = Uteke::open_with_backend(":memory:", None)
            .expect("open in-memory uteke without embedder");
        let shared = std::sync::Mutex::new(uteke);
        let ctx = ReqCtx {
            auth_token_hash: None,
            read_only_token_hash: None,
            cors_origins: vec![],
            recall_config: None,
            extraction_config: None,
            host_guard: Default::default(),
            store_id: String::new(),
            embed_warmer: Default::default(),
            remote_embeds: Default::default(),
        };

        let remember_body: &'static str = Box::leak(r#"{"content":"Payload conformance probe memory #1233 with distinctive tokens zebraquartz","namespace":"conf"}"#.to_string().into_boxed_str());
        let mut remember_req = tiny_http::TestRequest::new()
            .with_method(tiny_http::Method::Post)
            .with_path("/remember")
            .with_body(remember_body)
            .into();
        let remember_resp = route(&shared, &ctx, &mut remember_req);
        let mut rbuf = String::new();
        remember_resp
            .into_reader()
            .read_to_string(&mut rbuf)
            .unwrap();
        assert!(rbuf.contains("\"id\""), "remember must succeed: {rbuf}");

        let mut req = tiny_http::TestRequest::new()
            .with_method(tiny_http::Method::Post)
            .with_path("/recall")
            .with_body(r#"{"query":"zebraquartz","limit":5,"min_score":0.0,"namespace":"conf","strategy":"fts5"}"#)
            .into();
        let resp = route(&shared, &ctx, &mut req);
        let mut buf = String::new();
        resp.into_reader().read_to_string(&mut buf).unwrap();
        let v: serde_json::Value = serde_json::from_str(&buf).expect("valid JSON");

        // Raw payload must be an array of FULL SearchResult objects.
        let arr = v
            .as_array()
            .expect("recall response must be a top-level JSON array");
        assert!(!arr.is_empty(), "expected at least one hit");
        let first = &arr[0];
        // Full payload = the memory object itself, not a summary stub.
        let mem = first
            .get("memory")
            .expect("each hit must carry the full memory object");
        assert!(mem.get("id").is_some(), "hit must include memory.id");
        let content = mem
            .get("content")
            .and_then(|c| c.as_str())
            .expect("hit must include memory.content");
        assert!(
            content.contains("zebraquartz"),
            "content must be the FULL memory text"
        );
        assert!(
            mem.get("created_at").is_some(),
            "hit must include memory metadata"
        );
        assert!(
            first.get("score").and_then(|s| s.as_f64()).is_some(),
            "hit must include score"
        );
        // No stub markers anywhere.
        let s = v.to_string();
        assert!(
            !s.contains("raw_hits"),
            "hit-count stub leaked into payload"
        );
    }

    #[test]
    fn recall_http_empty_result_has_no_stub() {
        use uteke_core::Uteke;

        // No embedder: these tests are payload-shape conformance and must run
        // in CI builds without the ONNX runtime lib (same pattern as the
        // graph-edge tests). Keyword (fts5) recall needs no vectors.
        let uteke = Uteke::open_with_backend(":memory:", None)
            .expect("open in-memory uteke without embedder");
        let shared = std::sync::Mutex::new(uteke);
        let ctx = ReqCtx {
            auth_token_hash: None,
            read_only_token_hash: None,
            cors_origins: vec![],
            recall_config: None,
            extraction_config: None,
            host_guard: Default::default(),
            store_id: String::new(),
            embed_warmer: Default::default(),
            remote_embeds: Default::default(),
        };
        let mut req = tiny_http::TestRequest::new()
            .with_method(tiny_http::Method::Post)
            .with_path("/recall")
            .with_body(r#"{"query":"totally-unique-missing-query-xyz","limit":5,"min_score":0.0,"namespace":"conf","strategy":"fts5"}"#)
            .into();
        let resp = route(&shared, &ctx, &mut req);
        let mut buf = String::new();
        resp.into_reader().read_to_string(&mut buf).unwrap();
        let v: serde_json::Value = serde_json::from_str(&buf).expect("valid JSON");
        // Contract: an empty result set is a bare EMPTY JSON ARRAY — the same
        // full-payload shape as a populated response, just with zero hits.
        // A "N hits" summary string or a {"raw_hits": N} stub would fail this.
        let arr = v
            .as_array()
            .expect("recall response must be a top-level JSON array, never a summary string/stub");
        assert!(arr.is_empty(), "expected an empty array for a no-hit query");
    }
    /// #1252: an unauthenticated GET /health gets liveness only — no version,
    /// no counts — while an authenticated request (or auth-disabled server)
    /// still receives the full payload.
    #[test]
    fn test_health_anonymous_gets_minimal_payload() {
        struct HealthAuthApp {
            uteke: Mutex<Uteke>,
            admin_token: Option<&'static str>,
        }
        impl HealthAuthApp {
            fn with_auth(token: Option<&'static str>) -> Self {
                Self {
                    uteke: Mutex::new(
                        Uteke::open_with_backend(":memory:", None)
                            .expect("open in-memory uteke without embedder"),
                    ),
                    admin_token: token,
                }
            }

            fn call(&self, auth_header: Option<&str>) -> (u16, serde_json::Value) {
                let mut builder = tiny_http::TestRequest::new()
                    .with_method(tiny_http::Method::Get)
                    .with_path("/health");
                if let Some(h) = auth_header {
                    builder = builder
                        .with_header(tiny_http::Header::from_bytes("Authorization", h).unwrap());
                }
                let mut req: tiny_http::Request = builder.into();
                let ctx = ReqCtx {
                    auth_token_hash: self.admin_token.map(|t| {
                        use sha2::{Digest, Sha256};
                        Sha256::digest(t.as_bytes()).into()
                    }),
                    read_only_token_hash: None,
                    cors_origins: Vec::new(),
                    recall_config: None,
                    extraction_config: None,
                    host_guard: Default::default(),
                    store_id: String::new(),
                    embed_warmer: Default::default(),
                    remote_embeds: Default::default(),
                };
                let resp = route(&self.uteke, &ctx, &mut req);
                let status = resp.status_code().0;
                let bytes = resp.into_reader().into_inner();
                let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
                (status, json)
            }
        }

        // Auth ENABLED, no token -> minimal body only.
        let app = HealthAuthApp::with_auth(Some("secret-token"));
        let (status, json) = app.call(None);
        assert_eq!(status, 200);
        assert_eq!(json["status"], "ok", "liveness must stay available");
        assert!(
            json.get("version").is_none()
                && json.get("memories").is_none()
                && json.get("namespaces").is_none()
                && json.get("update_available").is_none(),
            "anonymous health must not leak instance details: {json}"
        );

        // Auth ENABLED, valid token -> full payload.
        let (status, json) = app.call(Some("Bearer secret-token"));
        assert_eq!(status, 200);
        assert_eq!(json["status"], "ok");
        assert!(
            json.get("version").is_some(),
            "authenticated health carries version: {json}"
        );
        assert!(
            json.get("memories").is_some(),
            "authenticated health carries counts: {json}"
        );

        // Auth ENABLED, wrong token -> same minimal body as anonymous:
        // an invalid credential must not see more than a scanner would,
        // and uptime probes keep a 200 while tokens are being rotated.
        let (status, json) = app.call(Some("Bearer wrong-token"));
        assert_eq!(status, 200);
        assert!(
            json.get("version").is_none() && json.get("memories").is_none(),
            "invalid credentials must get the minimal body: {json}"
        );

        // Auth DISABLED, no token -> full payload (single-operator local mode).
        let app = HealthAuthApp::with_auth(None);
        let (status, json) = app.call(None);
        assert_eq!(status, 200);
        assert!(
            json.get("memories").is_some(),
            "auth-disabled health stays full: {json}"
        );
    }
}

// ── /routes machine-readable registry (#1289) ──────────────────────────

#[cfg(test)]
mod routes_introspection_tests {
    use super::*;
    use sha2::{Digest, Sha256};

    struct RoutesApp {
        uteke: Mutex<Uteke>,
        read_only_token_hash: Option<[u8; 32]>,
    }

    impl RoutesApp {
        fn new() -> Self {
            // No embedder: storage-only server tests must run in CI builds
            // without the ONNX runtime lib.
            Self {
                uteke: Mutex::new(
                    Uteke::open_with_backend(":memory:", None)
                        .expect("open in-memory uteke without embedder"),
                ),
                read_only_token_hash: None,
            }
        }

        fn with_read_only_token(token: &str) -> Self {
            let mut app = Self::new();
            app.read_only_token_hash = Some(Sha256::digest(token.as_bytes()).into());
            app
        }

        fn call(
            &self,
            method: Method,
            url: &str,
            auth_header: Option<&str>,
        ) -> (u16, serde_json::Value) {
            let mut builder = tiny_http::TestRequest::new()
                .with_method(method)
                .with_path(url);
            if let Some(h) = auth_header {
                builder =
                    builder.with_header(tiny_http::Header::from_bytes("Authorization", h).unwrap());
            }
            let mut req: tiny_http::Request = builder.into();
            let ctx = ReqCtx {
                auth_token_hash: None,
                read_only_token_hash: self.read_only_token_hash,
                cors_origins: Vec::new(),
                recall_config: None,
                extraction_config: None,
                host_guard: Default::default(),
                store_id: "0123456789abcdef".to_string(),
                embed_warmer: Default::default(),
                remote_embeds: Default::default(),
            };
            let resp = route(&self.uteke, &ctx, &mut req);
            let status = resp.status_code().0;
            let bytes = resp.into_reader().into_inner();
            let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
            (status, json)
        }
    }

    #[test]
    fn routes_returns_full_registry() {
        let app = RoutesApp::new();
        let (status, json) = app.call(Method::Get, "/routes", None);
        assert_eq!(status, 200, "{json}");

        let entries = json.as_array().expect("routes payload is a JSON array");
        assert_eq!(
            entries.len(),
            crate::api_registry::ENDPOINTS.len(),
            "one entry per registered endpoint"
        );

        // Self-describing: /routes lists itself.
        let self_entry = entries
            .iter()
            .find(|e| e["path"] == "/routes" && e["method"] == "GET")
            .expect("/routes must list itself");
        assert!(self_entry["tier"].is_string(), "{self_entry}");
        assert!(self_entry["description"].is_string(), "{self_entry}");

        // Entry shape matches the registry struct fields.
        let first = &entries[0];
        for field in ["method", "path", "tier", "description", "issues"] {
            assert!(
                first.get(field).is_some(),
                "registry entry missing field '{field}': {first}"
            );
        }
    }

    #[test]
    fn routes_respects_auth_roles() {
        // RO-only server: no token -> 401.
        let app = RoutesApp::with_read_only_token("ro-secret");
        let (status, _) = app.call(Method::Get, "/routes", None);
        assert_eq!(status, 401, "anonymous must not read the registry");

        // Valid RO token -> allowed (GET is inherently read-only).
        let (status, json) = app.call(Method::Get, "/routes", Some("Bearer ro-secret"));
        assert_eq!(status, 200, "{json}");
        assert!(json.as_array().is_some(), "RO token gets the registry");
    }

    fn method_of(name: &str) -> Method {
        match name {
            "GET" => Method::Get,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "DELETE" => Method::Delete,
            other => panic!("unexpected registry method {other}"),
        }
    }

    /// Every registry row must have a handler row: the router consults the
    /// table first, so a row whose handler row is missing would silently 404 through
    /// the fallback. Built from the table, not from source text (#1344).
    #[test]
    fn every_registry_row_has_a_handler() {
        let app = RoutesApp::new();
        for e in crate::api_registry::ENDPOINTS {
            UNHANDLED_ROW.with(|c| c.set(false));
            let _ = app.call(method_of(e.method), e.path, None);
            assert!(
                !UNHANDLED_ROW.with(|c| c.get()),
                "{} {} is registered but has no handler row",
                e.method,
                e.path
            );
        }
    }

    /// The handler table and the registry name exactly the same
    /// (method, path) pairs, with no duplicates (#1344). Both are plain data,
    /// so no source text is scanned: a table row without a registry row is
    /// dead (the registry 404s it first) and a registry row without a table
    /// row is a 404 at run time.
    #[test]
    fn handler_table_equals_the_registry() {
        let mut table: Vec<(String, String)> = HANDLERS
            .iter()
            .map(|(m, p, _)| (m.to_string(), p.to_string()))
            .collect();
        let mut rows: Vec<(String, String)> = crate::api_registry::ENDPOINTS
            .iter()
            .map(|e| (e.method.to_string(), e.path.to_string()))
            .collect();
        let (table_count, row_count) = (table.len(), rows.len());
        table.sort();
        table.dedup();
        rows.sort();
        rows.dedup();
        assert_eq!(
            table.len(),
            table_count,
            "duplicate (method, path) table row"
        );
        assert_eq!(
            rows.len(),
            row_count,
            "duplicate (method, path) registry row"
        );
        assert_eq!(table, rows, "HANDLERS and api_registry::ENDPOINTS differ");
    }

    #[test]
    fn handler_for_matches_method_and_exact_path_only() {
        assert!(handler_for("POST", "/remember").is_some());
        assert!(handler_for("GET", "/remember").is_none());
        assert!(handler_for("POST", "/remember/").is_none());
        assert!(handler_for("POST", "/rememberx").is_none());
        assert!(handler_for("post", "/remember").is_none());
    }

    /// `GET /store` reports the store id and nothing else, is reachable with
    /// a read-only token, and is refused without a token when auth is on
    /// (#1445). The id is never a path.
    #[test]
    fn get_store_reports_the_store_id_to_authenticated_callers_only() {
        let app = RoutesApp::with_read_only_token("ro-token");
        let (status, json) = app.call(Method::Get, "/store", Some("Bearer ro-token"));
        assert_eq!(status, 200, "{json}");
        assert_eq!(json, serde_json::json!({ "id": "0123456789abcdef" }));
        let (status, _) = app.call(Method::Get, "/store", None);
        assert_eq!(status, 401);
        let (status, _) = app.call(Method::Post, "/store", Some("Bearer ro-token"));
        // Only GET is registered; the read-only gate answers before the 404.
        assert_eq!(status, 403, "POST /store is not a route");
    }

    /// A route that is not in the table is a 404 that never reaches a
    /// handler, even when the path exists under another verb.
    #[test]
    fn unregistered_method_path_pairs_are_404_before_dispatch() {
        let app = RoutesApp::new();
        for (method, path) in [
            (Method::Put, "/list"),
            (Method::Delete, "/recall"),
            (Method::Get, "/remember"),
            (Method::Post, "/health"),
            (Method::Get, "/no-such-route"),
        ] {
            UNHANDLED_ROW.with(|c| c.set(false));
            let (status, json) = app.call(method.clone(), path, None);
            assert_eq!(status, 404, "{method} {path}: {json}");
            assert!(
                !UNHANDLED_ROW.with(|c| c.get()),
                "{method} {path} must be refused by the table, not the match fallback"
            );
        }
    }

    /// The read-only token is refused (403, gate message) on exactly the
    /// rows the table marks as writes, and never on the others.
    #[test]
    fn read_only_token_gets_403_on_exactly_the_writing_rows() {
        const GATE_MSG: &str = "Read-only token cannot perform write operations";
        let app = RoutesApp::with_read_only_token("ro-secret");
        let mut gated = 0;
        for e in crate::api_registry::ENDPOINTS {
            let (status, json) = app.call(method_of(e.method), e.path, Some("Bearer ro-secret"));
            let refused = status == 403 && json["error"] == GATE_MSG;
            let expect_refused = e.method != "GET" && !(e.method == "POST" && !e.writes);
            assert_eq!(
                refused, expect_refused,
                "{} {}: {status} {json}",
                e.method, e.path
            );
            if e.writes {
                assert!(refused, "{} {} writes but was not gated", e.method, e.path);
                gated += 1;
            }
        }
        assert!(gated > 0, "table must contain writing rows");
    }

    #[test]
    fn routes_post_is_not_routed() {
        let app = RoutesApp::new();
        let (status, _) = app.call(Method::Post, "/routes", None);
        assert_eq!(status, 404, "only GET /routes exists (catch-all 404)");
    }
}

// ── #1302: plain /remember must honor (not silently normalize) `type` ──────

#[cfg(test)]
mod plain_remember_type_tests {
    use super::*;
    use tiny_http::TestRequest;

    /// Minimal harness mirroring the other in-memory route tests:
    /// no embedder (CI-safe), route() called directly (#1288).
    struct PlainRememberApp {
        uteke: Mutex<Uteke>,
    }

    impl PlainRememberApp {
        fn new() -> Self {
            Self {
                uteke: Mutex::new(
                    Uteke::open_with_backend(":memory:", None)
                        .expect("open in-memory uteke without embedder"),
                ),
            }
        }

        fn call(
            &self,
            method: Method,
            url: &str,
            body: Option<String>,
        ) -> (u16, serde_json::Value) {
            let mut req = match body {
                Some(b) => {
                    let leaked: &'static str = Box::leak(b.into_boxed_str());
                    TestRequest::new()
                        .with_method(method)
                        .with_path(url)
                        .with_body(leaked)
                        .into()
                }
                None => TestRequest::new().with_method(method).with_path(url).into(),
            };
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
            let resp = route(&self.uteke, &ctx, &mut req);
            let status = resp.status_code().0;
            let bytes = resp.into_reader().into_inner();
            let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
            (status, json)
        }
    }

    #[test]
    fn plain_remember_honors_explicit_type() {
        let app = PlainRememberApp::new();

        // Issue repro: explicit `decision` on the plain path must survive —
        // silently downgrading it to `fact` broke typed writers (tole #143).
        let body = serde_json::json!({
            "content": "ISOLATION-TEST decision typing contract",
            "namespace": "repo-mem-e2e",
            "type": "decision",
            "tags": ["test", "isolation"],
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/remember", Some(body));
        assert_eq!(status, 200, "{resp}");
        let id = resp["id"].as_str().expect("memory id").to_string();

        let (status, mem) = app.call(Method::Get, &format!("/memory?id={id}"), None);
        assert_eq!(status, 200, "{mem}");
        assert_eq!(
            mem["memory_type"].as_str(),
            Some("decision"),
            "explicit type must be stored verbatim, not normalized to fact: {mem}"
        );
        // Metadata copy retained (back-compat for metadata-based readers).
        assert_eq!(mem["metadata"]["type"].as_str(), Some("decision"));
    }

    #[test]
    fn plain_remember_rejects_unknown_type_loudly() {
        let app = PlainRememberApp::new();

        let body = serde_json::json!({
            "content": "ISOLATION-TEST unknown type must 400",
            "type": "journal",
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/remember", Some(body));
        assert_eq!(status, 400, "unknown type must fail loudly: {resp}");
        let err = resp["error"].as_str().unwrap_or_default();
        assert!(err.contains("Unknown memory type"), "{err}");
        assert!(
            err.contains("decision"),
            "error must list the supported vocabulary: {err}"
        );
    }

    #[test]
    fn plain_remember_rejects_unknown_type_even_with_contradiction() {
        let app = PlainRememberApp::new();

        // #1302 review follow-up: type validation runs BEFORE the branch, so
        // the contradiction arm is equally covered — no path may store an
        // invalid type. (Honoring a valid type on the contradiction arm is
        // verified by live E2E: it forwards the type to the core, which has
        // no embedder here — CI-safe validation-only assertion.)
        let body = serde_json::json!({
            "content": "ISOLATION-TEST unknown type contradiction arm",
            "type": "journal",
            "detect_contradiction": true,
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/remember", Some(body));
        assert_eq!(
            status, 400,
            "type validation must precede the contradiction arm: {resp}"
        );
        assert!(
            resp["error"]
                .as_str()
                .unwrap_or_default()
                .contains("Unknown memory type")
        );
    }

    #[test]
    fn plain_remember_without_type_still_auto_infers() {
        let app = PlainRememberApp::new();

        // No explicit type → legacy auto-inference path unchanged.
        let body = serde_json::json!({
            "content": "ISOLATION-TEST auto infer: we decided to keep the contract",
        })
        .to_string();
        let (status, resp) = app.call(Method::Post, "/remember", Some(body));
        assert_eq!(status, 200, "{resp}");
        let id = resp["id"].as_str().expect("memory id").to_string();

        let (status, mem) = app.call(Method::Get, &format!("/memory?id={id}"), None);
        assert_eq!(status, 200, "{mem}");
        assert_eq!(
            mem["memory_type"].as_str(),
            Some("decision"),
            "content contains 'we decided' → auto-inference must still run: {mem}"
        );
    }
}

#[cfg(test)]
mod host_guard_route_tests {
    use super::*;
    use crate::context::HostGuard;
    use tiny_http::{Header, TestRequest};

    fn status(guard: HostGuard, host: Option<&str>, path: &str) -> u16 {
        let uteke = Mutex::new(
            Uteke::open_with_backend(":memory:", None)
                .expect("open in-memory uteke without embedder"),
        );
        let ctx = ReqCtx {
            auth_token_hash: None,
            read_only_token_hash: None,
            cors_origins: Vec::new(),
            recall_config: None,
            extraction_config: None,
            host_guard: guard,
            store_id: String::new(),
            embed_warmer: Default::default(),
            remote_embeds: Default::default(),
        };
        let mut t = TestRequest::new().with_method(Method::Get).with_path(path);
        if let Some(h) = host {
            t = t.with_header(Header::from_bytes(&b"Host"[..], h.as_bytes()).unwrap());
        }
        let mut req = t.into();
        route(&uteke, &ctx, &mut req).status_code().0
    }

    // #1326 acceptance: a loopback bind rejects `Host: evil.example`.
    #[test]
    fn loopback_bind_rejects_foreign_host() {
        let g = HostGuard::new("127.0.0.1", &[]);
        assert_eq!(status(g.clone(), Some("evil.example:8767"), "/health"), 403);
        assert_eq!(status(g.clone(), Some("evil.example"), "/stats"), 403);
        assert_eq!(status(g.clone(), Some("127.0.0.1:8767"), "/health"), 200);
        assert_eq!(status(g, Some("localhost:8767"), "/health"), 200);
    }

    // #1326 acceptance: a Docker-style bind works, and allowed_hosts is honoured.
    #[test]
    fn docker_style_bind_and_allowed_hosts() {
        let open = HostGuard::new("0.0.0.0", &[]);
        assert_eq!(status(open, Some("uteke:8767"), "/health"), 200);

        let listed = HostGuard::new("0.0.0.0", &["uteke".to_string()]);
        assert_eq!(status(listed.clone(), Some("uteke:8767"), "/health"), 200);
        assert_eq!(status(listed, Some("evil.example"), "/health"), 403);
    }
}

#[cfg(test)]
mod mcp_http_hardening_tests {
    use super::*;
    use tiny_http::{Header, TestRequest};

    fn app() -> Mutex<Uteke> {
        Mutex::new(
            Uteke::open_with_backend(":memory:", None)
                .expect("open in-memory uteke without embedder"),
        )
    }

    fn ctx(origins: Vec<String>) -> ReqCtx {
        ReqCtx {
            auth_token_hash: None,
            read_only_token_hash: None,
            cors_origins: origins,
            recall_config: None,
            extraction_config: None,
            host_guard: Default::default(),
            store_id: String::new(),
            embed_warmer: Default::default(),
            remote_embeds: Default::default(),
        }
    }

    // #1328: an oversized /mcp body is a 413, not a truncated JSON parse error.
    #[test]
    fn mcp_oversized_body_is_413() {
        let big: &'static str = Box::leak("x".repeat(1024 * 1024 + 8).into_boxed_str());
        let mut req = TestRequest::new()
            .with_method(Method::Post)
            .with_path("/mcp")
            .with_body(big)
            .into();
        let resp = route(&app(), &ctx(Vec::new()), &mut req);
        assert_eq!(resp.status_code().0, 413);
    }

    // #1328: /mcp responses carry CORS headers like every other endpoint.
    #[test]
    fn mcp_response_has_cors_headers() {
        let origin = "https://app.example";
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let mut req = TestRequest::new()
            .with_method(Method::Post)
            .with_path("/mcp")
            .with_header(Header::from_bytes(&b"Origin"[..], origin.as_bytes()).unwrap())
            .with_body(body)
            .into();
        let resp = route(&app(), &ctx(vec![origin.to_string()]), &mut req);
        assert!(
            resp.headers()
                .iter()
                .any(|h| h.field.equiv("Access-Control-Allow-Origin")
                    && h.value.as_str() == origin),
            "missing ACAO on /mcp: {:?}",
            resp.headers()
        );
    }
}

// #1439: /mcp is open to read-only tokens; the per-tool gate inside uteke-mcp
// refuses the write tools, write tokens are unchanged.
#[cfg(test)]
mod mcp_read_only_tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use tiny_http::TestRequest;

    fn ro_ctx() -> ReqCtx {
        ReqCtx {
            auth_token_hash: Some(Sha256::digest(b"rw-secret").into()),
            read_only_token_hash: Some(Sha256::digest(b"ro-secret").into()),
            cors_origins: Vec::new(),
            recall_config: None,
            extraction_config: None,
            host_guard: Default::default(),
            store_id: String::new(),
            embed_warmer: Default::default(),
            remote_embeds: Default::default(),
        }
    }

    fn mcp(uteke: &Mutex<Uteke>, token: &str, tool: &str, args: &str) -> (u16, serde_json::Value) {
        let body: &'static str = Box::leak(
            format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{tool}","arguments":{args}}}}}"#
            )
            .into_boxed_str(),
        );
        let auth: &'static str = Box::leak(format!("Bearer {token}").into_boxed_str());
        let mut req = TestRequest::new()
            .with_method(Method::Post)
            .with_path("/mcp")
            .with_header(tiny_http::Header::from_bytes("Authorization", auth).unwrap())
            .with_body(body)
            .into();
        let resp = route(uteke, &ro_ctx(), &mut req);
        let status = resp.status_code().0;
        let bytes = resp.into_reader().into_inner();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    fn store() -> Mutex<Uteke> {
        Mutex::new(Uteke::open_with_backend(":memory:", None).unwrap())
    }

    #[test]
    fn read_only_token_reaches_read_tools() {
        let u = store();
        let (status, json) = mcp(&u, "ro-secret", "uteke_stats", "{}");
        assert_eq!(status, 200, "{json}");
        assert!(json.get("error").is_none(), "{json}");
        assert_ne!(json["result"]["isError"], true, "{json}");
    }

    #[test]
    fn read_only_token_is_refused_write_tools() {
        let u = store();
        let (status, json) = mcp(&u, "ro-secret", "uteke_remember", r#"{"content":"x"}"#);
        assert_eq!(status, 200, "{json}");
        assert_eq!(json["result"]["isError"], true, "{json}");
        assert_eq!(
            json["result"]["content"][0]["text"],
            "Read-only token cannot use uteke_remember"
        );
        assert_eq!(u.lock().unwrap().count(None).unwrap(), 0);
    }

    #[test]
    fn write_token_is_unchanged() {
        let u = store();
        let (status, json) = mcp(&u, "rw-secret", "uteke_remember", r#"{"content":"x"}"#);
        assert_eq!(status, 200, "{json}");
        assert!(json.get("error").is_none(), "{json}");
        assert_ne!(json["result"]["isError"], true, "{json}");
        assert_eq!(u.lock().unwrap().count(None).unwrap(), 1);
    }
}

#[cfg(test)]
mod namespace_deprecation_tests {
    use super::*;
    use tiny_http::TestRequest;

    fn call(
        uteke: &Mutex<Uteke>,
        method: Method,
        url: &str,
        body: serde_json::Value,
    ) -> (u16, String) {
        let leaked: &'static str = Box::leak(body.to_string().into_boxed_str());
        let mut req: Request = TestRequest::new()
            .with_method(method)
            .with_path(url)
            .with_body(leaked)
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
        let resp = route(uteke, &ctx, &mut req);
        let status = resp.status_code().0;
        let bytes = resp.into_reader().into_inner();
        (status, String::from_utf8(bytes).unwrap())
    }

    fn app() -> Mutex<Uteke> {
        Mutex::new(Uteke::open_with_backend(":memory:", None).expect("open without embedder"))
    }

    fn warning(raw: &str) -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(raw).unwrap()["warning"].clone()
    }

    #[test]
    fn remember_non_default_namespace_carries_warning() {
        let u = app();
        let (st, raw) = call(
            &u,
            Method::Post,
            "/remember",
            serde_json::json!({"content": "x", "namespace": "ns-http-remember"}),
        );
        assert_eq!(st, 200, "{raw}");
        let w = warning(&raw);
        let w = w.as_str().expect("warning is a string");
        assert!(w.contains(uteke_core::namespace_deprecation::NAMESPACE_DEPRECATION_WARNING));
    }

    #[test]
    fn remember_default_or_omitted_namespace_has_no_deprecation() {
        let u = app();
        for body in [
            serde_json::json!({"content": "a"}),
            serde_json::json!({"content": "b", "namespace": "default"}),
        ] {
            let (st, raw) = call(&u, Method::Post, "/remember", body);
            assert_eq!(st, 200, "{raw}");
            let w = warning(&raw);
            assert!(
                w.is_null() || !w.as_str().unwrap().contains("Namespaces are deprecated"),
                "{raw}"
            );
            // Same keys as before the change: warning stays a key. `redacted`
            // is the one additive key (#1464, agreed with cloud in #218).
            let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
            let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            assert_eq!(
                keys,
                [
                    "author_type",
                    "embedding_written",
                    "id",
                    "redacted",
                    "warning"
                ]
            );
        }
    }

    #[test]
    fn room_create_warning_only_for_non_default() {
        let u = app();
        let (_, raw) = call(
            &u,
            Method::Post,
            "/room/create",
            serde_json::json!({"room_id": "r-default"}),
        );
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(v.get("warning").is_none(), "{raw}");
        assert_eq!(v["namespace"], "default");

        let (_, raw) = call(
            &u,
            Method::Post,
            "/room/create",
            serde_json::json!({"room_id": "r-ns", "namespace": "ns-http-room"}),
        );
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            v["warning"],
            uteke_core::namespace_deprecation::NAMESPACE_DEPRECATION_WARNING
        );
        assert_eq!(v["created"], "r-ns");
    }

    #[test]
    fn with_namespace_warning_is_identity_for_default() {
        let body = serde_json::json!({"imported": 1, "skipped": 0});
        assert_eq!(with_namespace_warning(body.clone(), None), body);
        assert_eq!(with_namespace_warning(body.clone(), Some("default")), body);
        let w = with_namespace_warning(body, Some("other"));
        assert!(w["warning"].is_string());
        assert_eq!(w["imported"], 1);
    }
}

// ── #1343: `DELETE /forget` goes through the typed forget request ──────────

#[cfg(test)]
mod forget_route_tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use uteke_core::memory::types::Memory;

    const ID_A: &str = "abcd0000-0000-4000-8000-00000000000a";
    const ID_B: &str = "abcd0000-0000-4000-8000-00000000000b";
    const ID_C: &str = "cafe0000-0000-4000-8000-00000000000c";

    fn memory(id: &str, ns: &str, tag: &str) -> Memory {
        let now = chrono::Utc::now();
        Memory {
            id: id.to_string(),
            content: format!("forget route probe {id}"),
            embedding: vec![0.21; 768],
            tags: vec![tag.to_string()],
            metadata: serde_json::json!({}),
            created_at: now,
            updated_at: now,
            namespace: ns.to_string(),
            access_count: 0,
            recall_count: 0,
            last_accessed: None,
            deprecated: false,
            deprecated_at: None,
            valid_from: None,
            valid_until: None,
            memory_type: "fact".to_string(),
            importance: 0.5,
            pinned: false,
            content_type: "text".to_string(),
            slug: None,
            source: None,
            source_type: "user".to_string(),
            author_type: "agent".to_string(),
            author: None,
        }
    }

    fn app() -> Mutex<Uteke> {
        let uteke = Uteke::open_with_backend(":memory:", None)
            .expect("open in-memory uteke without embedder");
        uteke
            .store_for_tests()
            .insert(&memory(ID_A, "ns-a", "t1"))
            .unwrap();
        uteke
            .store_for_tests()
            .insert(&memory(ID_B, "ns-a", "t1"))
            .unwrap();
        uteke
            .store_for_tests()
            .insert(&memory(ID_C, "ns-b", "t2"))
            .unwrap();
        Mutex::new(uteke)
    }

    fn call(
        uteke: &Mutex<Uteke>,
        method: Method,
        url: &str,
        bearer: Option<&str>,
        tokens: bool,
    ) -> (u16, serde_json::Value) {
        let mut builder = tiny_http::TestRequest::new()
            .with_method(method)
            .with_path(url);
        if let Some(h) = bearer {
            builder =
                builder.with_header(tiny_http::Header::from_bytes("Authorization", h).unwrap());
        }
        let mut req: tiny_http::Request = builder.into();
        let ctx = ReqCtx {
            auth_token_hash: tokens.then(|| Sha256::digest("rw").into()),
            read_only_token_hash: tokens.then(|| Sha256::digest("ro").into()),
            cors_origins: Vec::new(),
            recall_config: None,
            extraction_config: None,
            host_guard: Default::default(),
            store_id: String::new(),
            embed_warmer: Default::default(),
            remote_embeds: Default::default(),
        };
        let resp = route(uteke, &ctx, &mut req);
        let status = resp.status_code().0;
        let bytes = resp.into_reader().into_inner();
        let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, json)
    }

    fn del(uteke: &Mutex<Uteke>, url: &str) -> (u16, serde_json::Value) {
        call(uteke, Method::Delete, url, None, false)
    }

    #[test]
    fn forget_by_full_id() {
        let u = app();
        let (s, body) = del(&u, &format!("/forget?id={ID_A}"));
        assert_eq!((s, &body), (200, &serde_json::json!({"forgotten": ID_A})));
    }

    #[test]
    fn forget_by_unambiguous_short_prefix() {
        let u = app();
        let (s, body) = del(&u, "/forget?id=cafe");
        assert_eq!((s, &body), (200, &serde_json::json!({"forgotten": ID_C})));
    }

    #[test]
    fn error_statuses_and_texts_are_unchanged() {
        let u = app();
        let (s, body) = del(&u, "/forget?id=ffff");
        assert_eq!(s, 404);
        assert_eq!(body["error"], "Memory not found: ffff");
        let absent = "11111111-1111-4111-8111-111111111111";
        let (s, body) = del(&u, &format!("/forget?id={absent}"));
        assert_eq!(s, 404);
        assert_eq!(body["error"], format!("Memory not found: {absent}"));
        let (s, body) = del(&u, "/forget?id=abcd");
        assert_eq!(s, 400);
        assert_eq!(
            body["error"],
            "Validation error: Ambiguous ID prefix 'abcd' — matches 2 memories. Use a longer prefix."
        );
        for url in ["/forget", "/forget?namespace=ns-a", "/forget?flag"] {
            let (s, body) = del(&u, url);
            assert_eq!(s, 400, "{url}");
            assert_eq!(body["error"], "Provide ?id= or ?tag= parameter", "{url}");
        }
    }

    #[test]
    fn id_wins_over_tag() {
        let u = app();
        let (s, body) = del(&u, &format!("/forget?tag=t1&id={ID_C}"));
        assert_eq!((s, &body), (200, &serde_json::json!({"forgotten": ID_C})));
        // The tag was not applied: the `t1` memories are untouched.
        assert!(
            !u.lock()
                .unwrap()
                .get_by_id(ID_A)
                .unwrap()
                .unwrap()
                .deprecated
        );
    }

    #[test]
    fn tag_forget_honours_namespace_and_none_means_default() {
        let u = app();
        // Wrong namespace: nothing matches.
        let (s, body) = del(&u, "/forget?tag=t1&namespace=ns-b");
        assert_eq!(s, 200);
        assert_eq!(body["deleted"], 0);
        let (s, body) = del(&u, "/forget?tag=t1&namespace=ns-a");
        assert_eq!(s, 200);
        assert_eq!(body["deleted"], 2);
        // No namespace means the default namespace, NOT every namespace:
        // `t2` lives in `ns-b`, so it is untouched until ns-b is named.
        let (s, body) = del(&u, "/forget?tag=t2");
        assert_eq!(s, 200);
        assert_eq!(body["deleted"], 0);
        let (s, body) = del(&u, "/forget?tag=t2&namespace=ns-b");
        assert_eq!(s, 200);
        assert_eq!(body["deleted"], 1);
    }

    #[test]
    fn read_only_token_cannot_forget() {
        let u = app();
        for url in [format!("/forget?id={ID_C}"), "/forget?tag=t2".to_string()] {
            let (s, body) = call(&u, Method::Delete, &url, Some("Bearer ro"), true);
            assert_eq!(s, 403, "{url}");
            assert_eq!(
                body["error"],
                "Read-only token cannot perform write operations"
            );
        }
        // Nothing was deleted by the blocked requests.
        assert!(
            !u.lock()
                .unwrap()
                .get_by_id(ID_C)
                .unwrap()
                .unwrap()
                .deprecated
        );
        // The write token still can.
        let (s, _) = call(
            &u,
            Method::Delete,
            &format!("/forget?id={ID_C}"),
            Some("Bearer rw"),
            true,
        );
        assert_eq!(s, 200);
    }

    #[test]
    fn one_resolver_serves_every_surface() {
        let u = app();
        let guard = u.lock().unwrap();
        let resolve = |input: &str| uteke_core::resolve_memory_id(&guard, input);
        // A short id resolves to the full one, a full id to itself.
        for (input, want) in [(ID_A, ID_A), ("cafe", ID_C), (ID_B, ID_B)] {
            assert_eq!(resolve(input).unwrap(), want, "{input}");
        }
        // An unknown prefix has one text (#1439).
        assert_eq!(
            resolve("ffff").unwrap_err().message(),
            "Memory not found: ffff"
        );
    }
}

/// Rejected-value tombstones over HTTP (#1597): `reason=wrong` on
/// `DELETE /forget`, 409 `rejected_value` on CORE writes, and the import count.
#[cfg(test)]
mod rejected_value_tests {
    use super::*;
    use tiny_http::TestRequest;

    fn call(
        uteke: &Mutex<Uteke>,
        method: Method,
        url: &str,
        body: &str,
    ) -> (u16, serde_json::Value) {
        let leaked: &'static str = Box::leak(body.to_string().into_boxed_str());
        let mut req: Request = TestRequest::new()
            .with_method(method)
            .with_path(url)
            .with_body(leaked)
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
        let resp = route(uteke, &ctx, &mut req);
        let status = resp.status_code().0;
        let bytes = resp.into_reader().into_inner();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    fn app() -> Mutex<Uteke> {
        Mutex::new(Uteke::open_with_backend(":memory:", None).expect("open without embedder"))
    }

    #[test]
    fn a_value_forgotten_as_wrong_is_refused_with_409() {
        let u = app();
        let text = "The server port is 9999";
        let (s, body) = call(
            &u,
            Method::Post,
            "/remember",
            &serde_json::json!({"content": text}).to_string(),
        );
        assert_eq!(s, 200, "{body}");
        let id = body["id"].as_str().unwrap().to_string();

        let (s, body) = call(
            &u,
            Method::Delete,
            &format!("/forget?id={id}&reason=wrong%3A+it+is+8767"),
            "",
        );
        assert_eq!(s, 200, "{body}");

        // case and spacing do not matter
        let again = serde_json::json!({"content": "the  SERVER port is 9999"}).to_string();
        let (s, body) = call(&u, Method::Post, "/remember", &again);
        assert_eq!(s, 409, "{body}");
        assert_eq!(body["error"], "rejected_value");
        assert_eq!(body["reason"], "wrong: it is 8767");
        assert!(
            !body.to_string().contains("9999"),
            "the value is not echoed: {body}"
        );

        let import = serde_json::json!({"content": format!("{{\"content\":\"{text}\"}}\n{{\"content\":\"a new fact\"}}\n")}).to_string();
        let (s, body) = call(&u, Method::Post, "/import", &import);
        assert_eq!(s, 200, "{body}");
        assert_eq!(
            (
                body["imported"].as_u64(),
                body["rejected_tombstone"].as_u64()
            ),
            (Some(1), Some(1))
        );
    }

    /// #1598 (Amendment 3): caller validity goes into the columns on
    /// `/remember` and `PUT /memory`, validated, 400 otherwise.
    #[test]
    fn remember_and_update_store_validity_in_the_columns() {
        let u = app();
        let post = |body: serde_json::Value| call(&u, Method::Post, "/remember", &body.to_string());
        let (s, body) = post(serde_json::json!({
            "content": "the office is in Bandung",
            "valid_from": "2025-01-01T00:00:00Z",
            "valid_until": "2026-01-01T00:00:00Z",
        }));
        assert_eq!(s, 200, "{body}");
        let id = body["id"].as_str().unwrap().to_string();
        let m = u.lock().unwrap().get_by_id(&id).unwrap().unwrap();
        assert_eq!(
            m.valid_from.unwrap().to_rfc3339(),
            "2025-01-01T00:00:00+00:00"
        );
        assert_eq!(
            m.valid_until.unwrap().to_rfc3339(),
            "2026-01-01T00:00:00+00:00"
        );
        // The metadata copy stays for one release.
        assert_eq!(m.metadata["valid_from"], "2025-01-01T00:00:00Z");

        for bad in [
            serde_json::json!({"content": "a", "valid_from": "yesterday"}),
            serde_json::json!({"content": "b", "valid_until": "2030"}),
            serde_json::json!({"content": "c", "valid_from": "2027-01-01T00:00:00Z", "valid_until": "2026-01-01T00:00:00Z"}),
        ] {
            let (s, body) = post(bad.clone());
            assert_eq!(s, 400, "{bad}: {body}");
        }
        assert_eq!(
            u.lock().unwrap().count_active(None).unwrap(),
            1,
            "a refused write stores nothing"
        );

        let put = |b: serde_json::Value| call(&u, Method::Put, "/memory", &b.to_string());
        let (s, body) = put(serde_json::json!({"id": id, "valid_until": "2027-06-01T00:00:00Z"}));
        assert_eq!(s, 200, "{body}");
        let m = u.lock().unwrap().get_by_id(&id).unwrap().unwrap();
        assert_eq!(
            m.valid_until.unwrap().to_rfc3339(),
            "2027-06-01T00:00:00+00:00"
        );
        assert_eq!(
            m.valid_from.unwrap().to_rfc3339(),
            "2025-01-01T00:00:00+00:00"
        );

        let (s, _) = put(serde_json::json!({"id": id, "valid_until": "2024-01-01T00:00:00Z"}));
        assert_eq!(s, 400, "an end before the stored start");
        let (s, _) = put(serde_json::json!({"id": id, "valid_from": "nope"}));
        assert_eq!(s, 400);
        let (s, _) = put(
            serde_json::json!({"id": uuid::Uuid::new_v4().to_string(), "valid_from": "2025-01-01T00:00:00Z"}),
        );
        assert_eq!(s, 404);

        // A field the update refuses leaves the validity as it was: it is
        // written only after the other fields went through.
        let (s, body) = put(serde_json::json!({
            "id": id,
            "valid_until": "2028-01-01T00:00:00Z",
            "importance": 5.0
        }));
        assert_eq!(s, 400, "{body}");
        let m = u.lock().unwrap().get_by_id(&id).unwrap().unwrap();
        assert_eq!(
            m.valid_until.unwrap().to_rfc3339(),
            "2027-06-01T00:00:00+00:00",
            "a refused update must not move valid_until"
        );
        // The same request with a valid importance writes both.
        let (s, body) = put(serde_json::json!({
            "id": id,
            "valid_until": "2028-01-01T00:00:00Z",
            "importance": 0.9
        }));
        assert_eq!(s, 200, "{body}");
        let m = u.lock().unwrap().get_by_id(&id).unwrap().unwrap();
        assert_eq!(
            m.valid_until.unwrap().to_rfc3339(),
            "2028-01-01T00:00:00+00:00"
        );
        assert!((m.importance - 0.9).abs() < 1e-9);
    }

    /// #1598 (Amendment 3): `at` on `/list` includes rows deprecated after
    /// the instant, with no extra parameter; after it they are gone.
    #[test]
    fn list_at_includes_rows_deprecated_after_the_instant() {
        let u = app();
        let (_, body) = call(
            &u,
            Method::Post,
            "/remember",
            &serde_json::json!({"content": "the port is 8080"}).to_string(),
        );
        let id = body["id"].as_str().unwrap().to_string();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let between = chrono::Utc::now().to_rfc3339();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let (s, _) = call(
            &u,
            Method::Delete,
            &format!("/forget?id={id}&reason=outdated"),
            "",
        );
        assert_eq!(s, 200);
        let list = |at: &str| {
            call(
                &u,
                Method::Post,
                "/list",
                &serde_json::json!({"at": at}).to_string(),
            )
            .1
        };
        let then = list(&between);
        assert_eq!(then.as_array().unwrap().len(), 1, "{then}");
        assert_eq!(then[0]["id"], id.as_str());
        let now = chrono::Utc::now().to_rfc3339();
        assert!(list(&now).as_array().unwrap().is_empty());
    }

    #[test]
    fn update_and_room_remember_answer_409_too() {
        let u = app();
        let (_, body) = call(
            &u,
            Method::Post,
            "/remember",
            &serde_json::json!({"content": "Max upload is 1 MB"}).to_string(),
        );
        let wrong = body["id"].as_str().unwrap().to_string();
        call(
            &u,
            Method::Delete,
            &format!("/forget?id={wrong}&reason=wrong"),
            "",
        );
        let (_, body) = call(
            &u,
            Method::Post,
            "/remember",
            &serde_json::json!({"content": "other"}).to_string(),
        );
        let other = body["id"].as_str().unwrap().to_string();

        let put = serde_json::json!({"id": other, "content": "max upload is 1 mb"}).to_string();
        let (s, body) = call(&u, Method::Put, "/memory", &put);
        assert_eq!(
            (s, body["error"].as_str()),
            (409, Some("rejected_value")),
            "{body}"
        );

        call(
            &u,
            Method::Post,
            "/room/create",
            &serde_json::json!({"room_id": "r1"}).to_string(),
        );
        let rr = serde_json::json!({"room_id": "r1", "content": "Max upload is 1 MB"}).to_string();
        let (s, body) = call(&u, Method::Post, "/room/remember", &rr);
        assert_eq!(
            (s, body["error"].as_str()),
            (409, Some("rejected_value")),
            "{body}"
        );
    }

    #[test]
    fn an_ordinary_forget_leaves_the_value_writable_and_import_unchanged() {
        let u = app();
        let text = serde_json::json!({"content": "temporary note"}).to_string();
        let (_, body) = call(&u, Method::Post, "/remember", &text);
        let id = body["id"].as_str().unwrap().to_string();
        let (s, _) = call(
            &u,
            Method::Delete,
            &format!("/forget?id={id}&reason=outdated"),
            "",
        );
        assert_eq!(s, 200);
        let (s, body) = call(&u, Method::Post, "/remember", &text);
        assert_eq!(s, 200, "{body}");

        let import = serde_json::json!({"content": "{\"content\":\"plain\"}\n"}).to_string();
        let (_, body) = call(&u, Method::Post, "/import", &import);
        assert!(body.get("rejected_tombstone").is_none(), "{body}");
    }
}
