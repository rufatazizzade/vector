//! Unix-socket server loop and request dispatch for the Vector daemon.

use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Mutex, Notify};
use tracing::{debug, info, warn};

use crate::protocol::{DaemonCommand, DaemonRequest, DaemonResponse};

/// Errors produced by the daemon server or client.
#[derive(Debug, Error)]
pub enum DaemonError {
    /// An underlying I/O or Unix socket error.
    #[error("daemon I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// A JSON serialization or deserialization error.
    #[error("daemon protocol error: {0}")]
    Protocol(#[from] serde_json::Error),
    /// The peer closed the connection before sending a response line.
    #[error("unexpected EOF waiting for daemon response")]
    UnexpectedEof,
}

/// In-memory session state held by the daemon process.
#[derive(Debug, Clone, Default)]
pub struct DaemonState {
    /// Currently opened URL, if any.
    pub current_url: Option<String>,
    /// Active trace output path, if recording.
    pub active_trace: Option<String>,
    /// Most recently recorded snapshot text, if any.
    pub last_snapshot: Option<String>,
    /// History of executed action descriptions.
    pub actions: Vec<String>,
    /// Total number of requests handled so far.
    pub request_count: u64,
    /// Whether a graceful shutdown has been requested.
    pub shutdown_requested: bool,
}

impl DaemonState {
    /// Create a fresh daemon state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Return whether graceful shutdown has been requested.
    pub fn is_shutdown_requested(&self) -> bool {
        self.shutdown_requested
    }
}

/// Process a single [`DaemonRequest`] against the mutable [`DaemonState`].
pub fn handle_request(state: &mut DaemonState, request: DaemonRequest) -> DaemonResponse {
    state.request_count = state.request_count.saturating_add(1);
    let id = request.id;

    match request.command {
        DaemonCommand::Ping => DaemonResponse::ok(id, json!({ "pong": true })),
        DaemonCommand::Open { url } => {
            let trimmed = url.trim();
            if trimmed.is_empty() {
                return DaemonResponse::err(id, "url must not be empty");
            }
            let normalized = trimmed.to_string();
            state.current_url = Some(normalized.clone());
            state.actions.push(format!("open {normalized}"));
            DaemonResponse::ok(
                id,
                json!({
                    "url": normalized,
                    "status": "opened",
                }),
            )
        }
        DaemonCommand::Snapshot => {
            let snapshot = state.last_snapshot.clone().unwrap_or_else(|| {
                state
                    .current_url
                    .as_deref()
                    .map_or_else(|| "page: (none)".to_string(), |u| format!("page: {u}"))
            });
            DaemonResponse::ok(
                id,
                json!({
                    "url": state.current_url,
                    "snapshot": snapshot,
                }),
            )
        }
        DaemonCommand::Click { r#ref } => {
            let trimmed = r#ref.trim();
            if trimmed.is_empty() {
                return DaemonResponse::err(id, "ref must not be empty");
            }
            state.actions.push(format!("click {trimmed}"));
            DaemonResponse::ok(
                id,
                json!({
                    "clicked": trimmed,
                    "url": state.current_url,
                }),
            )
        }
        DaemonCommand::Fill { r#ref, value } => {
            let trimmed = r#ref.trim();
            if trimmed.is_empty() {
                return DaemonResponse::err(id, "ref must not be empty");
            }
            state.actions.push(format!("fill {trimmed}"));
            DaemonResponse::ok(
                id,
                json!({
                    "filled": trimmed,
                    "value": value,
                    "url": state.current_url,
                }),
            )
        }
        DaemonCommand::Trace { path } => {
            let trimmed = path.trim();
            if trimmed.is_empty() {
                return DaemonResponse::err(id, "trace path must not be empty");
            }
            let normalized = trimmed.to_string();
            state.active_trace = Some(normalized.clone());
            state.actions.push(format!("trace {normalized}"));
            DaemonResponse::ok(
                id,
                json!({
                    "trace": normalized,
                    "recording": true,
                }),
            )
        }
        DaemonCommand::Compile { trace, out } => {
            if trace.trim().is_empty() {
                return DaemonResponse::err(id, "trace path must not be empty");
            }
            if out.trim().is_empty() {
                return DaemonResponse::err(id, "output path must not be empty");
            }
            state.actions.push(format!("compile {trace} -> {out}"));
            DaemonResponse::ok(
                id,
                json!({
                    "trace": trace,
                    "out": out,
                    "status": "compiled",
                }),
            )
        }
        DaemonCommand::Replay { trace } => {
            let trimmed = trace.trim();
            if trimmed.is_empty() {
                return DaemonResponse::err(id, "trace path must not be empty");
            }
            state.actions.push(format!("replay {trimmed}"));
            DaemonResponse::ok(
                id,
                json!({
                    "trace": trimmed,
                    "status": "replayed",
                }),
            )
        }
        DaemonCommand::Status => DaemonResponse::ok(
            id,
            json!({
                "running": true,
                "url": state.current_url,
                "active_trace": state.active_trace,
                "request_count": state.request_count,
                "action_count": state.actions.len(),
                "shutdown_requested": state.shutdown_requested,
            }),
        ),
        DaemonCommand::Shutdown => {
            state.shutdown_requested = true;
            DaemonResponse::ok(id, json!({ "shutting_down": true }))
        }
    }
}

/// Start the Unix-socket listener server loop with a default [`DaemonState`].
pub async fn run_server_with_default_state(
    socket_path: impl AsRef<Path>,
) -> Result<(), DaemonError> {
    let state = Arc::new(Mutex::new(DaemonState::new()));
    run_server(socket_path, state).await
}

/// Run the Unix-socket listener server loop until a `Shutdown` command is received.
pub async fn run_server(
    socket_path: impl AsRef<Path>,
    state: Arc<Mutex<DaemonState>>,
) -> Result<(), DaemonError> {
    let path = socket_path.as_ref();

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            tokio::fs::create_dir_all(parent).await?;
        }
    }

    match tokio::fs::remove_file(path).await {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(DaemonError::Io(err)),
    }

    let listener = UnixListener::bind(path)?;
    let shutdown = Arc::new(Notify::new());
    info!(socket = %path.display(), "vector daemon listening");

    loop {
        tokio::select! {
            accept_result = listener.accept() => {
                match accept_result {
                    Ok((stream, _addr)) => {
                        let conn_state = Arc::clone(&state);
                        let conn_shutdown = Arc::clone(&shutdown);
                        tokio::spawn(async move {
                            if let Err(err) = handle_connection(stream, conn_state, conn_shutdown).await {
                                debug!(error = %err, "daemon client connection ended with error");
                            }
                        });
                    }
                    Err(err) => {
                        warn!(error = %err, "failed to accept daemon socket connection");
                    }
                }
            }
            () = shutdown.notified() => {
                info!(socket = %path.display(), "vector daemon shutting down");
                break;
            }
        }
    }

    match tokio::fs::remove_file(path).await {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => warn!(error = %err, socket = %path.display(), "failed to remove daemon socket"),
    }

    Ok(())
}

