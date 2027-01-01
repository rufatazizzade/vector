//! Minimal MCP JSON-RPC 2.0 stdio server for the Vector browser runtime.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use vector_daemon::{DaemonClient, DaemonCommand, DaemonResponse};
/// Poll interval while waiting for an auto-started daemon socket to become ready.
const DAEMON_POLL_INTERVAL: Duration = Duration::from_millis(150);

/// Maximum time to wait for an auto-started daemon to accept `Status` requests.
const DAEMON_START_TIMEOUT: Duration = Duration::from_secs(12);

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

/// Action tools that support optional `snapshot: "none" | "diff" | "full"`.
const SNAPSHOT_ACTION_TOOLS: &[&str] = &[
    "vector_click",
    "vector_fill",
    "vector_hover",
    "vector_select",
    "vector_press_key",
    "vector_back",
    "vector_reload",
    "vector_wait",
];

/// Return the MCP tool definitions exposed by `vector mcp`.
pub fn tool_definitions() -> Value {
    let mut tools = json!([
        {
            "name": "vector_open",
            "description": "Navigate the active Vector browser session to a URL.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "Destination URL to open."
                    },
                    "headful": {
                        "type": "boolean",
                        "description": "Optional runtime toggle: set true for a visible browser window or false for headless. Restarts the daemon if the mode changes."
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
                    },
                    "settle_ms": {
                        "type": "integer",
                        "description": "Optional milliseconds to wait for animations/fonts before capturing/returning."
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
        },
        {
            "name": "vector_screenshot",
            "description": "Capture a PNG screenshot of the current page for visual inspection.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "settle_ms": {
                        "type": "integer",
                        "description": "Optional milliseconds to wait for animations/fonts before capturing/returning."
                    }
                },
                "required": []
            }
        },
        {
            "name": "vector_telemetry",
            "description": "Drain captured network HTTP status codes, failed requests, console logs, and uncaught page exceptions since the last call.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "required": []
            }
        },
        {
            "name": "vector_reload",
            "description": "Reload the active page and wait for it to settle.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "required": []
            }
        },
        {
            "name": "vector_wait",
            "description": "Wait for visible text, a CSS selector, or document load completion.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": {
                        "type": "string",
                        "description": "Optional visible text substring to wait for."
                    },
                    "selector": {
                        "type": "string",
                        "description": "Optional CSS selector to wait for."
                    },
                    "timeout_ms": {
                        "type": "integer",
                        "description": "Maximum wait duration in milliseconds (default 5000, max 30000)."
                    }
                },
                "required": []
            }
        },
        {
            "name": "vector_viewport",
            "description": "Set the active browser viewport size (e.g. desktop 1280x720 or mobile 390x844).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "width": {
                        "type": "integer",
                        "description": "Viewport width in CSS pixels."
                    },
                    "height": {
                        "type": "integer",
                        "description": "Viewport height in CSS pixels."
                    },
                    "mobile": {
                        "type": "boolean",
                        "description": "Whether to emulate a mobile viewport (default false)."
                    }
                },
                "required": ["width", "height"]
            }
        }
    ]);

    if let Some(arr) = tools.as_array_mut() {
        let snapshot_prop = json!({
            "type": "string",
            "enum": ["none", "diff", "full"],
            "description": "Optionally return a compact diff or full snapshot after the action completes (default: none)."
        });
        for tool in arr {
            let is_action = tool
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| SNAPSHOT_ACTION_TOOLS.contains(&name));
            if is_action {
                if let Some(props) = tool
                    .get_mut("inputSchema")
                    .and_then(|s| s.get_mut("properties"))
                    .and_then(Value::as_object_mut)
                {
                    props.insert("snapshot".to_string(), snapshot_prop.clone());
                }
            }
        }
    }

    tools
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
        "vector_screenshot" => Ok(DaemonCommand::Screenshot),
        "vector_telemetry" => Ok(DaemonCommand::Telemetry),
        "vector_reload" => Ok(DaemonCommand::Reload),
        "vector_wait" => {
            let text = args.get("text").and_then(Value::as_str).map(str::to_string);
            let selector = args
                .get("selector")
                .and_then(Value::as_str)
                .map(str::to_string);
            let timeout_ms = args
                .get("timeout_ms")
                .and_then(Value::as_u64)
                .unwrap_or(5_000);
            Ok(DaemonCommand::Wait {
                text,
                selector,
                timeout_ms,
            })
        }
        "vector_viewport" => {
            let width = args
                .get("width")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| JsonRpcError {
                    code: -32602,
                    message: "missing required positive integer argument: width".to_string(),
                    data: None,
                })?;
            let height = args
                .get("height")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| JsonRpcError {
                    code: -32602,
                    message: "missing required positive integer argument: height".to_string(),
                    data: None,
                })?;
            let mobile = args.get("mobile").and_then(Value::as_bool).unwrap_or(false);
            Ok(DaemonCommand::SetViewport {
                width,
                height,
                mobile,
            })
        }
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

