//! Tools for documents and for skills, which are documents.

use serde_json::Value;
use uteke_core::Uteke;
use uteke_core::remote_guard::EmbedNeed;
use uteke_core::skill_remote::{SkillRemoteArgs, SkillRemoteOp};

use super::core_failure;
use crate::{McpContent, ToolResult};

pub(super) fn tool_doc_create() -> Value {
    serde_json::json!({
        "description": "Create or update a document in the wiki/knowledge base. Markdown content is auto-chunked and embedded for section-level semantic search.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "slug": { "type": "string", "description": "URL-friendly identifier (globally unique)" },
                "title": { "type": "string", "description": "Document title (auto-derived from first heading if omitted)" },
                "content": { "type": "string", "description": "Full markdown content" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": "Tags (optional)" },
                "parent": { "type": "string", "description": "Parent document slug for hierarchy (optional)" }
            },
            "required": ["slug", "content"]
        }
    })
}

pub(super) fn tool_doc_update() -> Value {
    serde_json::json!({
        "description": "Partially update a document. Changed content triggers automatic chunk rebuild. Title/tags/metadata-only updates skip chunk rebuild.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Document UUID or slug" },
                "title": { "type": "string", "description": "New title (optional)" },
                "content": { "type": "string", "description": "New markdown content (optional, triggers chunk rebuild)" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": "Replace tags (optional)" },
                "metadata": { "type": "object", "description": "Replace metadata (optional)" },
            },
            "required": ["id"]
        }
    })
}

pub(super) fn tool_doc_get() -> Value {
    serde_json::json!({
        "description": "Get a document by slug or ID. Returns full markdown content.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id_or_slug": { "type": "string", "description": "Document slug or UUID" },
            },
            "required": ["id_or_slug"]
        }
    })
}

pub(super) fn tool_doc_list() -> Value {
    serde_json::json!({
        "description": "List documents in the wiki/knowledge base.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "limit": { "type": "integer", "description": "Max results (default 20)", "default": 20 },
            }
        }
    })
}

pub(super) fn tool_doc_search() -> Value {
    serde_json::json!({
        "description": "Search documents by meaning or keywords. Supports semantic, FTS5, and hybrid (default) search modes.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Search query" },
                "mode": { "type": "string", "description": "Search mode: semantic, fts, or hybrid (default: hybrid)" },
                "limit": { "type": "integer", "description": "Max results (default 5)", "default": 5 },
            },
            "required": ["query"]
        }
    })
}

pub(super) fn tool_doc_similar() -> Value {
    serde_json::json!({
        "description": "Find documents that are close to a document, or to a DRAFT text that is not stored yet (is there already a document like this before I create one?). Compares document vectors (the mean of the chunk vectors): relation possible_duplicate at score 0.92 and above, similar_to at 0.80 and above (configurable in uteke.toml [doc_similarity]); `threshold` overrides the floor. Give `slug` OR `text`; or `report: true` for the near-duplicate pairs and groups of a namespace or a `subtree`. Documents without vectors are skipped (documents_without_vector; `uteke repair --reembed` fills them). Nothing is written; `text` needs the embedding model. Returns JSON.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "slug": { "type": "string", "description": "Slug (or UUID) of a stored document to find neighbours for" },
                "text": { "type": "string", "description": "Draft text (markdown) that is not stored (at most 32768 characters; 'busy' when two embeddings already run); use instead of slug" },
                "report": { "type": "boolean", "description": "true: report near-duplicate pairs and groups instead (no slug or text)" },
                "subtree": { "type": "string", "description": "Report only: scan this document and its descendants" },
                "threshold": { "type": "number", "description": "Minimum cosine similarity 0 to 1 (default 0.80; 0.92 for a report)" },
                "limit": { "type": "integer", "description": "Max hits, 1 to 100 (default 10); pairs, 1 to 500, for a report (default 50)" },
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): only compare with documents of this namespace (optional)" }
            }
        }
    })
}

pub(super) fn tool_skill_search() -> Value {
    serde_json::json!({
        "description": "Search the personal skill library (#1731): the few skills whose indexed files (SKILL.md and reference files) match a task, best first, one hit per skill with its description, status, package hash, and the file and snippet that matched. Use it to load only the skills a task needs instead of every skill. Skill files are not documents and do not appear in uteke_doc_*. `status` approved means a human approved that exact hash. Read-only; returns JSON.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "What the task needs (at most 2000 characters)" },
                "mode": { "type": "string", "enum": ["hybrid", "semantic", "fts"], "description": "Search mode (default hybrid)" },
                "limit": { "type": "integer", "description": "Max skills, 1 to 50 (default 5)" },
                "approved_only": { "type": "boolean", "description": "Only skills whose current version is approved (default false)" }
            },
            "required": ["query"]
        }
    })
}

