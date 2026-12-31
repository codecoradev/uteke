//! Tools for rooms, and the links between rooms and documents.

use serde_json::Value;
use uteke_core::Uteke;

use super::{
    core_failure, display_id, namespace_deprecation_suffix, reject_unknown_args, resolve_id,
    rooms_text,
};
use crate::{McpContent, ToolResult};

pub(crate) fn tool_room_recall() -> Value {
    serde_json::json!({
        "description": "Semantic recall within a room context. Requires an EXISTING room_id (create via uteke_room_create first) — unknown room ids error at call time. Searches across all namespaces in the room using hybrid RRF ranking. Optional min_score, tags (any-of), pack/budget_chars/exclude_ids (budgeted context pack) mirror uteke_recall; every result carries its memory id.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Room identifier" },
                "query": { "type": "string", "description": "Search query" },
                "limit": { "type": "integer", "description": "Max results (default 5)", "default": 5 },
                "min_score": { "type": "number", "description": "Minimum score; weaker results are dropped (default 0.0)" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": "Keep only memories that carry at least one of these tags (optional)" },
                "pack": { "type": "boolean", "description": "Return a budgeted context pack (#1281): {selected, skipped, budget_used, budget_chars} instead of a bare list. Deterministic, LLM-free, rank-order preserving. Pair with budget_chars and exclude_ids.", "default": false },
                "budget_chars": { "type": "integer", "description": "Character budget for pack mode (default 4000).", "default": 4000 },
                "exclude_ids": { "type": "array", "items": { "type": "string" }, "description": "Memory IDs already injected this turn; excluded from the pack and reported as skipped[reason=excluded]." },
                "full_ids": { "type": "boolean", "description": "Print full UUIDs instead of the 8-char prefix in the id line (ids are UUIDv7, prefixes collide, #1357).", "default": false }
            },
            "required": ["room_id", "query"]
        }
    })
}

pub(super) fn tool_room_memories() -> Value {
    serde_json::json!({
        "description": "List all memories in a room chronologically (by joined_at). Cross-namespace: returns memories from all namespaces. Use this for full timeline listing without semantic ranking.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Room identifier" },
                "author": { "type": "string", "description": "Optional author filter" },
                "limit": { "type": "integer", "description": "Max results (default 100)", "default": 100 },
                "full_ids": { "type": "boolean", "description": "Print full UUIDs instead of the 8-char prefix. Use when prefixes are ambiguous (ids are UUIDv7: memories written within ~65s share a prefix, #1357).", "default": false }
            },
            "required": ["room_id"]
        }
    })
}

pub(super) fn tool_room_create() -> Value {
    serde_json::json!({
        "description": "Create a new room for collaborative memory. A room groups memories by topic with participant tracking.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Unique room identifier" },
                "title": { "type": "string", "description": "Room title (optional)" },
                "namespace": { "type": "string", "description": "DEPRECATED: namespaces will be removed in a future 0.x release; prefer rooms, tags and author. Namespace for the room (default: 'default')." }
            },
            "required": ["room_id"]
        }
    })
}

pub(crate) fn tool_room_list() -> Value {
    serde_json::json!({
        "description": "List all rooms, optionally filtered by namespace and/or by a case-insensitive substring of the room id or title.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Filter by namespace (omit for all)" },
                "name": { "type": "string", "description": "Keep only rooms whose id or title contains this text, case-insensitive (omit for all)" }
            }
        }
    })
}

pub(super) fn tool_room_delete() -> Value {
    serde_json::json!({
        "description": "Unregister a room: its links are removed and the memories are retained (they are not deleted). To delete a memory, use uteke_forget with its id.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Room identifier to delete" }
            },
            "required": ["room_id"]
        }
    })
}

pub(super) fn tool_room_rename() -> Value {
    serde_json::json!({
        "description": "Rename a room. The registry row and every member/document link move in one transaction; title, description, and namespace are preserved (#1202).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "from": { "type": "string", "description": "Current room identifier" },
                "to": { "type": "string", "description": "New room identifier (must not exist)" }
            },
            "required": ["from", "to"]
        }
    })
}

