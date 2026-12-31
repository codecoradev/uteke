//! uteke-mcp library — shared MCP protocol handler.
//!
//! Used by both the stdio binary (`uteke-mcp`) and the HTTP endpoint
//! on `uteke-server` (`POST /mcp`).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uteke_core::Uteke;

mod fence;
mod tools;

pub use fence::{FENCE_CLOSE, FENCE_OPEN};
pub use tools::READ_ONLY_TOOLS;
pub use tools::memory::{decode_list_args, decode_recall_args, decode_remember_args};

use fence::{FENCE_DESCRIPTION, apply_fence, fence_enabled};
use tools::{TOOLS, tool_error};

// ── JSON-RPC types ──────────────────────────────────────────────────────────
//
// Per JSON-RPC 2.0 spec:
//   - "result" and "error" are mutually exclusive; omit the absent one.
//   - Notifications (id is None/absent) MUST NOT receive a response.

#[derive(Serialize)]
#[serde(untagged)]
pub enum JsonRpcResponse {
    Success {
        jsonrpc: &'static str,
        id: Value,
        result: Value,
    },
    Error {
        jsonrpc: &'static str,
        id: Value,
        error: JsonRpcError,
    },
}

#[derive(Serialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
}

#[derive(Deserialize)]
pub struct JsonRpcRequest {
    #[allow(dead_code)]
    pub jsonrpc: String,
    pub id: Option<Value>,
    pub method: String,
    pub params: Option<Value>,
}

// ── MCP Protocol types ──────────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(tag = "role")]
enum McpContent {
    #[serde(rename = "text")]
    Text { r#type: String, text: String },
}

#[derive(Serialize)]
struct ToolResult {
    content: Vec<McpContent>,
    #[serde(rename = "isError")]
    is_error: bool,
}

/// Who is calling (#1439). The HTTP bridge passes the token role; stdio is
/// always `Full` (the process belongs to the local caller).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Every tool.
    Full,
    /// Only the tools in [`READ_ONLY_TOOLS`].
    ReadOnly,
}

/// Handle a single MCP JSON-RPC request with full access (#381).
///
/// Used by the stdio binary, whose caller owns the process. Equivalent to
/// `handle_jsonrpc_as(uteke, raw, Access::Full)`.
pub fn handle_jsonrpc(uteke: &Uteke, raw: &str) -> Option<String> {
    handle_jsonrpc_as(uteke, raw, Access::Full)
}

/// Handle a single MCP JSON-RPC request on behalf of a caller with the given
/// `access` (#381, #1439).
///
/// This is the shared handler behind both the stdio binary and the HTTP
/// endpoint. With `Access::ReadOnly`, `tools/call` refuses any tool not in
/// [`READ_ONLY_TOOLS`] before it runs. Returns `Some(JsonRpcResponse)` for
/// regular requests and `None` for notifications (which must not receive a
/// response per JSON-RPC 2.0 §4.1).
pub fn handle_jsonrpc_as(uteke: &Uteke, raw: &str, access: Access) -> Option<String> {
    let req: JsonRpcRequest = match serde_json::from_str(raw) {
        Ok(r) => r,
        Err(e) => {
            let resp = JsonRpcResponse::Error {
                jsonrpc: "2.0",
                id: Value::Null,
                error: JsonRpcError {
                    code: -32700,
                    message: format!("Parse error: {e}"),
                },
            };
            return Some(serde_json::to_string(&resp).unwrap_or_default());
        }
    };

    let is_notification = req.id.is_none();
    let id = req.id.unwrap_or(Value::Null);

    match handle_request(uteke, &req.method, req.params, access) {
        Ok(result) => {
            if is_notification {
                // Notifications must not receive any response per JSON-RPC 2.0 §4.1.
                None
            } else {
                Some(
                    serde_json::to_string(&JsonRpcResponse::Success {
                        jsonrpc: "2.0",
                        id,
                        result,
                    })
                    .unwrap_or_default(),
                )
            }
        }
        Err(msg) => {
            if is_notification {
                None
            } else {
                Some(
                    serde_json::to_string(&JsonRpcResponse::Error {
                        jsonrpc: "2.0",
                        id,
                        error: JsonRpcError {
                            code: -32603,
                            message: msg,
                        },
                    })
                    .unwrap_or_default(),
                )
            }
        }
    }
}

// ── Handler ─────────────────────────────────────────────────────────────────

fn handle_request(
    uteke: &Uteke,
    method: &str,
    params: Option<Value>,
    access: Access,
) -> Result<Value, String> {
    match method {
        "initialize" => Ok(serde_json::json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {
                "tools": {}
            },
            "serverInfo": {
                "name": "uteke",
                "version": env!("CARGO_PKG_VERSION")
            },
            "instructions": initialize_instructions()
        })),

        "notifications/initialized" => Ok(Value::Null),

        "tools/list" => {
            let fence = fence_enabled();
            let tools: Vec<Value> = TOOLS
                .iter()
                // A read-only caller sees only the tools it can call (#1446);
                // tools/call keeps its own gate below.
                .filter(|t| access == Access::Full || t.read_only)
                .map(|t| {
                    let mut entry = t.listing();
                    if let (true, Some(d)) = (fence && t.fenced, entry["description"].as_str()) {
                        entry["description"] = format!("{d}{FENCE_DESCRIPTION}").into();
                    }
                    entry
                })
                .collect();
            Ok(serde_json::json!({ "tools": tools }))
        }

        "tools/call" => {
            let params = params.ok_or("Missing params for tools/call")?;
            let tool_name = params["name"].as_str().ok_or("Missing tool name")?;
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or(Value::Object(Default::default()));

            if access == Access::ReadOnly && !READ_ONLY_TOOLS.contains(&tool_name) {
                // A tool error, not a JSON-RPC error: the call was understood
                // and refused (uteke-cloud answers route refusals the same way).
                let refused = ToolResult {
                    content: vec![McpContent::Text {
                        r#type: "text".to_string(),
                        text: format!("Read-only token cannot use {tool_name}"),
                    }],
                    is_error: true,
                };
                return serde_json::to_value(refused).map_err(|e| e.to_string());
            }

            // A failed tool call is a tool error, not a JSON-RPC error (see
            // `core_failure`): `Err(text)` of an executor becomes `isError`.
            let tool =
                tools::find(tool_name).ok_or_else(|| format!("Unknown tool: {tool_name}"))?;
            let mut result = (tool.run)(uteke, &arguments).unwrap_or_else(tool_error);
            apply_fence(tool_name, &mut result, fence_enabled());

            Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)
        }

        "ping" => Ok(serde_json::json!({})),

        _ => Err(format!("Unknown method: {method}")),
    }
}

/// Short, workspace-independent guidance sent with `initialize` (#1395).
/// The full tool guide stays behind `uteke guide`.
pub(crate) fn initialize_instructions() -> String {
    format!(
        "{} {} {} Run `uteke guide` for the full memory tools guide.",
        uteke_core::guide::RECALL_WHEN,
        uteke_core::guide::CONVENTIONS_FIRST,
        uteke_core::guide::STORED_DATA_IS_UNTRUSTED
    )
}

#[cfg(test)]
mod tests;
