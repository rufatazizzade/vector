//! Line-delimited JSON protocol types for communicating with the Vector daemon.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn default_wait_timeout_ms() -> u64 {
    5_000
}

/// Default Unix domain socket path for the Vector daemon.
pub const DEFAULT_SOCKET_PATH: &str = "/tmp/vector-daemon.sock";

/// Resolve the default daemon socket path from runtime environment inputs.
///
/// Precedence:
/// 1. `xdg_runtime_dir/vector/daemon.sock` when `xdg_runtime_dir` is set and non-empty.
/// 2. `temp_dir/vector-<user_id>/daemon.sock` when `user_id` is set and non-empty.
/// 3. `temp_dir/vector-daemon.sock` as a final fallback.
pub fn resolve_default_socket_path(
    xdg_runtime_dir: Option<&Path>,
    user_id: Option<&str>,
    temp_dir: &Path,
) -> PathBuf {
    if let Some(dir) = xdg_runtime_dir.filter(|d| !d.as_os_str().is_empty()) {
        return dir.join("vector").join("daemon.sock");
    }

    if let Some(uid) = user_id.map(str::trim).filter(|s| !s.is_empty()) {
        return temp_dir.join(format!("vector-{uid}")).join("daemon.sock");
    }

    temp_dir.join("vector-daemon.sock")
}

/// Resolve the per-user default Unix domain socket path for the Vector daemon.
///
/// Uses `$XDG_RUNTIME_DIR/vector/daemon.sock` when available, otherwise scopes
/// the socket under `<temp_dir>/vector-<user>/daemon.sock` using `$UID`,
/// `$USER`, `$LOGNAME`, or `$USERNAME`, and falls back to
/// `<temp_dir>/vector-daemon.sock` if none are set.
pub fn default_socket_path() -> PathBuf {
    let xdg_runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let user_id = ["UID", "USER", "LOGNAME", "USERNAME"]
        .into_iter()
        .find_map(|key| {
            std::env::var(key)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        });
    let temp_dir = std::env::temp_dir();

    resolve_default_socket_path(xdg_runtime_dir.as_deref(), user_id.as_deref(), &temp_dir)
}

/// Default loopback TCP address used by the Vector daemon on non-Unix platforms (e.g. Windows).
pub const DEFAULT_TCP_ADDR: &str = "127.0.0.1:4174";

/// Resolve a socket path or `host:port` endpoint string to a TCP [`std::net::SocketAddr`]
/// for the non-Unix loopback fallback transport.
///
/// If `endpoint` parses as a valid `SocketAddr`, that address is returned.
/// Otherwise (for example, when passed a path-like string such as `/tmp/vector-daemon.sock`),
/// [`DEFAULT_TCP_ADDR`] (`127.0.0.1:4174`) is returned.
pub fn resolve_tcp_addr(endpoint: &str) -> std::net::SocketAddr {
    endpoint
        .trim()
        .parse::<std::net::SocketAddr>()
        .unwrap_or_else(|_| std::net::SocketAddr::from(([127, 0, 0, 1], 4174)))
}

/// A line-delimited JSON request sent to the Vector daemon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonRequest {
    /// Unique request identifier echoed back in the response.
    pub id: String,
    /// Command to execute.
    pub command: DaemonCommand,
}

impl DaemonRequest {
    /// Create a new request with a freshly generated UUIDv4 identifier.
    pub fn new(command: DaemonCommand) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            command,
        }
    }

    /// Create a new request with an explicit identifier.
    pub fn with_id(id: impl Into<String>, command: DaemonCommand) -> Self {
        Self {
            id: id.into(),
            command,
        }
    }

    /// Serialize this request to a single-line JSON string (without trailing newline).
    pub fn to_json_line(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Deserialize a request from a single JSON line.
    pub fn from_json_line(line: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(line.trim())
    }
}

