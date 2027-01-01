//! Embedded paper-light Web UI and HTTP API for inspecting a running Vector daemon.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::State;
use axum::response::Html;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use crate::protocol::{default_socket_path, DaemonCommand, DaemonRequest, DaemonResponse};
use crate::server::{handle_request, handle_request_async, DaemonError, DaemonState};

type SharedState = Arc<Mutex<DaemonState>>;

/// Resolve the per-user default directory for Web UI trace and compiled spec files.
pub fn default_ui_session_dir() -> PathBuf {
    default_socket_path()
        .parent()
        .map_or_else(std::env::temp_dir, Path::to_path_buf)
}

/// Default per-user trace file path used by the Web UI when the request omits `path`.
pub fn default_ui_trace_path() -> PathBuf {
    default_ui_session_dir().join("vector-ui-session.jsonl")
}

/// Default per-user compiled spec file path used by the Web UI when the request omits `out`.
pub fn default_ui_spec_path() -> PathBuf {
    default_ui_session_dir().join("vector-ui-session.spec.ts")
}

fn resolve_non_empty_or_default(value: Option<String>, fallback: PathBuf) -> String {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_string_lossy().into_owned())
}

fn ensure_parent_dir(path: &str) {
    if let Some(parent) = Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
}

#[derive(Debug, Deserialize)]
struct OpenPayload {
    url: String,
}

#[derive(Debug, Deserialize)]
struct ClickPayload {
    r#ref: String,
}

#[derive(Debug, Deserialize)]
struct FillPayload {
    r#ref: String,
    value: String,
}

#[derive(Debug, Deserialize)]
struct TracePayload {
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CompilePayload {
    #[serde(default)]
    trace: Option<String>,
    #[serde(default)]
    out: Option<String>,
}

/// Build the Axum [`Router`] serving the embedded Vector Web UI and JSON API endpoints.
pub fn ui_router(state: Arc<Mutex<DaemonState>>) -> Router {
    Router::new()
        .route("/", get(index_html))
        .route("/api/status", get(api_status))
        .route("/api/snapshot", get(api_snapshot))
        .route("/api/open", post(api_open))
        .route("/api/click", post(api_click))
        .route("/api/fill", post(api_fill))
        .route("/api/trace", post(api_trace))
        .route("/api/compile", post(api_compile))
        .with_state(state)
}

/// Bind a TCP listener on `addr` and serve the embedded Vector Web UI until interrupted.
pub async fn serve_ui(addr: &str, state: Arc<Mutex<DaemonState>>) -> Result<(), DaemonError> {
    let listener = TcpListener::bind(addr).await?;
    axum::serve(listener, ui_router(state))
        .await
        .map_err(DaemonError::Io)
}

async fn index_html() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn api_status(State(state): State<SharedState>) -> Json<DaemonResponse> {
    let mut guard = state.lock().await;
    let response = handle_request(&mut guard, DaemonRequest::new(DaemonCommand::Status));
    Json(response)
}

async fn api_snapshot(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let mut guard = state.lock().await;
    if let Some(browser) = guard.browser.as_mut() {
        match browser.snapshot_text().await {
            Ok(text) => {
                let url = browser.last_snapshot().map(|s| s.url.clone());
                guard.current_url.clone_from(&url);
                guard.last_snapshot = Some(text.clone());
                return Json(json!({
                    "url": url,
                    "snapshot": text,
                }));
            }
            Err(err) => {
                return Json(json!({
                    "url": guard.current_url,
                    "snapshot": guard.last_snapshot,
                    "error": err.to_string(),
                }));
            }
        }
    }

    Json(json!({
        "url": guard.current_url,
        "snapshot": guard.last_snapshot,
    }))
}

async fn api_open(
    State(state): State<SharedState>,
    Json(payload): Json<OpenPayload>,
) -> Json<DaemonResponse> {
    let mut guard = state.lock().await;
    let response = handle_request_async(
        &mut guard,
        DaemonRequest::new(DaemonCommand::Open { url: payload.url }),
    )
    .await;
    Json(response)
}

async fn api_click(
    State(state): State<SharedState>,
    Json(payload): Json<ClickPayload>,
) -> Json<DaemonResponse> {
    let mut guard = state.lock().await;
    let response = handle_request_async(
        &mut guard,
        DaemonRequest::new(DaemonCommand::Click {
            r#ref: payload.r#ref,
        }),
    )
    .await;
    Json(response)
}

async fn api_fill(
    State(state): State<SharedState>,
    Json(payload): Json<FillPayload>,
) -> Json<DaemonResponse> {
    let mut guard = state.lock().await;
    let response = handle_request_async(
        &mut guard,
        DaemonRequest::new(DaemonCommand::Fill {
            r#ref: payload.r#ref,
            value: payload.value,
        }),
    )
    .await;
    Json(response)
}

async fn api_trace(
    State(state): State<SharedState>,
    Json(payload): Json<TracePayload>,
) -> Json<DaemonResponse> {
    let path = resolve_non_empty_or_default(payload.path, default_ui_trace_path());
    ensure_parent_dir(&path);
    let mut guard = state.lock().await;
    let response = handle_request_async(
        &mut guard,
        DaemonRequest::new(DaemonCommand::Trace { path }),
    )
    .await;
    Json(response)
}

async fn api_compile(
    State(state): State<SharedState>,
    Json(payload): Json<CompilePayload>,
) -> Json<DaemonResponse> {
    let trace = resolve_non_empty_or_default(payload.trace, default_ui_trace_path());
    let out = resolve_non_empty_or_default(payload.out, default_ui_spec_path());
    ensure_parent_dir(&out);
    let mut guard = state.lock().await;
    let response = handle_request_async(
        &mut guard,
        DaemonRequest::new(DaemonCommand::Compile { trace, out }),
    )
    .await;
    Json(response)
}

const INDEX_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Vector — Browser Runtime</title>
  <style>
    :root {
      --canvas: #FAFAF9;
      --surface: #FFFFFF;
      --border: #E4E4E7;
      --ink: #18181B;
      --muted: #71717A;
      --accent: #2563EB;
      --accent-soft: #EFF6FF;
      --settled: #15803D;
      --settled-soft: #F0FDF4;
      --font-sans: 'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
      --font-mono: 'JetBrains Mono', ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
      --radius: 8px;
      --radius-sm: 6px;
    }

