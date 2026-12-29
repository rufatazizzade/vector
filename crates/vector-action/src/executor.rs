//! Async action backend trait and retry-loop executor.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::sync::watch;
use tracing::{debug, trace, warn};
use vector_dom::{diff_snapshots, BoundingBox, ElementRef, SemanticSnapshot, SnapshotDiff};

use crate::checks::{
    bbox_is_stable, check_actionability, ActionabilityReport, CheckPolicy, ElementProbe,
};
use crate::error::ActionError;
use crate::result::{ActionResult, FailedRequest};
use crate::spec::{ActionKind, ActionOptions, ActionRequest};

/// Backend interface allowing [`ActionExecutor`] to run against real CDP sessions
/// or deterministic mocks in unit tests.
#[async_trait]
pub trait ActionBackend: Send + Sync {
    /// Returns the current page URL.
    async fn current_url(&self) -> Result<String, ActionError>;

    /// Captures a point-in-time semantic snapshot of the page.
    async fn snapshot(&self) -> Result<SemanticSnapshot, ActionError>;

    /// Probes the live DOM/layout actionability state of `ref_id`.
    async fn probe_element(&self, ref_id: &ElementRef) -> Result<ElementProbe, ActionError>;

    /// Dispatches the concrete browser action.
    async fn perform_action(&self, action: &ActionKind) -> Result<(), ActionError>;

    /// Drains any console errors emitted since the previous drain.
    async fn drain_console_errors(&self) -> Result<Vec<String>, ActionError>;

    /// Drains any failed network requests recorded since the previous drain.
    async fn drain_failed_requests(&self) -> Result<Vec<FailedRequest>, ActionError>;

    /// Waits for DOM/network settlement after dispatching an action.
    async fn wait_for_settle(&self, settle_ms: u64) -> Result<(), ActionError> {
        if settle_ms > 0 {
            tokio::time::sleep(Duration::from_millis(settle_ms)).await;
        }
        Ok(())
    }
}

/// Executes [`ActionRequest`]s with actionability retries, bounding-box stability polling,
/// settlement waiting, and post-action snapshot diffing.
#[derive(Debug)]
pub struct ActionExecutor<B> {
    backend: B,
}

