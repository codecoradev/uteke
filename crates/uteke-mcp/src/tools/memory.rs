//! Tools that write, find and correct memories.

use serde_json::Value;
use uteke_core::Uteke;

use super::{
    core_failure, display_id, hit_signals, namespace_deprecation_suffix, reject_unknown_args,
    resolve_id, rooms_text, str_arg,
};
use crate::{McpContent, ToolResult};

pub(super) fn tool_remember() -> Value {
    serde_json::json!({
        "description": "Store a memory that a later session would need: a decision with its reason, a preference, a non-obvious bug cause, a procedure. Call it when such a thing comes up, without waiting to be asked. One fact per memory, no secrets or credentials. The content is embedded and indexed for semantic search.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "content": { "type": "string", "description": "The text content to remember" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": "Tags for categorization (optional)" },
                "namespace": { "type": "string", "description": "DEPRECATED: namespaces will be removed in a future 0.x release; prefer rooms, tags and author. Namespace for isolation (default: 'default'); a non-default value makes the result carry a deprecation warning." },
                "type": { "type": "string", "description": "Memory type: fact, procedure, preference, decision, context, note, insight, reference, event (default: inferred from the content, else fact)" },
                "room": { "type": "string", "description": "Room ID for collaborative memory (optional)" },
                "source": { "type": "string", "description": "Where the memory comes from: URL, file path or identifier (optional)" },
                "source_type": { "type": "string", "description": "Source type: user, url, file, import, derived, system, unknown (default: user when a source is given)" },
                "author_type": { "type": "string", "enum": ["human", "agent"], "description": "Who wrote it: human or agent (default: agent)" },
                "author": { "type": "string", "description": "Who wrote this memory: the agent, user or tool name (1 to 128 characters). Recorded on the memory with or without a room; in a room it is also the room author (default there: anonymous)." },
                "valid_from": { "type": "string", "description": "When the fact starts to hold (RFC3339, default: now). Read by `at` in recall and list. Must be before valid_until." },
                "valid_until": { "type": "string", "description": "When the fact stops holding (RFC3339, default: no end). Needs valid_from when it is not after the write time." }
            },
            "required": ["content"]
        }
    })
}

pub(super) fn tool_recall() -> Value {
    serde_json::json!({
        "description": "Search the user's long-term memory (memories and documents) for what is already known. Call it at the start of a task and whenever the user refers to something from earlier (a decision, a preference, a project, a person, \"last time\"), before you answer or ask them to repeat it. Returns the most relevant results ranked by embedding similarity. Use type 'all' (default) to search both, 'memory' for memories only, or 'doc' for documents only.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "The search query" },
                "limit": { "type": "integer", "description": "Max results (default 10, at most 100; a larger value is capped at 100, a non-integer is an error)", "default": 10, "maximum": 100 },
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Namespace to search (default: 'default')" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": "Filter by tags (optional)" },
                "min_score": { "type": "number", "description": "Minimum similarity score 0..1 (default: 0.0)" },
                "type": { "type": "string", "enum": ["all", "memory", "doc"], "description": "Search type: 'all' (default, unified), 'memory', or 'doc'" },
                "strategy": { "type": "string", "enum": ["fusion", "hybrid", "vector", "fts5", "graph"], "description": "Recall strategy: 'fusion' (default since 0.16.0, weighted RRF of vector×1.7 + hybrid×1, #1123), 'hybrid' (vector+FTS5 via RRF), 'vector' (similarity only), 'fts5' (keyword only), or 'graph' (hybrid + graph-signal reranking)", "default": "fusion" },
                "explain": { "type": "boolean", "description": "Return per-result ranking signals (#1160): vector similarity/rank, RRF contributions, jaccard/salience/recency/graph boosts. Memory-only: do not pass type with explain." },
                "entity": { "type": "string", "description": "Only memories whose metadata entity equals this value" },
                "category": { "type": "string", "description": "Only memories whose metadata category equals this value" },
                "strict": { "type": "boolean", "description": "Confident matches only (#1650): keep a result when its similarity (the vector-leg cosine, shown as `sim`) reaches [recall] min_score_strict (default 0.5). Results found by full-text search only have no similarity and are dropped. Ranking scores and min_score are unchanged." },
                "min_trust": { "type": "string", "enum": ["human", "agent", "external", "untrusted"], "description": "Lowest provenance tier to return (#1651). Filters the tier (author_type + source_type) before the limit; documents have no tier and are dropped. author_type is self-declared: a convenience filter, not a security boundary, and not a trust state." },
                "enrich": { "type": "boolean", "description": "Attach linked documents and memories to each result" },
                "at": { "type": "string", "description": "Point in time (RFC3339): recall the memories that existed then. Not combinable with explain or pack." },
                "after": { "type": "string", "description": "Only memories created at or after this time (RFC3339). Not combinable with explain or pack." },
                "before": { "type": "string", "description": "Only memories created at or before this time (RFC3339). Not combinable with explain or pack." },
                "pack": { "type": "boolean", "description": "Return a budgeted context pack (#1281): {selected, skipped, budget_used, budget_chars} instead of a bare list. Deterministic, LLM-free, rank-order preserving. Pair with budget_chars and exclude_ids.", "default": false },
                "budget_chars": { "type": "integer", "description": "Character budget for pack mode (default 4000).", "default": 4000 },
                "exclude_ids": { "type": "array", "items": { "type": "string" }, "description": "Memory IDs already injected this turn; excluded from the pack and reported as skipped[reason=excluded]." },
                "cursor": { "type": "string", "description": "Cursor continuation (#1868): the `next_cursor` of a previous page, for the same query, limit and metadata filter. Absent = first page. Not combinable with explain, pack, at or strict." },
                "metadata": { "type": "object", "description": "Metadata equality filter (#1868): key/value pairs a memory's stored metadata must all match (strings as strings, numbers via f64). The response then carries `next_cursor` while rows remain.", "additionalProperties": { "type": ["string", "number", "boolean", "null"] } },
                "full_ids": { "type": "boolean", "description": "Print full UUIDs instead of the 8-char prefix. Use when prefixes are ambiguous (ids are UUIDv7: memories written within ~65s share a prefix, #1357).", "default": false }
            },
            "required": ["query"]
        }
    })
}

