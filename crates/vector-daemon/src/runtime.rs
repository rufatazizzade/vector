//! Live Chromium runtime wired through `vector-browser`, `vector-cdp`, `vector-dom`,
//! and `vector-action`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use thiserror::Error;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tracing::{debug, info};
use vector_action::{ActionBackend, ActionError, ActionKind, ElementProbe, FailedRequest};
use vector_browser::{
    BrowserError, BrowserProcess, ConsoleEntry, ConsoleLevel, LaunchConfig, NetworkEntry,
    PageException, TelemetryBuffer, TelemetrySnapshot,
};
use vector_cdp::domains::{
    accessibility, dom, dom_snapshot, emulation, input, network, page, runtime, target,
};
use vector_cdp::{BackendNodeId, CdpClient, CdpError, SessionId, TargetId};
use vector_dom::{
    format_snapshot, BoundingBox, ElementRef, NodeState, RawNodeInput, SemanticRole,
    SemanticSnapshot, SnapshotBuilder, SnapshotBuilderConfig,
};

fn map_key_spec(key: &str) -> (Option<String>, Option<i64>, Option<String>) {
    match key {
        "Enter" => (Some("Enter".to_string()), Some(13), Some("\r".to_string())),
        "Tab" => (Some("Tab".to_string()), Some(9), None),
        "Escape" | "Esc" => (Some("Escape".to_string()), Some(27), None),
        "Backspace" => (Some("Backspace".to_string()), Some(8), None),
        "Delete" => (Some("Delete".to_string()), Some(46), None),
        "ArrowUp" => (Some("ArrowUp".to_string()), Some(38), None),
        "ArrowDown" => (Some("ArrowDown".to_string()), Some(40), None),
        "ArrowLeft" => (Some("ArrowLeft".to_string()), Some(37), None),
        "ArrowRight" => (Some("ArrowRight".to_string()), Some(39), None),
        " " | "Space" => (Some("Space".to_string()), Some(32), Some(" ".to_string())),
        single if single.chars().count() == 1 => (None, None, Some(single.to_string())),
        _ => (None, None, None),
    }
}

const MAX_SNAPSHOT_DEPTH: usize = 12;

fn is_structural_indent_role(role: &str) -> bool {
    let r = SemanticRole::from_ax_role(role);
    !matches!(
        r,
        SemanticRole::Document
            | SemanticRole::Generic
            | SemanticRole::Presentation
            | SemanticRole::None
    )
}

/// Order AX nodes into depth-first pre-order by `child_ids` (falling back to
/// `parent_id` order) and compute compact visual indentation depth for each
/// node in `O(N)` time without cloning `node_id` strings.
///
/// Returns `(original_node_index, depth)` pairs.
fn order_ax_nodes_dfs(nodes: &[accessibility::AxNode]) -> Vec<(usize, usize)> {
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(nodes.len());
    let mut counts: Vec<bool> = Vec::with_capacity(nodes.len());
    for (idx, n) in nodes.iter().enumerate() {
        id_to_idx.insert(n.node_id.as_str(), idx);
        let role = n
            .role
            .as_ref()
            .and_then(|v| v.value.as_ref())
            .and_then(|v| v.as_str())
            .unwrap_or("generic");
        counts.push(!n.ignored && is_structural_indent_role(role));
    }

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut has_parent: Vec<bool> = vec![false; nodes.len()];

    // First honor explicit `child_ids` ordering from CDP when present.
    for (idx, n) in nodes.iter().enumerate() {
        if let Some(cids) = &n.child_ids {
            for cid in cids {
                if let Some(&child_idx) = id_to_idx.get(cid.as_str()) {
                    if child_idx != idx {
                        children[idx].push(child_idx);
                        has_parent[child_idx] = true;
                    }
                }
            }
        }
    }

    // Fall back to `parent_id` for any nodes not already attached via `child_ids`.
    for (idx, n) in nodes.iter().enumerate() {
        if has_parent[idx] {
            continue;
        }
        if let Some(pid) = n.parent_id.as_deref() {
            if let Some(&parent_idx) = id_to_idx.get(pid) {
                if parent_idx != idx {
                    children[parent_idx].push(idx);
                    has_parent[idx] = true;
                }
            }
        }
    }

    let mut visited: Vec<bool> = vec![false; nodes.len()];
    let mut ordered: Vec<(usize, usize)> = Vec::with_capacity(nodes.len());
    let mut stack: Vec<(usize, usize)> = Vec::with_capacity(64);

    // Seed with root nodes (reverse order so stack pops roots in original order).
    for idx in (0..nodes.len()).rev() {
        if !has_parent[idx] {
            stack.push((idx, 0));
        }
    }

    while let Some((idx, depth)) = stack.pop() {
        if visited[idx] {
            continue;
        }
        visited[idx] = true;
        ordered.push((idx, depth));
        let next_depth = depth
            .saturating_add(usize::from(counts[idx]))
            .min(MAX_SNAPSHOT_DEPTH);
        for &child_idx in children[idx].iter().rev() {
            if !visited[child_idx] {
                stack.push((child_idx, next_depth));
            }
        }
    }

    // Guard against disconnected cycles so no node is ever dropped.
    for (idx, &seen) in visited.iter().enumerate() {
        if !seen {
            ordered.push((idx, 0));
        }
    }

    ordered
}

/// Parses an element reference into `(optional_snapshot_id, ref_id)`.
///
/// Supports both plain refs (`"@e5"`, `"e5"`) and snapshot-scoped refs
/// (`"snap_id:@e5"`).
pub fn parse_scoped_ref(raw: &str) -> (Option<&str>, &str) {
    match raw.split_once(':') {
        Some((snap, rest)) if !snap.is_empty() && !rest.is_empty() => (Some(snap), rest),
        _ => (None, raw),
    }
}

/// Validates a scoped element ref's snapshot ID against the active snapshot ID.
///
/// Returns the inner element ref string when unscoped or when the snapshot ID matches.
fn validate_ref_snapshot<'a>(
    raw: &'a str,
    current_snapshot_id: Option<&str>,
) -> Result<&'a str, RuntimeError> {
    let (supplied_id, inner_ref) = parse_scoped_ref(raw);
    if let Some(supplied) = supplied_id {
        let expected = current_snapshot_id.unwrap_or("<none>");
        if current_snapshot_id != Some(supplied) {
            return Err(RuntimeError::StaleSnapshotRef {
                ref_id: inner_ref.to_string(),
                supplied: supplied.to_string(),
                expected: expected.to_string(),
            });
        }
    }
    Ok(inner_ref)
}

