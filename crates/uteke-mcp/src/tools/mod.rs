//! The tools, one row each in [`TOOLS`].
//!
//! To add a tool, write its schema and its handler in the file of its family
//! and add the row. A schema or handler without a row is dead code and does
//! not compile in CI; what a read-only caller may use, which results are
//! fenced, `tools/list` and `tools/call` all follow from the row.

pub(crate) mod documents;
pub(crate) mod graph;
pub(crate) mod maintenance;
pub(crate) mod memory;
pub(crate) mod rooms;

use serde_json::Value;
use uteke_core::Uteke;
use uteke_core::skill_remote::SkillRemoteOp;

use crate::{McpContent, ToolResult};

type Handler = fn(&Uteke, &Value) -> Result<ToolResult, String>;

/// One MCP tool.
pub(crate) struct Tool {
    pub(crate) name: &'static str,
    /// A second name `tools/call` accepts; `tools/list` does not show it.
    alias: Option<&'static str>,
    /// `description` and `inputSchema`, as listed.
    schema: fn() -> Value,
    pub(crate) run: Handler,
    /// Open to a read-only caller.
    pub(crate) read_only: bool,
    /// The result holds stored text and is wrapped in the fence.
    pub(crate) fenced: bool,
}

impl Tool {
    /// A tool that does not write: open to read-only callers. It returns
    /// stored text (memories, documents, titles, tags or labels built from
    /// them), so its result is fenced (#1599).
    const fn read(name: &'static str, schema: fn() -> Value, run: Handler) -> Self {
        Self {
            read_only: true,
            fenced: true,
            ..Self::write(name, schema, run)
        }
    }

    const fn write(name: &'static str, schema: fn() -> Value, run: Handler) -> Self {
        Self {
            name,
            alias: None,
            schema,
            run,
            read_only: false,
            fenced: false,
        }
    }

    const fn fenced(mut self) -> Self {
        self.fenced = true;
        self
    }

    const fn alias(mut self, alias: &'static str) -> Self {
        self.alias = Some(alias);
        self
    }

    /// The entry of `tools/list`.
    pub(crate) fn listing(&self) -> Value {
        let mut entry = (self.schema)();
        entry["name"] = self.name.into();
        entry
    }
}