pub(super) fn tool_list() -> Value {
    serde_json::json!({
        "description": "List memories, optionally filtered by tag.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "tag": { "type": "string", "description": "Filter by tag (optional)" },
                "limit": { "type": "integer", "description": "Max results (default 10, at most 1000; a larger value is capped at 1000, a non-integer is an error)", "default": 10, "maximum": 1000 },
                "offset": { "type": "integer", "description": "Pagination offset (default 0)", "default": 0 },
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Namespace (optional)" },
                "at": { "type": "string", "description": "Point in time (RFC3339): list the memories that existed then" },
                "include_meta": { "type": "boolean", "description": "Append the total, has_more and next_offset of the page (not with at)", "default": false },
                "full_ids": { "type": "boolean", "description": "Print full UUIDs instead of the 8-char prefix. Use when prefixes are ambiguous (ids are UUIDv7: memories written within ~65s share a prefix, #1357).", "default": false }
            }
        }
    })
}

pub(super) fn tool_get() -> Value {
    serde_json::json!({
        "description": "Fetch a single memory's FULL record by id — content, tags, metadata, timestamps, importance, no truncation. Use after recall/search when you need the complete entry.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Full UUID or unambiguous prefix (8-char id from recall/list works)" }
            },
            "required": ["id"]
        }
    })
}

pub(super) fn tool_provenance() -> Value {
    serde_json::json!({
        "description": "Full provenance report for a memory (#1172): author/source fields, trust tier, source hash at write vs live content hash (tamper evidence), and the full timeline event chain with actor + evidence. Use when auditing why a memory exists, who wrote it, and whether it changed after write.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Full UUID or unambiguous prefix" }
            },
            "required": ["id"]
        }
    })
}

/// Full provenance report for a memory (#1172 Fase 1).
pub(super) fn exec_provenance(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id_arg = args["id"].as_str().ok_or("Missing 'id'")?;
    let id = resolve_id(uteke, id_arg)?;

    let report = uteke
        .provenance(&id)
        .map_err(core_failure)?
        .ok_or_else(|| format!("Memory not found: {id}"))?;

    let text = serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string());
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(super) fn tool_timeline() -> Value {
    serde_json::json!({
        "description": "Timeline event chain for one memory (#347): created/updated/deprecated/forgot/superseded events with actor + evidence. Audit a memory's full lifecycle — who wrote it, when it changed, whether and by whom it was deprecated or deleted. Companion to uteke_provenance (which adds author/source/trust fields).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Full UUID or unambiguous prefix" },
                "limit": { "type": "number", "description": "Max events to return (default 100)" }
            },
            "required": ["id"]
        }
    })
}

/// Timeline event chain for one memory (#347, owner decision 2026-09-18:
/// audit-grade history). Events survive memory deletion, so this also works
/// as a tombstone lookup for forgotten memories.
pub(super) fn exec_timeline(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id_arg = args["id"].as_str().ok_or("Missing 'id'")?;
    let id = resolve_id(uteke, id_arg)?;
    let limit = args["limit"].as_u64().unwrap_or(100).min(1000) as usize;

    let events = uteke.timeline(&id, limit).map_err(core_failure)?;

    let text = serde_json::to_string_pretty(&events).unwrap_or_else(|_| "[]".to_string());
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(super) fn tool_contradictions() -> Value {
    serde_json::json!({
        "description": "List the contradiction resolution ledger (#1172): memories that were superseded and soft-deprecated by conflict resolution, with winner, reason, and timestamp. Audit what the pipeline decided without digging through timeline events.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Filter by namespace" },
                "limit": { "type": "integer", "description": "Max entries (default 50)" }
            },
            "required": []
        }
    })
}