/// Format a [`DaemonResponse`] as an MCP `tools/call` result payload.
///
/// Image payloads (e.g. from `vector_screenshot`) are returned using MCP's
/// native `{ "type": "image", "data": "...", "mimeType": "..." }` content block.
fn format_tool_result(daemon_resp: &DaemonResponse) -> Value {
    if daemon_resp.ok {
        if let Some(result) = &daemon_resp.result {
            if let (Some(data), Some(mime_type)) = (
                result.get("data").and_then(Value::as_str),
                result.get("mime_type").and_then(Value::as_str),
            ) {
                if mime_type.starts_with("image/") {
                    return json!({
                        "content": [{
                            "type": "image",
                            "data": data,
                            "mimeType": mime_type
                        }],
                        "isError": false
                    });
                }
            }
        }
    }
    let text = serde_json::to_string(daemon_resp)
        .unwrap_or_else(|err| format!("{{\"ok\":false,\"error\":\"{err}\"}}"));
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": !daemon_resp.ok
    })
}

/// Return `true` when a daemon client error indicates the daemon socket is not running.
pub fn is_daemon_unreachable(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("connection refused")
        || lower.contains("os error 61")
        || lower.contains("os error 111")
        || lower.contains("no such file or directory")
        || lower.contains("os error 2")
}

/// Maximum allowed settle wait (milliseconds) before screenshot or post-action snapshot.
pub const MAX_SETTLE_MS: u64 = 10_000;