async fn handle_connection(
    stream: UnixStream,
    state: Arc<Mutex<DaemonState>>,
    shutdown: Arc<Notify>,
) -> Result<(), DaemonError> {
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let mut line = String::new();

    loop {
        line.clear();
        let bytes = reader.read_line(&mut line).await?;
        if bytes == 0 {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }

        let (response, should_shutdown) = match DaemonRequest::from_json_line(&line) {
            Ok(req) => {
                let mut guard = state.lock().await;
                let resp = handle_request(&mut guard, req);
                let stop = guard.is_shutdown_requested();
                (resp, stop)
            }
            Err(err) => (
                DaemonResponse::err("", format!("invalid request JSON: {err}")),
                false,
            ),
        };

        let encoded = response.to_json_line()?;
        writer.write_all(encoded.as_bytes()).await?;
        writer.write_all(b"\n").await?;
        writer.flush().await?;

        if should_shutdown {
            shutdown.notify_waiters();
            break;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_ping_and_status() {
        let mut state = DaemonState::new();
        let ping = handle_request(&mut state, DaemonRequest::with_id("1", DaemonCommand::Ping));
        assert!(ping.ok);
        assert_eq!(ping.id, "1");
        assert_eq!(ping.result, Some(json!({ "pong": true })));

        let status = handle_request(
            &mut state,
            DaemonRequest::with_id("2", DaemonCommand::Status),
        );
        assert!(status.ok);
        assert_eq!(status.id, "2");
        assert_eq!(state.request_count, 2);
        assert!(!state.is_shutdown_requested());
    }

    #[test]
    fn handle_open_snapshot_click_fill() {
        let mut state = DaemonState::new();

        let open = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "open-1",
                DaemonCommand::Open {
                    url: "https://example.com".to_string(),
                },
            ),
        );
        assert!(open.ok);
        assert_eq!(state.current_url.as_deref(), Some("https://example.com"));

        let snap = handle_request(
            &mut state,
            DaemonRequest::with_id("snap-1", DaemonCommand::Snapshot),
        );
        assert!(snap.ok);
        assert_eq!(
            snap.result,
            Some(json!({
                "url": "https://example.com",
                "snapshot": "page: https://example.com"
            }))
        );

        let click = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "click-1",
                DaemonCommand::Click {
                    r#ref: "@e1".to_string(),
                },
            ),
        );
        assert!(click.ok);

        let fill = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "fill-1",
                DaemonCommand::Fill {
                    r#ref: "@e2".to_string(),
                    value: "vector".to_string(),
                },
            ),
        );
        assert!(fill.ok);
        assert_eq!(state.actions.len(), 3);
    }

    #[test]
    fn handle_validation_errors() {
        let mut state = DaemonState::new();

        let bad_open = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "1",
                DaemonCommand::Open {
                    url: "   ".to_string(),
                },
            ),
        );
        assert!(!bad_open.ok);
        assert!(bad_open.error.is_some());

        let bad_click = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "2",
                DaemonCommand::Click {
                    r#ref: String::new(),
                },
            ),
        );
        assert!(!bad_click.ok);

        let bad_fill = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "3",
                DaemonCommand::Fill {
                    r#ref: String::new(),
                    value: "v".to_string(),
                },
            ),
        );
        assert!(!bad_fill.ok);

        let bad_trace = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "4",
                DaemonCommand::Trace {
                    path: String::new(),
                },
            ),
        );
        assert!(!bad_trace.ok);

        let bad_compile = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "5",
                DaemonCommand::Compile {
                    trace: "t.json".to_string(),
                    out: String::new(),
                },
            ),
        );
        assert!(!bad_compile.ok);

        let bad_replay = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "6",
                DaemonCommand::Replay {
                    trace: String::new(),
                },
            ),
        );
        assert!(!bad_replay.ok);
    }

    #[test]
    fn handle_trace_compile_replay_and_shutdown() {
        let mut state = DaemonState::new();

        let trace = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "t",
                DaemonCommand::Trace {
                    path: "/tmp/a.json".to_string(),
                },
            ),
        );
        assert!(trace.ok);
        assert_eq!(state.active_trace.as_deref(), Some("/tmp/a.json"));

        let compile = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "c",
                DaemonCommand::Compile {
                    trace: "/tmp/a.json".to_string(),
                    out: "/tmp/a.spec.json".to_string(),
                },
            ),
        );
        assert!(compile.ok);

        let replay = handle_request(
            &mut state,
            DaemonRequest::with_id(
                "r",
                DaemonCommand::Replay {
                    trace: "/tmp/a.json".to_string(),
                },
            ),
        );
        assert!(replay.ok);

        let shutdown = handle_request(
            &mut state,
            DaemonRequest::with_id("s", DaemonCommand::Shutdown),
        );
        assert!(shutdown.ok);
        assert!(state.is_shutdown_requested());
    }
}