/// Errors produced by [`LiveBrowser`].
#[derive(Debug, Error)]
pub enum RuntimeError {
    /// Failed to discover, spawn, or shut down Chromium.
    #[error("browser error: {0}")]
    Browser(#[from] BrowserError),
    /// CDP transport or protocol failure.
    #[error("cdp error: {0}")]
    Cdp(#[from] CdpError),
    /// Target element reference does not exist in the current snapshot.
    #[error("unknown or stale element ref '{0}'; refs are invalidated after navigation or reload — call vector_snapshot first")]
    UnknownRef(String),
    /// Target element reference belongs to an older or missing snapshot.
    #[error("stale element ref '{ref_id}' from snapshot '{supplied}' (current snapshot is '{expected}') — call vector_snapshot first")]
    StaleSnapshotRef {
        /// Inner element reference (e.g. `@e5`).
        ref_id: String,
        /// Snapshot ID supplied with the reference.
        supplied: String,
        /// Currently active snapshot ID, or `<none>` if no snapshot is active.
        expected: String,
    },
    /// Target element could not be resolved to a live DOM object.
    #[error("failed to resolve element ref '{0}': {1}")]
    ResolveFailed(String, String),
    /// JavaScript evaluation returned an exception.
    #[error("javascript error: {0}")]
    JavaScript(String),
    /// Failed to load, parse, or write Playwright `storageState.json`.
    #[error("storage state error: {0}")]
    StorageState(String),
}

struct DomSnapshotMeta {
    tag: Option<String>,
    placeholder: Option<String>,
    label: Option<String>,
    test_id: Option<String>,
    href: Option<String>,
    input_type: Option<String>,
    bbox: Option<BoundingBox>,
}

fn str_at(strings: &[String], idx: i64) -> Option<&str> {
    usize::try_from(idx)
        .ok()
        .and_then(|i| strings.get(i))
        .map(String::as_str)
}

fn build_dom_meta_map(
    snap: &dom_snapshot::CaptureSnapshotResult,
    interactive_ids: &HashSet<i64>,
) -> (String, String, HashMap<i64, DomSnapshotMeta>) {
    let mut url = String::new();
    let mut title = String::new();
    let mut map: HashMap<i64, DomSnapshotMeta> = HashMap::with_capacity(interactive_ids.len());
    let strings = &snap.strings;

    for (doc_idx, doc) in snap.documents.iter().enumerate() {
        if doc_idx == 0 {
            if let Some(u) = str_at(strings, doc.document_url) {
                url = u.to_string();
            }
            if let Some(t) = str_at(strings, doc.title) {
                title = t.to_string();
            }
        }

        if interactive_ids.is_empty() {
            continue;
        }
        let Some(backend_ids) = doc.nodes.backend_node_id.as_ref() else {
            continue;
        };
        let node_names = doc.nodes.node_name.as_deref().unwrap_or(&[]);
        let attrs_list = doc.nodes.attributes.as_deref().unwrap_or(&[]);

        // Map node_index -> layout bounding box in O(L), skipping nodes with no rect.
        let mut bounds_by_node_idx: HashMap<usize, BoundingBox> = HashMap::new();
        for (layout_i, &n_idx) in doc.layout.node_index.iter().enumerate() {
            if let (Ok(ni), Some(b)) = (usize::try_from(n_idx), doc.layout.bounds.get(layout_i)) {
                if b.len() >= 4 {
                    if let Some(&bid) = backend_ids.get(ni) {
                        if interactive_ids.contains(&bid.as_i64()) {
                            bounds_by_node_idx.insert(ni, BoundingBox::new(b[0], b[1], b[2], b[3]));
                        }
                    }
                }
            }
        }

        for (ni, &bid) in backend_ids.iter().enumerate() {
            let bid_i64 = bid.as_i64();
            if !interactive_ids.contains(&bid_i64) {
                continue;
            }
            let tag = node_names
                .get(ni)
                .and_then(|&i| str_at(strings, i))
                .map(str::to_ascii_lowercase);
            let mut placeholder = None;
            let mut label = None;
            let mut test_id = None;
            let mut href = None;
            let mut input_type = None;

            if let Some(pairs) = attrs_list.get(ni) {
                let (chunks, _) = pairs.as_chunks::<2>();
                for pair in chunks {
                    let Some(k) = str_at(strings, pair[0]) else {
                        continue;
                    };
                    let Some(v) = str_at(strings, pair[1]) else {
                        continue;
                    };
                    match k {
                        "placeholder" => placeholder = Some(v.to_string()),
                        "aria-label" => label = Some(v.to_string()),
                        "data-testid" | "data-test-id" => test_id = Some(v.to_string()),
                        "href" => href = Some(v.to_string()),
                        "type" => input_type = Some(v.to_string()),
                        _ => {}
                    }
                }
            }

            let bbox = bounds_by_node_idx.get(&ni).copied();
            if tag.is_some()
                || placeholder.is_some()
                || label.is_some()
                || test_id.is_some()
                || href.is_some()
                || input_type.is_some()
                || bbox.is_some()
            {
                map.insert(
                    bid_i64,
                    DomSnapshotMeta {
                        tag,
                        placeholder,
                        label,
                        test_id,
                        href,
                        input_type,
                        bbox,
                    },
                );
            }
        }
    }

    (url, title, map)
}

#[derive(Debug, Deserialize)]
struct ProbePayload {
    attached: bool,
    visible: bool,
    enabled: bool,
    hit_target_ok: bool,
    obscured_by: Option<String>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Document HTTP status and redirect hops captured during a navigation.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NavigationInfo {
    /// Final destination URL after any redirects.
    pub url: String,
    /// HTTP status code of the final document response, if observed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    /// Ordered redirect hops (`3xx`) observed prior to the final document response.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redirects: Vec<RedirectHop>,
}

/// Single HTTP redirect hop captured from CDP `Network.requestWillBeSent`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RedirectHop {
    /// HTTP status code of the redirect response (e.g. `301`, `302`, `307`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// Redirect source URL.
    pub url: String,
}

#[derive(Debug, Default)]
struct NavTracker {
    http_status: Option<u16>,
    redirects: Vec<RedirectHop>,
}

impl NavTracker {
    fn reset(&mut self) {
        self.http_status = None;
        self.redirects.clear();
    }

    fn record_event(&mut self, method: &str, params: &serde_json::Value) {
        let is_document = params
            .get("type")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|t| t == "Document");
        if !is_document {
            return;
        }
        match method {
            "Network.requestWillBeSent" => {
                if let Some(redirect) = params.get("redirectResponse") {
                    let status = redirect
                        .get("status")
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|s| u16::try_from(s).ok());
                    if let Some(url) = redirect.get("url").and_then(serde_json::Value::as_str) {
                        self.redirects.push(RedirectHop {
                            status,
                            url: url.to_string(),
                        });
                    }
                }
            }
            "Network.responseReceived" => {
                if let Some(status) = params
                    .get("response")
                    .and_then(|r| r.get("status"))
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|s| u16::try_from(s).ok())
                {
                    self.http_status = Some(status);
                }
            }
            _ => {}
        }
    }
}

/// Maximum duration (in milliseconds) that [`animation_wait_js`] and
/// [`LiveBrowser::wait_for_animations`] will wait for active CSS animations or
/// transitions to finish before returning.
const MAX_ANIMATION_WAIT_MS: u64 = 10_000;

/// Builds a JavaScript expression that awaits all active, finite CSS animations
/// and transitions in the document (raced against a `setTimeout` fallback of
/// `max_ms`, capped at `10_000` ms).
///
/// Infinite animations (such as loading spinners with `iterations === Infinity`
/// or non-finite end times) are filtered out so the returned promise never hangs.
pub fn animation_wait_js(max_ms: u64) -> String {
    let capped_ms = max_ms.min(MAX_ANIMATION_WAIT_MS);
    format!(
        r"(async () => {{
  if (typeof document === 'undefined' || typeof document.getAnimations !== 'function') {{
    return;
  }}
  const animations = document.getAnimations({{ subtree: true }}).filter((anim) => {{
    if (!anim || anim.playState !== 'running') return false;
    const timing = anim.effect && typeof anim.effect.getComputedTiming === 'function'
      ? anim.effect.getComputedTiming()
      : null;
    if (!timing) return false;
    return timing.iterations !== Infinity && Number.isFinite(timing.endTime);
  }});
  if (animations.length === 0) return;
  const allFinished = Promise.allSettled(animations.map((a) => a.finished));
  let timer;
  const timeout = new Promise((resolve) => {{
    timer = setTimeout(resolve, {capped_ms});
  }});
  await Promise.race([allFinished, timeout]);
  clearTimeout(timer);
}})()"
    )
}