    * {
      box-sizing: border-box;
      margin: 0;
      padding: 0;
    }

    body {
      background: var(--canvas);
      color: var(--ink);
      font-family: var(--font-sans);
      font-size: 14px;
      line-height: 1.5;
      -webkit-font-smoothing: antialiased;
    }

    .topbar {
      position: sticky;
      top: 0;
      z-index: 10;
      height: 56px;
      background: var(--surface);
      border-bottom: 1px solid var(--border);
      display: flex;
      align-items: center;
      justify-content: space-between;
      padding: 0 24px;
    }

    .brand {
      display: flex;
      align-items: center;
      gap: 10px;
      font-weight: 600;
      font-size: 15px;
      letter-spacing: -0.01em;
    }

    .brand-mark {
      width: 22px;
      height: 22px;
      border-radius: 5px;
      background: var(--ink);
      color: var(--surface);
      display: inline-flex;
      align-items: center;
      justify-content: center;
      font-family: var(--font-mono);
      font-size: 12px;
      font-weight: 600;
    }

    .brand-sub {
      color: var(--muted);
      font-weight: 400;
      font-size: 13px;
    }

    .tabs {
      display: flex;
      align-items: center;
      gap: 4px;
      height: 100%;
    }

    .tab-btn {
      appearance: none;
      border: none;
      background: transparent;
      color: var(--muted);
      font-family: var(--font-sans);
      font-size: 13px;
      font-weight: 500;
      height: 100%;
      padding: 0 14px;
      cursor: pointer;
      border-bottom: 2px solid transparent;
      transition: color 120ms ease, border-color 120ms ease;
    }

    .tab-btn:hover {
      color: var(--ink);
    }

    .tab-btn.active {
      color: var(--accent);
      border-bottom-color: var(--accent);
    }