pub(super) fn tool_skill_list() -> Value {
    serde_json::json!({
        "description": "List the skills of the personal skill library by slug, with the current version of each (name, description, status, hash, validity, owner; no server path). `total` counts the skills that match before the limit. Read-only; returns JSON.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "status": { "type": "string", "enum": ["draft", "approved"], "description": "Only skills whose current version has this status" },
                "limit": { "type": "integer", "description": "Max skills, 1 to 200 (default 50)" }
            }
        }
    })
}

pub(super) fn tool_skill_show() -> Value {
    serde_json::json!({
        "description": "Everything the library knows about one skill: its current version (hash, status, validity and lint issues, file manifest), `approved_hash` (the hash a client may load, present only when the current version is approved), usage counters, the last 50 versions and the last 20 ledger rows. Read-only; returns JSON.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "slug": { "type": "string", "description": "The skill (at most 64 characters)" }
            },
            "required": ["slug"]
        }
    })
}

pub(super) fn tool_skill_similar() -> Value {
    serde_json::json!({
        "description": "Skills close to a skill, or to a DRAFT text that is not stored (is there already a skill like this one?). Compares the SKILL.md document vectors: relation possible_duplicate at score 0.92 and above, similar_to at 0.80 and above (configurable in uteke.toml [doc_similarity]); `threshold` overrides the floor. Give `slug` OR `text`. `text` needs the embedding model. Read-only; returns JSON.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "slug": { "type": "string", "description": "A skill of the library (at most 64 characters)" },
                "text": { "type": "string", "description": "Draft SKILL.md text that is not stored (at most 32768 characters; 'busy' when two embeddings already run); use instead of slug" },
                "threshold": { "type": "number", "description": "Minimum cosine similarity 0 to 1 (default 0.80)" },
                "limit": { "type": "integer", "description": "Max hits, 1 to 100 (default 10)" }
            }
        }
    })
}

pub(super) fn tool_doc_delete() -> Value {
    serde_json::json!({
        "description": "Delete a document by its UUID. Cascades to all chunks.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Document UUID" }
            },
            "required": ["id"]
        }
    })
}

pub(super) fn tool_doc_move() -> Value {
    serde_json::json!({
        "description": "Move a document to a new parent or root. Updates parent_id in the documents table.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Document UUID or slug to move" },
                "parent": { "type": "string", "description": "New parent document slug or UUID. Omit to move to root." }
            },
            "required": ["id"]
        }
    })
}

pub(crate) fn exec_doc_create(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let slug = args["slug"].as_str().ok_or("Missing 'slug'")?;
    let content = args["content"].as_str().ok_or("Missing 'content'")?;
    let title = args["title"].as_str().unwrap_or("");
    let parent = args["parent"].as_str();
    let tags: Vec<&str> = args["tags"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();

    let written = uteke
        .doc_upsert_detailed(slug, title, content, &tags, None, parent)
        .map_err(core_failure)?;

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!(
                "✓ Document '{}' stored (id: {}){}",
                written.slug,
                written.id,
                written
                    .redaction_summary()
                    .map(|s| format!("\n⚠ Secrets masked in the stored text (#1464): {s}"))
                    .unwrap_or_default()
            ),
        }],
        is_error: false,
    })
}

pub(crate) fn exec_doc_update(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id = args["id"].as_str().ok_or("Missing 'id'")?;
    let title = args["title"].as_str();
    let content = args["content"].as_str();
    let tags: Option<Vec<String>> = args["tags"].as_array().map(|a| {
        a.iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect()
    });
    let metadata = args.get("metadata").filter(|v| !v.is_null()).cloned();

    match uteke.doc_update_detailed(id, title, content, tags.as_deref(), metadata.as_ref()) {
        Ok(Some(updated)) => {
            let doc = &updated.document;
            let masked = updated
                .redaction_summary()
                .map(|s| format!("\n⚠ Secrets masked in the stored text (#1464): {s}"))
                .unwrap_or_default();
            let chunks_hint = if content.is_some() {
                " (chunks rebuilt)"
            } else {
                ""
            };
            Ok(ToolResult {
                content: vec![McpContent::Text {
                    r#type: "text".to_string(),
                    text: format!(
                        "✓ Document '{}' updated to v{}{chunks_hint}{masked}",
                        doc.slug, doc.version
                    ),
                }],
                is_error: false,
            })
        }
        Ok(None) => Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Document '{id}' not found"),
            }],
            is_error: false,
        }),
        Err(e) => Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Error: {}", core_failure(e)),
            }],
            is_error: true,
        }),
    }
}

pub(super) fn exec_doc_get(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id_or_slug = args["id_or_slug"].as_str().ok_or("Missing 'id_or_slug'")?;

    let doc = uteke.doc_get(id_or_slug).map_err(core_failure)?;

    match doc {
        Some(d) => Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("# {}\n\n{}", d.title, d.content),
            }],
            is_error: false,
        }),
        None => Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Document '{id_or_slug}' not found"),
            }],
            is_error: false,
        }),
    }
}