/// Commands accepted by the Vector daemon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DaemonCommand {
    /// Health check.
    Ping,
    /// Navigate to a URL.
    Open {
        /// Destination URL.
        url: String,
    },
    /// Capture a semantic DOM snapshot of the current page.
    Snapshot,
    /// Click an element identified by its semantic ref (e.g. `@e1`).
    Click {
        /// Target element reference.
        #[serde(rename = "ref")]
        r#ref: String,
    },
    /// Fill an input element identified by its semantic ref.
    Fill {
        /// Target element reference.
        #[serde(rename = "ref")]
        r#ref: String,
        /// Value to enter into the element.
        value: String,
    },
    /// Start or record a trace at the given path.
    Trace {
        /// Output path for the recorded trace.
        path: String,
    },
    /// Compile a recorded trace into an executable workflow spec.
    Compile {
        /// Input trace file path.
        trace: String,
        /// Output workflow spec file path.
        out: String,
    },
    /// Replay a recorded trace.
    Replay {
        /// Input trace file path to replay.
        trace: String,
    },
    /// Hover over an element identified by its semantic ref.
    Hover {
        /// Target element reference.
        #[serde(rename = "ref")]
        r#ref: String,
    },
    /// Select an option by value or visible label on a `<select>` element.
    Select {
        /// Target element reference.
        #[serde(rename = "ref")]
        r#ref: String,
        /// Option value or visible text label to select.
        value: String,
    },
    /// Press a keyboard key on the active page (e.g. `"Enter"`, `"Escape"`, `"Tab"`).
    PressKey {
        /// Key name to dispatch.
        key: String,
    },
    /// Navigate back in browser history.
    Back,
    /// Capture a PNG screenshot of the current page as base64.
    Screenshot,
    /// Drain captured network HTTP statuses, failed requests, console messages, and exceptions.
    Telemetry,
    /// Reload the active page.
    Reload,
    /// Wait for visible text, a CSS selector, or page load completion.
    Wait {
        /// Optional visible text substring to wait for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Optional CSS selector to wait for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selector: Option<String>,
        /// Maximum time to wait in milliseconds.
        #[serde(default = "default_wait_timeout_ms")]
        timeout_ms: u64,
    },
    /// Override the active viewport size (e.g. desktop vs mobile testing).
    SetViewport {
        /// Viewport width in CSS pixels.
        width: u32,
        /// Viewport height in CSS pixels.
        height: u32,
        /// Whether to emulate a mobile viewport.
        #[serde(default)]
        mobile: bool,
    },
    /// Query current daemon and session status.
    Status,
    /// Gracefully shut down the daemon.
    Shutdown,
}