    .status-pill {
      display: inline-flex;
      align-items: center;
      gap: 6px;
      padding: 4px 10px;
      border-radius: 999px;
      font-size: 12px;
      font-weight: 500;
      background: var(--settled-soft);
      color: var(--settled);
      border: 1px solid #BBF7D0;
    }

    .status-dot {
      width: 6px;
      height: 6px;
      border-radius: 50%;
      background: var(--settled);
    }

    .container {
      max-width: 1120px;
      margin: 0 auto;
      padding: 24px;
    }

    .panel {
      display: none;
    }

    .panel.active {
      display: block;
    }

    .card {
      background: var(--surface);
      border: 1px solid var(--border);
      border-radius: var(--radius);
      overflow: hidden;
    }

    .card + .card {
      margin-top: 16px;
    }

    .card-header {
      padding: 12px 16px;
      border-bottom: 1px solid var(--border);
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
    }

    .card-title {
      font-size: 13px;
      font-weight: 600;
      color: var(--ink);
    }

    .card-meta {
      font-size: 12px;
      color: var(--muted);
      font-family: var(--font-mono);
    }

    .card-body {
      padding: 16px;
    }

    .url-bar {
      display: flex;
      gap: 8px;
      align-items: center;
    }

    .input {
      flex: 1;
      height: 36px;
      padding: 0 12px;
      border: 1px solid var(--border);
      border-radius: var(--radius-sm);
      background: var(--canvas);
      color: var(--ink);
      font-family: var(--font-mono);
      font-size: 13px;
      outline: none;
    }

    .input:focus {
      border-color: var(--accent);
      background: var(--surface);
    }

    .btn {
      height: 36px;
      padding: 0 14px;
      border-radius: var(--radius-sm);
      border: 1px solid var(--border);
      background: var(--surface);
      color: var(--ink);
      font-family: var(--font-sans);
      font-size: 13px;
      font-weight: 500;
      cursor: pointer;
      white-space: nowrap;
    }

    .btn:hover {
      background: var(--canvas);
    }

    .btn-primary {
      background: var(--accent);
      border-color: var(--accent);
      color: var(--surface);
    }

    .btn-primary:hover {
      background: #1D4ED8;
      border-color: #1D4ED8;
    }

    .tree {
      font-family: var(--font-mono);
      font-size: 12.5px;
      line-height: 1.75;
      white-space: pre-wrap;
      word-break: break-word;
      color: var(--ink);
    }

    .tree-line {
      padding: 1px 6px;
      border-radius: 4px;
    }

    .tree-line:hover {
      background: var(--canvas);
    }

    .ref-pill {
      display: inline-block;
      padding: 0 6px;
      margin: 0 2px;
      border-radius: 4px;
      background: var(--accent-soft);
      color: var(--accent);
      border: 1px solid #BFDBFE;
      font-family: var(--font-mono);
      font-size: 11.5px;
      font-weight: 500;
    }

    .empty-state {
      color: var(--muted);
      font-size: 13px;
      padding: 24px 0;
      text-align: center;
    }

    .split-grid {
      display: grid;
      grid-template-columns: 1fr 1fr;
      gap: 16px;
    }

    .step-list {
      list-style: none;
    }

    .step-item {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      padding: 10px 0;
      border-bottom: 1px solid var(--border);
      font-size: 13px;
    }

    .step-item:last-child {
      border-bottom: none;
    }

    .step-left {
      display: flex;
      align-items: center;
      gap: 10px;
      min-width: 0;
    }

    .step-index {
      font-family: var(--font-mono);
      font-size: 11.5px;
      color: var(--muted);
      min-width: 24px;
    }