pub(super) fn tool_contradictions_undo() -> Value {
    serde_json::json!({
        "description": "Undo a contradiction resolution (#1172): restore a superseded memory to active, remove the supersession edge pair, and record the undo in the audit trail. Use when a conflict resolution was wrong.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Full UUID or unambiguous prefix of the RETIRED memory to restore" }
            },
            "required": ["id"]
        }
    })
}

/// Contradiction resolution ledger (#1172 Fase 2).
pub(crate) fn exec_contradictions(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let namespace = args["namespace"].as_str();
    let limit = args["limit"].as_u64().unwrap_or(50) as usize;

    let resolutions = uteke
        .contradiction_resolutions(namespace, limit)
        .map_err(core_failure)?;

    let text = serde_json::to_string_pretty(&resolutions).unwrap_or_else(|_| "[]".to_string());
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

/// Undo a contradiction resolution (#1172 Fase 2).
pub(crate) fn exec_contradictions_undo(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id_arg = args["id"].as_str().ok_or("Missing 'id'")?;
    let id = resolve_id(uteke, id_arg)?;

    match uteke.undo_supersession(&id).map_err(core_failure)? {
        Some(winner) => {
            let text = format!(
                "\u{2713} Restored memory {id}\n  was superseded by {winner}\n  supersession edges removed \u{2014} the pair is no longer flagged"
            );
            Ok(ToolResult {
                content: vec![McpContent::Text {
                    r#type: "text".to_string(),
                    text,
                }],
                is_error: false,
            })
        }
        None => Err(format!("No supersession found for memory: {id}")),
    }
}

pub(super) fn tool_supersede() -> Value {
    serde_json::json!({
        "description": "Mark a memory as superseded by a newer one (e.g. a decision pivot). Wires superseded_by/supersedes edges and soft-deprecates the old memory — recall flags the pair so agents don't act on stale info.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "old_id": { "type": "string", "description": "Full UUID or unambiguous prefix of the STALE memory" },
                "new_id": { "type": "string", "description": "Full UUID or unambiguous prefix of the CURRENT memory" },
                "reason": { "type": "string", "description": "Why it was superseded (stored on the deprecation, e.g. 'ADR-0005 pivot')" }
            },
            "required": ["old_id", "new_id"]
        }
    })
}

pub(super) fn tool_update() -> Value {
    serde_json::json!({
        "description": "Partially update a memory — only provided fields change (same semantics as HTTP PUT /memory). Changing content regenerates its embedding.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Full UUID or unambiguous prefix" },
                "content": { "type": "string", "description": "New content (triggers re-embed)" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": "Replacement tag set" },
                "metadata": { "type": "object", "description": "Replacement metadata JSON" },
                "importance": { "type": "number", "description": "0.0–1.0" },
                "pinned": { "type": "boolean", "description": "Pin (never decays) or unpin" },
                "memory_type": { "type": "string", "description": "fact | procedure | preference | decision | context | note | insight | reference | event" },
                "namespace": { "type": "string", "description": "DEPRECATED: namespaces will be removed in a future 0.x release; prefer rooms, tags and author. Move the memory to this namespace (#1181 — plain move, no re-embed); the result carries a deprecation warning." },
                "valid_from": { "type": "string", "description": "When the fact starts to hold (RFC3339). Read by `at` in recall and list." },
                "valid_until": { "type": "string", "description": "When the fact stops holding (RFC3339). Refused on a deprecated memory." }
            },
            "required": ["id"]
        }
    })
}

pub(super) fn tool_forget() -> Value {
    serde_json::json!({
        "description": "Delete a memory by its ID. With reason \"wrong\" (or \"wrong: <note>\") the value is also recorded as rejected and cannot be stored again.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Full UUID or unambiguous prefix (8-char id from recall/list works)" },
                "reason": { "type": "string", "description": "Why it is forgotten. \"wrong\" or \"wrong: <note>\" records a rejected-value tombstone (#1597); other text is kept on the deprecation." }
            },
            "required": ["id"]
        }
    })
}

pub(super) fn tool_search() -> Value {
    serde_json::json!({
        "description": "Keyword (FTS5) text search over stored memories. Faster than semantic recall for exact matches.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Keywords to search for" },
                "limit": { "type": "integer", "description": "Max results (default 10)", "default": 10 },
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Namespace (optional)" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": "Filter by tags (optional)" }
            },
            "required": ["query"]
        }
    })
}

