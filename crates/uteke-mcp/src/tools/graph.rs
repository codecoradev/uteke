//! Tools for the memory graph.

use serde_json::Value;
use uteke_core::Uteke;

use super::{core_failure, resolve_id};
use crate::{McpContent, ToolResult};

pub(super) fn tool_graph() -> Value {
    serde_json::json!({
        "description": "Get the memory graph: nodes (live memories, and the documents of provenance edges), edges (auto-links, supersession, explicit edges, provenance edges to documents), stats, and the most recent edges.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Filter by namespace (optional)" },
                "limit": { "type": "integer", "description": "Max edges (default 500, max 5000)" }
            }
        }
    })
}

pub(super) fn tool_graph_add_edge() -> Value {
    serde_json::json!({
        "description": "Add an edge in the knowledge graph. By default it joins two memories, which must both exist; with target_kind \"document\" the target is a document ID or slug instead, and the edge records that the memory came from that document (edge_type defaults to 'derived_from'). Self-loops are rejected.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "source": { "type": "string", "description": "Source memory ID" },
                "target": { "type": "string", "description": "Target memory ID, or the document ID or slug when target_kind is \"document\"" },
                "target_kind": { "type": "string", "enum": ["memory", "document"], "description": "What `target` names: a memory (the default) or a document" },
                "edge_type": { "type": "string", "description": "Edge relation type (default: 'related', or 'derived_from' for a document target)" },
                "weight": { "type": "number", "description": "Edge weight (default: 1.0; not stored for a document target)" }
            },
            "required": ["source", "target"]
        }
    })
}

pub(super) fn tool_graph_remove_edge() -> Value {
    serde_json::json!({
        "description": "Remove an edge from the knowledge graph. By default it joins two memories; with target_kind \"document\" it is the provenance edge between the memory and a document (ID or slug).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "source": { "type": "string", "description": "Source memory ID" },
                "target": { "type": "string", "description": "Target memory ID, or the document ID or slug when target_kind is \"document\"" },
                "target_kind": { "type": "string", "enum": ["memory", "document"], "description": "What `target` names: a memory (the default) or a document" }
            },
            "required": ["source", "target"]
        }
    })
}

pub(super) fn exec_graph(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let namespace = args["namespace"].as_str();
    let limit = args["limit"]
        .as_u64()
        .map(|v| v as usize)
        .unwrap_or(uteke_core::graph_view::GRAPH_VIEW_DEFAULT_LIMIT);

    let view = uteke
        .graph_view(namespace, None, limit)
        .map_err(core_failure)?;

    let mut text = format!(
        "Graph: {} nodes, {} edges, {} relation types{}",
        view.stats.node_count,
        view.stats.edge_count,
        view.stats.relation_types.len(),
        if view.truncated {
            " (truncated; raise 'limit')"
        } else {
            ""
        }
    );
    // Show the most recent edges so the agent can actually use the graph.
    let label: std::collections::HashMap<&str, &str> = view
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), n.label.as_str()))
        .collect();
    for e in view.edges.iter().take(15) {
        text.push_str(&format!(
            "\n- {} -[{}]-> {}",
            label
                .get(e.source_id.as_str())
                .unwrap_or(&e.source_id.as_str()),
            e.relation,
            label
                .get(e.target_id.as_str())
                .unwrap_or(&e.target_id.as_str())
        ));
    }

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

const TARGET_KIND_ERROR: &str = "Invalid 'target_kind': expected 'memory' or 'document'";

/// The `target_kind` argument of the graph edge tools (#1846): `false` for a
/// memory target (absent, the behaviour before #1846), `true` for a document.
fn document_target(args: &Value) -> Result<bool, String> {
    let kind = match &args["target_kind"] {
        Value::Null => return Ok(false),
        Value::String(kind) => kind,
        _ => return Err(TARGET_KIND_ERROR.to_string()),
    };
    match kind.as_str() {
        "memory" => Ok(false),
        "document" => Ok(true),
        _ => Err(TARGET_KIND_ERROR.to_string()),
    }
}

pub(crate) fn exec_graph_add_edge(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let to_document = document_target(args)?;
    let source_arg = args["source"].as_str().ok_or("Missing 'source'")?;
    let source = resolve_id(uteke, source_arg)?;
    let target_arg = args["target"].as_str().ok_or("Missing 'target'")?;
    // A provenance edge names a document, which is not a memory id (#1846).
    let target = if to_document {
        target_arg.to_string()
    } else {
        resolve_id(uteke, target_arg)?
    };
    let edge_type = args["edge_type"].as_str().unwrap_or(if to_document {
        uteke_core::EDGE_DERIVED_FROM
    } else {
        "related"
    });
    let weight = args["weight"].as_f64().unwrap_or(1.0);

    if source == target {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: "Error: self-loop edges are not allowed (source == target)".to_string(),
            }],
            is_error: true,
        });
    }

    if to_document {
        let document_id = uteke
            .link_memory_to_document(&source, &target, edge_type)
            .map_err(core_failure)?;
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("✓ Added edge: {source} -[{edge_type}]-> document {document_id}"),
            }],
            is_error: false,
        });
    }

    // Validate both memories exist
    match uteke.get_by_id(&source) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return Ok(ToolResult {
                content: vec![McpContent::Text {
                    r#type: "text".to_string(),
                    text: format!("Error: source memory not found: {source}"),
                }],
                is_error: true,
            });
        }
        Err(e) => return Err(core_failure(e)),
    }
    match uteke.get_by_id(&target) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return Ok(ToolResult {
                content: vec![McpContent::Text {
                    r#type: "text".to_string(),
                    text: format!("Error: target memory not found: {target}"),
                }],
                is_error: true,
            });
        }
        Err(e) => return Err(core_failure(e)),
    }

    let gs = uteke.graph();
    gs.add_edge_for_memories(&source, &target, edge_type, weight)
        .map_err(core_failure)?;

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!("✓ Added edge: {source} -[{edge_type}]-> {target}"),
        }],
        is_error: false,
    })
}

pub(crate) fn exec_graph_remove_edge(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let to_document = document_target(args)?;
    let source_arg = args["source"].as_str().ok_or("Missing 'source'")?;
    let source = resolve_id(uteke, source_arg)?;
    let target_arg = args["target"].as_str().ok_or("Missing 'target'")?;
    // A provenance edge names a document, which is not a memory id (#1846).
    let target = if to_document {
        target_arg.to_string()
    } else {
        resolve_id(uteke, target_arg)?
    };

    let removed = if to_document {
        uteke
            .unlink_memory_from_document(&source, &target)
            .map_err(core_failure)?
    } else {
        uteke
            .graph()
            .remove_edge_between(&source, &target)
            .map_err(core_failure)?
    };

    if removed {
        Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("✓ Removed edge: {source} -> {target}"),
            }],
            is_error: false,
        })
    } else {
        Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Edge not found: {source} -> {target}"),
            }],
            is_error: true,
        })
    }
}