    .step-detail {
      font-family: var(--font-mono);
      font-size: 12px;
      color: var(--ink);
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    .badge-passed {
      display: inline-block;
      padding: 2px 8px;
      border-radius: 999px;
      font-size: 11.5px;
      font-weight: 500;
      background: var(--settled-soft);
      color: var(--settled);
      border: 1px solid #BBF7D0;
    }

    .code-panel {
      background: var(--canvas);
      border: 1px solid var(--border);
      border-radius: var(--radius-sm);
      padding: 14px;
      font-family: var(--font-mono);
      font-size: 12px;
      line-height: 1.65;
      color: var(--ink);
      white-space: pre;
      overflow-x: auto;
    }

    .kpi-grid {
      display: grid;
      grid-template-columns: repeat(4, 1fr);
      gap: 16px;
      margin-bottom: 16px;
    }

    .kpi-card {
      background: var(--surface);
      border: 1px solid var(--border);
      border-radius: var(--radius);
      padding: 16px;
    }

    .kpi-label {
      font-size: 12px;
      color: var(--muted);
      font-weight: 500;
      margin-bottom: 8px;
    }

    .kpi-value {
      font-size: 20px;
      font-weight: 600;
      color: var(--ink);
      letter-spacing: -0.02em;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    .kpi-value.mono {
      font-family: var(--font-mono);
      font-size: 14px;
    }

    .kv-row {
      display: flex;
      justify-content: space-between;
      padding: 9px 0;
      border-bottom: 1px solid var(--border);
      font-size: 13px;
    }

    .kv-row:last-child {
      border-bottom: none;
    }

    .kv-key {
      color: var(--muted);
    }

    .kv-val {
      font-family: var(--font-mono);
      font-size: 12.5px;
      color: var(--ink);
    }

    .notice {
      margin-top: 10px;
      font-size: 12px;
      color: var(--muted);
      min-height: 18px;
    }

    .notice.error {
      color: #B91C1C;
    }

    @media (max-width: 860px) {
      .kpi-grid {
        grid-template-columns: repeat(2, 1fr);
      }
      .split-grid {
        grid-template-columns: 1fr;
      }
      .topbar {
        padding: 0 12px;
      }
      .brand-sub {
        display: none;
      }
    }
  </style>
</head>
<body>
  <header class="topbar">
    <div class="brand">
      <span class="brand-mark">V</span>
      <span>Vector</span>
      <span class="brand-sub">Runtime Console</span>
    </div>
    <nav class="tabs" aria-label="Primary">
      <button type="button" class="tab-btn active" data-tab="session">Session</button>
      <button type="button" class="tab-btn" data-tab="trace">Trace &amp; Compiler</button>
      <button type="button" class="tab-btn" data-tab="metrics">Sessions &amp; Metrics</button>
    </nav>
    <div class="status-pill" id="daemon-pill">
      <span class="status-dot"></span>
      <span id="daemon-pill-text">Settled</span>
    </div>
  </header>

  <main class="container">
    <section id="tab-session" class="panel active">
      <div class="card">
        <div class="card-header">
          <span class="card-title">Browser Navigation</span>
          <span class="card-meta" id="current-url-meta">No active URL</span>
        </div>
        <div class="card-body">
          <form class="url-bar" id="open-form">
            <input
              type="text"
              class="input"
              id="url-input"
              placeholder="https://example.com"
              autocomplete="off"
            >
            <button type="submit" class="btn btn-primary" id="go-btn">Go</button>
            <button type="button" class="btn" id="refresh-snapshot-btn">Refresh Snapshot</button>
          </form>
          <div class="url-bar" style="margin-top: 10px;">
            <input type="text" class="input" id="ref-input" placeholder="@e1" style="max-width: 110px; font-family: var(--font-mono);" autocomplete="off">
            <input type="text" class="input" id="fill-value-input" placeholder="Value for Fill (optional)" autocomplete="off">
            <button type="button" class="btn" id="click-ref-btn">Click</button>
            <button type="button" class="btn" id="fill-ref-btn">Fill</button>
            <button type="button" class="btn" id="start-trace-btn">Start Trace</button>
            <button type="button" class="btn btn-primary" id="compile-spec-btn">Compile .spec.ts</button>
          </div>
          <div class="notice" id="session-notice"></div>
        </div>
      </div>

      <div class="card">
        <div class="card-header">
          <span class="card-title">Semantic Tree</span>
          <span class="card-meta" id="snapshot-meta">0 nodes</span>
        </div>
        <div class="card-body">
          <div id="snapshot-tree" class="empty-state">No snapshot captured yet. Navigate to a URL or click Refresh Snapshot.</div>
        </div>
      </div>
    </section>

    <section id="tab-trace" class="panel">
      <div class="split-grid">
        <div class="card">
          <div class="card-header">
            <span class="card-title">Trace Steps</span>
            <span class="card-meta" id="trace-path-meta">Idle</span>
          </div>
          <div class="card-body">
            <ul class="step-list" id="trace-step-list">
              <li class="empty-state">No trace steps recorded in this session view yet.</li>
            </ul>
          </div>
        </div>

        <div class="card">
          <div class="card-header">
            <span class="card-title">Compiled Playwright (.spec.ts)</span>
            <button type="button" class="btn" id="copy-spec-btn">Copy</button>
          </div>
          <div class="card-body">
            <pre class="code-panel" id="spec-viewer"></pre>
          </div>
        </div>
      </div>
    </section>

    <section id="tab-metrics" class="panel">
      <div class="kpi-grid">
        <div class="kpi-card">
          <div class="kpi-label">Active Context</div>
          <div class="kpi-value mono" id="kpi-url">None</div>
        </div>
        <div class="kpi-card">
          <div class="kpi-label">Request Count</div>
          <div class="kpi-value" id="kpi-requests">0</div>
        </div>
        <div class="kpi-card">
          <div class="kpi-label">Actions Executed</div>
          <div class="kpi-value" id="kpi-actions">0</div>
        </div>
        <div class="kpi-card">
          <div class="kpi-label">Active Trace</div>
          <div class="kpi-value mono" id="kpi-trace">Idle</div>
        </div>
      </div>

      <div class="card">
        <div class="card-header">
          <span class="card-title">Daemon Status</span>
          <button type="button" class="btn" id="refresh-status-btn">Refresh Metrics</button>
        </div>
        <div class="card-body">
          <div class="kv-row">
            <span class="kv-key">Running</span>
            <span class="kv-val" id="status-running">—</span>
          </div>
          <div class="kv-row">
            <span class="kv-key">Shutdown Requested</span>
            <span class="kv-val" id="status-shutdown">—</span>
          </div>
          <div class="kv-row">
            <span class="kv-key">Current URL</span>
            <span class="kv-val" id="status-url">None</span>
          </div>
          <div class="kv-row">
            <span class="kv-key">Trace Path</span>
            <span class="kv-val" id="status-trace">None</span>
          </div>
        </div>
      </div>
    </section>
  </main>

  <script>
    const sessionSteps = [];

    function escapeHtml(text) {
      return text
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/"/g, '&quot;');
    }

    function renderSnapshot(text) {
      const container = document.getElementById('snapshot-tree');
      const meta = document.getElementById('snapshot-meta');
      if (!text || !text.trim()) {
        container.className = 'empty-state';
        container.textContent = 'No snapshot captured yet. Navigate to a URL or click Refresh Snapshot.';
        meta.textContent = '0 lines';
        return;
      }

      const lines = text.split('\n');
      meta.textContent = lines.length + (lines.length === 1 ? ' line' : ' lines');
      container.className = 'tree';
      container.innerHTML = lines.map((line) => {
        const escaped = escapeHtml(line).replace(
          /(@e\d+)/g,
          '<span class="ref-pill">$1</span>'
        );
        return '<div class="tree-line">' + escaped + '</div>';
      }).join('');
    }

    function renderTraceAndSpec() {
      const list = document.getElementById('trace-step-list');
      const viewer = document.getElementById('spec-viewer');

      if (sessionSteps.length === 0) {
        list.innerHTML = '<li class="empty-state">No trace steps recorded in this session view yet.</li>';
      } else {
        list.innerHTML = sessionSteps.map((step, idx) => (
          '<li class="step-item">' +
            '<div class="step-left">' +
              '<span class="step-index">#' + idx + '</span>' +
              '<span class="step-detail">' + escapeHtml(step.label) + '</span>' +
            '</div>' +
            '<span class="badge-passed">Passed</span>' +
          '</li>'
        )).join('');
      }

      const navLines = sessionSteps
        .filter((s) => s.op === 'open')
        .map((s) => "  await page.goto('" + s.url.replace(/'/g, "\\'") + "');");

      const body = navLines.length > 0
        ? navLines.join('\n')
        : "  // Navigate in the Session tab to preview compiled steps.";

      viewer.textContent =
        "import { test, expect } from '@playwright/test';\n\n" +
        "test('vector recorded session', async ({ page }) => {\n" +
        body + "\n" +
        "});\n";
    }

    function setNotice(msg, isError) {
      const el = document.getElementById('session-notice');
      el.textContent = msg || '';
      el.className = isError ? 'notice error' : 'notice';
    }

    async function refreshStatus() {
      try {
        const res = await fetch('/api/status');
        const data = await res.json();
        if (!data || !data.ok || !data.result) return;
        const r = data.result;

        const urlText = r.url || 'None';
        const traceText = r.active_trace || 'Idle';

        document.getElementById('kpi-url').textContent = urlText;
        document.getElementById('kpi-requests').textContent = String(r.request_count ?? 0);
        document.getElementById('kpi-actions').textContent = String(r.action_count ?? 0);
        document.getElementById('kpi-trace').textContent = traceText;

        document.getElementById('status-running').textContent = r.running ? 'true' : 'false';
        document.getElementById('status-shutdown').textContent = r.shutdown_requested ? 'true' : 'false';
        document.getElementById('status-url').textContent = urlText;
        document.getElementById('status-trace').textContent = r.active_trace || 'None';

        document.getElementById('current-url-meta').textContent = r.url || 'No active URL';
        document.getElementById('trace-path-meta').textContent = traceText;
        document.getElementById('daemon-pill-text').textContent = r.running ? 'Settled' : 'Offline';
      } catch (err) {
        document.getElementById('daemon-pill-text').textContent = 'Error';
      }
    }

    async function refreshSnapshot() {
      try {
        const res = await fetch('/api/snapshot');
        const data = await res.json();
        if (data.url) {
          document.getElementById('current-url-meta').textContent = data.url;
          document.getElementById('url-input').value = data.url;
        }
        renderSnapshot(data.snapshot);
        if (data.error) {
          setNotice(data.error, true);
        } else {
          setNotice('Snapshot updated.', false);
        }
      } catch (err) {
        setNotice('Failed to fetch snapshot.', true);
      }
    }

    async function openUrl(url) {
      const trimmed = (url || '').trim();
      if (!trimmed) {
        setNotice('Enter a valid URL.', true);
        return;
      }
      setNotice('Navigating…', false);
      try {
        const res = await fetch('/api/open', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ url: trimmed }),
        });
        const data = await res.json();
        if (data && data.ok) {
          const openedUrl = (data.result && data.result.url) || trimmed;
          sessionSteps.push({ op: 'open', url: openedUrl, label: 'open ' + openedUrl });
          renderTraceAndSpec();
          setNotice('Opened ' + openedUrl, false);
          await refreshSnapshot();
          await refreshStatus();
        } else {
          setNotice((data && data.error) || 'Navigation failed.', true);
        }
      } catch (err) {
        setNotice('Request failed.', true);
      }
    }

    document.querySelectorAll('.tab-btn').forEach((btn) => {
      btn.addEventListener('click', () => {
        const target = btn.dataset.tab;
        document.querySelectorAll('.tab-btn').forEach((b) => b.classList.remove('active'));
        document.querySelectorAll('.panel').forEach((p) => p.classList.remove('active'));
        btn.classList.add('active');
        document.getElementById('tab-' + target).classList.add('active');
        if (target === 'metrics') {
          refreshStatus();
        }
      });
    });

    document.getElementById('open-form').addEventListener('submit', (e) => {
      e.preventDefault();
      openUrl(document.getElementById('url-input').value);
    });

    document.getElementById('refresh-snapshot-btn').addEventListener('click', refreshSnapshot);
    document.getElementById('refresh-status-btn').addEventListener('click', refreshStatus);
    document.getElementById('click-ref-btn').addEventListener('click', async () => {
      const ref = (document.getElementById('ref-input').value || '').trim();
      if (!ref) { setNotice('Enter an element ref like @e1.', true); return; }
      try {
        const res = await fetch('/api/click', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ ref }),
        });
        const data = await res.json();
        if (data && data.ok) {
          sessionSteps.push({ op: 'click', ref, label: 'click ' + ref });
          renderTraceAndSpec();
          setNotice('Clicked ' + ref, false);
          await refreshSnapshot();
          await refreshStatus();
        } else {
          setNotice((data && data.error) || 'Click failed.', true);
        }
      } catch (err) {
        setNotice('Click request failed.', true);
      }
    });
    document.getElementById('fill-ref-btn').addEventListener('click', async () => {
      const ref = (document.getElementById('ref-input').value || '').trim();
      const value = document.getElementById('fill-value-input').value || '';
      if (!ref) { setNotice('Enter an element ref like @e1.', true); return; }
      try {
        const res = await fetch('/api/fill', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ ref, value }),
        });
        const data = await res.json();
        if (data && data.ok) {
          sessionSteps.push({ op: 'fill', ref, value, label: 'fill ' + ref + ' "' + value + '"' });
          renderTraceAndSpec();
          setNotice('Filled ' + ref, false);
          await refreshSnapshot();
          await refreshStatus();
        } else {
          setNotice((data && data.error) || 'Fill failed.', true);
        }
      } catch (err) {
        setNotice('Fill request failed.', true);
      }
    });
    document.getElementById('start-trace-btn').addEventListener('click', async () => {
      try {
        const res = await fetch('/api/trace', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({}),
        });
        const data = await res.json();
        if (data && data.ok) {
          const tracePath = (data.result && data.result.trace) || 'default session trace';
          setNotice('Recording trace to ' + tracePath, false);
          await refreshStatus();
        } else {
          setNotice((data && data.error) || 'Failed to start trace.', true);
        }
      } catch (err) {
        setNotice('Trace request failed.', true);
      }
    });
    document.getElementById('compile-spec-btn').addEventListener('click', async () => {
      try {
        const res = await fetch('/api/compile', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({}),
        });
        const data = await res.json();
        if (data && data.ok) {
          const outPath = (data.result && data.result.out) || 'default session spec';
          setNotice('Compiled ' + outPath, false);
        } else {
          setNotice((data && data.error) || 'Compile failed (start trace first).', true);
        }
      } catch (err) {
        setNotice('Compile request failed.', true);
      }
    });
    document.getElementById('copy-spec-btn').addEventListener('click', async () => {
      const text = document.getElementById('spec-viewer').textContent || '';
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
      }
    });

    renderTraceAndSpec();
    refreshStatus();
    refreshSnapshot();
  </script>