pub(crate) fn tool_capture() -> Value {
    serde_json::json!({
        "description": "Queue one raw conversation turn for later fact extraction (#1466). No embedding, no LLM call now: a scheduled run (uteke-serve) or `uteke extract-queue run` extracts each session's turns together, on a budget. Refused unless [capture] enabled is on in the global uteke.toml. Capturing the same turn twice is a no-op.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "session_id": { "type": "string", "description": "Conversation the turn belongs to; its turns are extracted together" },
                "role": { "type": "string", "enum": ["user", "assistant", "tool"], "description": "Who said it (a tool output keeps its first 2000 characters)" },
                "content": { "type": "string", "description": "The turn text" },
                "source": { "type": "string", "description": "Optional source label (e.g. the client name)" },
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): namespace the extracted facts are stored in" }
            },
            "required": ["session_id", "role", "content"]
        }
    })
}

pub(super) fn tool_pin() -> Value {
    serde_json::json!({
        "description": "Pin a memory so it never decays. Pinned memories are immune to aging and pruning during maintenance cycles.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Full UUID or unambiguous prefix (8-char id from recall/list works)" }
            },
            "required": ["id"]
        }
    })
}

pub(super) fn tool_unpin() -> Value {
    serde_json::json!({
        "description": "Unpin a memory, allowing it to decay normally.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Full UUID or unambiguous prefix (8-char id from recall/list works)" }
            },
            "required": ["id"]
        }
    })
}

/// Decode the arguments of `uteke_remember` into the typed request shared
/// with the HTTP server and the CLI (#1343), under the same rules as
/// `POST /remember` (#1439): content and tags validated at decode, an omitted
/// `type` inferred from the content, an unknown `type` refused, a `type` copied
/// into the metadata, a wrong-shaped `tags` an error and an unknown argument
/// refused. `room` is the one MCP-only argument (it routes the write to a room).
/// The tool exposes no entity/category/metadata/source/author_type fields, so
/// those stay unset.
pub fn decode_remember_args(args: &Value) -> Result<uteke_core::RememberRequest, String> {
    reject_unknown_args(&tool_remember(), args, &[])?;
    let content = args["content"].as_str().ok_or("Missing 'content'")?;
    let tags = match &args["tags"] {
        Value::Null => Vec::new(),
        Value::Array(a) => a
            .iter()
            .map(|v| v.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or("Invalid 'tags': expected an array of strings")?,
        _ => return Err("Invalid 'tags': expected an array of strings".into()),
    };
    let input = uteke_core::RememberInput {
        content: content.to_string(),
        tags,
        namespace: args["namespace"].as_str().map(str::to_string),
        memory_type: match &args["type"] {
            Value::Null => None,
            Value::String(t) => Some(t.clone()),
            _ => return Err("Invalid 'type': expected a string".into()),
        },
        room: args["room"].as_str().map(str::to_string),
        author: args["author"].as_str().map(str::to_string),
        source: args["source"].as_str().map(str::to_string),
        source_type: args["source_type"].as_str().map(str::to_string),
        author_type: args["author_type"].as_str().map(str::to_string),
        valid_from: str_arg(args, "valid_from")?,
        valid_until: str_arg(args, "valid_until")?,
        ..uteke_core::RememberInput::default()
    };
    uteke_core::RememberRequest::decode(input).map_err(|e| e.to_string())
}

pub(crate) fn exec_remember(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let req = decode_remember_args(args)?;
    let namespace = req.namespace.as_deref();
    // The write and its provenance follow-ups run in the core (#1516).
    let run = uteke.run_remember(&req).map_err(core_failure)?;
    let outcome = run.outcome;

    let mut text = format!("✓ Stored memory with ID: {}", outcome.id);
    if let Some(ref warn) = outcome.warning {
        text.push_str(&format!(
            "\n⚠ Embedding NOT written: {warn}\nMemory is keyword-searchable only; run `uteke repair` to backfill."
        ));
    }
    if let Some(summary) = outcome.redaction_summary() {
        text.push_str(&format!(
            "\n⚠ Secrets masked in the stored text (#1464): {summary}"
        ));
    }
    for w in &run.provenance_warnings {
        text.push_str(&format!("\n⚠ Stored, but could not record {w}"));
    }
    text.push_str(&namespace_deprecation_suffix(namespace));
    // #1715: the room this write created is outside `category:title`.
    if let Some(w) = &run.room_warning {
        text.push_str(&format!("\nWarning: {w}"));
    }

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

/// Decode the arguments of `uteke_recall` into the typed request shared with
/// the HTTP server and the CLI (#1343), under the MCP policy: no limit cap,
/// blank queries accepted, `tags: []` kept as a filter.
pub fn decode_recall_args(args: &Value) -> Result<uteke_core::RecallRequest, String> {
    let query = args["query"].as_str().ok_or("Missing 'query'")?;
    // An invalid `limit` is an error, as on `POST /recall`, not a silent default (#1439).
    let limit = match &args["limit"] {
        Value::Null => None,
        v => Some(
            v.as_u64()
                .ok_or("Invalid 'limit': expected a non-negative integer")? as usize,
        ),
    };
    let input = uteke_core::RecallInput {
        query: query.to_string(),
        limit,
        tags: args["tags"].as_array().map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        }),
        namespace: args["namespace"].as_str().map(str::to_string),
        min_score: args["min_score"].as_f64().map(|m| m as f32),
        search_type: args["type"].as_str().map(str::to_string),
        entity: args["entity"].as_str().map(str::to_string),
        category: args["category"].as_str().map(str::to_string),
        strict: args["strict"].as_bool().unwrap_or(false),
        min_trust: args["min_trust"].as_str().map(str::to_string),
        enrich: args["enrich"].as_bool().unwrap_or(false),
        at: args["at"].as_str().map(str::to_string),
        after: args["after"].as_str().map(str::to_string),
        before: args["before"].as_str().map(str::to_string),
        pack: args["pack"].as_bool().unwrap_or(false),
        budget_chars: args["budget_chars"].as_u64().map(|b| b as usize),
        exclude_ids: args["exclude_ids"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        strategy: args["strategy"].as_str().map(str::to_string),
        explain: args["explain"].as_bool().unwrap_or(false),
        cursor: match args.get("cursor") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(Value::String(s)) => Some(s.clone()),
            // Parity with the HTTP surface (#1868): a wrong-typed cursor is
            // an error, never a silent restart at page 1.
            Some(_) => return Err("cursor must be a string".to_string()),
        },
        metadata: match args.get("metadata") {
            None | Some(Value::Null) => None,
            // Parity with the HTTP surface: a present metadata must be a
            // JSON object (empty object = paged mode with no filter).
            Some(v) if v.as_object().is_some() => Some(v.clone()),
            Some(_) => return Err("metadata must be a JSON object of key/value pairs".to_string()),
        },
    };
    uteke_core::RecallRequest::decode(input).map_err(|e| e.to_string())
}