/// Every tool, in the order of `tools/list`.
#[rustfmt::skip]
pub(crate) const TOOLS: &[Tool] = &[
    Tool::write("uteke_remember", memory::tool_remember, memory::exec_remember),
    Tool::read("uteke_recall", memory::tool_recall, memory::exec_recall),
    Tool::read("uteke_search", memory::tool_search, memory::exec_search),
    Tool::read("uteke_list", memory::tool_list, memory::exec_list),
    Tool::read("uteke_get", memory::tool_get, memory::exec_get),
    Tool::read("uteke_provenance", memory::tool_provenance, memory::exec_provenance),
    Tool::read("uteke_timeline", memory::tool_timeline, memory::exec_timeline),
    Tool::read("uteke_contradictions", memory::tool_contradictions, memory::exec_contradictions),
    Tool::write("uteke_contradictions_undo", memory::tool_contradictions_undo, memory::exec_contradictions_undo),
    Tool::write("uteke_supersede", memory::tool_supersede, memory::exec_supersede),
    Tool::write("uteke_update", memory::tool_update, memory::exec_update),
    Tool::write("uteke_forget", memory::tool_forget, memory::exec_forget),
    Tool::read("uteke_stats", maintenance::tool_stats, maintenance::exec_stats),
    Tool::write("uteke_context", maintenance::tool_context, maintenance::exec_context).fenced(),
    Tool::write("uteke_dream", maintenance::tool_dream, maintenance::exec_dream),
    Tool::write("uteke_capture", memory::tool_capture, memory::exec_capture),
    Tool::write("uteke_verify", maintenance::tool_verify, |u, _| maintenance::exec_verify(u)),
    Tool::write("uteke_repair", maintenance::tool_repair, |u, _| maintenance::exec_repair(u)),
    Tool::write("uteke_doc_create", documents::tool_doc_create, documents::exec_doc_create),
    Tool::write("uteke_doc_update", documents::tool_doc_update, documents::exec_doc_update),
    Tool::read("uteke_doc_get", documents::tool_doc_get, documents::exec_doc_get),
    Tool::read("uteke_doc_list", documents::tool_doc_list, documents::exec_doc_list),
    Tool::read("uteke_doc_search", documents::tool_doc_search, documents::exec_doc_search),
    Tool::read("uteke_doc_similar", documents::tool_doc_similar, documents::exec_doc_similar),
    Tool::read("uteke_skill_search", documents::tool_skill_search, |u, args| documents::exec_skill(u, SkillRemoteOp::Search, args)),
    Tool::read("uteke_skill_list", documents::tool_skill_list, |u, args| documents::exec_skill(u, SkillRemoteOp::List, args)),
    Tool::read("uteke_skill_show", documents::tool_skill_show, |u, args| documents::exec_skill(u, SkillRemoteOp::Show, args)),
    Tool::read("uteke_skill_similar", documents::tool_skill_similar, |u, args| documents::exec_skill(u, SkillRemoteOp::Similar, args)),
    Tool::write("uteke_doc_delete", documents::tool_doc_delete, documents::exec_doc_delete),
    Tool::write("uteke_doc_move", documents::tool_doc_move, documents::exec_doc_move),
    Tool::read("uteke_graph", graph::tool_graph, graph::exec_graph),
    Tool::write("uteke_graph_add_edge", graph::tool_graph_add_edge, graph::exec_graph_add_edge),
    Tool::write("uteke_graph_remove_edge", graph::tool_graph_remove_edge, graph::exec_graph_remove_edge),
    Tool::write("uteke_room_create", rooms::tool_room_create, rooms::exec_room_create),
    Tool::read("uteke_room_list", rooms::tool_room_list, rooms::exec_room_list),
    Tool::write("uteke_room_delete", rooms::tool_room_delete, rooms::exec_room_delete),
    Tool::write("uteke_room_rename", rooms::tool_room_rename, rooms::exec_room_rename),
    Tool::write("uteke_room_update", rooms::tool_room_update, rooms::exec_room_update),
    Tool::write("uteke_room_memory_move", rooms::tool_room_memory_move, rooms::exec_room_memory_move),
    Tool::write("uteke_room_link_memory", rooms::tool_room_link_memory, rooms::exec_room_link_memory),
    Tool::read("uteke_room_recall", rooms::tool_room_recall, rooms::exec_room_recall),
    Tool::read("uteke_room_memories", rooms::tool_room_memories, rooms::exec_room_memories),
    Tool::read("uteke_room_stats", rooms::tool_room_stats, rooms::exec_room_stats),
    Tool::read("uteke_room_search", rooms::tool_room_search, rooms::exec_room_search),
    Tool::read("uteke_room_summary", rooms::tool_room_summary, rooms::exec_room_summary),
    Tool::read("uteke_room_summary_document", rooms::tool_room_document, rooms::exec_room_document).alias("uteke_room_document"),
    Tool::write("uteke_room_add_document", rooms::tool_room_add_document, rooms::exec_room_add_document),
    Tool::write("uteke_room_remove_document", rooms::tool_room_remove_document, rooms::exec_room_remove_document),
    Tool::read("uteke_room_list_documents", rooms::tool_room_list_documents, rooms::exec_room_list_documents),
    Tool::read("uteke_doc_list_rooms", rooms::tool_doc_list_rooms, rooms::exec_doc_list_rooms),
    Tool::read("uteke_tags_list", maintenance::tool_tags_list, maintenance::exec_tags_list),
    Tool::write("uteke_tags_rename", maintenance::tool_tags_rename, maintenance::exec_tags_rename),
    Tool::write("uteke_tags_delete", maintenance::tool_tags_delete, maintenance::exec_tags_delete),
    Tool::write("uteke_namespace_rename", maintenance::tool_namespace_rename, maintenance::exec_namespace_rename),
    Tool::write("uteke_namespace_delete", maintenance::tool_namespace_delete, maintenance::exec_namespace_delete),
    Tool::write("uteke_pin", memory::tool_pin, memory::exec_pin),
    Tool::write("uteke_unpin", memory::tool_unpin, memory::exec_unpin),
];

/// The tool a client calls by this name.
pub(crate) fn find(name: &str) -> Option<&'static Tool> {
    TOOLS
        .iter()
        .find(|t| t.name == name || t.alias == Some(name))
}

/// The names a read-only caller may use, aliases included: the MCP
/// counterparts of the GET rows and the non-writing POST rows in
/// uteke-server's `api_registry`, which checks this list against them.
pub const READ_ONLY_TOOLS: &[&str] = &read_only_names::<{ read_only_count() }>();

const fn read_only_count() -> usize {
    let (mut count, mut i) = (0, 0);
    while i < TOOLS.len() {
        if TOOLS[i].read_only {
            count += 1 + TOOLS[i].alias.is_some() as usize;
        }
        i += 1;
    }
    count
}

const fn read_only_names<const N: usize>() -> [&'static str; N] {
    let mut names = [""; N];
    let (mut at, mut i) = (0, 0);
    while i < TOOLS.len() {
        if TOOLS[i].read_only {
            names[at] = TOOLS[i].name;
            at += 1;
            if let Some(alias) = TOOLS[i].alias {
                names[at] = alias;
                at += 1;
            }
        }
        i += 1;
    }
    names
}

/// An optional string argument: absent or null is `None`, any other type is an
/// error (a number must not be read as "not given").
pub(crate) fn str_arg(args: &Value, key: &str) -> Result<Option<String>, String> {
    match &args[key] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        _ => Err(format!("Invalid '{key}': expected a string")),
    }
}

