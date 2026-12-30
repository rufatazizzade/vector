//! Daemon server loop and request dispatch for the Vector daemon.

use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[cfg(not(unix))]
use tokio::net::{TcpListener, TcpStream};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Mutex, Notify};
use tracing::{debug, info, warn};
use vector_browser::LaunchConfig;
use vector_compile::{compile_trace, CompileOptions};
use vector_dom::synthesize_locators;
use vector_trace::{
    read_trace_jsonl, StepOutcome, TraceHeader, TraceOperation, TraceStep, TraceWriter,
};

#[cfg(not(unix))]
use crate::protocol::resolve_tcp_addr;
use crate::protocol::{DaemonCommand, DaemonRequest, DaemonResponse};
use crate::runtime::LiveBrowser;

#[cfg(unix)]
type IpcStream = UnixStream;
#[cfg(not(unix))]
type IpcStream = TcpStream;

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
#[derive(Debug, Default)]
pub struct DaemonState {
    /// Currently opened URL, if any.
    pub current_url: Option<String>,
    /// Active trace output path, if recording.
    pub active_trace: Option<String>,
    /// Append-only trace writer when recording a live session.
    pub trace_writer: Option<TraceWriter>,
    /// Next 0-based sequence index for recorded trace steps.
    pub trace_seq: u64,
    /// Most recently recorded snapshot text, if any.
    pub last_snapshot: Option<String>,
    /// History of executed action descriptions.
    pub actions: Vec<String>,
    /// Total number of requests handled so far.
    pub request_count: u64,
    /// Whether a graceful shutdown has been requested.
    pub shutdown_requested: bool,
    /// Optional live Chromium session attached to this daemon.
    pub browser: Option<LiveBrowser>,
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
        DaemonCommand::Hover { r#ref } => {
            let trimmed = r#ref.trim();
            if trimmed.is_empty() {
                return DaemonResponse::err(id, "ref must not be empty");
            }
            state.actions.push(format!("hover {trimmed}"));
            DaemonResponse::ok(
                id,
                json!({
                    "hovered": trimmed,
                    "url": state.current_url,
                }),
            )
        }
        DaemonCommand::Select { r#ref, value } => {
            let trimmed = r#ref.trim();
            if trimmed.is_empty() {
                return DaemonResponse::err(id, "ref must not be empty");
            }
            state.actions.push(format!("select {trimmed}={value}"));
            DaemonResponse::ok(
                id,
                json!({
                    "selected": value,
                    "ref": trimmed,
                    "url": state.current_url,
                }),
            )
        }
        DaemonCommand::PressKey { key } => {
            let trimmed = key.trim();
            if trimmed.is_empty() {
                return DaemonResponse::err(id, "key must not be empty");
            }
            state.actions.push(format!("press_key {trimmed}"));
            DaemonResponse::ok(
                id,
                json!({
                    "key": trimmed,
                    "url": state.current_url,
                }),
            )
        }
        DaemonCommand::Back => {
            state.actions.push("back".to_string());
            DaemonResponse::ok(id, json!({ "url": state.current_url, "status": "back" }))
        }
        DaemonCommand::Screenshot => {
            DaemonResponse::err(id, "live browser unavailable for screenshot")
        }
        DaemonCommand::Telemetry => DaemonResponse::ok(
            id,
            json!({
                "console": [],
                "exceptions": [],
                "network": [],
                "next_seq": 0,
                "summary": {
                    "network_count": 0,
                    "failed_request_count": 0,
                    "http_error_count": 0,
                    "console_error_count": 0,
                    "exception_count": 0,
                }
            }),
        ),
        DaemonCommand::Reload => {
            state.actions.push("reload".to_string());
            DaemonResponse::ok(
                id,
                json!({ "url": state.current_url, "status": "reloaded" }),
            )
        }
        DaemonCommand::Wait {
            text,
            selector,
            timeout_ms,
        } => {
            state.actions.push("wait".to_string());
            DaemonResponse::ok(
                id,
                json!({
                    "ready": true,
                    "text": text,
                    "selector": selector,
                    "timeout_ms": timeout_ms,
                }),
            )
        }
        DaemonCommand::SetViewport {
            width,
            height,
            mobile,
        } => {
            if width == 0 || height == 0 {
                return DaemonResponse::err(id, "viewport width and height must be positive");
            }
            state.actions.push(format!("viewport {width}x{height}"));
            DaemonResponse::ok(
                id,
                json!({
                    "viewport": { "width": width, "height": height, "mobile": mobile },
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

/// Process a single [`DaemonRequest`] asynchronously, using the attached [`LiveBrowser`],
/// [`TraceWriter`], and Playwright `.spec.ts` compiler when available.
pub async fn handle_request_async(
    state: &mut DaemonState,
    request: DaemonRequest,
) -> DaemonResponse {
    let has_live = state.browser.is_some();
    match &request.command {
        DaemonCommand::Open { url } if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let target_url = url.trim().to_string();
            if target_url.is_empty() {
                return DaemonResponse::err(id, "url must not be empty");
            }
            let started = std::time::Instant::now();
            let before = state.current_url.clone().unwrap_or_default();
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.navigate_with_info(&target_url).await {
                Ok(info) => {
                    let final_url = info.url;
                    state.current_url = Some(final_url.clone());
                    state.actions.push(format!("open {final_url}"));
                    record_trace_step(
                        state,
                        TraceOperation::Navigate {
                            url: final_url.clone(),
                        },
                        None,
                        Vec::new(),
                        &before,
                        &final_url,
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    );
                    DaemonResponse::ok(
                        id,
                        json!({
                            "url": final_url,
                            "status": "opened",
                            "http_status": info.http_status,
                            "redirects": info.redirects,
                        }),
                    )
                }
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Snapshot if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.snapshot_text().await {
                Ok(text) => {
                    let url = browser.last_snapshot().map(|s| s.url.clone());
                    let viewport = browser
                        .viewport()
                        .await
                        .ok()
                        .map(|(w, h)| json!({ "width": w, "height": h }));
                    state.current_url.clone_from(&url);
                    state.last_snapshot = Some(text.clone());
                    DaemonResponse::ok(
                        id,
                        json!({
                            "url": url,
                            "snapshot": text,
                            "viewport": viewport,
                        }),
                    )
                }
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Click { r#ref } if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let ref_str = r#ref.trim().to_string();
            if ref_str.is_empty() {
                return DaemonResponse::err(id, "ref must not be empty");
            }
            let started = std::time::Instant::now();
            let before = state.current_url.clone().unwrap_or_default();
            let locators = state
                .browser
                .as_ref()
                .and_then(LiveBrowser::last_snapshot)
                .and_then(|s| s.get_node(&vector_dom::ElementRef::new(&ref_str)))
                .map_or_default(synthesize_locators);
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.click(&ref_str).await {
                Ok(()) => {
                    let after = browser
                        .current_url()
                        .await
                        .unwrap_or_else(|_| before.clone());
                    state.current_url = Some(after.clone());
                    state.actions.push(format!("click {ref_str}"));
                    record_trace_step(
                        state,
                        TraceOperation::Click { button: None },
                        Some(ref_str.clone()),
                        locators,
                        &before,
                        &after,
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    );
                    DaemonResponse::ok(id, json!({ "clicked": ref_str, "url": after }))
                }
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Fill { r#ref, value } if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let ref_str = r#ref.trim().to_string();
            let val = value.clone();
            if ref_str.is_empty() {
                return DaemonResponse::err(id, "ref must not be empty");
            }
            let started = std::time::Instant::now();
            let before = state.current_url.clone().unwrap_or_default();
            let locators = state
                .browser
                .as_ref()
                .and_then(LiveBrowser::last_snapshot)
                .and_then(|s| s.get_node(&vector_dom::ElementRef::new(&ref_str)))
                .map_or_default(synthesize_locators);
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.fill(&ref_str, &val).await {
                Ok(()) => {
                    state.actions.push(format!("fill {ref_str}"));
                    record_trace_step(
                        state,
                        TraceOperation::Fill { value: val.clone() },
                        Some(ref_str.clone()),
                        locators,
                        &before,
                        &before,
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    );
                    DaemonResponse::ok(
                        id,
                        json!({ "filled": ref_str, "value": val, "url": state.current_url }),
                    )
                }
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Trace { path } => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let trimmed = path.trim();
            if trimmed.is_empty() {
                return DaemonResponse::err(id, "trace path must not be empty");
            }
            let header = TraceHeader::new("vector-session");
            match TraceWriter::create(trimmed, &header) {
                Ok(writer) => {
                    state.trace_writer = Some(writer);
                    state.trace_seq = 0;
                    state.active_trace = Some(trimmed.to_string());
                    state.actions.push(format!("trace {trimmed}"));
                    DaemonResponse::ok(id, json!({ "trace": trimmed, "recording": true }))
                }
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Compile { trace, out } => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            if trace.trim().is_empty() || out.trim().is_empty() {
                return DaemonResponse::err(id, "trace and output paths must not be empty");
            }
            if let Some(writer) = state.trace_writer.as_mut() {
                let _ = writer.flush();
            }
            let mut doc = match read_trace_jsonl(trace) {
                Ok(d) => d,
                Err(err) => return DaemonResponse::err(id, err.to_string()),
            };
            let redacted_secrets = vector_trace::redact_trace_secrets(&mut doc);
            let spec = match compile_trace(&doc, &CompileOptions::default()) {
                Ok(s) => s,
                Err(err) => return DaemonResponse::err(id, err.to_string()),
            };
            if let Err(err) = tokio::fs::write(out, &spec).await {
                return DaemonResponse::err(id, format!("failed to write spec: {err}"));
            }
            DaemonResponse::ok(
                id,
                json!({
                    "trace": trace,
                    "out": out,
                    "steps": doc.steps.len(),
                    "redacted_secrets": redacted_secrets,
                    "status": "compiled"
                }),
            )
        }
        DaemonCommand::Replay { trace } => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            if trace.trim().is_empty() {
                return DaemonResponse::err(id, "trace path must not be empty");
            }
            match read_trace_jsonl(trace) {
                Ok(doc) => DaemonResponse::ok(
                    id,
                    json!({ "trace": trace, "steps": doc.steps.len(), "status": "validated" }),
                ),
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Hover { r#ref } if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let ref_str = r#ref.trim().to_string();
            if ref_str.is_empty() {
                return DaemonResponse::err(id, "ref must not be empty");
            }
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.hover(&ref_str).await {
                Ok(()) => {
                    DaemonResponse::ok(id, json!({ "hovered": ref_str, "url": state.current_url }))
                }
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Screenshot if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let Some(browser) = state.browser.as_ref() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.capture_screenshot_base64().await {
                Ok(data) => {
                    DaemonResponse::ok(id, json!({ "mime_type": "image/png", "data": data }))
                }
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Telemetry if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            let snap = browser.drain_telemetry().await;
            let failed_request_count = snap.network.iter().filter(|n| n.failed).count();
            let http_error_count = snap
                .network
                .iter()
                .filter(|n| n.status.is_some_and(|s| s >= 400))
                .count();
            let console_error_count = snap
                .console
                .iter()
                .filter(|c| matches!(c.level, vector_browser::ConsoleLevel::Error))
                .count();
            let exception_count = snap.exceptions.len();
            DaemonResponse::ok(
                id,
                json!({
                    "console": snap.console,
                    "exceptions": snap.exceptions,
                    "network": snap.network,
                    "next_seq": snap.next_seq,
                    "summary": {
                        "network_count": snap.network.len(),
                        "failed_request_count": failed_request_count,
                        "http_error_count": http_error_count,
                        "console_error_count": console_error_count,
                        "exception_count": exception_count,
                    }
                }),
            )
        }
        DaemonCommand::Reload if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.reload().await {
                Ok(url) => {
                    state.current_url = Some(url.clone());
                    state.actions.push("reload".to_string());
                    DaemonResponse::ok(id, json!({ "url": url, "status": "reloaded" }))
                }
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Select { r#ref, value } if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let ref_str = r#ref.trim().to_string();
            let val = value.clone();
            if ref_str.is_empty() {
                return DaemonResponse::err(id, "ref must not be empty");
            }
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.select(&ref_str, &val).await {
                Ok(()) => DaemonResponse::ok(
                    id,
                    json!({ "selected": val, "ref": ref_str, "url": state.current_url }),
                ),
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Wait {
            text,
            selector,
            timeout_ms,
        } if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let txt = text.clone();
            let sel = selector.clone();
            let timeout = *timeout_ms;
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser
                .wait_for(txt.as_deref(), sel.as_deref(), timeout)
                .await
            {
                Ok(()) => DaemonResponse::ok(
                    id,
                    json!({
                        "ready": true,
                        "text": txt,
                        "selector": sel,
                        "timeout_ms": timeout,
                    }),
                ),
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::PressKey { key } if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let key_str = key.trim().to_string();
            if key_str.is_empty() {
                return DaemonResponse::err(id, "key must not be empty");
            }
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.press_key(&key_str).await {
                Ok(()) => {
                    DaemonResponse::ok(id, json!({ "key": key_str, "url": state.current_url }))
                }
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Back if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.go_back().await {
                Ok(url) => {
                    state.current_url = Some(url.clone());
                    state.actions.push("back".to_string());
                    DaemonResponse::ok(id, json!({ "url": url, "status": "back" }))
                }
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::SetViewport {
            width,
            height,
            mobile,
        } if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let (w, h, m) = (*width, *height, *mobile);
            let Some(browser) = state.browser.as_mut() else {
                return DaemonResponse::err(id, "live browser unavailable");
            };
            match browser.set_viewport(w, h, m).await {
                Ok(()) => DaemonResponse::ok(
                    id,
                    json!({
                        "viewport": { "width": w, "height": h, "mobile": m },
                    }),
                ),
                Err(err) => DaemonResponse::err(id, err.to_string()),
            }
        }
        DaemonCommand::Status if has_live => {
            state.request_count = state.request_count.saturating_add(1);
            let id = request.id;
            let viewport = match state.browser.as_ref() {
                Some(b) => b
                    .viewport()
                    .await
                    .ok()
                    .map(|(w, h)| json!({ "width": w, "height": h })),
                None => None,
            };
            DaemonResponse::ok(
                id,
                json!({
                    "running": true,
                    "url": state.current_url,
                    "active_trace": state.active_trace,
                    "request_count": state.request_count,
                    "action_count": state.actions.len(),
                    "shutdown_requested": state.shutdown_requested,
                    "viewport": viewport,
                }),
            )
        }
        DaemonCommand::Shutdown => {
            state.request_count = state.request_count.saturating_add(1);
            state.shutdown_requested = true;
            if let Some(mut writer) = state.trace_writer.take() {
                let _ = writer.flush();
            }
            if let Some(browser) = state.browser.take() {
                let _ = browser.close().await;
            }
            DaemonResponse::ok(request.id, json!({ "shutting_down": true }))
        }
        _ => handle_request(state, request),
    }
}

fn record_trace_step(
    state: &mut DaemonState,
    operation: TraceOperation,
    target_ref: Option<String>,
    locators: Vec<vector_dom::PlaywrightLocator>,
    url_before: &str,
    url_after: &str,
    duration_ms: u64,
) {
    let Some(writer) = state.trace_writer.as_mut() else {
        return;
    };
    let mut step = TraceStep::new(
        state.trace_seq,
        operation,
        url_before,
        url_after,
        StepOutcome::Passed,
    )
    .with_locators(locators)
    .with_duration_ms(duration_ms);
    if let Some(r) = target_ref {
        step = step.with_target_ref(r);
    }
    if writer.append_step(&step).is_ok() {
        state.trace_seq = state.trace_seq.saturating_add(1);
    }
}

/// Start the Unix-socket listener server loop with a live Chromium [`LiveBrowser`] attached.
pub async fn run_live_server(
    socket_path: impl AsRef<Path>,
    launch_config: LaunchConfig,
) -> Result<(), DaemonError> {
    let browser = LiveBrowser::launch(launch_config)
        .await
        .map_err(|e| DaemonError::Io(std::io::Error::other(e.to_string())))?;
    let mut state = DaemonState::new();
    state.browser = Some(browser);
    run_server(socket_path, Arc::new(Mutex::new(state))).await
}

/// Start the Unix-socket listener server loop with a default [`DaemonState`].
pub async fn run_server_with_default_state(
    socket_path: impl AsRef<Path>,
) -> Result<(), DaemonError> {
    let state = Arc::new(Mutex::new(DaemonState::new()));
    run_server(socket_path, state).await
}

/// Run the daemon listener server loop until a `Shutdown` command is received.
///
/// Uses a Unix domain socket on Unix platforms and falls back to loopback TCP on non-Unix
/// platforms (e.g. Windows).
pub async fn run_server(
    socket_path: impl AsRef<Path>,
    state: Arc<Mutex<DaemonState>>,
) -> Result<(), DaemonError> {
    #[cfg(unix)]
    {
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
            Err(err) => {
                warn!(error = %err, socket = %path.display(), "failed to remove daemon socket");
            }
        }

        Ok(())
    }

    #[cfg(not(unix))]
    {
        let addr = resolve_tcp_addr(&socket_path.as_ref().to_string_lossy());
        let listener = TcpListener::bind(addr).await?;
        let shutdown = Arc::new(Notify::new());
        info!(addr = %addr, "vector daemon listening on TCP loopback");

        loop {
            tokio::select! {
                accept_result = listener.accept() => {
                    match accept_result {
                        Ok((stream, _peer)) => {
                            let conn_state = Arc::clone(&state);
                            let conn_shutdown = Arc::clone(&shutdown);
                            tokio::spawn(async move {
                                if let Err(err) = handle_connection(stream, conn_state, conn_shutdown).await {
                                    debug!(error = %err, "daemon client connection ended with error");
                                }
                            });
                        }
                        Err(err) => {
                            warn!(error = %err, "failed to accept daemon TCP connection");
                        }
                    }
                }
                () = shutdown.notified() => {
                    info!(addr = %addr, "vector daemon shutting down");
                    break;
                }
            }
        }

        Ok(())
    }
}

async fn handle_connection(
    stream: IpcStream,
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
                let resp = handle_request_async(&mut guard, req).await;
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
