//! Tools over the whole store: statistics, context, upkeep, tags, namespaces.

use serde_json::Value;
use uteke_core::Uteke;

use super::core_failure;
use crate::{McpContent, ToolResult};

pub(super) fn tool_stats() -> Value {
    serde_json::json!({
        "description": "Get memory statistics (total count, tags, tiers).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Namespace (optional)" }
            }
        }
    })
}

pub(super) fn tool_context() -> Value {
    serde_json::json!({
        "description": "Get a smart project context summary. Returns memory counts by type, top tags, and recent activity — ready to inject into agent prompts. Not raw recall, but a structured overview of what the agent knows.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Namespace to summarize (default: 'default')" }
            }
        }
    })
}

pub(super) fn tool_dream() -> Value {
    serde_json::json!({
        "description": "Run the dream cycle maintenance pipeline: lint → backlinks → dedup → orphans → compact → verify. DESTRUCTIVE when applied — defaults to dry_run (preview only). To apply changes you MUST pass dry_run=false, and ideally scope to a single namespace. Always dry-run first to preview projected changes.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Namespace to process. STRONGLY RECOMMENDED — omitting processes ALL namespaces" },
                "dry_run": { "type": "boolean", "description": "Preview changes without applying (default: TRUE — no mutations). Pass false explicitly to apply" },
                "phases": { "type": "array", "items": { "type": "string" }, "description": "Specific phases: lint, backlinks, dedup, orphans, compact, verify (default: all)" },
                "confirm_large": { "type": "boolean", "description": "Required when an APPLYING run projects more than 100 changes (default: false — run refuses instead)" }
            }
        }
    })
}

pub(super) fn tool_verify() -> Value {
    serde_json::json!({
        "description": "Check vector-index/SQLite consistency without mutating anything (#1266). Reports row/vector counts and whether they match. Run after serve upgrades or whenever recall behaves as if recent memories lack vectors.",
        "inputSchema": { "type": "object", "properties": {} }
    })
}

pub(super) fn tool_repair() -> Value {
    serde_json::json!({
        "description": "Rebuild the vector index from stored embeddings (#1266). Fixes recall desync where rows exist in SQLite/FTS5 but not in the usearch index. DESTRUCTIVE to the index only — SQLite data is untouched; the index is rebuilt from it. Verify first with uteke_verify.",
        "inputSchema": { "type": "object", "properties": {} }
    })
}

pub(super) fn tool_tags_list() -> Value {
    serde_json::json!({
        "description": "List all tags with usage counts. Optionally filter by namespace and sort by count (default) or alphabetically.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Namespace to filter tags (default: all namespaces)" },
                "sort": { "type": "string", "enum": ["count", "alpha"], "description": "Sort order: 'count' by usage count descending (default), 'alpha' alphabetically" }
            }
        }
    })
}

pub(super) fn tool_tags_rename() -> Value {
    serde_json::json!({
        "description": "Rename a tag across all memories. Updates both the tag index and memory records atomically.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "old_tag": { "type": "string", "description": "Current tag name to rename" },
                "new_tag": { "type": "string", "description": "New tag name" },
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Namespace scope (default: all namespaces)" }
            },
            "required": ["old_tag", "new_tag"]
        }
    })
}

pub(super) fn tool_tags_delete() -> Value {
    serde_json::json!({
        "description": "Delete a tag from all memories. Removes the tag from every memory that uses it.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "tag": { "type": "string", "description": "Tag name to delete" },
                "namespace": { "type": "string", "description": "DEPRECATED (prefer rooms, tags and author): Namespace scope (default: all namespaces)" }
            },
            "required": ["tag"]
        }
    })
}

pub(super) fn tool_namespace_rename() -> Value {
    serde_json::json!({
        "description": "DEPRECATED (namespaces will be removed in a future 0.x release; prefer rooms, tags and author). Rename a namespace, merging into the target when it already exists. Namespaces are a derived view — the old name vanishes when its last memory moved (#1181).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "from": { "type": "string", "description": "Current namespace name" },
                "to": { "type": "string", "description": "New namespace name (existing name = merge)" }
            },
            "required": ["from", "to"]
        }
    })
}

pub(super) fn tool_namespace_delete() -> Value {
    serde_json::json!({
        "description": "DEPRECATED (namespaces will be removed in a future 0.x release; prefer rooms, tags and author). Delete a namespace with an explicit strategy for its memories: refuse (default — error while any memory uses the name), merge (move all memories to `target`), or deprecate (soft-delete — restorable via promote, never hard-deleted) (#1181).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "name": { "type": "string", "description": "Namespace to delete" },
                "strategy": { "type": "string", "enum": ["refuse", "merge", "deprecate"], "description": "Default: refuse" },
                "target": { "type": "string", "description": "Target namespace when strategy = merge" }
            },
            "required": ["name"]
        }
    })
}