/// A line-delimited JSON response returned by the Vector daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonResponse {
    /// Echoed identifier from the originating [`DaemonRequest`].
    pub id: String,
    /// Whether the command succeeded.
    pub ok: bool,
    /// Command-specific payload when `ok` is `true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    /// Human-readable error message when `ok` is `false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl DaemonResponse {
    /// Construct a successful response with a JSON payload.
    pub fn ok(id: impl Into<String>, result: serde_json::Value) -> Self {
        Self {
            id: id.into(),
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    /// Construct an error response with a human-readable message.
    pub fn err(id: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ok: false,
            result: None,
            error: Some(message.into()),
        }
    }

    /// Serialize this response to a single-line JSON string (without trailing newline).
    pub fn to_json_line(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Deserialize a response from a single JSON line.
    pub fn from_json_line(line: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(line.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_round_trips_all_commands() -> Result<(), serde_json::Error> {
        let commands = vec![
            DaemonCommand::Ping,
            DaemonCommand::Open {
                url: "https://example.com".to_string(),
            },
            DaemonCommand::Snapshot,
            DaemonCommand::Click {
                r#ref: "@e1".to_string(),
            },
            DaemonCommand::Fill {
                r#ref: "@e2".to_string(),
                value: "hello world".to_string(),
            },
            DaemonCommand::Trace {
                path: "/tmp/trace.json".to_string(),
            },
            DaemonCommand::Compile {
                trace: "/tmp/trace.json".to_string(),
                out: "/tmp/spec.json".to_string(),
            },
            DaemonCommand::Replay {
                trace: "/tmp/trace.json".to_string(),
            },
            DaemonCommand::Hover {
                r#ref: "@e3".to_string(),
            },
            DaemonCommand::Select {
                r#ref: "@e4".to_string(),
                value: "opt-1".to_string(),
            },
            DaemonCommand::PressKey {
                key: "Enter".to_string(),
            },
            DaemonCommand::Back,
            DaemonCommand::Screenshot,
            DaemonCommand::Telemetry,
            DaemonCommand::Reload,
            DaemonCommand::Wait {
                text: Some("Ready".to_string()),
                selector: None,
                timeout_ms: 3_000,
            },
            DaemonCommand::SetViewport {
                width: 390,
                height: 844,
                mobile: true,
            },
            DaemonCommand::Status,
            DaemonCommand::Shutdown,
        ];

        for (idx, cmd) in commands.into_iter().enumerate() {
            let req = DaemonRequest::with_id(format!("req-{idx}"), cmd);
            let line = req.to_json_line()?;
            assert!(!line.contains('\n'), "protocol frame must be single-line");
            let decoded = DaemonRequest::from_json_line(&format!("{line}\n"))?;
            assert_eq!(decoded, req);
        }

        Ok(())
    }

    #[test]
    fn response_ok_and_err_round_trip() -> Result<(), serde_json::Error> {
        let ok_resp = DaemonResponse::ok("abc", json!({ "pong": true }));
        let ok_line = ok_resp.to_json_line()?;
        assert!(!ok_line.contains("\"error\""));
        let decoded_ok = DaemonResponse::from_json_line(&ok_line)?;
        assert_eq!(decoded_ok, ok_resp);

        let err_resp = DaemonResponse::err("def", "something went wrong");
        let err_line = err_resp.to_json_line()?;
        assert!(!err_line.contains("\"result\""));
        let decoded_err = DaemonResponse::from_json_line(&err_line)?;
        assert_eq!(decoded_err, err_resp);

        Ok(())
    }

    #[test]
    fn click_uses_ref_json_field() -> Result<(), serde_json::Error> {
        let raw = r#"{"id":"1","command":{"op":"click","ref":"@e7"}}"#;
        let req = DaemonRequest::from_json_line(raw)?;
        assert_eq!(
            req.command,
            DaemonCommand::Click {
                r#ref: "@e7".to_string()
            }
        );
        Ok(())
    }

    #[test]
    fn default_socket_path_is_non_empty() {
        assert!(!DEFAULT_SOCKET_PATH.is_empty());
        assert!(DEFAULT_SOCKET_PATH.ends_with(".sock"));
        let resolved = default_socket_path();
        assert!(resolved.ends_with("daemon.sock") || resolved.ends_with("vector-daemon.sock"));
    }

    #[test]
    fn resolve_default_socket_path_prefers_xdg_runtime_dir() {
        let path = resolve_default_socket_path(
            Some(Path::new("/run/user/1000")),
            Some("alice"),
            Path::new("/tmp"),
        );
        assert_eq!(path, PathBuf::from("/run/user/1000/vector/daemon.sock"));
    }

    #[test]
    fn resolve_default_socket_path_uses_user_scoped_temp_dir() {
        let path = resolve_default_socket_path(None, Some("1000"), Path::new("/tmp"));
        assert_eq!(path, PathBuf::from("/tmp/vector-1000/daemon.sock"));

        let empty_xdg = resolve_default_socket_path(
            Some(Path::new("")),
            Some("  alice  "),
            Path::new("/var/tmp"),
        );
        assert_eq!(
            empty_xdg,
            PathBuf::from("/var/tmp/vector-alice/daemon.sock")
        );
    }

    #[test]
    fn resolve_default_socket_path_falls_back_to_temp_dir() {
        let path = resolve_default_socket_path(None, None, Path::new("/tmp"));
        assert_eq!(path, PathBuf::from("/tmp/vector-daemon.sock"));

        let blank_inputs =
            resolve_default_socket_path(Some(Path::new("")), Some("   "), Path::new("/var/tmp"));
        assert_eq!(blank_inputs, PathBuf::from("/var/tmp/vector-daemon.sock"));
    }

    #[test]
    fn resolve_tcp_addr_parses_endpoints_and_falls_back_for_paths() {
        assert_eq!(
            resolve_tcp_addr(DEFAULT_SOCKET_PATH).to_string(),
            DEFAULT_TCP_ADDR
        );
        assert_eq!(
            resolve_tcp_addr(r"C:\Users\dev\vector.sock").to_string(),
            DEFAULT_TCP_ADDR
        );
        assert_eq!(resolve_tcp_addr("").to_string(), DEFAULT_TCP_ADDR);
        assert_eq!(
            resolve_tcp_addr("127.0.0.1:9999").to_string(),
            "127.0.0.1:9999"
        );
        assert_eq!(resolve_tcp_addr("  [::1]:5555  ").to_string(), "[::1]:5555");
    }

    #[test]
    fn request_new_generates_unique_ids() {
        let a = DaemonRequest::new(DaemonCommand::Ping);
        let b = DaemonRequest::new(DaemonCommand::Ping);
        assert_ne!(a.id, b.id);
        assert!(!a.id.is_empty());
    }
}