impl<B> ActionExecutor<B>
where
    B: ActionBackend,
{
    /// Creates a new executor wrapping the provided backend.
    pub fn new(backend: B) -> Self {
        Self { backend }
    }

    /// Borrows the underlying backend.
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Consumes the executor and returns the underlying backend.
    pub fn into_backend(self) -> B {
        self.backend
    }

    /// Executes an [`ActionRequest`] to completion or timeout.
    pub async fn execute(&self, request: &ActionRequest) -> Result<ActionResult, ActionError> {
        let (_tx, rx) = watch::channel(false);
        self.execute_with_cancel(request, rx).await
    }

    /// Executes an [`ActionRequest`] while observing a cancellation signal.
    pub async fn execute_with_cancel(
        &self,
        request: &ActionRequest,
        cancel: watch::Receiver<bool>,
    ) -> Result<ActionResult, ActionError> {
        validate_request(request)?;
        check_cancelled(&cancel)?;

        let started = Instant::now();
        let options = &request.options;
        let deadline = started + Duration::from_millis(options.timeout_ms);

        debug!(
            action = request.action.name(),
            target = ?request.action.target_ref(),
            timeout_ms = options.timeout_ms,
            force = options.force,
            "starting action execution"
        );

        let before_snapshot = if options.capture_diff {
            Some(self.backend.snapshot().await?)
        } else {
            None
        };
        let url_before = match &before_snapshot {
            Some(snap) => snap.url.clone(),
            None => self.backend.current_url().await?,
        };

        let actionability = match &request.action {
            ActionKind::WaitFor {
                ref_id,
                text,
                url_contains,
            } => {
                self.wait_for_condition(
                    ref_id.as_ref(),
                    text.as_deref(),
                    url_contains.as_deref(),
                    options,
                    deadline,
                    &cancel,
                )
                .await?;
                None
            }
            action if action.requires_actionability() => {
                if let Some(ref_id) = action.target_ref() {
                    Some(
                        self.wait_until_actionable(ref_id, action, options, deadline, &cancel)
                            .await?,
                    )
                } else {
                    None
                }
            }
            _ => None,
        };

        check_cancelled(&cancel)?;
        self.backend.perform_action(&request.action).await?;
        self.backend.wait_for_settle(options.settle_ms).await?;

        let (url_after, diff) = if let Some(before) = before_snapshot {
            let after = self.backend.snapshot().await?;
            let url = after.url.clone();
            let d = diff_snapshots(&before, &after);
            (url, d)
        } else {
            let url = self.backend.current_url().await?;
            let url_changed = if url_before == url {
                None
            } else {
                Some((url_before.clone(), url.clone()))
            };
            let empty = SnapshotDiff {
                from_generation: 0,
                to_generation: 0,
                url_changed,
                title_changed: None,
                changes: Vec::new(),
            };
            (url, empty)
        };

        let console_errors = self.backend.drain_console_errors().await?;
        let failed_requests = self.backend.drain_failed_requests().await?;
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

        debug!(
            action = request.action.name(),
            duration_ms,
            console_errors = console_errors.len(),
            failed_requests = failed_requests.len(),
            diff_changes = diff.changes.len(),
            "finished action execution"
        );

        Ok(ActionResult {
            success: true,
            duration_ms,
            url_before,
            url_after,
            diff,
            console_errors,
            failed_requests,
            actionability,
        })
    }

    async fn wait_until_actionable(
        &self,
        ref_id: &ElementRef,
        action: &ActionKind,
        options: &ActionOptions,
        deadline: Instant,
        cancel: &watch::Receiver<bool>,
    ) -> Result<ActionabilityReport, ActionError> {
        let policy = CheckPolicy {
            force: options.force,
            require_enabled: action.requires_enabled(),
            require_hit_target: action.requires_hit_target(),
            stability_frames: options.stability_frames.max(1),
            stability_tolerance_px: options.stability_tolerance_px,
        };

        let mut attempts: u32 = 0;
        let mut prev_bbox: Option<BoundingBox> = None;
        let mut consecutive_stable: u32 = 0;

        loop {
            check_cancelled(cancel)?;
            attempts = attempts.saturating_add(1);

            let probe = self.backend.probe_element(ref_id).await?;

            consecutive_stable = match (prev_bbox, probe.bbox) {
                (Some(prev), Some(curr))
                    if !curr.is_zero_size()
                        && bbox_is_stable(prev, curr, policy.stability_tolerance_px) =>
                {
                    consecutive_stable.saturating_add(1)
                }
                (_, Some(curr)) if !curr.is_zero_size() => 1,
                _ => 0,
            };
            prev_bbox = probe.bbox;

            let (report, maybe_err) =
                check_actionability(ref_id, &probe, consecutive_stable, attempts, policy);

            match maybe_err {
                None => {
                    trace!(
                        ref_id = %ref_id,
                        attempts,
                        consecutive_stable,
                        force = policy.force,
                        "element became actionable"
                    );
                    return Ok(report);
                }
                Some(err) if err.is_retryable() => {
                    let last_reason = err.reason();
                    if !sleep_for_retry(deadline, options.poll_interval_ms).await {
                        warn!(
                            action = action.name(),
                            ref_id = %ref_id,
                            attempts,
                            last_reason = %last_reason,
                            "actionability polling timed out"
                        );
                        return Err(ActionError::Timeout {
                            action: action.name().to_string(),
                            ref_id: Some(ref_id.clone()),
                            timeout_ms: options.timeout_ms,
                            attempts,
                            last_reason,
                        });
                    }
                    trace!(
                        ref_id = %ref_id,
                        attempts,
                        reason = %last_reason,
                        "retrying actionability check"
                    );
                }
                Some(err) => return Err(err),
            }
        }
    }

    async fn wait_for_condition(
        &self,
        ref_id: Option<&ElementRef>,
        text: Option<&str>,
        url_contains: Option<&str>,
        options: &ActionOptions,
        deadline: Instant,
        cancel: &watch::Receiver<bool>,
    ) -> Result<(), ActionError> {
        let mut attempts: u32 = 0;

        loop {
            check_cancelled(cancel)?;
            attempts = attempts.saturating_add(1);

            let snapshot = self.backend.snapshot().await?;
            let mut missing = Vec::new();

            if let Some(target) = ref_id {
                if snapshot.get_node(target).is_none() {
                    missing.push(format!("ref {target} not present"));
                }
            }
            if let Some(needle) = text {
                let found = snapshot.nodes.iter().any(|n| {
                    n.name.contains(needle)
                        || n.value.as_deref().is_some_and(|v| v.contains(needle))
                }) || snapshot.title.contains(needle);
                if !found {
                    missing.push(format!("text '{needle}' not found"));
                }
            }
            if let Some(substr) = url_contains {
                if !snapshot.url.contains(substr) {
                    missing.push(format!(
                        "url '{}' does not contain '{substr}'",
                        snapshot.url
                    ));
                }
            }

            if missing.is_empty() {
                return Ok(());
            }

            let last_reason = missing.join("; ");
            if !sleep_for_retry(deadline, options.poll_interval_ms).await {
                return Err(ActionError::Timeout {
                    action: "wait_for".to_string(),
                    ref_id: ref_id.cloned(),
                    timeout_ms: options.timeout_ms,
                    attempts,
                    last_reason,
                });
            }
        }
    }
}

fn validate_request(request: &ActionRequest) -> Result<(), ActionError> {
    match &request.action {
        ActionKind::Navigate { url } if url.trim().is_empty() => Err(ActionError::InvalidRequest {
            reason: "navigate url must not be empty".to_string(),
        }),
        ActionKind::Press { key, .. } if key.trim().is_empty() => {
            Err(ActionError::InvalidRequest {
                reason: "press key must not be empty".to_string(),
            })
        }
        ActionKind::WaitFor {
            ref_id: None,
            text: None,
            url_contains: None,
        } => Err(ActionError::InvalidRequest {
            reason: "wait_for requires at least one of ref_id, text, or url_contains".to_string(),
        }),
        _ => Ok(()),
    }
}

fn check_cancelled(cancel: &watch::Receiver<bool>) -> Result<(), ActionError> {
    if *cancel.borrow() {
        Err(ActionError::Aborted {
            reason: "cancelled by caller".to_string(),
        })
    } else {
        Ok(())
    }
}

/// Sleeps up to `poll_interval_ms` without overshooting `deadline`.
/// Returns `false` if the deadline has already elapsed.
async fn sleep_for_retry(deadline: Instant, poll_interval_ms: u64) -> bool {
    let now = Instant::now();
    if now >= deadline {
        return false;
    }
    let remaining = deadline.saturating_duration_since(now);
    let interval = Duration::from_millis(poll_interval_ms);
    tokio::time::sleep(interval.min(remaining)).await;
    true
}