pub(super) fn exec_stats(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let namespace = args["namespace"].as_str();

    let stats = uteke.stats(namespace).map_err(core_failure)?;

    // #1052: agents need triage fields on one call — tiers, pinned/deprecated
    // split, and (when unscoped) the per-namespace breakdown.
    let pinned = uteke.count_pinned(namespace).unwrap_or(0);
    let deprecated = uteke.count_deprecated(namespace).unwrap_or(0);

    let mut lines = vec![
        format!(
            "Total: {} | Tags: {} | DB: {} bytes",
            stats.total_memories, stats.unique_tags, stats.db_size_bytes
        ),
        format!(
            "Tiers: hot {} | warm {} | cold {}",
            stats.hot, stats.warm, stats.cold
        ),
        format!(
            "Pinned: {} | Deprecated (soft-deleted): {}",
            pinned, deprecated
        ),
        format!(
            "Recall cache: {} hits / {} misses",
            stats.cache_hits, stats.cache_misses
        ),
    ];

    if namespace.is_none() {
        if let Ok(ns_counts) = uteke.namespace_counts() {
            if ns_counts.len() > 1 {
                lines.push("Namespaces:".to_string());
                for (ns, count) in ns_counts {
                    lines.push(format!("  {ns}: {count}"));
                }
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

pub(super) fn exec_context(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let namespace = args["namespace"].as_str();

    let context = uteke.build_context(namespace).map_err(core_failure)?;

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: context,
        }],
        is_error: false,
    })
}

pub(super) fn exec_verify(uteke: &Uteke) -> Result<ToolResult, String> {
    let report = uteke.verify().map_err(core_failure)?;
    let text = serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string());
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(super) fn exec_repair(uteke: &Uteke) -> Result<ToolResult, String> {
    let report = uteke.repair().map_err(core_failure)?;
    let text = serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string());
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}

pub(super) fn exec_dream(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let namespace = args["namespace"].as_str();
    // #1050: dry_run defaults to TRUE — a no-args call must never mutate.
    // Applying requires an explicit dry_run=false.
    let dry_run = args["dry_run"].as_bool().unwrap_or(true);
    let confirm_large = args["confirm_large"].as_bool().unwrap_or(false);
    const LARGE_BATCH_THRESHOLD: usize = 100;

    // Parse phases if specified.
    let phases: Vec<uteke_core::DreamPhase> = args["phases"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .filter_map(|s| match s {
                    "lint" => Some(uteke_core::DreamPhase::Lint),
                    "backlinks" => Some(uteke_core::DreamPhase::Backlinks),
                    "dedup" => Some(uteke_core::DreamPhase::Dedup),
                    "orphans" => Some(uteke_core::DreamPhase::Orphans),
                    "compact" => Some(uteke_core::DreamPhase::Compact),
                    "verify" => Some(uteke_core::DreamPhase::Verify),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();

    // Applying runs are guarded (#1050):
    // 1. Unscoped (namespace=None) applying runs must announce the scope —
    //    we require a namespace for applying runs unless confirm_large is
    //    also set, making "accidental whole-store maintenance" a two-flag
    //    decision instead of a default.
    // 2. Large batches (>100 projected changes) need confirm_large=true,
    //    else the run refuses and reports what it WOULD have done.
    if !dry_run && namespace.is_none() && !confirm_large {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: "Refused: applying run without a namespace scope. Pass namespace=<ns> to scope the maintenance, or set confirm_large=true to apply across ALL namespaces.".to_string(),
            }],
            is_error: true,
        });
    }

    // First pass: always compute the DRY report to learn projected changes.
    let preview = uteke
        .dream(namespace, true, &phases)
        .map_err(core_failure)?;

    if !dry_run && preview.total_changes > LARGE_BATCH_THRESHOLD && !confirm_large {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!(
                    "Refused: applying run projects {} changes (> {LARGE_BATCH_THRESHOLD}). Re-run with confirm_large=true to apply, or keep dry_run=true to preview.",
                    preview.total_changes
                ),
            }],
            is_error: true,
        });
    }

    // Dry-run request (or nothing to apply) → return the preview report.
    if dry_run || preview.total_changes == 0 {
        let mut lines = vec![format!(
            "Dream dry-run preview: {} changes, {} warnings, {} errors ({}ms){}",
            preview.total_changes,
            preview.total_warnings,
            preview.total_errors,
            preview.duration_ms,
            if namespace.is_none() {
                " [SCOPE: ALL NAMESPACES]"
            } else {
                ""
            }
        )];
        for phase in &preview.phases {
            lines.push(format!(
                "  {}: {} changes, {} warnings",
                phase.phase, phase.changes, phase.warnings
            ));
        }
        if !dry_run && preview.total_changes == 0 {
            lines.push("Nothing to apply — no changes projected.".to_string());
        } else {
            lines.push(
                "To apply: dry_run=false (scope a namespace, or confirm_large=true for all-namespaces / >100 changes)."
                    .to_string(),
            );
        }
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: lines.join("\n"),
            }],
            is_error: false,
        });
    }

    // Applying run (scoped, or confirm_large, and under threshold / confirmed).
    let report = uteke
        .dream(namespace, false, &phases)
        .map_err(core_failure)?;

    let mut lines = vec![format!(
        "Dream cycle applied: {} changes, {} warnings, {} errors ({}ms){}",
        report.total_changes,
        report.total_warnings,
        report.total_errors,
        report.duration_ms,
        if namespace.is_none() {
            " [SCOPE: ALL NAMESPACES]"
        } else {
            ""
        }
    )];

    for phase in &report.phases {
        lines.push(format!(
            "  {}: {} changes, {} warnings",
            phase.phase, phase.changes, phase.warnings
        ));
    }

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: lines.join("\n"),
        }],
        is_error: false,
    })
}