pub(crate) fn exec_recall(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    reject_unknown_args(&tool_recall(), args, &["full_ids"])?;
    let mut req = decode_recall_args(args)?;
    // The documented MCP default is memories and documents; the shared
    // execution treats an absent type as memory-only, so name it here. Explain
    // is memory-only and keeps its type absent.
    if !req.explain {
        req = req.with_default_search_type("all");
    }
    let full_ids = args["full_ids"].as_bool().unwrap_or(false);

    // The similarity floor and the strategy fall back to `[recall]` of
    // uteke.toml (defaults equal the built-ins), as `POST /recall` does.
    let recall = uteke.recall_settings();
    let defaults = uteke_core::recall_exec::RecallDefaults {
        min_score: Some(recall.min_score),
        min_score_strict: Some(recall.min_score_strict),
        default_strategy: Some(recall.default_strategy.as_str()),
        ..Default::default()
    };
    // The same decision tree as `POST /recall` (#1439): a guard failure or an
    // unknown strategy/type is the bare message; anything else is `Failed: ...`.
    let output = uteke.run_recall(&req, defaults).map_err(|e| match e {
        // The wire name of `search_type` is `type` on this tool.
        uteke_core::Error::Validation(msg) => msg.replace("omit search_type", "omit type"),
        other => core_failure(other),
    })?;

    let text_result = |text: String| ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    };
    use uteke_core::recall_exec::RecallOutput;
    match output {
        RecallOutput::Explained(explained) => {
            if explained.is_empty() {
                return Ok(text_result("No results found.".to_string()));
            }
            Ok(text_result(
                serde_json::to_string_pretty(&explained).unwrap_or_else(|_| "[]".to_string()),
            ))
        }
        RecallOutput::Packed(pack) => {
            if pack.selected.is_empty() {
                return Ok(text_result("No results fit the budget.".to_string()));
            }
            Ok(text_result(
                serde_json::to_string_pretty(&pack).unwrap_or_else(|_| "{}".to_string()),
            ))
        }
        RecallOutput::Unified(results) => {
            if results.is_empty() {
                return Ok(text_result("No results found.".to_string()));
            }
            let mut lines = Vec::new();
            for (i, r) in results.iter().enumerate() {
                let type_label = match r.result_type {
                    uteke_core::SearchResultType::Memory => "[mem]",
                    uteke_core::SearchResultType::Document => "[doc]",
                };
                let detail = match &r.result_type {
                    uteke_core::SearchResultType::Memory => r
                        .memory_id
                        .as_ref()
                        .map(|id| {
                            format!(
                                " (id: {}{})",
                                display_id(id, full_ids),
                                hit_signals(r.similarity, r.trust_tier)
                            )
                        })
                        .unwrap_or_default(),
                    uteke_core::SearchResultType::Document => r
                        .doc_slug
                        .as_ref()
                        .map(|slug| format!(" (slug: {})", slug))
                        .unwrap_or_default(),
                };
                lines.push(format!(
                    "{}{}. [{:.2}] {}",
                    i + 1,
                    type_label,
                    r.score,
                    r.content
                ));
                if !detail.is_empty() {
                    lines.push(format!("       {}", detail));
                }
                if let Some(line) = rooms_text(&r.rooms) {
                    lines.push(line);
                }
                // #1053: flag memories superseded by a newer decision so agents
                // don't act on stale info.
                if let uteke_core::SearchResultType::Memory = r.result_type {
                    if let Some(mid) = &r.memory_id {
                        if let Ok(Some(newer)) = uteke.supersession_of(mid) {
                            let short: String = newer.chars().take(8).collect();
                            lines.push(format!(
                                "       ⚠ superseded by {short} — verify before acting"
                            ));
                        }
                    }
                }
            }
            Ok(text_result(lines.join("\n")))
        }
        // Memory-only results (a point in time was given): the same shape as
        // the unified lines, all memories.
        RecallOutput::Memories { results, .. } => {
            if results.is_empty() {
                return Ok(text_result("No results found.".to_string()));
            }
            let mut lines = Vec::new();
            for (i, r) in results.iter().enumerate() {
                lines.push(format!(
                    "{}[mem]. [{:.2}] {}",
                    i + 1,
                    r.score,
                    r.memory.content
                ));
                lines.push(format!(
                    "       (id: {}{})",
                    display_id(&r.memory.id, full_ids),
                    hit_signals(r.similarity, Some(uteke_core::TrustTier::of(&r.memory)))
                ));
                if let Some(line) = rooms_text(&r.rooms) {
                    lines.push(line);
                }
            }
            Ok(text_result(lines.join("\n")))
        }
        // Paged recall (#1868): the same result lines, wrapped in a JSON
        // object that carries `next_cursor` inside the payload (not after
        // the uteke-recall wrapper).
        RecallOutput::Paged {
            results,
            next_cursor,
        } => {
            if results.is_empty() {
                return Ok(text_result(
                    serde_json::to_string_pretty(&serde_json::json!({
                        "results": [],
                        "next_cursor": next_cursor,
                    }))
                    .unwrap_or_else(|_| "{}".to_string()),
                ));
            }
            let mut lines = Vec::new();
            for (i, r) in results.iter().enumerate() {
                let type_label = match r.result_type {
                    uteke_core::SearchResultType::Memory => "[mem]",
                    uteke_core::SearchResultType::Document => "[doc]",
                };
                let detail = match &r.result_type {
                    uteke_core::SearchResultType::Memory => r
                        .memory_id
                        .as_ref()
                        .map(|id| {
                            format!(
                                " (id: {}{})",
                                display_id(id, full_ids),
                                hit_signals(r.similarity, r.trust_tier)
                            )
                        })
                        .unwrap_or_default(),
                    uteke_core::SearchResultType::Document => r
                        .doc_slug
                        .as_ref()
                        .map(|slug| format!(" (slug: {})", slug))
                        .unwrap_or_default(),
                };
                lines.push(format!(
                    "{}{}. [{:.2}] {}",
                    i + 1,
                    type_label,
                    r.score,
                    r.content
                ));
                if !detail.is_empty() {
                    lines.push(format!("       {}", detail));
                }
                if let Some(line) = rooms_text(&r.rooms) {
                    lines.push(line);
                }
            }
            let mut payload = serde_json::Map::new();
            payload.insert(
                "results".to_string(),
                serde_json::Value::String(lines.join("\n")),
            );
            if let Some(c) = next_cursor {
                payload.insert("next_cursor".to_string(), serde_json::Value::String(c));
            }
            Ok(text_result(
                serde_json::to_string_pretty(&serde_json::Value::Object(payload))
                    .unwrap_or_else(|_| "{}".to_string()),
            ))
        }
    }
}