pub(super) fn tool_room_update() -> Value {
    serde_json::json!({
        "description": "Update a room's title and/or description. Omitted fields stay unchanged (#1202).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Room identifier" },
                "title": { "type": "string", "description": "New title (omit to keep current)" },
                "description": { "type": "string", "description": "New description (omit to keep current)" }
            },
            "required": ["room_id"]
        }
    })
}

pub(super) fn tool_room_memory_move() -> Value {
    serde_json::json!({
        "description": "Move a memory from one room to another, preserving the link's author/role/joined_at provenance (#1202).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "memory_id": { "type": "string", "description": "Memory identifier" },
                "from_room": { "type": "string", "description": "Source room (memory must be a member)" },
                "to_room": { "type": "string", "description": "Target room (must exist)" }
            },
            "required": ["memory_id", "from_room", "to_room"]
        }
    })
}

pub(super) fn tool_room_link_memory() -> Value {
    serde_json::json!({
        "description": "Add an EXISTING memory to a room without copying it (#1589). Idempotent: linking twice is not an error and keeps the first link.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "memory_id": { "type": "string", "description": "Full UUID or unambiguous prefix" },
                "room_id": { "type": "string", "description": "Room to add the memory to (must exist)" },
                "author": { "type": "string", "description": "Who adds it (default: anonymous)" }
            },
            "required": ["memory_id", "room_id"]
        }
    })
}

pub(super) fn tool_room_stats() -> Value {
    serde_json::json!({
        "description": "Show room statistics including memory count, participant list, and activity timestamps.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Room identifier" }
            },
            "required": ["room_id"]
        }
    })
}

pub(super) fn tool_room_search() -> Value {
    serde_json::json!({
        "description": "Find rooms for a topic (#1704). Use it when you do not know which room holds something; do not list every room. Fuses a match on room id, title and description with the rooms of the memories a recall of the query finds, so a room with no title is still found by its content. Returns the best rooms first, each with its id, name, description, memory count, last update and up to two matching memories to check before opening it with uteke_room_recall. Keep the query short (2-3 keywords).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "What the room is about (keywords)" },
                "limit": { "type": "integer", "description": "Max rooms (default 10, max 100)", "default": 10 },
                "namespace": { "type": "string", "description": "Only rooms of this namespace (DEPRECATED, prefer no filter)" },
                "full_ids": { "type": "boolean", "description": "Show full memory ids instead of 8-character prefixes", "default": false }
            },
            "required": ["query"]
        }
    })
}

pub(super) fn tool_room_summary() -> Value {
    serde_json::json!({
        "description": "Generate a topic clustering summary for a room. Returns topic clusters, participants, time range, top tags, recent decisions, and pinned highlights.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Room identifier" }
            },
            "required": ["room_id"]
        }
    })
}

pub(super) fn tool_room_document() -> Value {
    serde_json::json!({
        "description": "Generate a structured document from room memories, grouped by memory type (decisions, facts, procedures, preferences, etc.). Useful for producing meeting minutes or decision records.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Room identifier" }
            },
            "required": ["room_id"]
        }
    })
}

pub(super) fn tool_room_add_document() -> Value {
    serde_json::json!({
        "description": "Link a document to a room. The document must already exist (use uteke_doc_upsert first).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Room identifier" },
                "doc_slug": { "type": "string", "description": "Document slug to link" }
            },
            "required": ["room_id", "doc_slug"]
        }
    })
}

pub(super) fn tool_room_remove_document() -> Value {
    serde_json::json!({
        "description": "Unlink a document from a room. Does not delete the document itself.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Room identifier" },
                "doc_slug": { "type": "string", "description": "Document slug to unlink" }
            },
            "required": ["room_id", "doc_slug"]
        }
    })
}

