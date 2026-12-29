//! Deterministic action execution engine with Playwright-style actionability checks,
//! stability polling, retries, cancellation, and post-action semantic snapshot diffing.

pub mod checks;
pub mod error;
pub mod executor;
pub mod result;
pub mod spec;

pub use checks::{
    bbox_is_stable, check_actionability, ActionabilityReport, CheckPolicy, ElementProbe,
};
pub use error::ActionError;
pub use executor::{ActionBackend, ActionExecutor};
pub use result::{ActionResult, FailedRequest};
pub use spec::{
    ActionKind, ActionOptions, ActionRequest, DEFAULT_POLL_INTERVAL_MS, DEFAULT_SETTLE_MS,
    DEFAULT_STABILITY_FRAMES, DEFAULT_STABILITY_TOLERANCE_PX, DEFAULT_TIMEOUT_MS,
};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use tokio::sync::watch;
    use vector_dom::{
        BoundingBox, ElementRef, NodeChange, NodeState, NodeTarget, SemanticNode, SemanticRole,
        SemanticSnapshot,
    };

    use super::*;

    fn make_node(
        ref_str: &str,
        role: SemanticRole,
        name: &str,
        value: Option<&str>,
    ) -> SemanticNode {
        SemanticNode {
            ref_id: ElementRef::new(ref_str),
            role,
            name: name.to_string(),
            value: value.map(ToString::to_string),
            description: None,
            placeholder: None,
            label: None,
            test_id: None,
            tag_name: None,
            href: None,
            input_type: None,
            css_selector: None,
            state: NodeState::default(),
            bbox: Some(BoundingBox::new(10.0, 20.0, 120.0, 36.0)),
            target: NodeTarget {
                backend_node_id: 1,
                frame_id: "frame-1".to_string(),
                session_id: None,
            },
            depth: 0,
            attributes: BTreeMap::new(),
        }
    }

    fn make_snapshot(
        url: &str,
        title: &str,
        generation: u64,
        nodes: Vec<SemanticNode>,
    ) -> SemanticSnapshot {
        let ref_map = nodes
            .iter()
            .map(|n| (n.ref_id.clone(), n.target.clone()))
            .collect();
        SemanticSnapshot {
            url: url.to_string(),
            title: title.to_string(),
            frame_id: "frame-1".to_string(),
            generation,
            nodes,
            ref_map,
        }
    }

    #[derive(Debug, Default)]
    struct MockState {
        url: String,
        snapshots: VecDeque<SemanticSnapshot>,
        last_snapshot: Option<SemanticSnapshot>,
        probes: VecDeque<Result<ElementProbe, ActionError>>,
        default_probe: Option<Result<ElementProbe, ActionError>>,
        performed: Vec<ActionKind>,
        perform_error: Option<ActionError>,
        console_errors: Vec<String>,
        failed_requests: Vec<FailedRequest>,
        probe_calls: u32,
        settle_calls: u32,
    }

    #[derive(Debug, Clone)]
    struct MockBackend {
        state: Arc<Mutex<MockState>>,
    }

    impl MockBackend {
        fn new(initial: SemanticSnapshot) -> Self {
            let mut snapshots = VecDeque::new();
            snapshots.push_back(initial.clone());
            Self {
                state: Arc::new(Mutex::new(MockState {
                    url: initial.url.clone(),
                    snapshots,
                    last_snapshot: Some(initial),
                    default_probe: Some(Ok(ElementProbe::default())),
                    ..MockState::default()
                })),
            }
        }

        fn push_snapshot(&self, snap: SemanticSnapshot) {
            self.state.lock().unwrap().snapshots.push_back(snap);
        }

        fn push_probe(&self, probe: Result<ElementProbe, ActionError>) {
            self.state.lock().unwrap().probes.push_back(probe);
        }

        fn set_default_probe(&self, probe: Result<ElementProbe, ActionError>) {
            self.state.lock().unwrap().default_probe = Some(probe);
        }

        fn push_console_error(&self, err: impl Into<String>) {
            self.state.lock().unwrap().console_errors.push(err.into());
        }

        fn push_failed_request(&self, req: FailedRequest) {
            self.state.lock().unwrap().failed_requests.push(req);
        }

        fn performed_actions(&self) -> Vec<ActionKind> {
            self.state.lock().unwrap().performed.clone()
        }

        fn probe_calls(&self) -> u32 {
            self.state.lock().unwrap().probe_calls
        }

        fn settle_calls(&self) -> u32 {
            self.state.lock().unwrap().settle_calls
        }
    }

    #[async_trait]
    impl ActionBackend for MockBackend {
        async fn current_url(&self) -> Result<String, ActionError> {
            Ok(self.state.lock().unwrap().url.clone())
        }

        async fn snapshot(&self) -> Result<SemanticSnapshot, ActionError> {
            let mut state = self.state.lock().unwrap();
            if let Some(next) = state.snapshots.pop_front() {
                state.url.clone_from(&next.url);
                state.last_snapshot = Some(next.clone());
                return Ok(next);
            }
            state
                .last_snapshot
                .clone()
                .ok_or_else(|| ActionError::Backend {
                    message: "no snapshot configured".to_string(),
                })
        }

        async fn probe_element(&self, _ref_id: &ElementRef) -> Result<ElementProbe, ActionError> {
            let mut state = self.state.lock().unwrap();
            state.probe_calls += 1;
            if let Some(next) = state.probes.pop_front() {
                return next;
            }
            state
                .default_probe
                .clone()
                .unwrap_or_else(|| Ok(ElementProbe::default()))
        }

        async fn perform_action(&self, action: &ActionKind) -> Result<(), ActionError> {
            let mut state = self.state.lock().unwrap();
            if let Some(err) = state.perform_error.take() {
                return Err(err);
            }
            if let ActionKind::Navigate { url } = action {
                state.url.clone_from(url);
            }
            state.performed.push(action.clone());
            Ok(())
        }

        async fn drain_console_errors(&self) -> Result<Vec<String>, ActionError> {
            let mut state = self.state.lock().unwrap();
            Ok(std::mem::take(&mut state.console_errors))
        }

        async fn drain_failed_requests(&self) -> Result<Vec<FailedRequest>, ActionError> {
            let mut state = self.state.lock().unwrap();
            Ok(std::mem::take(&mut state.failed_requests))
        }

        async fn wait_for_settle(&self, _settle_ms: u64) -> Result<(), ActionError> {
            self.state.lock().unwrap().settle_calls += 1;
            Ok(())
        }
    }

    fn fast_options() -> ActionOptions {
        ActionOptions::default()
            .with_timeout_ms(200)
            .with_poll_interval_ms(5)
            .with_settle_ms(0)
            .with_stability_frames(2)
    }

    #[tokio::test]
    async fn click_succeeds_with_stability_and_diff() {
        let before = make_snapshot(
            "https://example.com",
            "Login",
            1,
            vec![make_node("@e1", SemanticRole::Button, "Sign in", None)],
        );
        let after = make_snapshot(
            "https://example.com/dashboard",
            "Dashboard",
            2,
            vec![make_node("@e2", SemanticRole::Heading, "Welcome", None)],
        );

        let backend = MockBackend::new(before);
        backend.push_snapshot(after);

        let executor = ActionExecutor::new(backend.clone());
        let req = ActionRequest::with_options(
            ActionKind::Click {
                ref_id: ElementRef::new("@e1"),
            },
            fast_options(),
        );

        let result = executor.execute(&req).await.unwrap();
        assert!(result.success);
        assert!(result.navigated());
        assert_eq!(result.url_before, "https://example.com");
        assert_eq!(result.url_after, "https://example.com/dashboard");
        assert_eq!(result.diff.from_generation, 1);
        assert_eq!(result.diff.to_generation, 2);
        assert_eq!(result.diff.added_count(), 1);
        assert_eq!(result.diff.removed_count(), 1);
        assert_eq!(
            result.diff.url_changed,
            Some((
                "https://example.com".to_string(),
                "https://example.com/dashboard".to_string()
            ))
        );

        let report = result.actionability.unwrap();
        assert!(report.is_actionable());
        assert_eq!(report.attempts, 2);
        assert_eq!(report.stability_samples, 2);
        assert_eq!(backend.settle_calls(), 1);
        assert_eq!(backend.performed_actions().len(), 1);
    }

    #[tokio::test]
    async fn fill_reports_value_change_in_diff() {
        let before = make_snapshot(
            "https://example.com/form",
            "Form",
            1,
            vec![make_node("@e1", SemanticRole::Textbox, "Email", Some(""))],
        );
        let after = make_snapshot(
            "https://example.com/form",
            "Form",
            2,
            vec![make_node(
                "@e1",
                SemanticRole::Textbox,
                "Email",
                Some("ada@example.com"),
            )],
        );

        let backend = MockBackend::new(before);
        backend.push_snapshot(after);

        let executor = ActionExecutor::new(backend);
        let req = ActionRequest::with_options(
            ActionKind::Fill {
                ref_id: ElementRef::new("@e1"),
                value: "ada@example.com".to_string(),
            },
            fast_options(),
        );

        let result = executor.execute(&req).await.unwrap();
        assert!(result.success);
        assert!(!result.navigated());
        assert_eq!(result.diff.changed_count(), 1);
        assert!(matches!(
            &result.diff.changes[0],
            NodeChange::Changed { ref_id, field, before, after }
                if ref_id.as_str() == "@e1"
                    && field == "value"
                    && before.is_empty()
                    && after == "ada@example.com"
        ));
    }

    #[tokio::test]
    async fn retries_when_obscured_until_overlay_clears() {
        let snap = make_snapshot(
            "https://example.com",
            "Modal",
            1,
            vec![make_node("@e1", SemanticRole::Button, "Save", None)],
        );
        let backend = MockBackend::new(snap);
        backend.push_probe(Ok(ElementProbe {
            hit_target_ok: false,
            obscured_by: Some("div.cookie-banner".to_string()),
            ..ElementProbe::default()
        }));
        backend.push_probe(Ok(ElementProbe {
            hit_target_ok: false,
            obscured_by: Some("div.cookie-banner".to_string()),
            ..ElementProbe::default()
        }));
        // Subsequent probes use default_probe (unobscured, same bbox).

        let executor = ActionExecutor::new(backend.clone());
        let req = ActionRequest::with_options(
            ActionKind::Click {
                ref_id: ElementRef::new("@e1"),
            },
            fast_options(),
        );

        let result = executor.execute(&req).await.unwrap();
        assert!(result.success);
        let report = result.actionability.unwrap();
        assert!(report.is_actionable());
        assert!(report.unobscured);
        assert_eq!(report.attempts, 3);
        assert_eq!(backend.performed_actions().len(), 1);
    }

    #[tokio::test]
    async fn permanently_obscured_times_out_with_diagnostics() {
        let snap = make_snapshot(
            "https://example.com",
            "Blocked",
            1,
            vec![make_node("@e1", SemanticRole::Button, "Submit", None)],
        );
        let backend = MockBackend::new(snap);
        backend.set_default_probe(Ok(ElementProbe {
            hit_target_ok: false,
            obscured_by: Some("div.loading-backdrop".to_string()),
            ..ElementProbe::default()
        }));

        let executor = ActionExecutor::new(backend.clone());
        let req = ActionRequest::with_options(
            ActionKind::Click {
                ref_id: ElementRef::new("@e1"),
            },
            fast_options().with_timeout_ms(40).with_poll_interval_ms(5),
        );

        let err = executor.execute(&req).await.unwrap_err();
        match err {
            ActionError::Timeout {
                action,
                ref_id,
                timeout_ms,
                attempts,
                last_reason,
            } => {
                assert_eq!(action, "click");
                assert_eq!(ref_id, Some(ElementRef::new("@e1")));
                assert_eq!(timeout_ms, 40);
                assert!(attempts >= 2);
                assert!(last_reason.contains("div.loading-backdrop"));
            }
            other => panic!("expected Timeout, got {other:?}"),
        }
        assert!(backend.performed_actions().is_empty());
    }

    #[tokio::test]
    async fn retries_when_disabled_until_enabled() {
        let snap = make_snapshot(
            "https://example.com",
            "Form",
            1,
            vec![make_node("@e1", SemanticRole::Button, "Continue", None)],
        );
        let backend = MockBackend::new(snap);
        backend.push_probe(Ok(ElementProbe {
            enabled: false,
            ..ElementProbe::default()
        }));
        backend.push_probe(Ok(ElementProbe {
            enabled: false,
            ..ElementProbe::default()
        }));

        let executor = ActionExecutor::new(backend);
        let req = ActionRequest::with_options(
            ActionKind::Click {
                ref_id: ElementRef::new("@e1"),
            },
            fast_options().with_stability_frames(1),
        );

        let result = executor.execute(&req).await.unwrap();
        let report = result.actionability.unwrap();
        assert!(report.enabled);
        assert_eq!(report.attempts, 3);
    }

    #[tokio::test]
    async fn retries_unstable_bbox_until_layout_settles() {
        let snap = make_snapshot(
            "https://example.com",
            "Animated",
            1,
            vec![make_node("@e1", SemanticRole::Button, "Buy", None)],
        );
        let backend = MockBackend::new(snap);
        backend.push_probe(Ok(ElementProbe {
            bbox: Some(BoundingBox::new(10.0, 100.0, 100.0, 32.0)),
            ..ElementProbe::default()
        }));
        backend.push_probe(Ok(ElementProbe {
            bbox: Some(BoundingBox::new(10.0, 120.0, 100.0, 32.0)),
            ..ElementProbe::default()
        }));
        backend.push_probe(Ok(ElementProbe {
            bbox: Some(BoundingBox::new(10.0, 140.0, 100.0, 32.0)),
            ..ElementProbe::default()
        }));
        backend.push_probe(Ok(ElementProbe {
            bbox: Some(BoundingBox::new(10.0, 140.2, 100.0, 32.0)),
            ..ElementProbe::default()
        }));

        let executor = ActionExecutor::new(backend);
        let req = ActionRequest::with_options(
            ActionKind::Click {
                ref_id: ElementRef::new("@e1"),
            },
            fast_options().with_stability_frames(2),
        );

        let result = executor.execute(&req).await.unwrap();
        let report = result.actionability.unwrap();
        assert!(report.bbox_stable);
        assert_eq!(report.attempts, 4);
        assert_eq!(report.stability_samples, 2);
    }

    #[tokio::test]
    async fn permanently_unstable_bbox_times_out() {
        let snap = make_snapshot(
            "https://example.com",
            "Jitter",
            1,
            vec![make_node("@e1", SemanticRole::Button, "Catch me", None)],
        );
        let backend = MockBackend::new(snap);
        for i in 0..20 {
            backend.push_probe(Ok(ElementProbe {
                bbox: Some(BoundingBox::new(f64::from(i) * 15.0, 20.0, 100.0, 32.0)),
                ..ElementProbe::default()
            }));
        }

        let executor = ActionExecutor::new(backend);
        let req = ActionRequest::with_options(
            ActionKind::Click {
                ref_id: ElementRef::new("@e1"),
            },
            fast_options()
                .with_timeout_ms(35)
                .with_poll_interval_ms(5)
                .with_stability_frames(2),
        );

        let err = executor.execute(&req).await.unwrap_err();
        assert!(matches!(
            err,
            ActionError::Timeout { last_reason, .. } if last_reason.contains("unstable")
        ));
    }

    #[tokio::test]
    async fn force_bypasses_obscured_and_disabled_but_not_detached() {
        let snap = make_snapshot(
            "https://example.com",
            "Force",
            1,
            vec![make_node("@e1", SemanticRole::Button, "Force me", None)],
        );
        let backend = MockBackend::new(snap);
        backend.set_default_probe(Ok(ElementProbe {
            attached: true,
            visible: false,
            enabled: false,
            hit_target_ok: false,
            obscured_by: Some("modal".to_string()),
            ..ElementProbe::default()
        }));

        let executor = ActionExecutor::new(backend.clone());
        let req = ActionRequest::with_options(
            ActionKind::Click {
                ref_id: ElementRef::new("@e1"),
            },
            fast_options().with_force(true),
        );

        let result = executor.execute(&req).await.unwrap();
        let report = result.actionability.unwrap();
        assert!(report.forced);
        assert!(report.is_actionable());
        assert_eq!(report.attempts, 1);

        // Detached elements still fail even with force=true.
        backend.set_default_probe(Ok(ElementProbe {
            attached: false,
            ..ElementProbe::default()
        }));
        let err = executor
            .execute(&req.clone().timeout(25))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            ActionError::Timeout { last_reason, .. } if last_reason.contains("detached")
        ));
    }

    #[tokio::test]
    async fn unknown_ref_fails_immediately_without_retrying() {
        let snap = make_snapshot("https://example.com", "Empty", 1, vec![]);
        let backend = MockBackend::new(snap);
        backend.set_default_probe(Err(ActionError::UnknownRef {
            ref_id: ElementRef::new("@e99"),
        }));

        let executor = ActionExecutor::new(backend.clone());
        let req = ActionRequest::with_options(
            ActionKind::Click {
                ref_id: ElementRef::new("@e99"),
            },
            fast_options(),
        );

        let err = executor.execute(&req).await.unwrap_err();
        assert_eq!(
            err,
            ActionError::UnknownRef {
                ref_id: ElementRef::new("@e99")
            }
        );
        assert_eq!(backend.probe_calls(), 1);
    }

    #[tokio::test]
    async fn cancelled_action_returns_aborted() {
        let snap = make_snapshot(
            "https://example.com",
            "Cancel",
            1,
            vec![make_node("@e1", SemanticRole::Button, "Go", None)],
        );
        let backend = MockBackend::new(snap);
        let executor = ActionExecutor::new(backend);
        let (_tx, rx) = watch::channel(true);

        let req = ActionRequest::new(ActionKind::Click {
            ref_id: ElementRef::new("@e1"),
        });
        let err = executor.execute_with_cancel(&req, rx).await.unwrap_err();
        assert!(matches!(err, ActionError::Aborted { .. }));
    }

    #[tokio::test]
    async fn navigate_collects_console_errors_and_failed_requests() {
        let before = make_snapshot("https://example.com/", "Home", 1, vec![]);
        let after = make_snapshot("https://example.com/broken", "Error", 2, vec![]);
        let backend = MockBackend::new(before);
        backend.push_snapshot(after);
        backend.push_console_error("TypeError: Cannot read properties of undefined");
        backend.push_failed_request(FailedRequest {
            url: "https://example.com/api/data".to_string(),
            method: Some("GET".to_string()),
            status: Some(500),
            reason: "HTTP 500".to_string(),
        });

        let executor = ActionExecutor::new(backend);
        let req = ActionRequest::with_options(
            ActionKind::Navigate {
                url: "https://example.com/broken".to_string(),
            },
            fast_options(),
        );

        let result = executor.execute(&req).await.unwrap();
        assert!(result.success);
        assert!(result.navigated());
        assert!(result.has_errors());
        assert_eq!(result.console_errors.len(), 1);
        assert_eq!(result.failed_requests.len(), 1);
        assert!(result.actionability.is_none());
        assert!(result.format_summary().contains("console_errors: 1"));
    }

    #[tokio::test]
    async fn wait_for_polls_until_text_appears() {
        let s1 = make_snapshot("https://example.com", "Loading", 1, vec![]);
        let s2 = make_snapshot("https://example.com", "Loading...", 2, vec![]);
        let s3 = make_snapshot(
            "https://example.com",
            "Done",
            3,
            vec![make_node(
                "@e1",
                SemanticRole::Status,
                "Saved successfully",
                None,
            )],
        );

        let backend = MockBackend::new(s1);
        backend.push_snapshot(s2);
        backend.push_snapshot(s3);

        let executor = ActionExecutor::new(backend);
        let req = ActionRequest::with_options(
            ActionKind::WaitFor {
                ref_id: Some(ElementRef::new("@e1")),
                text: Some("Saved".to_string()),
                url_contains: None,
            },
            fast_options(),
        );

        let result = executor.execute(&req).await.unwrap();
        assert!(result.success);
    }

    #[tokio::test]
    async fn invalid_requests_are_rejected_early() {
        let snap = make_snapshot("https://example.com", "Home", 1, vec![]);
        let executor = ActionExecutor::new(MockBackend::new(snap));

        let empty_nav = ActionRequest::new(ActionKind::Navigate {
            url: "   ".to_string(),
        });
        assert!(matches!(
            executor.execute(&empty_nav).await.unwrap_err(),
            ActionError::InvalidRequest { .. }
        ));

        let empty_wait = ActionRequest::new(ActionKind::WaitFor {
            ref_id: None,
            text: None,
            url_contains: None,
        });
        assert!(matches!(
            executor.execute(&empty_wait).await.unwrap_err(),
            ActionError::InvalidRequest { .. }
        ));
    }

    #[test]
    fn action_request_and_result_serde_roundtrip() {
        let req = ActionRequest::with_options(
            ActionKind::Fill {
                ref_id: ElementRef::new("@e3"),
                value: "hello".to_string(),
            },
            fast_options(),
        );
        let json = serde_json::to_string(&req).unwrap();
        let decoded: ActionRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(req, decoded);

        let s1 = make_snapshot("https://a.test", "A", 1, vec![]);
        let s2 = make_snapshot("https://b.test", "B", 2, vec![]);
        let result = ActionResult {
            success: true,
            duration_ms: 42,
            url_before: "https://a.test".to_string(),
            url_after: "https://b.test".to_string(),
            diff: vector_dom::diff_snapshots(&s1, &s2),
            console_errors: vec![],
            failed_requests: vec![],
            actionability: None,
        };
        let rjson = serde_json::to_string(&result).unwrap();
        let rdecoded: ActionResult = serde_json::from_str(&rjson).unwrap();
        assert_eq!(result, rdecoded);
    }
}