/// Live headless/headful Chromium session controlled directly over CDP.
#[derive(Debug)]
pub struct LiveBrowser {
    process: BrowserProcess,
    client: CdpClient,
    target_id: TargetId,
    session_id: SessionId,
    generation: u64,
    last_snapshot: Option<SemanticSnapshot>,
    last_snapshot_id: Option<String>,
    telemetry: Arc<Mutex<TelemetryBuffer>>,
    telemetry_cursor: u64,
    nav_tracker: Arc<Mutex<NavTracker>>,
    telemetry_task: Option<JoinHandle<()>>,
    screencast_buffer: Option<Arc<Mutex<crate::screencast::ScreencastBuffer>>>,
    screencast_task: Option<JoinHandle<()>>,
}

impl LiveBrowser {
    /// Launches Chromium, connects over CDP, attaches to a page target, and enables core domains.
    pub async fn launch(config: LaunchConfig) -> Result<Self, RuntimeError> {
        let process = BrowserProcess::launch(&config).await?;
        let ws_url = process.ws_url_str().to_string();
        info!(ws_url = %ws_url, "connecting to Chromium CDP");

        let client = CdpClient::connect(&ws_url).await?;
        let created =
            target::create_target(&client, &target::CreateTargetParams::new("about:blank")).await?;
        let target_id = created.target_id;
        let session_id = target::attach_to_target(&client, &target_id, true).await?;

        page::enable(&client, Some(&session_id)).await?;
        dom::enable(&client, Some(&session_id)).await?;
        dom_snapshot::enable(&client, Some(&session_id)).await?;
        accessibility::enable(&client, Some(&session_id)).await?;
        runtime::enable(&client, Some(&session_id)).await?;
        let _ = network::enable(
            &client,
            &network::EnableParams::default(),
            Some(&session_id),
        )
        .await;

        if let Some(ref vp) = config.context.viewport {
            if vp.width > 0 && vp.height > 0 {
                let params = emulation::SetDeviceMetricsOverrideParams {
                    width: i64::from(vp.width),
                    height: i64::from(vp.height),
                    device_scale_factor: vp.device_scale_factor,
                    mobile: false,
                    screen_width: Some(i64::from(vp.width)),
                    screen_height: Some(i64::from(vp.height)),
                    position_x: None,
                    position_y: None,
                };
                emulation::set_device_metrics_override(&client, &params, Some(&session_id)).await?;
            }
        }

        let telemetry = Arc::new(Mutex::new(TelemetryBuffer::default()));
        let telemetry_bg = Arc::clone(&telemetry);
        let nav_tracker = Arc::new(Mutex::new(NavTracker::default()));
        let nav_tracker_bg = Arc::clone(&nav_tracker);
        let mut events = client.subscribe_events();
        let watched_session = session_id.clone();
        let telemetry_task = tokio::spawn(async move {
            while let Ok(evt) = events.recv().await {
                if evt.session_id.as_ref() != Some(&watched_session) {
                    continue;
                }
                let params = evt.params;
                let now_ms = u64::try_from(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis()),
                )
                .unwrap_or(u64::MAX);
                let method = evt.method.as_str();
                if matches!(
                    method,
                    "Network.requestWillBeSent" | "Network.responseReceived"
                ) {
                    nav_tracker_bg.lock().await.record_event(method, &params);
                }
                let mut buf = telemetry_bg.lock().await;
                match method {
                    "Runtime.consoleAPICalled" => {
                        let level_str =
                            params.get("type").and_then(|v| v.as_str()).unwrap_or("log");
                        let level = match level_str {
                            "error" | "assert" => ConsoleLevel::Error,
                            "warning" | "warn" => ConsoleLevel::Warn,
                            "info" => ConsoleLevel::Info,
                            "debug" => ConsoleLevel::Debug,
                            _ => ConsoleLevel::Log,
                        };
                        let text = params
                            .get("args")
                            .and_then(|v| v.as_array())
                            .map_or_default(|args| {
                                args.iter()
                                    .filter_map(|a| {
                                        a.get("value").and_then(|v| v.as_str()).or_else(|| {
                                            a.get("description").and_then(|v| v.as_str())
                                        })
                                    })
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            });
                        buf.push_console(ConsoleEntry {
                            seq: 0,
                            timestamp_ms: now_ms,
                            level,
                            text,
                            url: None,
                            line: None,
                        });
                    }
                    "Runtime.exceptionThrown" => {
                        let msg = params
                            .get("exceptionDetails")
                            .and_then(|d| d.get("text"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("uncaught exception")
                            .to_string();
                        buf.push_exception(PageException {
                            seq: 0,
                            timestamp_ms: now_ms,
                            message: msg,
                            stack: None,
                            url: None,
                            line: None,
                            column: None,
                        });
                    }
                    "Network.responseReceived" => {
                        if let Some(resp) = params.get("response") {
                            let status = resp
                                .get("status")
                                .and_then(serde_json::Value::as_u64)
                                .and_then(|s| u16::try_from(s).ok());
                            if status.is_some_and(|s| s >= 400) {
                                let req_id = params
                                    .get("requestId")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or_default()
                                    .to_string();
                                let url = resp
                                    .get("url")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or_default()
                                    .to_string();
                                buf.push_network(NetworkEntry {
                                    seq: 0,
                                    timestamp_ms: now_ms,
                                    request_id: req_id,
                                    method: "GET".to_string(),
                                    url,
                                    status,
                                    resource_type: None,
                                    duration_ms: None,
                                    failed: true,
                                    error_text: None,
                                });
                            }
                        }
                    }
                    "Network.loadingFailed" => {
                        let req_id = params
                            .get("requestId")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let err = params
                            .get("errorText")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        buf.push_network(NetworkEntry {
                            seq: 0,
                            timestamp_ms: now_ms,
                            request_id: req_id,
                            method: "GET".to_string(),
                            url: String::new(),
                            status: None,
                            resource_type: None,
                            duration_ms: None,
                            failed: true,
                            error_text: err,
                        });
                    }
                    _ => {}
                }
            }
        });

        Ok(Self {
            process,
            client,
            target_id,
            session_id,
            generation: 0,
            last_snapshot: None,
            last_snapshot_id: None,
            telemetry,
            telemetry_cursor: 0,
            nav_tracker,
            telemetry_task: Some(telemetry_task),
            screencast_buffer: None,
            screencast_task: None,
        })
    }

    /// Drains console, exception, and failed network telemetry recorded since the last drain.
    pub async fn drain_telemetry(&mut self) -> TelemetrySnapshot {
        let mut buf = self.telemetry.lock().await;
        let snap = buf.drain_since(self.telemetry_cursor);
        self.telemetry_cursor = snap.next_seq;
        snap
    }

    /// Launches Chromium with default headless configuration.
    pub async fn launch_headless() -> Result<Self, RuntimeError> {
        Self::launch(LaunchConfig::default()).await
    }

    /// Returns the most recently captured [`SemanticSnapshot`], if any.
    pub fn last_snapshot(&self) -> Option<&SemanticSnapshot> {
        self.last_snapshot.as_ref()
    }

    /// Returns the UUID of the most recently captured snapshot, if any.
    pub fn snapshot_id(&self) -> Option<&str> {
        self.last_snapshot_id.as_deref()
    }

    /// Returns the current snapshot generation counter.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Navigates the active page to `url` and waits briefly for document readiness.
    pub async fn navigate(&mut self, url: &str) -> Result<String, RuntimeError> {
        debug!(url = %url, "navigating page");
        self.last_snapshot = None;
        self.last_snapshot_id = None;
        self.generation = self.generation.saturating_add(1);
        let res = page::navigate(
            &self.client,
            &page::NavigateParams::new(url),
            Some(&self.session_id),
        )
        .await?;
        if let Some(err) = res.error_text {
            return Err(RuntimeError::JavaScript(format!(
                "navigation failed: {err}"
            )));
        }

        for _ in 0..50 {
            let state = self
                .eval_string("document.readyState")
                .await
                .unwrap_or_default();
            if state == "complete" || state == "interactive" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.current_url().await
    }

    /// Navigates to `url` and returns the final URL along with the document HTTP status
    /// code and any `3xx` redirect hops observed during navigation.
    pub async fn navigate_with_info(&mut self, url: &str) -> Result<NavigationInfo, RuntimeError> {
        self.nav_tracker.lock().await.reset();
        let final_url = self.navigate(url).await?;
        let tracker = self.nav_tracker.lock().await;
        Ok(NavigationInfo {
            url: final_url,
            http_status: tracker.http_status,
            redirects: tracker.redirects.clone(),
        })
    }

    /// Returns the current page URL.
    pub async fn current_url(&self) -> Result<String, RuntimeError> {
        self.eval_string("window.location.href").await
    }

    /// Reloads the current page and waits for `readyState` to settle.
    ///
    /// Invalidates the cached snapshot and increments the snapshot generation so
    /// stale element refs from before the reload cannot be reused.
    pub async fn reload(&mut self) -> Result<String, RuntimeError> {
        self.last_snapshot = None;
        self.last_snapshot_id = None;
        self.generation = self.generation.saturating_add(1);
        let _ = self.eval_string("window.location.reload(); 'ok'").await?;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            if let Ok(state) = self.eval_string("document.readyState").await {
                if state == "complete" || state == "interactive" {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.current_url().await
    }

    /// Waits for visible text, a CSS selector, or `document.readyState === 'complete'`.
    pub async fn wait_for(
        &mut self,
        text: Option<&str>,
        selector: Option<&str>,
        timeout_ms: u64,
    ) -> Result<(), RuntimeError> {
        let clamped_ms = timeout_ms.clamp(100, 30_000);
        let deadline = tokio::time::Instant::now() + Duration::from_millis(clamped_ms);

        let expr = if let Some(sel) = selector.map(str::trim).filter(|s| !s.is_empty()) {
            let encoded = serde_json::to_string(sel).unwrap_or_else(|_| "\"\"".to_string());
            format!("Boolean(document.querySelector({encoded})) ? 'ready' : 'pending'")
        } else if let Some(txt) = text.filter(|s| !s.is_empty()) {
            let encoded = serde_json::to_string(txt).unwrap_or_else(|_| "\"\"".to_string());
            format!("((document.body && document.body.innerText) || '').includes({encoded}) ? 'ready' : 'pending'")
        } else {
            "document.readyState === 'complete' ? 'ready' : 'pending'".to_string()
        };

        while tokio::time::Instant::now() < deadline {
            if let Ok(status) = self.eval_string(&expr).await {
                if status == "ready" {
                    return Ok(());
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        Err(RuntimeError::JavaScript(format!(
            "timed out after {clamped_ms}ms waiting for page condition"
        )))
    }

    /// Returns the current page title.
    pub async fn title(&self) -> Result<String, RuntimeError> {
        self.eval_string("document.title").await
    }

    /// Captures a semantic snapshot by running `Accessibility.getFullAXTree` and
    /// `DOMSnapshot.captureSnapshot` concurrently in a single batched CDP round-trip.
    pub async fn snapshot(&mut self) -> Result<SemanticSnapshot, RuntimeError> {
        Ok(self.snapshot_into_state().await?.clone())
    }

    /// Captures and stores the latest [`SemanticSnapshot`] in place without cloning it.
    async fn snapshot_into_state(&mut self) -> Result<&SemanticSnapshot, RuntimeError> {
        // Release the previous snapshot's heap allocations before parsing the next one.
        self.last_snapshot = None;
        self.last_snapshot_id = None;

        let ds_params = dom_snapshot::CaptureSnapshotParams {
            computed_styles: Vec::new(),
            // `layout.bounds` is still emitted when `include_dom_rects` is false; skipping
            // the extra offset/scroll/client rects cuts payload size dramatically on huge pages.
            include_dom_rects: Some(false),
            include_paint_order: Some(false),
            include_blended_background_colors: Some(false),
            include_text_color_opacities: Some(false),
        };
        let ax_params = accessibility::GetFullAxTreeParams::default();
        let (ax, ds) = tokio::try_join!(
            accessibility::get_full_ax_tree(&self.client, &ax_params, Some(&self.session_id)),
            dom_snapshot::capture_snapshot(&self.client, &ds_params, Some(&self.session_id)),
        )?;

        self.generation = self.generation.saturating_add(1);
        let frame_id = self.target_id.as_str().to_string();
        let session_str = self.session_id.as_str().to_string();

        let ordered_ax = order_ax_nodes_dfs(&ax.nodes);
        let mut ax_slots: Vec<Option<accessibility::AxNode>> =
            ax.nodes.into_iter().map(Some).collect();
        let mut interactive_ids: HashSet<i64> = HashSet::new();
        let mut raw_nodes: Vec<RawNodeInput> = ordered_ax
            .into_iter()
            .filter_map(|(idx, depth)| {
                let node = ax_slots.get_mut(idx)?.take()?;
                // Skip ignored AX nodes before allocating any strings.
                if node.ignored {
                    return None;
                }
                let backend_node_id = node.backend_dom_node_id?.as_i64();
                let role_str = node
                    .role
                    .as_ref()
                    .and_then(|v| v.value.as_ref())
                    .and_then(|v| v.as_str())
                    .unwrap_or("generic");
                if SemanticRole::from_ax_role(role_str).is_interactive() {
                    interactive_ids.insert(backend_node_id);
                }
                let role_str = role_str.to_string();
                let name = node
                    .name
                    .as_ref()
                    .and_then(|v| v.value.as_ref())
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let value = node
                    .value
                    .as_ref()
                    .and_then(|v| v.value.as_ref())
                    .map(|v| match v {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    });

                let mut disabled = false;
                let mut focused = false;
                let mut checked = None;
                let mut selected = None;
                let mut expanded = None;
                let mut required = false;
                let mut readonly = false;
                let mut invalid = false;
                let mut level = None;
                if let Some(props) = node.properties {
                    for prop in props {
                        let b = prop
                            .value
                            .value
                            .as_ref()
                            .and_then(serde_json::Value::as_bool);
                        let tri = prop.value.value.as_ref().and_then(|v| match v {
                            serde_json::Value::Bool(flag) => Some(*flag),
                            serde_json::Value::String(s) if s == "true" => Some(true),
                            serde_json::Value::String(s) if s == "false" => Some(false),
                            _ => None,
                        });
                        match prop.name.as_str() {
                            "disabled" => disabled = b.unwrap_or(false),
                            "focused" => focused = b.unwrap_or(false),
                            "checked" => checked = tri,
                            "selected" => selected = tri,
                            "expanded" => expanded = tri,
                            "required" => required = b.unwrap_or(false),
                            "readonly" => readonly = b.unwrap_or(false),
                            "invalid" => {
                                invalid = prop.value.value.as_ref().is_some_and(|v| match v {
                                    serde_json::Value::Bool(flag) => *flag,
                                    serde_json::Value::String(s) => {
                                        !s.is_empty() && !s.eq_ignore_ascii_case("false")
                                    }
                                    _ => false,
                                });
                            }
                            "level" => {
                                level = prop
                                    .value
                                    .value
                                    .as_ref()
                                    .and_then(serde_json::Value::as_u64)
                                    .and_then(|n| u8::try_from(n).ok());
                            }
                            _ => {}
                        }
                    }
                }

                Some(RawNodeInput {
                    backend_node_id,
                    frame_id: frame_id.clone(),
                    session_id: Some(session_str.clone()),
                    role: role_str,
                    name,
                    value,
                    state: NodeState {
                        enabled: !disabled,
                        focused,
                        checked,
                        selected,
                        expanded,
                        required,
                        readonly,
                        invalid,
                        level,
                    },
                    ignored: false,
                    visible: true,
                    opacity: Some(1.0),
                    depth,
                    ..RawNodeInput::default()
                })
            })
            .collect();

        let (url, title, mut meta_map) = build_dom_meta_map(&ds, &interactive_ids);
        // Drop the raw DOMSnapshot tree immediately before building the semantic snapshot.
        drop(ds);

        // Enrich interactive nodes by moving strings out of the filtered DOMSnapshot map.
        for node in &mut raw_nodes {
            if !interactive_ids.contains(&node.backend_node_id) {
                continue;
            }
            if let Some(meta) = meta_map.remove(&node.backend_node_id) {
                node.tag_name = meta.tag;
                node.placeholder = meta.placeholder;
                node.label = meta.label;
                node.test_id = meta.test_id;
                node.href = meta.href;
                node.input_type = meta.input_type;
                if let Some(bbox) = meta.bbox {
                    node.visible = !bbox.is_zero_size();
                    node.bbox = Some(bbox);
                }
            }
        }
        drop(meta_map);

        let mut builder = SnapshotBuilder::new(url, title, &frame_id)
            .with_generation(self.generation)
            .with_config(SnapshotBuilderConfig::default());
        builder.extend_nodes(raw_nodes);
        let snap = builder.build();
        self.last_snapshot = Some(snap);
        self.last_snapshot_id = Some(uuid::Uuid::new_v4().to_string());
        self.last_snapshot
            .as_ref()
            .ok_or_else(|| RuntimeError::JavaScript("snapshot unexpectedly missing".to_string()))
    }

    /// Captures and formats a compact LLM-friendly semantic snapshot string.
    pub async fn snapshot_text(&mut self) -> Result<String, RuntimeError> {
        let snap = self.snapshot_into_state().await?;
        Ok(format_snapshot(snap))
    }

    /// Probes the live DOM/layout actionability of `ref_id` including `elementFromPoint`.
    pub async fn probe_element(&self, ref_id: &ElementRef) -> Result<ElementProbe, ActionError> {
        let object_id = self
            .resolve_ref(ref_id.as_str())
            .await
            .map_err(|e| match e {
                RuntimeError::UnknownRef(_) | RuntimeError::StaleSnapshotRef { .. } => {
                    ActionError::UnknownRef {
                        ref_id: ref_id.clone(),
                    }
                }
                other => ActionError::Backend {
                    message: other.to_string(),
                },
            })?;

        let params = runtime::CallFunctionOnParams {
            function_declaration: r"function() {
                const el = this;
                if (!el || !el.isConnected) {
                    return { attached: false, visible: false, enabled: false, hit_target_ok: false, obscured_by: null, x: 0, y: 0, width: 0, height: 0 };
                }
                const rect = el.getBoundingClientRect();
                const style = window.getComputedStyle(el);
                const visible = style.display !== 'none' && style.visibility !== 'hidden' && parseFloat(style.opacity || '1') > 0 && rect.width > 0 && rect.height > 0;
                const enabled = !el.disabled && el.getAttribute('aria-disabled') !== 'true';
                let hit_target_ok = false;
                let obscured_by = null;
                if (visible) {
                    const cx = rect.left + rect.width / 2;
                    const cy = rect.top + rect.height / 2;
                    const top = document.elementFromPoint(cx, cy);
                    if (top === el || (top && el.contains(top))) {
                        hit_target_ok = true;
                    } else if (top) {
                        const tag = top.tagName ? top.tagName.toLowerCase() : 'node';
                        const id = top.id ? '#' + top.id : '';
                        obscured_by = tag + id;
                    }
                }
                return { attached: true, visible, enabled, hit_target_ok, obscured_by, x: rect.x, y: rect.y, width: rect.width, height: rect.height };
            }"
            .to_string(),
            object_id: Some(object_id),
            return_by_value: Some(true),
            ..runtime::CallFunctionOnParams::default()
        };

        let res = runtime::call_function_on(&self.client, &params, Some(&self.session_id))
            .await
            .map_err(|e| ActionError::Backend {
                message: e.to_string(),
            })?;
        let val = res.result.value.ok_or_else(|| ActionError::Backend {
            message: "empty probe payload".to_string(),
        })?;
        let payload: ProbePayload =
            serde_json::from_value(val).map_err(|e| ActionError::Backend {
                message: format!("invalid probe payload: {e}"),
            })?;

        Ok(ElementProbe {
            attached: payload.attached,
            visible: payload.visible,
            enabled: payload.enabled,
            bbox: if payload.attached {
                Some(BoundingBox::new(
                    payload.x,
                    payload.y,
                    payload.width,
                    payload.height,
                ))
            } else {
                None
            },
            hit_target_ok: payload.hit_target_ok,
            obscured_by: payload.obscured_by,
            visibility_reason: if payload.visible {
                None
            } else {
                Some("hidden or zero-size".to_string())
            },
        })
    }

    /// Clicks the element referenced by `ref_id` (e.g. `"@e3"`).
    pub async fn click(&mut self, ref_id: &str) -> Result<(), RuntimeError> {
        let object_id = self.resolve_ref(ref_id).await?;
        self.call_on_object(
            &object_id,
            "function() { this.scrollIntoView({ block: 'center' }); this.focus?.(); this.click(); return true; }",
            None,
        )
        .await?;
        tokio::time::sleep(Duration::from_millis(50)).await;
        Ok(())
    }

    /// Fills an input/textarea referenced by `ref_id` and fires `input`/`change` events.
    pub async fn fill(&mut self, ref_id: &str, value: &str) -> Result<(), RuntimeError> {
        let object_id = self.resolve_ref(ref_id).await?;
        let arg = runtime::CallArgument {
            value: Some(serde_json::Value::String(value.to_string())),
            ..runtime::CallArgument::default()
        };
        self.call_on_object(
            &object_id,
            "function(val) { \
                this.scrollIntoView({ block: 'center' }); \
                this.focus?.(); \
                const proto = Object.getPrototypeOf(this); \
                const desc = Object.getOwnPropertyDescriptor(proto, 'value'); \
                if (desc && desc.set) { desc.set.call(this, val); } else { this.value = val; } \
                this.dispatchEvent(new Event('input', { bubbles: true })); \
                this.dispatchEvent(new Event('change', { bubbles: true })); \
                return true; \
            }",
            Some(vec![arg]),
        )
        .await?;
        tokio::time::sleep(Duration::from_millis(50)).await;
        Ok(())
    }

    /// Hovers over the element referenced by `ref_id`.
    pub async fn hover(&mut self, ref_id: &str) -> Result<(), RuntimeError> {
        let object_id = self.resolve_ref(ref_id).await?;
        self.call_on_object(
            &object_id,
            "function() { this.scrollIntoView({ block: 'center' }); this.dispatchEvent(new MouseEvent('mouseover', { bubbles: true })); return true; }",
            None,
        )
        .await?;
        Ok(())
    }

    /// Selects an option by value or visible label on a `<select>` element referenced by `ref_id`.
    pub async fn select(&mut self, ref_id: &str, value: &str) -> Result<(), RuntimeError> {
        let object_id = self.resolve_ref(ref_id).await?;
        let arg = runtime::CallArgument {
            value: Some(serde_json::Value::String(value.to_string())),
            ..runtime::CallArgument::default()
        };
        self.call_on_object(
            &object_id,
            "function(target) { \
                if (!this || this.tagName?.toLowerCase() !== 'select') { \
                    throw new Error('target element is not a <select>'); \
                } \
                const options = Array.from(this.options || []); \
                const opt = options.find(o => o.value === target || (o.textContent || '').trim() === target); \
                if (!opt) { \
                    throw new Error('option not found: ' + target); \
                } \
                this.scrollIntoView({ block: 'center' }); \
                this.value = opt.value; \
                this.dispatchEvent(new Event('input', { bubbles: true })); \
                this.dispatchEvent(new Event('change', { bubbles: true })); \
                return true; \
            }",
            Some(vec![arg]),
        )
        .await?;
        tokio::time::sleep(Duration::from_millis(50)).await;
        Ok(())
    }

    /// Dispatches a keyboard key press (`KeyDown` + `KeyUp`) to the active page.
    pub async fn press_key(&mut self, key: &str) -> Result<(), RuntimeError> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return Err(RuntimeError::JavaScript(
                "key must not be empty".to_string(),
            ));
        }
        let (code, vk, text) = map_key_spec(trimmed);
        let key_down = input::DispatchKeyEventParams {
            event_type: input::KeyEventType::KeyDown,
            modifiers: None,
            timestamp: None,
            text: text.clone(),
            unmodified_text: text,
            key_identifier: None,
            code: code.clone(),
            key: Some(trimmed.to_string()),
            windows_virtual_key_code: vk,
            native_virtual_key_code: vk,
            auto_repeat: None,
            is_keypad: None,
            is_system_key: None,
        };
        let key_up = input::DispatchKeyEventParams {
            event_type: input::KeyEventType::KeyUp,
            modifiers: None,
            timestamp: None,
            text: None,
            unmodified_text: None,
            key_identifier: None,
            code,
            key: Some(trimmed.to_string()),
            windows_virtual_key_code: vk,
            native_virtual_key_code: vk,
            auto_repeat: None,
            is_keypad: None,
            is_system_key: None,
        };
        input::dispatch_key_event(&self.client, &key_down, Some(&self.session_id)).await?;
        input::dispatch_key_event(&self.client, &key_up, Some(&self.session_id)).await?;
        tokio::time::sleep(Duration::from_millis(50)).await;
        Ok(())
    }

    /// Navigates back in browser history and returns the resulting URL.
    pub async fn go_back(&mut self) -> Result<String, RuntimeError> {
        let _ = self.eval_string("window.history.back(); 'ok'").await?;
        tokio::time::sleep(Duration::from_millis(150)).await;
        self.current_url().await
    }

    /// Returns the active viewport dimensions `(width, height)` in CSS pixels.
    pub async fn viewport(&self) -> Result<(u32, u32), RuntimeError> {
        let raw = self
            .eval_string("`${window.innerWidth}x${window.innerHeight}`")
            .await?;
        let (w_str, h_str) = raw
            .split_once('x')
            .ok_or_else(|| RuntimeError::JavaScript(format!("unexpected viewport value: {raw}")))?;
        let width = w_str
            .parse::<u32>()
            .map_err(|_| RuntimeError::JavaScript(format!("invalid viewport width: {w_str}")))?;
        let height = h_str
            .parse::<u32>()
            .map_err(|_| RuntimeError::JavaScript(format!("invalid viewport height: {h_str}")))?;
        Ok((width, height))
    }

    /// Overrides the viewport dimensions via `Emulation.setDeviceMetricsOverride`.
    pub async fn set_viewport(
        &mut self,
        width: u32,
        height: u32,
        mobile: bool,
    ) -> Result<(), RuntimeError> {
        if width == 0 || height == 0 {
            return Err(RuntimeError::JavaScript(
                "viewport width and height must be positive".to_string(),
            ));
        }
        let params = emulation::SetDeviceMetricsOverrideParams {
            width: i64::from(width),
            height: i64::from(height),
            device_scale_factor: 1.0,
            mobile,
            screen_width: Some(i64::from(width)),
            screen_height: Some(i64::from(height)),
            position_x: None,
            position_y: None,
        };
        emulation::set_device_metrics_override(&self.client, &params, Some(&self.session_id))
            .await?;
        Ok(())
    }

    /// Captures the current page as a base64-encoded PNG via `Page.captureScreenshot`.
    pub async fn capture_screenshot_base64(&self) -> Result<String, RuntimeError> {
        let params = page::CaptureScreenshotParams {
            format: Some("png".to_string()),
            from_surface: Some(true),
            ..page::CaptureScreenshotParams::default()
        };
        let res = page::capture_screenshot(&self.client, &params, Some(&self.session_id)).await?;
        Ok(res.data)
    }

    /// Starts an opt-in CDP screencast buffered in memory (up to `max_frames`).
    pub async fn start_screencast(
        &mut self,
        params: page::StartScreencastParams,
        max_frames: usize,
    ) -> Result<(), RuntimeError> {
        if let Some(handle) = self.screencast_task.take() {
            handle.abort();
        }
        let buffer = Arc::new(Mutex::new(crate::screencast::ScreencastBuffer::new(
            max_frames,
        )));
        let buffer_bg = Arc::clone(&buffer);
        let client_bg = self.client.clone();
        let watched_session = self.session_id.clone();
        let mut events = self.client.subscribe_events();
        let task = tokio::spawn(async move {
            while let Ok(evt) = events.recv().await {
                if evt.session_id.as_ref() != Some(&watched_session) {
                    continue;
                }
                if evt.method != "Page.screencastFrame" {
                    continue;
                }
                if let Ok(frame) = serde_json::from_value::<page::ScreencastFrameEvent>(evt.params)
                {
                    let now_ms = u64::try_from(
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_millis()),
                    )
                    .unwrap_or(u64::MAX);
                    buffer_bg
                        .lock()
                        .await
                        .push(now_ms, frame.data, frame.metadata);
                    let _ = page::screencast_frame_ack(
                        &client_bg,
                        &page::ScreencastFrameAckParams {
                            session_id: frame.session_id,
                        },
                        Some(&watched_session),
                    )
                    .await;
                }
            }
        });
        page::start_screencast(&self.client, &params, Some(&self.session_id)).await?;
        self.screencast_buffer = Some(buffer);
        self.screencast_task = Some(task);
        Ok(())
    }

    /// Stops an active CDP screencast and drains all buffered frames.
    pub async fn stop_screencast(
        &mut self,
    ) -> Result<Vec<crate::screencast::ScreencastFrame>, RuntimeError> {
        let _ = page::stop_screencast(&self.client, Some(&self.session_id)).await;
        if let Some(handle) = self.screencast_task.take() {
            handle.abort();
        }
        if let Some(buffer) = self.screencast_buffer.take() {
            Ok(buffer.lock().await.drain_all())
        } else {
            Ok(Vec::new())
        }
    }

    /// Waits for active finite CSS animations and transitions to finish, up to `max_ms`
    /// (capped at `10_000` ms). Returns `Ok(())` immediately when `max_ms == 0`.
    pub async fn wait_for_animations(&self, max_ms: u64) -> Result<(), RuntimeError> {
        if max_ms == 0 {
            return Ok(());
        }
        let expr = animation_wait_js(max_ms);
        let mut params = runtime::EvaluateParams::new(expr);
        params.await_promise = Some(true);
        params.return_by_value = Some(true);
        let res = runtime::evaluate(&self.client, &params, Some(&self.session_id)).await?;
        if let Some(exc) = res.exception_details {
            return Err(RuntimeError::JavaScript(exc.text));
        }
        Ok(())
    }

    /// Evaluates a JS expression and returns its string value.
    pub async fn eval_string(&self, expression: &str) -> Result<String, RuntimeError> {
        let mut params = runtime::EvaluateParams::new(expression);
        params.return_by_value = Some(true);
        let res = runtime::evaluate(&self.client, &params, Some(&self.session_id)).await?;
        if let Some(exc) = res.exception_details {
            return Err(RuntimeError::JavaScript(exc.text));
        }
        Ok(res
            .result
            .value
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default())
    }

    /// Imports cookies (and `localStorage` for the current origin if matched)
    /// from a Playwright-compatible [`crate::StorageState`].
    pub async fn import_storage_state(
        &self,
        state: &crate::StorageState,
    ) -> Result<(), RuntimeError> {
        if !state.cookies.is_empty() {
            let params: Vec<network::CookieParam> = state
                .cookies
                .iter()
                .map(crate::StorageCookie::to_cookie_param)
                .collect();
            network::set_cookies(&self.client, params, Some(&self.session_id)).await?;
        }
        if !state.origins.is_empty() {
            let current_origin = self.eval_string("window.location.origin").await?;
            if let Some(origin_data) = state.origins.iter().find(|o| o.origin == current_origin) {
                for entry in &origin_data.local_storage {
                    let k = serde_json::to_string(&entry.name).unwrap_or_default();
                    let v = serde_json::to_string(&entry.value).unwrap_or_default();
                    let expr = format!("localStorage.setItem({k}, {v}); 'ok'");
                    let _ = self.eval_string(&expr).await?;
                }
            }
        }
        Ok(())
    }

    /// Exports all browser cookies and the current origin's `localStorage`
    /// in Playwright-compatible [`crate::StorageState`] format.
    pub async fn export_storage_state(&self) -> Result<crate::StorageState, RuntimeError> {
        let cookies = network::get_all_cookies(&self.client, Some(&self.session_id))
            .await?
            .into_iter()
            .map(crate::StorageCookie::from)
            .collect();
        let origin = self.eval_string("window.location.origin").await?;
        let mut origins = Vec::new();
        if origin != "null" && !origin.is_empty() {
            let raw = self
                .eval_string(
                    "JSON.stringify(Object.keys(localStorage).map(k => ({ name: k, value: localStorage.getItem(k) ?? '' })))",
                )
                .await?;
            let local_storage: Vec<crate::LocalStorageEntry> =
                serde_json::from_str(&raw).unwrap_or_default();
            if !local_storage.is_empty() {
                origins.push(crate::OriginStorage {
                    origin,
                    local_storage,
                });
            }
        }
        Ok(crate::StorageState { cookies, origins })
    }

    /// Gracefully closes the target, CDP connection, and Chromium process.
    pub async fn close(mut self) -> Result<(), RuntimeError> {
        if let Some(handle) = self.screencast_task.take() {
            handle.abort();
        }
        if let Some(handle) = self.telemetry_task.take() {
            handle.abort();
        }
        let _ = target::close_target(&self.client, &self.target_id).await;
        let _ = self.client.close().await;
        self.process.close().await?;
        Ok(())
    }

    async fn resolve_ref(&self, ref_id: &str) -> Result<String, RuntimeError> {
        let inner_ref = validate_ref_snapshot(ref_id, self.last_snapshot_id.as_deref())?;
        let snap = self
            .last_snapshot
            .as_ref()
            .ok_or_else(|| RuntimeError::UnknownRef(inner_ref.to_string()))?;
        let key = ElementRef::new(inner_ref);
        let node = snap
            .get_node(&key)
            .ok_or_else(|| RuntimeError::UnknownRef(inner_ref.to_string()))?;
        let resolved = dom::resolve_node(
            &self.client,
            &dom::ResolveNodeParams {
                backend_node_id: Some(BackendNodeId::new(node.target.backend_node_id)),
                ..dom::ResolveNodeParams::default()
            },
            Some(&self.session_id),
        )
        .await?;
        resolved.object.object_id.ok_or_else(|| {
            RuntimeError::ResolveFailed(ref_id.to_string(), "missing objectId".into())
        })
    }

    async fn call_on_object(
        &self,
        object_id: &str,
        function_declaration: &str,
        arguments: Option<Vec<runtime::CallArgument>>,
    ) -> Result<(), RuntimeError> {
        let params = runtime::CallFunctionOnParams {
            function_declaration: function_declaration.to_string(),
            object_id: Some(object_id.to_string()),
            arguments,
            return_by_value: Some(true),
            user_gesture: Some(true),
            ..runtime::CallFunctionOnParams::default()
        };
        let res = runtime::call_function_on(&self.client, &params, Some(&self.session_id)).await?;
        if let Some(exc) = res.exception_details {
            return Err(RuntimeError::JavaScript(exc.text));
        }
        Ok(())
    }
}

/// [`ActionBackend`] implementation backed by a live [`LiveBrowser`] instance.
#[derive(Debug, Clone)]
pub struct CdpActionBackend {
    browser: Arc<Mutex<LiveBrowser>>,
}

impl CdpActionBackend {
    /// Creates a new [`CdpActionBackend`] wrapping a shared [`LiveBrowser`].
    pub fn new(browser: Arc<Mutex<LiveBrowser>>) -> Self {
        Self { browser }
    }
}

#[async_trait]
impl ActionBackend for CdpActionBackend {
    async fn current_url(&self) -> Result<String, ActionError> {
        self.browser
            .lock()
            .await
            .current_url()
            .await
            .map_err(|e| ActionError::Backend {
                message: e.to_string(),
            })
    }

    async fn snapshot(&self) -> Result<SemanticSnapshot, ActionError> {
        self.browser
            .lock()
            .await
            .snapshot()
            .await
            .map_err(|e| ActionError::Backend {
                message: e.to_string(),
            })
    }

    async fn probe_element(&self, ref_id: &ElementRef) -> Result<ElementProbe, ActionError> {
        self.browser.lock().await.probe_element(ref_id).await
    }

    async fn perform_action(&self, action: &ActionKind) -> Result<(), ActionError> {
        let mut browser = self.browser.lock().await;
        let res = match action {
            ActionKind::Navigate { url } => browser.navigate(url).await.map(|_| ()),
            ActionKind::Click { ref_id } => browser.click(ref_id.as_str()).await,
            ActionKind::Fill { ref_id, value }
            | ActionKind::Type {
                ref_id,
                text: value,
                ..
            } => browser.fill(ref_id.as_str(), value).await,
            ActionKind::Hover { ref_id } => browser.hover(ref_id.as_str()).await,
            ActionKind::WaitFor { .. } => Ok(()),
            other => {
                return Err(ActionError::Backend {
                    message: format!("unsupported live CDP action: {}", other.name()),
                });
            }
        };
        res.map_err(|e| ActionError::Backend {
            message: e.to_string(),
        })
    }

    async fn drain_console_errors(&self) -> Result<Vec<String>, ActionError> {
        let snap = self.browser.lock().await.drain_telemetry().await;
        let mut errors: Vec<String> = snap
            .console
            .into_iter()
            .filter(|c| c.level == ConsoleLevel::Error)
            .map(|c| c.text)
            .collect();
        errors.extend(snap.exceptions.into_iter().map(|e| e.message));
        Ok(errors)
    }

    async fn drain_failed_requests(&self) -> Result<Vec<FailedRequest>, ActionError> {
        let snap = self.browser.lock().await.drain_telemetry().await;
        Ok(snap
            .network
            .into_iter()
            .filter(|n| n.failed || n.status.is_some_and(|s| s >= 400))
            .map(|n| FailedRequest {
                method: Some(n.method),
                url: n.url,
                status: n.status,
                reason: n
                    .error_text
                    .unwrap_or_else(|| "http error or failed request".to_string()),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_ax_node(
        node_id: &str,
        parent_id: Option<&str>,
        role: &str,
        ignored: bool,
    ) -> accessibility::AxNode {
        accessibility::AxNode {
            node_id: node_id.to_string(),
            ignored,
            role: Some(accessibility::AxValue {
                value_type: "role".to_string(),
                value: Some(serde_json::Value::String(role.to_string())),
            }),
            chrome_role: None,
            name: None,
            description: None,
            value: None,
            properties: None,
            parent_id: parent_id.map(str::to_string),
            child_ids: None,
            backend_dom_node_id: None,
            frame_id: None,
        }
    }

    #[test]
    fn order_ax_nodes_dfs_skips_non_structural_ancestors_and_fixes_out_of_order_children() {
        let mut root = make_ax_node("root", None, "RootWebArea", false);
        root.child_ids = Some(vec!["main".to_string()]);
        let mut main = make_ax_node("main", Some("root"), "main", false);
        main.child_ids = Some(vec!["stat".to_string(), "search_form".to_string()]);
        let mut stat = make_ax_node("stat", Some("main"), "region", false);
        stat.child_ids = Some(vec!["counter".to_string()]);
        let search_form = make_ax_node("search_form", Some("main"), "form", false);
        // Intentionally serialized AFTER `search_form` even though its parent is `stat`.
        let counter = make_ax_node("counter", Some("stat"), "StaticText", false);

        let nodes = vec![root, main, stat, search_form, counter];
        let ordered = order_ax_nodes_dfs(&nodes);
        let ids: Vec<(&str, usize)> = ordered
            .iter()
            .map(|&(idx, depth)| (nodes[idx].node_id.as_str(), depth))
            .collect();

        assert_eq!(
            ids,
            vec![
                ("root", 0),
                ("main", 0),
                ("stat", 1),
                ("counter", 2),
                ("search_form", 1),
            ]
        );
    }

    #[test]
    fn order_ax_nodes_dfs_skips_document_generic_and_ignored_ancestors() {
        let nodes = vec![
            make_ax_node("root", None, "RootWebArea", false),
            make_ax_node("main", Some("root"), "main", false),
            make_ax_node("wrap", Some("main"), "generic", false),
            make_ax_node("ign", Some("wrap"), "region", true),
            make_ax_node("card", Some("ign"), "region", false),
            make_ax_node("link", Some("card"), "link", false),
        ];

        let ordered = order_ax_nodes_dfs(&nodes);
        let depths: Vec<usize> = ordered.into_iter().map(|(_, d)| d).collect();
        assert_eq!(depths, vec![0, 0, 1, 1, 1, 2]);
    }

    #[test]
    fn nav_tracker_records_document_redirects_and_final_status() {
        let mut tracker = NavTracker::default();
        tracker.record_event(
            "Network.requestWillBeSent",
            &serde_json::json!({
                "type": "Document",
                "redirectResponse": { "status": 302, "url": "http://localhost/old" }
            }),
        );
        // Non-document subresource should be ignored.
        tracker.record_event(
            "Network.responseReceived",
            &serde_json::json!({
                "type": "XHR",
                "response": { "status": 404 }
            }),
        );
        tracker.record_event(
            "Network.responseReceived",
            &serde_json::json!({
                "type": "Document",
                "response": { "status": 200 }
            }),
        );

        assert_eq!(tracker.http_status, Some(200));
        assert_eq!(
            tracker.redirects,
            vec![RedirectHop {
                status: Some(302),
                url: "http://localhost/old".to_string(),
            }]
        );
    }

    #[test]
    fn unknown_ref_error_mentions_stale_reload_and_snapshot() {
        let err = RuntimeError::UnknownRef("e42".to_string());
        let msg = err.to_string();
        assert!(msg.contains("e42"), "message should include ref id: {msg}");
        assert!(
            msg.contains("stale"),
            "message should mention stale refs: {msg}"
        );
        assert!(
            msg.contains("reload"),
            "message should mention reload invalidation: {msg}"
        );
        assert!(
            msg.contains("vector_snapshot"),
            "message should instruct caller to run vector_snapshot: {msg}"
        );
    }

    #[test]
    fn parse_scoped_ref_handles_plain_and_scoped_refs() {
        assert_eq!(parse_scoped_ref("@e5"), (None, "@e5"));
        assert_eq!(parse_scoped_ref("e5"), (None, "e5"));
        assert_eq!(parse_scoped_ref("snap-123:@e5"), (Some("snap-123"), "@e5"));
        assert_eq!(
            parse_scoped_ref("550e8400-e29b-41d4-a716-446655440000:e9"),
            (Some("550e8400-e29b-41d4-a716-446655440000"), "e9")
        );
        // Empty snapshot ID or empty ref falls back to plain ref.
        assert_eq!(parse_scoped_ref(":@e5"), (None, ":@e5"));
        assert_eq!(parse_scoped_ref("snap-123:"), (None, "snap-123:"));
    }

    #[test]
    fn validate_ref_snapshot_detects_mismatch_and_missing_snapshot() {
        let err = validate_ref_snapshot("old-snap:@e5", Some("new-snap"));
        assert!(err.is_err(), "mismatched snapshot id should error");
        if let Err(RuntimeError::StaleSnapshotRef {
            ref_id,
            supplied,
            expected,
        }) = err
        {
            assert_eq!(ref_id, "@e5");
            assert_eq!(supplied, "old-snap");
            assert_eq!(expected, "new-snap");
            let msg = RuntimeError::StaleSnapshotRef {
                ref_id,
                supplied,
                expected,
            }
            .to_string();
            assert!(msg.contains("old-snap"), "msg: {msg}");
            assert!(msg.contains("new-snap"), "msg: {msg}");
            assert!(msg.contains("vector_snapshot"), "msg: {msg}");
        } else {
            panic!("expected StaleSnapshotRef");
        }

        let err_none = validate_ref_snapshot("old-snap:@e5", None);
        assert!(
            matches!(
                err_none,
                Err(RuntimeError::StaleSnapshotRef { ref expected, .. }) if expected == "<none>"
            ),
            "expected StaleSnapshotRef with <none> when no snapshot is active"
        );
    }

    #[test]
    fn validate_ref_snapshot_allows_matching_and_plain_refs() {
        assert_eq!(
            validate_ref_snapshot("snap-1:@e5", Some("snap-1")).ok(),
            Some("@e5")
        );
        assert_eq!(
            validate_ref_snapshot("@e5", Some("snap-1")).ok(),
            Some("@e5")
        );
        assert_eq!(validate_ref_snapshot("@e5", None).ok(), Some("@e5"));
    }

    #[test]
    fn animation_wait_js_uses_get_animations_and_filters_infinite() {
        let js = animation_wait_js(350);
        assert!(
            js.contains("document.getAnimations({ subtree: true })"),
            "missing getAnimations({{ subtree: true }}): {js}"
        );
        assert!(
            js.contains("playState !== 'running'"),
            "missing running-state filter: {js}"
        );
        assert!(
            js.contains("timing.iterations !== Infinity"),
            "missing infinite iterations filter: {js}"
        );
        assert!(
            js.contains("Number.isFinite(timing.endTime)"),
            "missing finite endTime check: {js}"
        );
        assert!(
            js.contains("Promise.allSettled"),
            "should settle all animations without rejecting: {js}"
        );
        assert!(
            js.contains("Promise.race"),
            "should race animations against timeout: {js}"
        );
        assert!(
            js.contains("setTimeout(resolve, 350)"),
            "missing expected timeout fallback: {js}"
        );
    }

    #[test]
    fn animation_wait_js_caps_timeout_at_max_ms() {
        let capped = animation_wait_js(60_000);
        assert!(
            capped.contains("setTimeout(resolve, 10000)"),
            "expected timeout capped at 10000ms: {capped}"
        );
        assert!(
            !capped.contains("60000"),
            "uncapped timeout should not appear: {capped}"
        );

        let zero = animation_wait_js(0);
        assert!(
            zero.contains("setTimeout(resolve, 0)"),
            "expected 0ms timeout preserved: {zero}"
        );
    }
}