pub(super) fn tool_room_list_documents() -> Value {
    serde_json::json!({
        "description": "List all document slugs linked to a room.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "room_id": { "type": "string", "description": "Room identifier" }
            },
            "required": ["room_id"]
        }
    })
}

pub(super) fn tool_doc_list_rooms() -> Value {
    serde_json::json!({
        "description": "List all rooms that reference a specific document.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "doc_slug": { "type": "string", "description": "Document slug to look up" }
            },
            "required": ["doc_slug"]
        }
    })
}

/// Parsed arguments of `uteke_room_recall` (same names and defaults as
/// `uteke_recall` where they overlap).
#[derive(Debug, PartialEq)]
pub(crate) struct RoomRecallArgs {
    pub(crate) limit: usize,
    pub(crate) min_score: f32,
    pub(crate) tags: Vec<String>,
    pub(crate) pack: bool,
    pub(crate) budget_chars: usize,
    pub(crate) exclude_ids: Vec<String>,
    pub(crate) full_ids: bool,
}

pub(crate) fn parse_room_recall_args(args: &Value) -> RoomRecallArgs {
    let strings = |key: &str| -> Vec<String> {
        args[key]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    RoomRecallArgs {
        limit: args["limit"].as_u64().unwrap_or(5) as usize,
        min_score: args["min_score"].as_f64().unwrap_or(0.0).max(0.0) as f32,
        tags: strings("tags"),
        pack: args["pack"].as_bool().unwrap_or(false),
        budget_chars: args["budget_chars"].as_u64().unwrap_or(4000) as usize,
        exclude_ids: strings("exclude_ids"),
        full_ids: args["full_ids"].as_bool().unwrap_or(false),
    }
}

/// Plain-list output: the historical `[score] content` line, followed by an
/// indented `(id: …)` line so the result can be passed to `uteke_provenance`,
/// `uteke_get` or `exclude_ids`.
pub(crate) fn format_room_recall_lines(
    results: &[uteke_core::SearchResult],
    full_ids: bool,
) -> Vec<String> {
    let mut lines = Vec::with_capacity(results.len() * 2);
    for sr in results {
        lines.push(format!("[{:.2}] {}", sr.score, sr.memory.content));
        lines.push(format!(
            "       (id: {})",
            display_id(&sr.memory.id, full_ids)
        ));
        if let Some(line) = rooms_text(&sr.rooms) {
            lines.push(line);
        }
    }
    lines
}

pub(crate) fn exec_room_recall(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;
    let query = args["query"].as_str().ok_or("Missing 'query'")?;
    let a = parse_room_recall_args(args);
    let tag_refs: Vec<&str> = a.tags.iter().map(String::as_str).collect();
    let tags = (!tag_refs.is_empty()).then_some(tag_refs.as_slice());

    let text_result = |text: String| ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    };

    // Budgeted context pack (#1335, same envelope as uteke_recall #1281).
    if a.pack {
        let pack = uteke
            .recall_room_packed(
                room_id,
                query,
                a.limit,
                None,
                a.min_score,
                tags,
                a.budget_chars,
                &a.exclude_ids,
            )
            .map_err(core_failure)?;
        // Nothing matched at all: say so. Otherwise return the pack even when
        // `selected` is empty, so `skipped` explains why (excluded / budget).
        if pack.selected.is_empty() && pack.skipped.is_empty() {
            return Ok(text_result("No memories found in room.".to_string()));
        }
        return Ok(text_result(
            serde_json::to_string_pretty(&pack).unwrap_or_else(|_| "{}".to_string()),
        ));
    }

    let results = uteke
        .recall_room_semantic_filtered(room_id, query, a.limit, None, a.min_score, tags)
        .map_err(core_failure)?;

    if results.is_empty() {
        return Ok(text_result("No memories found in room.".to_string()));
    }
    Ok(text_result(
        format_room_recall_lines(&results, a.full_ids).join("\n"),
    ))
}