pub(super) fn exec_doc_list(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let limit = args["limit"].as_u64().unwrap_or(20) as usize;
    let namespace = args["namespace"].as_str();

    let docs = uteke.doc_list(namespace, limit).map_err(core_failure)?;

    if docs.is_empty() {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: "No documents found.".to_string(),
            }],
            is_error: false,
        });
    }

    let lines: Vec<String> = docs
        .iter()
        .map(|d| format!("{} — {} (v{})", d.slug, d.title, d.version))
        .collect();

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: lines.join("\n"),
        }],
        is_error: false,
    })
}

pub(crate) fn exec_doc_search(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let query = args["query"].as_str().ok_or("Missing 'query'")?;
    let mode = args["mode"].as_str().unwrap_or("hybrid");
    let limit = args["limit"].as_u64().unwrap_or(5) as usize;

    // A semantic or hybrid search embeds the query: take a slot of the gate.
    let _permit = uteke
        .embed_gate()
        .admit(EmbedNeed::for_doc_search(query, mode).map_err(core_failure)?)
        .map_err(core_failure)?;
    let results = uteke.doc_search(query, limit, mode).map_err(core_failure)?;

    if results.is_empty() {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: "No documents found.".to_string(),
            }],
            is_error: false,
        });
    }

    let lines: Vec<String> = results
        .iter()
        .map(|d| {
            // #1052: score + chunk snippet make ranking visible and results
            // actionable (was: bare "slug — title").
            let mut line = format!(
                "[{:.2}] {} — {}",
                d.score, d.document.slug, d.document.title
            );
            if !d.chunk_heading.is_empty() {
                line.push_str(&format!(" § {}", d.chunk_heading));
            }
            if !d.chunk_snippet.is_empty() {
                let snip: String = d.chunk_snippet.chars().take(120).collect();
                line.push_str(&format!(" \"{snip}…\""));
            }
            line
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

/// `uteke_doc_similar` (#1730): the same validation and answers as
/// `POST /doc/similar`, as JSON text.
pub(crate) fn exec_doc_similar(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    use uteke_core::doc_similarity::DocSimilarQuery;
    let slug = args["slug"].as_str().or_else(|| args["id"].as_str());
    let query = DocSimilarQuery::resolve(
        slug,
        args["text"].as_str(),
        args["report"].as_bool().unwrap_or(false),
        args["subtree"].as_str(),
    )?;
    let threshold = match args.get("threshold").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_f64().ok_or("'threshold' must be a number")? as f32),
        None => None,
    };
    let limit = match args.get("limit").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_u64().ok_or("'limit' must be a non-negative integer")? as usize),
        None => None,
    };
    // A draft text is embedded: bound it and the number running at once.
    let _permit = uteke
        .embed_gate()
        .admit(query.embed_need())
        .map_err(core_failure)?;
    let answer = uteke
        .doc_similarity_query(&query, args["namespace"].as_str(), threshold, limit)
        .map_err(core_failure)?;
    let text = serde_json::to_string_pretty(&answer).map_err(|e| e.to_string())?;
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

/// The four read-only skill tools (#1731): the arguments are parsed and
/// validated by `Uteke::skill_remote`, the entry point of the HTTP routes too.
pub(crate) fn exec_skill(
    uteke: &Uteke,
    op: SkillRemoteOp,
    args: &Value,
) -> Result<ToolResult, String> {
    let parsed = SkillRemoteArgs::from_json(args).map_err(core_failure)?;
    let _permit = uteke
        .embed_gate()
        .admit(parsed.embed_need(op))
        .map_err(core_failure)?;
    let answer = uteke.skill_remote(op, &parsed).map_err(core_failure)?;
    let text = serde_json::to_string_pretty(&answer).map_err(|e| e.to_string())?;
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(super) fn exec_doc_delete(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id = args["id"].as_str().ok_or("Missing 'id'")?;

    let (deleted, chunks) = uteke.doc_delete(id).map_err(core_failure)?;

    if deleted {
        Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("✓ Deleted document: {id} ({chunks} chunks removed)"),
            }],
            is_error: false,
        })
    } else {
        Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Document not found: {id}"),
            }],
            is_error: false,
        })
    }
}

pub(super) fn exec_doc_move(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let id = args["id"].as_str().ok_or("Missing 'id'")?;
    let parent = args["parent"].as_str();

    let moved = uteke.doc_move(id, parent, None).map_err(core_failure)?;

    let msg = match parent {
        Some(p) => format!("Moved document: {id} -> parent: {p} ({moved} row(s) updated)"),
        None => format!("Moved document: {id} -> root ({moved} row(s) updated)"),
    };

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: msg,
        }],
        is_error: false,
    })
}