/// Decode the arguments of `uteke_list` into the typed request shared with
/// the HTTP server and the CLI (#1343), under the MCP policy: default limit
/// 20, no cap. Fields of the wrong type fall back to their defaults. The tool
/// exposes no `at`/`include_meta`, so those stay unset.
pub fn decode_list_args(args: &Value) -> Result<uteke_core::ListRequest, String> {
    // A field of the wrong type is an error, as on `POST /list`, not a silent
    // default (#1439).
    let uint = |key: &str| -> Result<Option<usize>, String> {
        match &args[key] {
            Value::Null => Ok(None),
            v => v
                .as_u64()
                .map(|n| Some(n as usize))
                .ok_or_else(|| format!("Invalid '{key}': expected a non-negative integer")),
        }
    };
    let text = |key: &str| -> Result<Option<String>, String> {
        match &args[key] {
            Value::Null => Ok(None),
            Value::String(s) => Ok(Some(s.clone())),
            _ => Err(format!("Invalid '{key}': expected a string")),
        }
    };
    let include_meta = match &args["include_meta"] {
        Value::Null => false,
        Value::Bool(b) => *b,
        _ => return Err("Invalid 'include_meta': expected a boolean".to_string()),
    };
    let input = uteke_core::ListInput {
        tag: text("tag")?,
        limit: uint("limit")?,
        offset: uint("offset")?,
        namespace: text("namespace")?,
        at: text("at")?,
        include_meta,
    };
    uteke_core::ListRequest::decode(input).map_err(|e| e.to_string())
}