</body>
</html>
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    async fn send_http_request(
        addr: std::net::SocketAddr,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> Result<(String, String), DaemonError> {
        let mut stream = TcpStream::connect(addr).await?;
        let payload = body.unwrap_or("");
        let request = if body.is_some() {
            format!(
                "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            )
        } else {
            format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        };
        stream.write_all(request.as_bytes()).await?;
        let mut raw = String::new();
        stream.read_to_string(&mut raw).await?;
        let (head, body) = raw
            .split_once("\r\n\r\n")
            .ok_or(DaemonError::UnexpectedEof)?;
        Ok((head.to_string(), body.to_string()))
    }

    async fn spawn_test_ui(
        state: Arc<Mutex<DaemonState>>,
    ) -> Result<std::net::SocketAddr, DaemonError> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let router = ui_router(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Ok(addr)
    }

    #[tokio::test]
    async fn index_serves_vector_paper_light_ui_with_three_tabs() -> Result<(), DaemonError> {
        let state = Arc::new(Mutex::new(DaemonState::new()));
        let addr = spawn_test_ui(state).await?;

        let (head, body) = send_http_request(addr, "GET", "/", None).await?;
        assert!(head.contains("200 OK"), "unexpected status line: {head}");
        assert!(body.contains("Vector"));
        assert!(body.contains("#FAFAF9"));
        assert!(body.contains("Session"));
        assert!(body.contains("Trace &amp; Compiler"));
        assert!(body.contains("Sessions &amp; Metrics"));
        Ok(())
    }

    #[tokio::test]
    async fn api_status_returns_ok_true_json() -> Result<(), DaemonError> {
        let state = Arc::new(Mutex::new(DaemonState::new()));
        let addr = spawn_test_ui(state).await?;

        let (head, body) = send_http_request(addr, "GET", "/api/status", None).await?;
        assert!(head.contains("200 OK"), "unexpected status line: {head}");
        let json: serde_json::Value = serde_json::from_str(&body)?;
        assert_eq!(
            json.get("ok").and_then(serde_json::Value::as_bool),
            Some(true)
        );
        assert_eq!(
            json.get("result")
                .and_then(|r| r.get("running"))
                .and_then(serde_json::Value::as_bool),
            Some(true)
        );
        Ok(())
    }

    #[tokio::test]
    async fn api_open_and_snapshot_round_trip_without_live_browser() -> Result<(), DaemonError> {
        let state = Arc::new(Mutex::new(DaemonState::new()));
        {
            let mut guard = state.lock().await;
            guard.last_snapshot = Some("button @e1 \"Continue\"".to_string());
        }
        let addr = spawn_test_ui(state).await?;

        let (open_head, open_body) = send_http_request(
            addr,
            "POST",
            "/api/open",
            Some(r#"{"url":"https://example.com"}"#),
        )
        .await?;
        assert!(open_head.contains("200 OK"));
        let open_json: serde_json::Value = serde_json::from_str(&open_body)?;
        assert_eq!(
            open_json.get("ok").and_then(serde_json::Value::as_bool),
            Some(true)
        );
        assert_eq!(
            open_json
                .get("result")
                .and_then(|r| r.get("url"))
                .and_then(serde_json::Value::as_str),
            Some("https://example.com")
        );

        let (snap_head, snap_body) = send_http_request(addr, "GET", "/api/snapshot", None).await?;
        assert!(snap_head.contains("200 OK"));
        let snap_json: serde_json::Value = serde_json::from_str(&snap_body)?;
        assert_eq!(
            snap_json.get("url").and_then(serde_json::Value::as_str),
            Some("https://example.com")
        );
        assert_eq!(
            snap_json
                .get("snapshot")
                .and_then(serde_json::Value::as_str),
            Some("button @e1 \"Continue\"")
        );
        Ok(())
    }

    #[tokio::test]
    async fn api_trace_and_compile_use_per_user_defaults_when_omitted() -> Result<(), DaemonError> {
        let state = Arc::new(Mutex::new(DaemonState::new()));
        let addr = spawn_test_ui(state).await?;

        let (trace_head, trace_body) =
            send_http_request(addr, "POST", "/api/trace", Some("{}")).await?;
        assert!(trace_head.contains("200 OK"));
        let trace_json: serde_json::Value = serde_json::from_str(&trace_body)?;
        assert_eq!(
            trace_json.get("ok").and_then(serde_json::Value::as_bool),
            Some(true)
        );
        assert_eq!(
            trace_json
                .get("result")
                .and_then(|r| r.get("trace"))
                .and_then(serde_json::Value::as_str),
            Some(default_ui_trace_path().to_string_lossy().as_ref())
        );

        let (compile_head, compile_body) =
            send_http_request(addr, "POST", "/api/compile", Some("{}")).await?;
        assert!(compile_head.contains("200 OK"));
        let compile_json: serde_json::Value = serde_json::from_str(&compile_body)?;
        let err_msg = compile_json
            .get("error")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        assert!(
            !err_msg.contains("No such file"),
            "compile should find the default per-user trace file, got error: {err_msg}"
        );
        assert_eq!(
            resolve_non_empty_or_default(None, default_ui_spec_path()),
            default_ui_spec_path().to_string_lossy().as_ref()
        );
        assert_eq!(
            resolve_non_empty_or_default(Some("   ".to_string()), default_ui_trace_path()),
            default_ui_trace_path().to_string_lossy().as_ref()
        );
        assert_eq!(
            resolve_non_empty_or_default(
                Some("/custom/trace.jsonl".to_string()),
                default_ui_trace_path()
            ),
            "/custom/trace.jsonl"
        );
        let _ = std::fs::remove_file(default_ui_trace_path());
        let _ = std::fs::remove_file(default_ui_spec_path());
        Ok(())
    }
}
