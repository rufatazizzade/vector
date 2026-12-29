//! Live Chromium runtime wired through `vector-browser`, `vector-cdp`, and `vector-dom`.

use std::time::Duration;

use thiserror::Error;
use tracing::{debug, info};
use vector_browser::{BrowserError, BrowserProcess, LaunchConfig};
use vector_cdp::domains::{accessibility, dom, page, runtime, target};
use vector_cdp::{BackendNodeId, CdpClient, CdpError, SessionId, TargetId};
use vector_dom::{
    format_snapshot, ElementRef, NodeState, RawNodeInput, SemanticSnapshot, SnapshotBuilder,
    SnapshotBuilderConfig,
};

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
    #[error("unknown element ref '{0}'; run snapshot first")]
    UnknownRef(String),
    /// Target element could not be resolved to a live DOM object.
    #[error("failed to resolve element ref '{0}': {1}")]
    ResolveFailed(String, String),
    /// JavaScript evaluation returned an exception.
    #[error("javascript error: {0}")]
    JavaScript(String),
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
        accessibility::enable(&client, Some(&session_id)).await?;
        runtime::enable(&client, Some(&session_id)).await?;

        Ok(Self {
            process,
            client,
            target_id,
            session_id,
            generation: 0,
            last_snapshot: None,
        })
    }

    /// Launches Chromium with default headless configuration.
    pub async fn launch_headless() -> Result<Self, RuntimeError> {
        Self::launch(LaunchConfig::default()).await
    }

    /// Navigates the active page to `url` and waits briefly for document readiness.
    pub async fn navigate(&mut self, url: &str) -> Result<String, RuntimeError> {
        debug!(url = %url, "navigating page");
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

        // Poll document.readyState until interactive/complete (bounded).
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

    /// Returns the current page URL.
    pub async fn current_url(&self) -> Result<String, RuntimeError> {
        self.eval_string("window.location.href").await
    }

    /// Returns the current page title.
    pub async fn title(&self) -> Result<String, RuntimeError> {
        self.eval_string("document.title").await
    }

    /// Captures a semantic snapshot from Chrome's live accessibility tree.
    pub async fn snapshot(&mut self) -> Result<SemanticSnapshot, RuntimeError> {
        let url = self.current_url().await?;
        let title = self.title().await?;
        let ax = accessibility::get_full_ax_tree(
            &self.client,
            &accessibility::GetFullAxTreeParams::default(),
            Some(&self.session_id),
        )
        .await?;

        self.generation = self.generation.saturating_add(1);
        let frame_id = self.target_id.as_str().to_string();
        let session_str = self.session_id.as_str().to_string();

        let raw_nodes: Vec<RawNodeInput> = ax
            .nodes
            .into_iter()
            .filter_map(|node| {
                let backend_node_id = node.backend_dom_node_id?.as_i64();
                let role_str = node
                    .role
                    .as_ref()
                    .and_then(|v| v.value.as_ref())
                    .and_then(|v| v.as_str())
                    .unwrap_or("generic")
                    .to_string();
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
                if let Some(props) = node.properties {
                    for prop in props {
                        let b = prop
                            .value
                            .value
                            .as_ref()
                            .and_then(serde_json::Value::as_bool);
                        match prop.name.as_str() {
                            "disabled" => disabled = b.unwrap_or(false),
                            "focused" => focused = b.unwrap_or(false),
                            "checked" => {
                                checked = prop.value.value.as_ref().and_then(|v| match v {
                                    serde_json::Value::Bool(flag) => Some(*flag),
                                    serde_json::Value::String(s) if s == "true" => Some(true),
                                    serde_json::Value::String(s) if s == "false" => Some(false),
                                    _ => None,
                                });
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
                        ..NodeState::default()
                    },
                    ignored: node.ignored,
                    visible: true,
                    opacity: Some(1.0),
                    ..RawNodeInput::default()
                })
            })
            .collect();

        let mut builder = SnapshotBuilder::new(url, title, &frame_id)
            .with_generation(self.generation)
            .with_config(SnapshotBuilderConfig::default());
        builder.extend_nodes(raw_nodes);
        let snap = builder.build();
        self.last_snapshot = Some(snap.clone());
        Ok(snap)
    }

    /// Captures and formats a compact LLM-friendly semantic snapshot string.
    pub async fn snapshot_text(&mut self) -> Result<String, RuntimeError> {
        let snap = self.snapshot().await?;
        Ok(format_snapshot(&snap))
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

    /// Gracefully closes the target, CDP connection, and Chromium process.
    pub async fn close(mut self) -> Result<(), RuntimeError> {
        let _ = target::close_target(&self.client, &self.target_id).await;
        let _ = self.client.close().await;
        self.process.close().await?;
        Ok(())
    }

    async fn resolve_ref(&self, ref_id: &str) -> Result<String, RuntimeError> {
        let snap = self
            .last_snapshot
            .as_ref()
            .ok_or_else(|| RuntimeError::UnknownRef(ref_id.to_string()))?;
        let key = ElementRef::new(ref_id);
        let node = snap
            .get_node(&key)
            .ok_or_else(|| RuntimeError::UnknownRef(ref_id.to_string()))?;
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
