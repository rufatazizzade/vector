//! Minimal MCP JSON-RPC 2.0 stdio server for the Vector browser runtime.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use vector_daemon::{DaemonClient, DaemonCommand};

/// MCP protocol version advertised during `initialize`.
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Incoming JSON-RPC 2.0 request or notification.
#[derive(Debug, Clone, Deserialize)]
pub struct JsonRpcRequest {
    /// JSON-RPC version string (expected `"2.0"`).
    #[allow(dead_code)]
    pub jsonrpc: String,
    /// Request identifier; `None` indicates a notification.
    #[serde(default)]
    pub id: Option<Value>,
    /// RPC method name.
    pub method: String,
    /// Optional method parameters.
    #[serde(default)]
    pub params: Value,
}

/// Outgoing JSON-RPC 2.0 response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    /// JSON-RPC version string (`"2.0"`).
    pub jsonrpc: String,
    /// Echoed request identifier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    /// Result payload on success.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// Error object on failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

/// JSON-RPC 2.0 error payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcError {
    /// Numeric error code.
    pub code: i64,
    /// Human-readable error message.
    pub message: String,
    /// Optional structured error details.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcResponse {
    /// Construct a successful JSON-RPC 2.0 response.
    pub fn ok(id: Option<Value>, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    /// Construct an error JSON-RPC 2.0 response.
    pub fn err(id: Option<Value>, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
                data: None,
            }),
        }
    }
}

/// Return the MCP tool definitions exposed by `vector mcp`.
pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "vector_open",
            "description": "Navigate the active Vector browser session to a URL.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "Destination URL to open."
                    }
                },
                "required": ["url"]
            }
        },
        {
            "name": "vector_snapshot",
            "description": "Capture a semantic DOM snapshot of the current page.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "required": []
            }
        },
        {
            "name": "vector_click",
            "description": "Click an element identified by its semantic ref (e.g. @e1).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref": {
                        "type": "string",
                        "description": "Semantic element ref from a snapshot."
                    }
                },
                "required": ["ref"]
            }
        },
        {
            "name": "vector_fill",
            "description": "Fill an input element identified by its semantic ref.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref": {
                        "type": "string",
                        "description": "Semantic element ref from a snapshot."
                    },
                    "value": {
                        "type": "string",
                        "description": "Text value to enter into the input."
                    }
                },
                "required": ["ref", "value"]
            }
        },
        {
            "name": "vector_compile",
            "description": "Compile a recorded Vector trace into an executable workflow spec.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "trace": {
                        "type": "string",
                        "description": "Input trace file path."
                    },
                    "out": {
                        "type": "string",
                        "description": "Output workflow spec file path."
                    }
                },
                "required": ["trace", "out"]
            }
        },
        {
            "name": "vector_hover",
            "description": "Hover over an element identified by its semantic ref (e.g. @e1).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref": {
                        "type": "string",
                        "description": "Semantic element ref from a snapshot."
                    }
                },
                "required": ["ref"]
            }
        },
        {
            "name": "vector_select",
            "description": "Select an option by value or visible label on a <select> element identified by its semantic ref.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref": {
                        "type": "string",
                        "description": "Semantic element ref from a snapshot."
                    },
                    "value": {
                        "type": "string",
                        "description": "Option value or visible text label to select."
                    }
                },
                "required": ["ref", "value"]
            }
        },
        {
            "name": "vector_press_key",
            "description": "Press a keyboard key on the active page (e.g. Enter, Escape, Tab, ArrowDown).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "key": {
                        "type": "string",
                        "description": "Key name to press."
                    }
                },
                "required": ["key"]
            }
        },
        {
            "name": "vector_back",
            "description": "Navigate back in browser history.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "required": []
            }
        }
    ])
}

/// Build the MCP `initialize` response payload.
pub fn initialize_result() -> Value {
    json!({
        "protocolVersion": MCP_PROTOCOL_VERSION,
        "capabilities": {
            "tools": {}
        },
        "serverInfo": {
            "name": "vector",
            "version": env!("CARGO_PKG_VERSION")
        }
    })
}