pub(super) fn exec_tags_list(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let namespace = args["namespace"].as_str();
    let sort = args["sort"].as_str().unwrap_or("count");

    let mut tags = uteke.tags_with_counts(namespace).map_err(core_failure)?;

    if sort == "alpha" {
        tags.sort_by(|a, b| a.name.cmp(&b.name));
    }

    if tags.is_empty() {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: "No tags found.".to_string(),
            }],
            is_error: false,
        });
    }

    let lines: Vec<String> = tags
        .iter()
        .map(|t| format!("{} ({})", t.name, t.count))
        .collect();

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: lines.join("\n"),
        }],
        is_error: false,
    })
}

pub(super) fn exec_tags_rename(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let old_tag = args["old_tag"].as_str().ok_or("Missing 'old_tag'")?;
    let new_tag = args["new_tag"].as_str().ok_or("Missing 'new_tag'")?;
    let namespace = args["namespace"].as_str();

    let count = uteke
        .rename_tag(old_tag, new_tag, namespace)
        .map_err(core_failure)?;

    if count == 0 {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Tag '{}' not found in scope.", old_tag),
            }],
            is_error: true,
        });
    }

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!(
                "Renamed tag '{}' -> '{}' ({} memories updated)",
                old_tag, new_tag, count
            ),
        }],
        is_error: false,
    })
}

pub(super) fn exec_tags_delete(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let tag = args["tag"].as_str().ok_or("Missing 'tag'")?;
    let namespace = args["namespace"].as_str();

    let count = uteke.delete_tag(tag, namespace).map_err(core_failure)?;

    if count == 0 {
        return Ok(ToolResult {
            content: vec![McpContent::Text {
                r#type: "text".to_string(),
                text: format!("Tag '{}' not found in scope.", tag),
            }],
            is_error: true,
        });
    }

    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!("Deleted tag '{}' ({} memories updated)", tag, count),
        }],
        is_error: false,
    })
}

/// Rename a namespace, merging into an existing target (#1181).
pub(super) fn exec_namespace_rename(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let from = args["from"].as_str().ok_or("Missing 'from'")?;
    let to = args["to"].as_str().ok_or("Missing 'to'")?;

    let result = uteke.rename_namespace(from, to).map_err(core_failure)?;

    let kind = if result.target_existed {
        "merged into existing"
    } else {
        "renamed to"
    };
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text: format!(
                "✓ Namespace '{}' {} '{}' — {} memories moved",
                result.from, kind, result.to, result.moved
            ),
        }],
        is_error: false,
    })
}

/// Delete a namespace with an explicit memory-fate strategy (#1181).
pub(super) fn exec_namespace_delete(uteke: &Uteke, args: &Value) -> Result<ToolResult, String> {
    let name = args["name"].as_str().ok_or("Missing 'name'")?;
    let strategy = args["strategy"].as_str().unwrap_or("refuse");
    let target = args["target"].as_str();

    let result = uteke
        .delete_namespace(name, strategy, target)
        .map_err(core_failure)?;

    let text = match result.strategy.as_str() {
        "merge" => format!(
            "✓ Moved {} memories from '{}' to '{}' — namespace removed",
            result.affected,
            result.name,
            result.target.as_deref().unwrap_or("?")
        ),
        "deprecate" => format!(
            "✓ Soft-deleted {} memories in '{}' (restorable via promote; the name stays visible as deprecated-only)",
            result.affected, result.name
        ),
        other => format!("✓ Namespace '{}' deleted (strategy={other})", result.name),
    };
    Ok(ToolResult {
        content: vec![McpContent::Text {
            r#type: "text".to_string(),
            text,
        }],
        is_error: false,
    })
}