pub(super) fn exec_room_memories(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;
    let author = args["author"].as_str();
    let limit = args["limit"].as_u64().unwrap_or(100) as usize;
    let full_ids = args["full_ids"].as_bool().unwrap_or(false);

    let memories = uteke
        .recall_room(room_id, author, limit)
        .map_err(core_failure)?;

    if memories.is_empty() {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: "No memories found in room.".to_string(),
            }],
            is_error: false,
        });
    }

    let lines: Vec<String> = memories
        .iter()
        .map(|m| {
            // #1052/#1048: include the short id so the next tool call
            // (pin/forget/graph edges) can act on the row directly.
            let created = m.created_at.format("%Y-%m-%d %H:%M");
            let id = display_id(&m.id, full_ids);
            format!("[{created} | {} | {}] {}", id, m.namespace, m.content)
        })
        .collect();
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: lines.join("\n"),
        }],
        is_error: false,
    })
}

/// The stage-1 naming warning (#1715) as a line to append to a create or
/// rename result; empty when the id has the `category:title` shape.
fn room_id_warning_suffix(room_id: &str) -> String {
    uteke_core::room_naming::room_id_warning(room_id)
        .map(|w| format!("\nWarning: {w}"))
        .unwrap_or_default()
}

pub(crate) fn exec_room_create(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;
    let title = args["title"].as_str();
    let namespace = args["namespace"].as_str().unwrap_or("default");

    uteke
        .create_room(room_id, title, namespace)
        .map_err(core_failure)?;

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!(
                "Room created: {room_id} (namespace: {namespace}){}{}",
                namespace_deprecation_suffix(Some(namespace)),
                room_id_warning_suffix(room_id)
            ),
        }],
        is_error: false,
    })
}

/// Keep rooms whose id or title contains `name` (case-insensitive, #1336).
/// A blank `name` keeps everything.
pub(crate) fn filter_rooms_by_name(
    rooms: Vec<uteke_core::Room>,
    name: Option<&str>,
) -> Vec<uteke_core::Room> {
    let needle = name.map(|n| n.trim().to_lowercase()).unwrap_or_default();
    if needle.is_empty() {
        return rooms;
    }
    rooms
        .into_iter()
        .filter(|r| {
            r.id.to_lowercase().contains(&needle)
                || r.title
                    .as_deref()
                    .is_some_and(|t| t.to_lowercase().contains(&needle))
        })
        .collect()
}

pub(super) fn exec_room_list(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let namespace = args["namespace"].as_str();

    let rooms = filter_rooms_by_name(
        uteke.list_rooms(namespace).map_err(core_failure)?,
        args["name"].as_str(),
    );

    if rooms.is_empty() {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: "No rooms found.".to_string(),
            }],
            is_error: false,
        });
    }

    let lines: Vec<String> = rooms
        .iter()
        .map(|r| {
            let title = r.title.as_deref().unwrap_or("(no title)");
            format!("[{}] {} (ns: {})", r.id, title, r.namespace)
        })
        .collect();

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!("Rooms ({}):\n{}", rooms.len(), lines.join("\n")),
        }],
        is_error: false,
    })
}

pub(crate) fn exec_room_delete(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;

    let unlinked = uteke.delete_room(room_id).map_err(core_failure)?;

    let text = format!(
        "Room '{room_id}' unregistered. {unlinked} memory link(s) removed; the memories are retained, no longer linked to any room. To delete a memory, use uteke_forget with its id."
    );

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(crate) fn exec_room_rename(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let from = args["from"].as_str().ok_or("Missing 'from'")?;
    let to = args["to"].as_str().ok_or("Missing 'to'")?;

    uteke.rename_room(from, to).map_err(core_failure)?;

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!(
                "✓ Room '{from}' renamed to '{to}' — all links moved atomically; '{from}' still works as an alias{}",
                room_id_warning_suffix(to)
            ),
        }],
        is_error: false,
    })
}