pub(crate) fn exec_list(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    reject_unknown_args(&tool_list(), args, &["full_ids"])?;
    let req = decode_list_args(args)?;
    let full_ids = args["full_ids"].as_bool().unwrap_or(false);

    // The same page / point-in-time / envelope choice as `POST /list` (#1439).
    use uteke_core::list_exec::ListOutput;
    let (memories, footer) = match uteke.run_list(&req).map_err(core_failure)? {
        ListOutput::Memories(m) => (m, None),
        ListOutput::Page {
            memories,
            total,
            meta,
        } => {
            let next = meta
                .next_offset
                .map_or("none".to_string(), |n| n.to_string());
            (
                memories,
                Some(format!(
                    "-- total {total}, has_more {}, next_offset {next}",
                    meta.has_more
                )),
            )
        }
    };

    if memories.is_empty() {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: "No memories found.".to_string(),
            }],
            is_error: false,
        });
    }

    let mut lines: Vec<String> = memories
        .iter()
        .map(|m| {
            let id = display_id(&m.id, full_ids);
            format!("[{id}] {} ({})", m.content, m.tags.join(", "))
        })
        .collect();
    lines.extend(footer);

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: lines.join("\n"),
        }],
        is_error: false,
    })
}

/// #1053: mark old_id superseded by new_id — wires the edge pair
/// (superseded_by / supersedes) and soft-deprecates the old memory.
pub(crate) fn exec_supersede(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let old_arg = args["old_id"].as_str().ok_or("Missing 'old_id'")?;
    let new_arg = args["new_id"].as_str().ok_or("Missing 'new_id'")?;
    let reason = args["reason"].as_str();
    let old_id = resolve_id(uteke, old_arg)?;
    let new_id = resolve_id(uteke, new_arg)?;

    let (o, n) = uteke
        .supersede(&old_id, &new_id, reason)
        .map_err(core_failure)?;

    let mut text = format!("✓ Superseded {o} → {n}");
    text.push_str("\n  old memory soft-deprecated (restore: uteke lifecycle promote)");
    text.push_str("\n  recall results now flag the pair until the old row is pruned");
    if let Some(r) = reason {
        text.push_str(&format!("\n  reason: {r}"));
    }

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

/// #1049: read a single memory by id (or unambiguous prefix) — full record,
/// no truncation. recall/search return ranked excerpts; list truncates.
pub(crate) fn exec_get(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id_arg = args["id"].as_str().ok_or("Missing 'id'")?;
    let id = resolve_id(uteke, id_arg)?;

    let m = uteke
        .get_by_id(&id)
        .map_err(core_failure)?
        .ok_or_else(|| format!("Memory not found: {id}"))?;

    let body = serde_json::json!({
        "id": m.id,
        "content": m.content,
        "tags": m.tags,
        "metadata": m.metadata,
        "namespace": m.namespace,
        "memory_type": m.memory_type,
        "importance": m.importance,
        "pinned": m.pinned,
        "deprecated": m.deprecated,
        "created_at": m.created_at,
        "updated_at": m.updated_at,
        "last_accessed": m.last_accessed,
        "access_count": m.access_count,
        "source": m.source,
    });

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: serde_json::to_string_pretty(&body)
                .map_err(|e| format!("Serialization failed: {e}"))?,
        }],
        is_error: false,
    })
}

/// #1049: partial update — same semantics as HTTP PUT /memory (#659):
/// only provided fields change; content changes regenerate the embedding.
pub(crate) fn exec_update(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id_arg = args["id"].as_str().ok_or("Missing 'id'")?;
    let id = resolve_id(uteke, id_arg)?;

    let content = args["content"].as_str();
    let importance = args["importance"].as_f64();
    let pinned = args["pinned"].as_bool();
    let memory_type = args["memory_type"].as_str();
    let tags: Option<Vec<String>> = args["tags"].as_array().map(|a| {
        a.iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    });
    let metadata = args.get("metadata").filter(|m| !m.is_null());

    // One core execution (#1751): the validity is checked before the fields
    // and written after them (#1598), then the namespace moves (#1181).
    let request = uteke_core::UpdateRequest::decode(uteke_core::UpdateInput {
        id: id.clone(),
        content: content.map(str::to_string),
        tags,
        metadata: metadata.cloned(),
        importance,
        pinned,
        memory_type: memory_type.map(str::to_string),
        namespace: args["namespace"].as_str().map(str::to_string),
        valid_from: str_arg(args, "valid_from")?,
        valid_until: str_arg(args, "valid_until")?,
    })
    .map_err(|e| e.to_string())?;
    let outcome = match uteke.run_update(&request) {
        Ok(run) => run,
        Err(uteke_core::Error::NotFound(msg)) => {
            return Ok(ToolResult {
                content: vec![McpContent::Text {
                    r#type: "text".to_string(),
                    text: msg,
                }],
                is_error: true,
            });
        }
        Err(e) => return Err(core_failure(e)),
    };

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!(
                "✓ Updated memory {id}{}{}",
                outcome
                    .redaction_summary()
                    .map(|s| format!("\n⚠ Secrets masked in the stored text (#1464): {s}"))
                    .unwrap_or_default(),
                namespace_deprecation_suffix(args["namespace"].as_str())
            ),
        }],
        is_error: false,
    })
}