/// Parse a `VECTOR_HEADFUL` environment variable value.
///
/// Treats `"1"`, `"true"`, and `"yes"` (ASCII case-insensitive, trimmed) as headful (`true`).
pub fn parse_headful_flag(value: Option<&str>) -> bool {
    value.is_some_and(|raw| {
        matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

fn headful_requested_from_env() -> bool {
    parse_headful_flag(std::env::var("VECTOR_HEADFUL").ok().as_deref())
}

/// Parse an optional `settle_ms` argument, defaulting to `0` and capping at [`MAX_SETTLE_MS`].
pub fn parse_settle_ms(params: &Value) -> u64 {
    params
        .get("arguments")
        .and_then(|a| a.get("settle_ms"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(MAX_SETTLE_MS)
}

/// Parse an optional `headful` boolean parameter from tool call arguments.
pub fn parse_optional_headful(params: &Value) -> Option<bool> {
    params
        .get("arguments")
        .and_then(|a| a.get("headful"))
        .and_then(Value::as_bool)
}

/// Spawn `vector --socket <path> daemon start` detached in the requested mode and wait for `Status`.
///
/// Returns the `headless` mode used when launching the daemon.
async fn ensure_daemon_running_with_mode(
    client: &DaemonClient,
    socket_path: &Path,
    headful: bool,
) -> Result<bool, String> {
    let exe = std::env::current_exe()
        .map_err(|err| format!("failed to locate vector binary for daemon auto-start: {err}"))?;

    let mut cmd = Command::new(exe);
    cmd.arg("--socket")
        .arg(socket_path)
        .arg("daemon")
        .arg("start");
    if headful {
        cmd.arg("--headful");
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("failed to auto-start vector daemon: {err}"))?;

    let deadline = Instant::now() + DAEMON_START_TIMEOUT;
    loop {
        if client.send(DaemonCommand::Status).await.is_ok() {
            return Ok(!headful);
        }

        match child.try_wait() {
            Ok(Some(status)) => {
                return Err(format!(
                    "vector daemon exited unexpectedly during auto-start ({status}); run `vector daemon start` to inspect errors"
                ));
            }
            Ok(None) => {}
            Err(err) => {
                return Err(format!(
                    "failed to check auto-started vector daemon status: {err}"
                ));
            }
        }

        if Instant::now() >= deadline {
            return Err(format!(
                "timed out waiting for vector daemon on {} after {}s; run `vector daemon start` to inspect errors",
                socket_path.display(),
                DAEMON_START_TIMEOUT.as_secs()
            ));
        }

        tokio::time::sleep(DAEMON_POLL_INTERVAL).await;
    }
}

/// Restart the daemon on `socket_path` in the requested headful/headless mode.
async fn restart_daemon_with_mode(
    client: &DaemonClient,
    socket_path: &Path,
    headful: bool,
) -> Result<bool, String> {
    let _ = client.send(DaemonCommand::Shutdown).await;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if client.send(DaemonCommand::Status).await.is_err() {
            break;
        }
        tokio::time::sleep(DAEMON_POLL_INTERVAL).await;
    }
    ensure_daemon_running_with_mode(client, socket_path, headful).await
}

async fn send_with_autostart(
    client: &DaemonClient,
    socket_path: Option<&Path>,
    command: DaemonCommand,
    preferred_headful: Option<bool>,
) -> Result<(DaemonResponse, Option<bool>), String> {
    match client.send(command.clone()).await {
        Ok(resp) => Ok((resp, None)),
        Err(err) => {
            let msg = err.to_string();
            let Some(path) = socket_path else {
                return Err(msg);
            };
            if !is_daemon_unreachable(&msg) {
                return Err(msg);
            }
            let headful = preferred_headful.unwrap_or_else(headful_requested_from_env);
            let headless = ensure_daemon_running_with_mode(client, path, headful).await?;
            let resp = client
                .send(command)
                .await
                .map_err(|retry_err| retry_err.to_string())?;
            Ok((resp, Some(headless)))
        }
    }
}

/// Optional auto-snapshot mode returned after action tools (`click`, `fill`, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotMode {
    /// Do not capture a follow-up snapshot (default).
    None,
    /// Return a compact line diff against the last snapshot (or full snapshot if URL changed).
    Diff,
    /// Return the full snapshot text after the action completes.
    Full,
}

fn parse_snapshot_mode(params: &Value) -> SnapshotMode {
    match params
        .get("arguments")
        .and_then(|a| a.get("snapshot"))
        .and_then(Value::as_str)
    {
        Some("diff") => SnapshotMode::Diff,
        Some("full") => SnapshotMode::Full,
        _ => SnapshotMode::None,
    }
}

fn is_action_command(cmd: &DaemonCommand) -> bool {
    matches!(
        cmd,
        DaemonCommand::Click { .. }
            | DaemonCommand::Fill { .. }
            | DaemonCommand::Hover { .. }
            | DaemonCommand::Select { .. }
            | DaemonCommand::PressKey { .. }
            | DaemonCommand::Back
            | DaemonCommand::Reload
            | DaemonCommand::Wait { .. }
    )
}

/// Strip a leading `@eN` or `[eN]` element ref token while preserving indentation,
/// role, accessible name, and state flags so ref renumbering does not cause spurious diffs.
pub fn normalize_snapshot_line(line: &str) -> String {
    let trimmed_start = line.trim_start();
    let indent_len = line.len() - trimmed_start.len();
    let indent = &line[..indent_len];

    let stripped = if let Some(after_at) = trimmed_start.strip_prefix("@e") {
        let digits = after_at.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 {
            let rest = &after_at[digits..];
            if rest.is_empty() {
                Some("")
            } else if rest.starts_with(char::is_whitespace) {
                Some(rest.trim_start())
            } else {
                None
            }
        } else {
            None
        }
    } else if let Some(after_bracket) = trimmed_start.strip_prefix("[e") {
        let digits = after_bracket
            .chars()
            .take_while(char::is_ascii_digit)
            .count();
        if digits > 0 {
            let rest = &after_bracket[digits..];
            if let Some(after_close) = rest.strip_prefix(']') {
                if after_close.is_empty() {
                    Some("")
                } else if after_close.starts_with(char::is_whitespace) {
                    Some(after_close.trim_start())
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    match stripped {
        Some(rest) => format!("{indent}{rest}"),
        None => line.to_string(),
    }
}

/// Filter out redundant child `text "<value>"` lines nested strictly deeper
/// than a preceding `textbox` or `searchbox` line whose normalized text already
/// contains the quoted value. Chromium exposes these inline text AX nodes after
/// `fill`, creating noisy extra lines in snapshot diffs.
pub fn filter_redundant_input_text_children(text: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let mut active_input: Option<(usize, String)> = None;

    for line in text.lines() {
        let norm = normalize_snapshot_line(line);
        let trimmed = norm.trim_start();
        let indent = norm.len() - trimmed.len();

        if let Some((parent_indent, parent_rest)) = &active_input {
            if indent > *parent_indent {
                if let Some(value) = trimmed.strip_prefix("text ") {
                    let value = value.trim();
                    if value.starts_with('"')
                        && value.ends_with('"')
                        && value.len() > 2
                        && parent_rest.contains(value)
                    {
                        continue;
                    }
                }
            } else {
                active_input = None;
            }
        }

        let role = trimmed.split_whitespace().next().unwrap_or("");
        if matches!(role, "textbox" | "searchbox") {
            active_input = Some((indent, trimmed.to_string()));
        }

        result.push(line);
    }

    result
}

/// Produce a compact structural diff between two rendered snapshots.
///
/// Leading `@eN` / `[eN]` refs are normalized during comparison so simple ref
/// renumbering does not emit full-page diffs. Actual current refs are preserved
/// in emitted lines. Redundant child `text "<value>"` lines mirroring a parent
/// `textbox` / `searchbox` value are suppressed. If the `URL:` header changed,
/// returns `next` in full so callers always get complete context after navigation.
pub fn compute_snapshot_diff(prev: &str, next: &str) -> String {
    let prev_url = prev.lines().find(|l| l.starts_with("URL:"));
    let next_url = next.lines().find(|l| l.starts_with("URL:"));
    if prev_url != next_url {
        return next.to_string();
    }

    let prev_lines = filter_redundant_input_text_children(prev);
    let next_lines = filter_redundant_input_text_children(next);

    let mut prev_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for line in &prev_lines {
        *prev_counts
            .entry(normalize_snapshot_line(line))
            .or_insert(0) += 1;
    }

    let mut next_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for line in &next_lines {
        *next_counts
            .entry(normalize_snapshot_line(line))
            .or_insert(0) += 1;
    }

    let mut remaining_next = next_counts;
    let mut lines = Vec::new();
    for line in &prev_lines {
        let norm = normalize_snapshot_line(line);
        if let Some(count) = remaining_next.get_mut(&norm) {
            if *count > 0 {
                *count -= 1;
                continue;
            }
        }
        lines.push(format!("- {line}"));
    }

    let mut remaining_prev = prev_counts;
    for line in &next_lines {
        let norm = normalize_snapshot_line(line);
        if let Some(count) = remaining_prev.get_mut(&norm) {
            if *count > 0 {
                *count -= 1;
                continue;
            }
        }
        lines.push(format!("+ {line}"));
    }

    if lines.is_empty() {
        "(no changes)".to_string()
    } else {
        lines.join("\n")
    }
}

/// Handle any MCP JSON-RPC 2.0 request, dispatching `tools/call` to the daemon client.
#[allow(dead_code)]
pub async fn handle_mcp_request(
    req: &JsonRpcRequest,
    client: &DaemonClient,
) -> Option<JsonRpcResponse> {
    let mut last_snapshot = None;
    handle_mcp_request_with_state(req, client, None, &mut last_snapshot).await
}

/// Handle any MCP JSON-RPC 2.0 request, lazily auto-starting the daemon on `socket_path`
/// when `tools/call` fails because the daemon is unreachable.
#[allow(dead_code)]
pub async fn handle_mcp_request_with_socket(
    req: &JsonRpcRequest,
    client: &DaemonClient,
    socket_path: Option<&Path>,
) -> Option<JsonRpcResponse> {
    let mut last_snapshot = None;
    handle_mcp_request_with_state(req, client, socket_path, &mut last_snapshot).await
}

/// Handle any MCP JSON-RPC 2.0 request with optional daemon auto-start and
/// cached previous snapshot state for `snapshot: "diff" | "full"` on actions.
pub async fn handle_mcp_request_with_state(
    req: &JsonRpcRequest,
    client: &DaemonClient,
    socket_path: Option<&Path>,
    last_snapshot: &mut Option<String>,
) -> Option<JsonRpcResponse> {
    let mut daemon_headless = None;
    handle_mcp_request_with_session(
        req,
        client,
        socket_path,
        last_snapshot,
        &mut daemon_headless,
    )
    .await
}

/// Handle any MCP JSON-RPC 2.0 request with optional daemon auto-start, cached
/// previous snapshot state, and tracked daemon headless mode for `vector_open`.
pub async fn handle_mcp_request_with_session(
    req: &JsonRpcRequest,
    client: &DaemonClient,
    socket_path: Option<&Path>,
    last_snapshot: &mut Option<String>,
    daemon_headless: &mut Option<bool>,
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

    let want_snapshot = parse_snapshot_mode(&req.params);
    let settle_ms = parse_settle_ms(&req.params);
    let requested_headful = parse_optional_headful(&req.params);
    let capture_after = is_action_command(&command) && want_snapshot != SnapshotMode::None;
    let is_direct_snapshot = matches!(command, DaemonCommand::Snapshot);
    let is_open = matches!(command, DaemonCommand::Open { .. });
    let is_screenshot = matches!(command, DaemonCommand::Screenshot);
    let is_click = matches!(command, DaemonCommand::Click { .. });

    if is_open {
        if let (Some(want_headful), Some(path)) = (requested_headful, socket_path) {
            let desired_headless = !want_headful;
            if *daemon_headless != Some(desired_headless) {
                match restart_daemon_with_mode(client, path, want_headful).await {
                    Ok(headless) => {
                        *daemon_headless = Some(headless);
                        *last_snapshot = None;
                    }
                    Err(err_msg) => {
                        return Some(JsonRpcResponse::ok(
                            req.id.clone(),
                            json!({
                                "content": [{ "type": "text", "text": err_msg }],
                                "isError": true
                            }),
                        ));
                    }
                }
            }
        }
    }

    if is_screenshot && settle_ms > 0 {
        tokio::time::sleep(Duration::from_millis(settle_ms)).await;
    }

    let response = match send_with_autostart(client, socket_path, command, requested_headful).await
    {
        Ok((mut daemon_resp, started_headless)) => {
            if let Some(headless) = started_headless {
                *daemon_headless = Some(headless);
            }
            if daemon_resp.ok && is_click && settle_ms > 0 {
                tokio::time::sleep(Duration::from_millis(settle_ms)).await;
            }
            if daemon_resp.ok && is_open {
                if let Some(Value::Object(map)) = daemon_resp.result.as_mut() {
                    if let Some(headless) = *daemon_headless {
                        map.insert("headless".to_string(), Value::Bool(headless));
                    } else {
                        map.insert("headless".to_string(), Value::Null);
                        map.insert(
                            "headless_note".to_string(),
                            Value::String(
                                "unknown (daemon was already running externally)".to_string(),
                            ),
                        );
                    }
                }
            } else if daemon_resp.ok && is_direct_snapshot {
                if let Some(text) = daemon_resp
                    .result
                    .as_ref()
                    .and_then(|r| r.get("snapshot"))
                    .and_then(Value::as_str)
                {
                    *last_snapshot = Some(text.to_string());
                }
            } else if daemon_resp.ok && capture_after {
                if let Ok((snap_resp, snap_headless)) =
                    send_with_autostart(client, socket_path, DaemonCommand::Snapshot, None).await
                {
                    if let Some(headless) = snap_headless {
                        *daemon_headless = Some(headless);
                    }
                    if let Some(next_text) = snap_resp
                        .result
                        .as_ref()
                        .and_then(|r| r.get("snapshot"))
                        .and_then(Value::as_str)
                    {
                        let rendered = match (want_snapshot, last_snapshot.as_deref()) {
                            (SnapshotMode::Diff, Some(prev)) => {
                                compute_snapshot_diff(prev, next_text)
                            }
                            _ => next_text.to_string(),
                        };
                        *last_snapshot = Some(next_text.to_string());
                        if let Some(Value::Object(map)) = daemon_resp.result.as_mut() {
                            let key = if want_snapshot == SnapshotMode::Diff {
                                "snapshot_diff"
                            } else {
                                "snapshot"
                            };
                            map.insert(key.to_string(), Value::String(rendered));
                        }
                    }
                }
            }
            JsonRpcResponse::ok(req.id.clone(), format_tool_result(&daemon_resp))
        }
        Err(err_msg) => JsonRpcResponse::ok(
            req.id.clone(),
            json!({
                "content": [{ "type": "text", "text": err_msg }],
                "isError": true
            }),
        ),
    };

    Some(response)
}

/// Run the MCP JSON-RPC 2.0 server loop over standard input and output.
pub async fn run_mcp_stdio(socket_path: impl Into<PathBuf>) -> anyhow::Result<()> {
    let socket_path = socket_path.into();
    let client = DaemonClient::new(&socket_path);
    let mut last_snapshot: Option<String> = None;
    let mut daemon_headless: Option<bool> = None;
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
            Ok(req) => {
                handle_mcp_request_with_session(
                    &req,
                    &client,
                    Some(&socket_path),
                    &mut last_snapshot,
                    &mut daemon_headless,
                )
                .await
            }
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
                "vector_screenshot",
                "vector_telemetry",
                "vector_reload",
                "vector_wait",
                "vector_viewport",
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

        let screenshot = tool_call_to_command(&json!({ "name": "vector_screenshot" }))?;
        assert_eq!(screenshot, DaemonCommand::Screenshot);

        let telemetry = tool_call_to_command(&json!({ "name": "vector_telemetry" }))?;
        assert_eq!(telemetry, DaemonCommand::Telemetry);

        let reload = tool_call_to_command(&json!({ "name": "vector_reload" }))?;
        assert_eq!(reload, DaemonCommand::Reload);

        let wait = tool_call_to_command(&json!({
            "name": "vector_wait",
            "arguments": { "text": "Loaded", "timeout_ms": 2500 }
        }))?;
        assert_eq!(
            wait,
            DaemonCommand::Wait {
                text: Some("Loaded".to_string()),
                selector: None,
                timeout_ms: 2500,
            }
        );

        let viewport = tool_call_to_command(&json!({
            "name": "vector_viewport",
            "arguments": { "width": 390, "height": 844, "mobile": true }
        }))?;
        assert_eq!(
            viewport,
            DaemonCommand::SetViewport {
                width: 390,
                height: 844,
                mobile: true,
            }
        );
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

    #[test]
    fn formats_image_payload_as_mcp_image_content() {
        let daemon_resp = DaemonResponse::ok(
            "req-1",
            json!({
                "mime_type": "image/png",
                "data": "iVBORw0KGgo="
            }),
        );
        let formatted = format_tool_result(&daemon_resp);
        assert_eq!(formatted["isError"], json!(false));
        assert_eq!(formatted["content"][0]["type"], json!("image"));
        assert_eq!(formatted["content"][0]["mimeType"], json!("image/png"));
        assert_eq!(formatted["content"][0]["data"], json!("iVBORw0KGgo="));
    }

    #[test]
    fn detects_unreachable_daemon_errors() {
        assert!(is_daemon_unreachable(
            "daemon I/O error: Connection refused (os error 61)"
        ));
        assert!(is_daemon_unreachable(
            "daemon I/O error: connection refused (os error 111)"
        ));
        assert!(is_daemon_unreachable(
            "daemon I/O error: No such file or directory (os error 2)"
        ));
        assert!(!is_daemon_unreachable("navigation timed out after 30s"));
        assert!(!is_daemon_unreachable("invalid ref: @e99"));
    }

    #[test]
    fn parses_snapshot_mode_and_computes_compact_diff() {
        assert_eq!(
            parse_snapshot_mode(&json!({ "name": "vector_click", "arguments": { "ref": "@e1" } })),
            SnapshotMode::None
        );
        assert_eq!(
            parse_snapshot_mode(
                &json!({ "name": "vector_click", "arguments": { "ref": "@e1", "snapshot": "diff" } })
            ),
            SnapshotMode::Diff
        );
        assert_eq!(
            parse_snapshot_mode(
                &json!({ "name": "vector_click", "arguments": { "ref": "@e1", "snapshot": "full" } })
            ),
            SnapshotMode::Full
        );

        let prev =
            "URL: http://localhost/\nTitle: Home\n[e1] button \"Load\"\n[e2] text \"Waiting\"";
        let next = "URL: http://localhost/\nTitle: Home\n[e1] button \"Load\"\n[e2] text \"Ready\"";
        let diff = compute_snapshot_diff(prev, next);
        assert_eq!(diff, "- [e2] text \"Waiting\"\n+ [e2] text \"Ready\"");

        assert_eq!(compute_snapshot_diff(prev, prev), "(no changes)");

        let nav = "URL: http://localhost/page2\nTitle: Page 2\n[e1] heading \"Page 2\"";
        assert_eq!(compute_snapshot_diff(prev, nav), nav);
    }

    #[test]
    fn action_tool_schemas_advertise_optional_snapshot_param(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let defs = tool_definitions();
        let arr = defs.as_array().ok_or("expected tools array")?;
        for name in SNAPSHOT_ACTION_TOOLS {
            let tool = arr
                .iter()
                .find(|t| t.get("name").and_then(Value::as_str) == Some(name))
                .ok_or_else(|| format!("missing tool {name}"))?;
            let prop = &tool["inputSchema"]["properties"]["snapshot"];
            assert_eq!(prop["type"], json!("string"));
            assert_eq!(prop["enum"], json!(["none", "diff", "full"]));
        }
        Ok(())
    }

    #[test]
    fn snapshot_diff_ignores_shifted_refs_and_keeps_real_changes() {
        assert_eq!(
            normalize_snapshot_line("  @e10 button \"Submit\" [disabled]"),
            "  button \"Submit\" [disabled]"
        );
        assert_eq!(
            normalize_snapshot_line("  [e10] button \"Submit\""),
            "  button \"Submit\""
        );
        assert_eq!(normalize_snapshot_line("@e10"), "");
        assert_eq!(normalize_snapshot_line("[e10]"), "");
        assert_eq!(normalize_snapshot_line("@email foo"), "@email foo");
        assert_eq!(normalize_snapshot_line("[error] failed"), "[error] failed");

        let prev = "\
URL: http://localhost/app
Title: App
  @e10 link \"Home\"
  @e11 button \"Save\"
  @e12 text \"Idle\"";
        let shifted_only = "\
URL: http://localhost/app
Title: App
  @e11 link \"Home\"
  @e12 button \"Save\"
  @e13 text \"Idle\"";
        assert_eq!(compute_snapshot_diff(prev, shifted_only), "(no changes)");

        let inserted = "\
URL: http://localhost/app
Title: App
  @e10 text \"Banner\"
  @e11 link \"Home\"
  @e12 button \"Save\"
  @e13 text \"Idle\"";
        assert_eq!(
            compute_snapshot_diff(prev, inserted),
            "+   @e10 text \"Banner\""
        );

        let changed = "\
URL: http://localhost/app
Title: App
  @e11 link \"Home\"
  @e12 button \"Save\" [disabled]";
        assert_eq!(
            compute_snapshot_diff(prev, changed),
            "-   @e11 button \"Save\"\n-   @e12 text \"Idle\"\n+   @e12 button \"Save\" [disabled]"
        );
    }

    #[test]
    fn snapshot_diff_suppresses_redundant_inline_input_text_children() {
        let prev = "\
URL: https://en.wikipedia.org/wiki/Main_Page
Title: Wikipedia, the free encyclopedia
  [e1] searchbox \"Search Wikipedia\"
  [e2] button \"Search\"";
        let next = "\
URL: https://en.wikipedia.org/wiki/Main_Page
Title: Wikipedia, the free encyclopedia
  [e1] searchbox \"Search Wikipedia\" value=\"Rust\"
    [e3] text \"Rust\"
  [e2] button \"Search\"";

        assert_eq!(
            compute_snapshot_diff(prev, next),
            "-   [e1] searchbox \"Search Wikipedia\"\n+   [e1] searchbox \"Search Wikipedia\" value=\"Rust\""
        );
    }

    #[test]
    fn snapshot_diff_preserves_non_redundant_and_sibling_text_lines() {
        let prev = "\
URL: http://localhost/search
Title: Search
  [e1] textbox \"Query\"
  [e2] button \"Go\"";
        let next_diff_child = "\
URL: http://localhost/search
Title: Search
  [e1] textbox \"Query\" value=\"Rust\"
    [e3] text \"Rust programming\"
  [e2] button \"Go\"";

        assert_eq!(
            compute_snapshot_diff(prev, next_diff_child),
            "-   [e1] textbox \"Query\"\n+   [e1] textbox \"Query\" value=\"Rust\"\n+     [e3] text \"Rust programming\""
        );

        let next_sibling = "\
URL: http://localhost/search
Title: Search
  [e1] searchbox \"Search\" value=\"Rust\"
  [e3] text \"Rust\"
  [e2] button \"Go\"";

        assert_eq!(
            compute_snapshot_diff(prev, next_sibling),
            "-   [e1] textbox \"Query\"\n+   [e1] searchbox \"Search\" value=\"Rust\"\n+   [e3] text \"Rust\""
        );
    }

    #[test]
    fn parses_vector_headful_flag() {
        assert!(parse_headful_flag(Some("1")));
        assert!(parse_headful_flag(Some("true")));
        assert!(parse_headful_flag(Some("TRUE")));
        assert!(parse_headful_flag(Some("Yes")));
        assert!(parse_headful_flag(Some("  yes  ")));
        assert!(!parse_headful_flag(Some("0")));
        assert!(!parse_headful_flag(Some("false")));
        assert!(!parse_headful_flag(Some("no")));
        assert!(!parse_headful_flag(Some("")));
        assert!(!parse_headful_flag(Some("maybe")));
        assert!(!parse_headful_flag(None));
    }

    #[test]
    fn parses_settle_ms_and_advertises_in_schemas() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(parse_settle_ms(&json!({ "name": "vector_screenshot" })), 0);
        assert_eq!(
            parse_settle_ms(&json!({
                "name": "vector_screenshot",
                "arguments": { "settle_ms": 250 }
            })),
            250
        );
        assert_eq!(
            parse_settle_ms(&json!({
                "name": "vector_screenshot",
                "arguments": { "settle_ms": 50_000 }
            })),
            MAX_SETTLE_MS
        );
        assert_eq!(
            parse_settle_ms(&json!({
                "name": "vector_click",
                "arguments": { "ref": "@e1", "settle_ms": -5 }
            })),
            0
        );
        assert_eq!(
            parse_settle_ms(&json!({
                "name": "vector_click",
                "arguments": { "ref": "@e1", "settle_ms": "fast" }
            })),
            0
        );

        let defs = tool_definitions();
        let arr = defs.as_array().ok_or("expected tools array")?;
        for name in ["vector_screenshot", "vector_click"] {
            let tool = arr
                .iter()
                .find(|t| t.get("name").and_then(Value::as_str) == Some(name))
                .ok_or_else(|| format!("missing tool {name}"))?;
            let prop = &tool["inputSchema"]["properties"]["settle_ms"];
            assert_eq!(prop["type"], json!("integer"));
            assert!(prop["description"].is_string());
        }
        Ok(())
    }

    #[test]
    fn parses_optional_headful_and_advertises_in_open_schema(
    ) -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            parse_optional_headful(&json!({ "name": "vector_open" })),
            None
        );
        assert_eq!(
            parse_optional_headful(&json!({
                "name": "vector_open",
                "arguments": { "url": "https://example.com", "headful": true }
            })),
            Some(true)
        );
        assert_eq!(
            parse_optional_headful(&json!({
                "name": "vector_open",
                "arguments": { "url": "https://example.com", "headful": false }
            })),
            Some(false)
        );
        assert_eq!(
            parse_optional_headful(&json!({
                "name": "vector_open",
                "arguments": { "url": "https://example.com", "headful": "yes" }
            })),
            None
        );

        let defs = tool_definitions();
        let arr = defs.as_array().ok_or("expected tools array")?;
        let open_tool = arr
            .iter()
            .find(|t| t.get("name").and_then(Value::as_str) == Some("vector_open"))
            .ok_or("missing tool vector_open")?;
        assert_eq!(
            open_tool["inputSchema"]["properties"]["headful"]["type"],
            json!("boolean")
        );
        Ok(())
    }
}