pub(super) fn exec_room_update(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;
    let title = args["title"].as_str();
    let description = args["description"].as_str();

    let room = uteke
        .update_room(room_id, title, description)
        .map_err(core_failure)?
        .ok_or_else(|| format!("Room not found: {room_id}"))?;

    let title_out = room.title.as_deref().unwrap_or("(none)");
    let desc_out = room.description.as_deref().unwrap_or("(none)");
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!(
                "✓ Room '{room_id}' updated — title: {title_out}, description: {desc_out}"
            ),
        }],
        is_error: false,
    })
}

pub(super) fn exec_room_memory_move(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let memory_id = args["memory_id"].as_str().ok_or("Missing 'memory_id'")?;
    let from_room = args["from_room"].as_str().ok_or("Missing 'from_room'")?;
    let to_room = args["to_room"].as_str().ok_or("Missing 'to_room'")?;

    let moved = uteke
        .move_memory_to_room(memory_id, from_room, to_room)
        .map_err(core_failure)?;
    if moved == 0 {
        return Err(format!(
            "Memory '{memory_id}' has no link in room '{from_room}'"
        ));
    }

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!("✓ Memory '{memory_id}' moved from '{from_room}' to '{to_room}'"),
        }],
        is_error: false,
    })
}

pub(super) fn exec_room_link_memory(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    reject_unknown_args(&tool_room_link_memory(), args, &[])?;
    let memory_arg = args["memory_id"].as_str().ok_or("Missing 'memory_id'")?;
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;
    let author = args["author"].as_str().unwrap_or("anonymous");
    let memory_id = resolve_id(uteke, memory_arg)?;
    let linked = uteke
        .add_memory_to_room(&memory_id, room_id, author)
        .map_err(core_failure)?;
    let text = if linked {
        format!("✓ Memory '{memory_id}' added to room '{room_id}'")
    } else {
        format!("✓ Memory '{memory_id}' was already in room '{room_id}'")
    };
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(super) fn exec_room_search(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let query = args["query"].as_str().ok_or("Missing 'query'")?;
    let limit = args["limit"].as_u64().unwrap_or(0) as usize;
    let namespace = args["namespace"].as_str();
    let full_ids = args["full_ids"].as_bool().unwrap_or(false);
    let hits = uteke
        .search_rooms(query, limit, namespace)
        .map_err(core_failure)?;
    let text = if hits.is_empty() {
        "No rooms found.".to_string()
    } else {
        let mut lines = Vec::new();
        for (i, hit) in hits.iter().enumerate() {
            let name = if hit.room_name == hit.room_id {
                String::new()
            } else {
                format!(" ({})", hit.room_name)
            };
            lines.push(format!(
                "{}. {}{} - {} memories, updated {}",
                i + 1,
                hit.room_id,
                name,
                hit.memory_count,
                hit.updated_at
            ));
            if let Some(description) = &hit.description {
                lines.push(format!("       {description}"));
            }
            for m in &hit.matches {
                lines.push(format!(
                    "       match (id: {}): {}",
                    display_id(&m.memory_id, full_ids),
                    m.snippet
                ));
            }
        }
        lines.join("\n")
    };
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(super) fn exec_room_stats(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;

    let stats = uteke.room_stats(room_id).map_err(core_failure)?;

    let stats = match stats {
        Some(s) => s,
        None => {
            return Ok(ToolResult {
                content: vec![McpContent::Text {
                    r#type: "text".to_string(),
                    text: format!("Room not found: {room_id}"),
                }],
                is_error: false,
            });
        }
    };

    let text = format!(
        "Room: {} (title: {})\nMemories: {}\nParticipants ({}): {}\nCreated: {}\nLast activity: {}",
        stats.room_id,
        stats.title.as_deref().unwrap_or("(none)"),
        stats.memory_count,
        stats.participant_count,
        stats.participants.join(", "),
        stats.created_at,
        stats.last_activity.as_deref().unwrap_or("N/A"),
    );

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(super) fn exec_room_summary(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;

    let summary = uteke.room_summary(room_id).map_err(core_failure)?;

    let summary = match summary {
        Some(s) => s,
        None => {
            return Ok(ToolResult {
                content: vec![McpContent::Text {
                    r#type: "text".to_string(),
                    text: format!("Room not found: {room_id}"),
                }],
                is_error: false,
            });
        }
    };

    let mut lines = vec![format!(
        "Room: {} — {} memories, {} participants ({}..{})",
        summary.room_id,
        summary.total_memories,
        summary.participants.len(),
        summary.time_range.earliest,
        summary.time_range.latest,
    )];

    if !summary.clusters.is_empty() {
        lines.push("".to_string());
        lines.push("Topic Clusters:".to_string());
        for c in &summary.clusters {
            lines.push(format!(
                "  [{:.1}] {} ({} memories, tags: {})",
                c.score,
                c.topic,
                c.memory_count,
                c.tags.join(", "),
            ));
        }
    }

    if !summary.recent_decisions.is_empty() {
        lines.push("".to_string());
        lines.push("Recent Decisions:".to_string());
        for d in &summary.recent_decisions {
            lines.push(format!("  - {d}"));
        }
    }

    if !summary.pinned_highlights.is_empty() {
        lines.push("".to_string());
        lines.push("Pinned Highlights:".to_string());
        for h in &summary.pinned_highlights {
            lines.push(format!("  * {h}"));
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

pub(super) fn exec_room_document(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;

    let doc = uteke.room_summary_document(room_id).map_err(core_failure)?;

    let doc = match doc {
        Some(d) => d,
        None => {
            return Ok(ToolResult {
                content: vec![McpContent::Text {
                    r#type: "text".to_string(),
                    text: format!("Room not found: {room_id}"),
                }],
                is_error: false,
            });
        }
    };

    let mut lines = vec![format!(
        "Document for: {} (generated: {})",
        doc.room_id, doc.generated_at,
    )];

    for section in &doc.sections {
        lines.push("".to_string());
        lines.push(format!("{} {}", section.icon, section.heading));
        for entry in &section.entries {
            lines.push(format!(
                "  [{}] {} — {}",
                entry.author, entry.created_at, entry.content,
            ));
            if !entry.tags.is_empty() {
                lines.push(format!("    tags: {}", entry.tags.join(", ")));
            }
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

pub(super) fn exec_room_add_document(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;
    let doc_slug = args["doc_slug"].as_str().ok_or("Missing 'doc_slug'")?;

    uteke
        .room_add_document(room_id, doc_slug)
        .map_err(core_failure)?;

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!("Linked document '{doc_slug}' to room '{room_id}'."),
        }],
        is_error: false,
    })
}

pub(super) fn exec_room_remove_document(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;
    let doc_slug = args["doc_slug"].as_str().ok_or("Missing 'doc_slug'")?;

    uteke
        .room_remove_document(room_id, doc_slug)
        .map_err(core_failure)?;

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!("Unlinked document '{doc_slug}' from room '{room_id}'."),
        }],
        is_error: false,
    })
}

pub(super) fn exec_room_list_documents(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let room_id = args["room_id"].as_str().ok_or("Missing 'room_id'")?;

    let docs = uteke.room_list_documents(room_id).map_err(core_failure)?;

    let text = if docs.is_empty() {
        format!("No documents linked to room '{room_id}'.")
    } else {
        format!(
            "Documents linked to room '{}':\n{}",
            room_id,
            docs.iter()
                .map(|s| format!("  • {s}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    };

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(super) fn exec_doc_list_rooms(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let doc_slug = args["doc_slug"].as_str().ok_or("Missing 'doc_slug'")?;

    let rooms = uteke.document_list_rooms(doc_slug).map_err(core_failure)?;

    let text = if rooms.is_empty() {
        format!("No rooms reference document '{doc_slug}'.")
    } else {
        format!(
            "Rooms referencing document '{}':\n{}",
            doc_slug,
            rooms
                .iter()
                .map(|s| format!("  • {s}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    };

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}