/// Map an MCP `tools/call` params object into a [`DaemonCommand`].
pub fn tool_call_to_command(params: &Value) -> Result<DaemonCommand, JsonRpcError> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| JsonRpcError {
            code: -32602,
            message: "missing required string field: name".to_string(),
            data: None,
        })?;

    let args = params.get("arguments").unwrap_or(&Value::Null);

    match name {
        "vector_open" => {
            let url = require_string(args, "url")?;
            Ok(DaemonCommand::Open { url })
        }
        "vector_snapshot" => Ok(DaemonCommand::Snapshot),
        "vector_click" => {
            let r#ref = require_string(args, "ref")?;
            Ok(DaemonCommand::Click { r#ref })
        }
        "vector_fill" => {
            let r#ref = require_string(args, "ref")?;
            let value = require_string(args, "value")?;
            Ok(DaemonCommand::Fill { r#ref, value })
        }
        "vector_compile" => {
            let trace = require_string(args, "trace")?;
            let out = require_string(args, "out")?;
            Ok(DaemonCommand::Compile { trace, out })
        }
        "vector_hover" => {
            let r#ref = require_string(args, "ref")?;
            Ok(DaemonCommand::Hover { r#ref })
        }
        "vector_select" => {
            let r#ref = require_string(args, "ref")?;
            let value = require_string(args, "value")?;
            Ok(DaemonCommand::Select { r#ref, value })
        }
        "vector_press_key" => {
            let key = require_string(args, "key")?;
            Ok(DaemonCommand::PressKey { key })
        }
        "vector_back" => Ok(DaemonCommand::Back),
        other => Err(JsonRpcError {
            code: -32602,
            message: format!("unknown tool: {other}"),
            data: None,
        }),
    }
}

fn require_string(args: &Value, field: &str) -> Result<String, JsonRpcError> {
    args.get(field)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| JsonRpcError {
            code: -32602,
            message: format!("missing required string argument: {field}"),
            data: None,
        })
}

/// Handle stateless MCP methods (`initialize`, `tools/list`, `ping`).
///
/// Returns `None` for notifications (requests without an `id`) that do not
/// require a response.
pub fn handle_static_request(req: &JsonRpcRequest) -> Option<JsonRpcResponse> {
    req.id.as_ref()?;

    let response = match req.method.as_str() {
        "initialize" => JsonRpcResponse::ok(req.id.clone(), initialize_result()),
        "tools/list" => JsonRpcResponse::ok(req.id.clone(), json!({ "tools": tool_definitions() })),
        "ping" => JsonRpcResponse::ok(req.id.clone(), json!({})),
        method => JsonRpcResponse::err(
            req.id.clone(),
            -32601,
            format!("method not found: {method}"),
        ),
    };

    Some(response)
}

/// Handle any MCP JSON-RPC 2.0 request, dispatching `tools/call` to the daemon client.
pub async fn handle_mcp_request(
    req: &JsonRpcRequest,
    client: &DaemonClient,
) -> Option<JsonRpcResponse> {
    req.id.as_ref()?;

    if req.method != "tools/call" {
        return handle_static_request(req);
    }

    let command = match tool_call_to_command(&req.params) {
        Ok(cmd) => cmd,
        Err(err) => {
            return Some(JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id: req.id.clone(),
                result: None,
                error: Some(err),
            });
        }
    };

    let response = match client.send(command).await {
        Ok(daemon_resp) => {
            let text = serde_json::to_string(&daemon_resp)
                .unwrap_or_else(|err| format!("{{\"ok\":false,\"error\":\"{err}\"}}"));
            JsonRpcResponse::ok(
                req.id.clone(),
                json!({
                    "content": [{ "type": "text", "text": text }],
                    "isError": !daemon_resp.ok
                }),
            )
        }
        Err(err) => JsonRpcResponse::ok(
            req.id.clone(),
            json!({
                "content": [{ "type": "text", "text": err.to_string() }],
                "isError": true
            }),
        ),
    };

    Some(response)
}

/// Run the MCP JSON-RPC 2.0 server loop over standard input and output.
pub async fn run_mcp_stdio(socket_path: impl Into<PathBuf>) -> anyhow::Result<()> {
    let client = DaemonClient::new(socket_path);
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut reader = BufReader::new(stdin);
    let mut line = String::new();

    loop {
        line.clear();
        let bytes = reader.read_line(&mut line).await?;
        if bytes == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let maybe_response = match serde_json::from_str::<JsonRpcRequest>(trimmed) {
            Ok(req) => handle_mcp_request(&req, &client).await,
            Err(err) => Some(JsonRpcResponse::err(
                None,
                -32700,
                format!("parse error: {err}"),
            )),
        };

        if let Some(resp) = maybe_response {
            let encoded = serde_json::to_string(&resp)?;
            stdout.write_all(encoded.as_bytes()).await?;
            stdout.write_all(b"\n").await?;
            stdout.flush().await?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_returns_protocol_version_and_tools_capability(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(json!(1)),
            method: "initialize".to_string(),
            params: json!({}),
        };

        let resp = handle_static_request(&req).ok_or("expected response")?;
        assert_eq!(resp.jsonrpc, "2.0");
        assert_eq!(resp.id, Some(json!(1)));
        assert!(resp.error.is_none());

        let result = resp.result.ok_or("expected result")?;
        assert_eq!(result["protocolVersion"], json!(MCP_PROTOCOL_VERSION));
        assert!(result["capabilities"]["tools"].is_object());
        assert_eq!(result["serverInfo"]["name"], json!("vector"));

        Ok(())
    }

    #[test]
    fn tools_list_exposes_all_expected_tools() -> Result<(), Box<dyn std::error::Error>> {
        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(json!("list-1")),
            method: "tools/list".to_string(),
            params: json!({}),
        };

        let resp = handle_static_request(&req).ok_or("expected response")?;
        assert!(resp.error.is_none());

        let result = resp.result.ok_or("expected result")?;
        let tools = result["tools"].as_array().ok_or("expected tools array")?;
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();

        assert_eq!(
            names,
            vec![
                "vector_open",
                "vector_snapshot",
                "vector_click",
                "vector_fill",
                "vector_compile",
                "vector_hover",
                "vector_select",
                "vector_press_key",
                "vector_back",
            ]
        );

        for tool in tools {
            assert!(tool["description"].is_string());
            assert_eq!(tool["inputSchema"]["type"], json!("object"));
        }

        Ok(())
    }

    #[test]
    fn notifications_return_no_response() {
        let notif = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: None,
            method: "notifications/initialized".to_string(),
            params: json!({}),
        };
        assert!(handle_static_request(&notif).is_none());
    }

    #[test]
    fn unknown_method_returns_method_not_found() -> Result<(), Box<dyn std::error::Error>> {
        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(json!(42)),
            method: "does/not/exist".to_string(),
            params: json!({}),
        };

        let resp = handle_static_request(&req).ok_or("expected response")?;
        assert!(resp.result.is_none());
        let err = resp.error.ok_or("expected error")?;
        assert_eq!(err.code, -32601);
        Ok(())
    }

    #[test]
    fn tool_call_maps_all_tools_to_daemon_commands() -> Result<(), JsonRpcError> {
        let open = tool_call_to_command(&json!({
            "name": "vector_open",
            "arguments": { "url": "https://example.com" }
        }))?;
        assert_eq!(
            open,
            DaemonCommand::Open {
                url: "https://example.com".to_string()
            }
        );

        let snap = tool_call_to_command(&json!({ "name": "vector_snapshot" }))?;
        assert_eq!(snap, DaemonCommand::Snapshot);

        let click = tool_call_to_command(&json!({
            "name": "vector_click",
            "arguments": { "ref": "@e3" }
        }))?;
        assert_eq!(
            click,
            DaemonCommand::Click {
                r#ref: "@e3".to_string()
            }
        );

        let fill = tool_call_to_command(&json!({
            "name": "vector_fill",
            "arguments": { "ref": "@e4", "value": "hello" }
        }))?;
        assert_eq!(
            fill,
            DaemonCommand::Fill {
                r#ref: "@e4".to_string(),
                value: "hello".to_string()
            }
        );

        let compile = tool_call_to_command(&json!({
            "name": "vector_compile",
            "arguments": { "trace": "t.json", "out": "s.json" }
        }))?;
        assert_eq!(
            compile,
            DaemonCommand::Compile {
                trace: "t.json".to_string(),
                out: "s.json".to_string()
            }
        );

        let hover = tool_call_to_command(&json!({
            "name": "vector_hover",
            "arguments": { "ref": "@e5" }
        }))?;
        assert_eq!(
            hover,
            DaemonCommand::Hover {
                r#ref: "@e5".to_string()
            }
        );

        let select = tool_call_to_command(&json!({
            "name": "vector_select",
            "arguments": { "ref": "@e6", "value": "EU" }
        }))?;
        assert_eq!(
            select,
            DaemonCommand::Select {
                r#ref: "@e6".to_string(),
                value: "EU".to_string()
            }
        );

        let press_key = tool_call_to_command(&json!({
            "name": "vector_press_key",
            "arguments": { "key": "Enter" }
        }))?;
        assert_eq!(
            press_key,
            DaemonCommand::PressKey {
                key: "Enter".to_string()
            }
        );

        let back = tool_call_to_command(&json!({ "name": "vector_back" }))?;
        assert_eq!(back, DaemonCommand::Back);

        Ok(())
    }

    #[test]
    fn tool_call_rejects_missing_args_and_unknown_tool() {
        let missing_url = tool_call_to_command(&json!({
            "name": "vector_open",
            "arguments": {}
        }));
        assert!(missing_url.is_err());

        let unknown = tool_call_to_command(&json!({
            "name": "vector_nope",
            "arguments": {}
        }));
        assert!(unknown.is_err());
    }
}