/// Deprecation signal for a namespaced write (#1427, phase 1): a trailing
/// warning line for the tool text, empty for the default namespace so those
/// results stay byte-identical. Also logs once per namespace (server side).
pub(crate) fn namespace_deprecation_suffix(namespace: Option<&str>) -> String {
    uteke_core::namespace_deprecation::namespace_write_warning(namespace)
        .map(|w| format!("\n⚠ {w}"))
        .unwrap_or_default()
}

/// The one MCP mapping from an error class to its wire shape (#1752): every
/// core error is a TOOL error (`isError: true` with this text), never a
/// JSON-RPC error. The MCP spec reserves protocol errors for malformed
/// requests (parse error, unknown method or tool, missing params); a failure
/// of the tool itself, bad arguments, a missing target and a busy server
/// included, is reported in the tool result so the model can read it and
/// retry. The text starts with the same code the HTTP API answers for the
/// three rich classes (`secret_detected`, `rejected_value`,
/// `invalid_room_id`); a client error shows its message as it is; anything
/// else is `Failed: ...`.
pub(crate) fn core_failure(e: uteke_core::Error) -> String {
    use uteke_core::ErrorClass;
    match e.class() {
        ErrorClass::SecretDetected => format!("secret_detected: {e}"),
        ErrorClass::RejectedValue => format!("rejected_value: {e}"),
        ErrorClass::InvalidRoomId => format!("invalid_room_id: {e}"),
        ErrorClass::BadRequest | ErrorClass::NotFound | ErrorClass::Busy => e.to_string(),
        ErrorClass::Embedding | ErrorClass::Internal => format!("Failed: {e}"),
    }
}

/// A failed tool call as the MCP result: `isError: true` with the text.
pub(crate) fn tool_error(text: String) -> ToolResult {
    ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: true,
    }
}

/// `, sim 0.68, tier human` after a hit's id: the vector-leg similarity
/// (`null` when only full-text search found it, #1650) and the provenance tier
/// (#1651). The JSON surfaces carry the same two values as `similarity` and
/// `trust_tier`.
pub(crate) fn hit_signals(similarity: Option<f32>, tier: Option<uteke_core::TrustTier>) -> String {
    let sim = similarity.map_or_else(|| "null".to_string(), |s| format!("{s:.2}"));
    let tier = tier
        .map(|t| format!(", tier {}", t.as_str()))
        .unwrap_or_default();
    format!(", sim {sim}{tier}")
}

/// `(rooms: id (name), other-id)` under a hit (#1703): the rooms its memory
/// belongs to, so the agent can follow up with `uteke_room_recall`. `None` for
/// a memory in no room, so such lines are unchanged.
pub(crate) fn rooms_text(rooms: &[uteke_core::RoomRef]) -> Option<String> {
    if rooms.is_empty() {
        return None;
    }
    let shown: Vec<String> = rooms
        .iter()
        .map(|r| {
            if r.room_name == r.room_id {
                r.room_id.clone()
            } else {
                format!("{} ({})", r.room_id, r.room_name)
            }
        })
        .collect();
    Some(format!("       (rooms: {})", shown.join(", ")))
}

/// Refuse an argument the tool does not declare (#1439), with the list of the
/// ones it does. The list comes from the tool's own `inputSchema`, so the two
/// cannot drift; `extra` are accepted names the schema does not list.
pub(crate) fn reject_unknown_args(
    tool: &Value,
    args: &Value,
    extra: &[&str],
) -> Result<(), String> {
    let (Some(given), Some(declared)) = (
        args.as_object(),
        tool["inputSchema"]["properties"].as_object(),
    ) else {
        return Ok(());
    };
    for key in given.keys() {
        if !declared.contains_key(key) && !extra.contains(&key.as_str()) {
            let mut supported: Vec<&str> = declared
                .keys()
                .map(String::as_str)
                .chain(extra.iter().copied())
                .collect();
            supported.sort_unstable();
            return Err(format!(
                "Unknown argument '{key}'. Supported: {}",
                supported.join(", ")
            ));
        }
    }
    Ok(())
}

/// Render a memory id for tool output: the 8-char prefix, or the full UUID
/// when `full_ids` is set. IDs are UUIDv7, so memories written within the same
/// ~65s share their first 8 chars and the prefix alone can be ambiguous (#1357).
pub(crate) fn display_id(id: &str, full: bool) -> &str {
    if full { id } else { id.get(..8).unwrap_or(id) }
}

/// Resolve an id argument to a full UUID (#1048).
///
/// Accepts the full UUID or any unambiguous prefix (e.g. the 8-char ids
/// printed by recall/list). Errors loudly on ambiguous prefixes instead of
/// silently no-oping. Exact UUIDs skip the prefix scan.
pub(crate) fn resolve_id<'a>(uteke: &'a Uteke, id: &'a str) -> Result<String, String> {
    // The shared resolver under the MCP policy (#1343): hex-and-dash ids
    // only (#1328), full UUIDs normalised, no existence check.
    uteke_core::resolve_memory_id(uteke, id).map_err(|e| e.message().to_string())
}