pub(crate) fn exec_forget(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    // The tool takes an id only: a `tag` or `namespace` is refused rather than
    // ignored, so an extra key can never widen the target. The id is resolved
    // by the typed request shared with HTTP and the CLI (#1343, #1439).
    reject_unknown_args(&tool_forget(), args, &[])?;
    let id_arg = args["id"].as_str().ok_or("Missing 'id'")?;
    let request = uteke_core::ForgetRequest::decode(uteke_core::ForgetInput {
        id: Some(id_arg.to_string()),
        ..Default::default()
    })
    .map_err(|e| e.message().to_string())?;
    let id = request
        .resolve(uteke)
        .map_err(|e| e.message().to_string())?
        .ok_or("Missing 'id'")?;

    let reason = args["reason"].as_str();
    uteke
        .forget_with_reason(&id, reason)
        .map_err(core_failure)?;
    let rejected = reason.is_some_and(uteke_core::tombstone::is_wrong_reason);

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: if rejected {
                format!("✓ Forgotten: {id} (rejected as wrong: this value cannot be stored again)")
            } else {
                format!("✓ Forgotten: {id}")
            },
        }],
        is_error: false,
    })
}

pub(crate) fn exec_search(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let query = args["query"].as_str().ok_or("Missing 'query'")?;
    let limit = args["limit"].as_u64().unwrap_or(10) as usize;
    let namespace = args["namespace"].as_str();

    let tags_filter: Option<Vec<&str>> = args["tags"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>());
    let tags_ref = tags_filter.as_deref();

    let results = uteke
        .search(query, limit, tags_ref, namespace)
        .map_err(core_failure)?;

    if results.is_empty() {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: "No memories found.".to_string(),
            }],
            is_error: false,
        });
    }

    let mut lines: Vec<String> = Vec::with_capacity(results.len());
    for sr in &results {
        lines.push(format!("[{:.2}] {}", sr.score, sr.memory.content));
        if let Some(line) = rooms_text(&sr.rooms) {
            lines.push(line);
        }
    }

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: lines.join("\n"),
        }],
        is_error: false,
    })
}

pub(crate) fn exec_capture(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    if !uteke.capture_settings().enabled {
        return Err(
            "Capture is off: set `enabled = true` under [capture] in the global uteke.toml"
                .to_string(),
        );
    }
    let session = args["session_id"]
        .as_str()
        .ok_or("Missing required parameter: session_id")?;
    let content = args["content"]
        .as_str()
        .ok_or("Missing required parameter: content")?;
    let role: uteke_core::capture::Role = args["role"]
        .as_str()
        .ok_or("Missing required parameter: role")?
        .parse()
        .map_err(|e: uteke_core::Error| e.to_string())?;
    let out = uteke
        .capture(
            session,
            role,
            content,
            args["source"].as_str(),
            args["namespace"].as_str(),
        )
        .map_err(core_failure)?;
    let text = if out.duplicate {
        format!("Already captured: {}", out.id)
    } else {
        format!("✓ Captured: {}", out.id)
    };
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(crate) fn exec_pin(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id_arg = args["id"].as_str().ok_or("Missing 'id'")?;
    let id = resolve_id(uteke, id_arg)?;

    match uteke.pin(&id) {
        Ok(true) => Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Pinned memory: {id}"),
            }],
            is_error: false,
        }),
        Ok(false) => Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Memory not found: {id}"),
            }],
            is_error: true,
        }),
        Err(e) => Err(core_failure(e)),
    }
}

pub(super) fn exec_unpin(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id_arg = args["id"].as_str().ok_or("Missing 'id'")?;
    let id = resolve_id(uteke, id_arg)?;

    match uteke.unpin(&id) {
        Ok(true) => Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Unpinned memory: {id}"),
            }],
            is_error: false,
        }),
        Ok(false) => Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Memory not found: {id}"),
            }],
            is_error: true,
        }),
        Err(e) => Err(core_failure(e)),
    }
}
