//! AI-native agent runtime, LLM tool-calling abstractions, loop guards,
//! and heuristic locator self-healing for Vector.

pub mod audit;
pub mod error;
pub mod flake;
pub mod heal;
pub mod heal_evidence;
pub mod loop_guard;
pub mod openai;
pub mod playwright_json;
pub mod playwright_log;
pub mod provider;
pub mod runner;

pub use audit::{
    extract_origin, normalize_same_origin_url, AuditFinding, AuditFindingKind, AuditReport,
    AuditSeverity, AuditSummary,
};
pub use error::AgentError;
pub use flake::{diagnose_flake, FlakeCause, FlakeDiagnosis, FlakeSignals};
pub use heal::{
    format_unified_diff, heal_locator, propose_heals, BrokenLocator, HealPatch, HealProposal,
};
pub use heal_evidence::{HealEvidence, DEFAULT_AMBIGUITY_MARGIN};
pub use loop_guard::LoopGuard;
pub use openai::{OpenAiCompatibleConfig, OpenAiCompatibleProvider};
pub use playwright_json::parse_playwright_json;
pub use playwright_log::{parse_playwright_failures, ParsedFailure};
pub use provider::{
    default_browser_tools, LlmMessage, LlmProvider, LlmResponse, LlmRole, ToolCall, ToolDefinition,
};
pub use runner::{AgentConfig, AgentRunResult, AgentRunner, AgentStepLog, ToolExecutor};

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use serde_json::json;
    use vector_dom::{BoundingBox, PlaywrightLocator, RawNodeInput, SnapshotBuilder};

    use super::*;

    struct MockProvider {
        responses: Mutex<VecDeque<Result<LlmResponse, AgentError>>>,
        recorded_messages: Mutex<Vec<Vec<LlmMessage>>>,
    }

    impl MockProvider {
        fn new(responses: Vec<Result<LlmResponse, AgentError>>) -> Self {
            Self {
                responses: Mutex::new(VecDeque::from(responses)),
                recorded_messages: Mutex::new(Vec::new()),
            }
        }

        fn call_count(&self) -> usize {
            self.recorded_messages.lock().map_or(0, |m| m.len())
        }
    }

    #[async_trait]
    impl LlmProvider for MockProvider {
        fn name(&self) -> &'static str {
            "mock"
        }

        async fn complete(
            &self,
            messages: &[LlmMessage],
            _tools: &[ToolDefinition],
        ) -> Result<LlmResponse, AgentError> {
            if let Ok(mut recorded) = self.recorded_messages.lock() {
                recorded.push(messages.to_vec());
            }
            let next = self.responses.lock().ok().and_then(|mut q| q.pop_front());
            next.unwrap_or_else(|| Err(AgentError::Provider("no mock responses left".to_string())))
        }
    }

    struct MockExecutor {
        outcomes: Mutex<VecDeque<Result<String, AgentError>>>,
        executed_calls: Mutex<Vec<ToolCall>>,
    }

    impl MockExecutor {
        fn new(outcomes: Vec<Result<String, AgentError>>) -> Self {
            Self {
                outcomes: Mutex::new(VecDeque::from(outcomes)),
                executed_calls: Mutex::new(Vec::new()),
            }
        }

        fn executed_names(&self) -> Vec<String> {
            self.executed_calls
                .lock()
                .map_or_default(|calls| calls.iter().map(|c| c.name.clone()).collect())
        }
    }

    #[async_trait]
    impl ToolExecutor for MockExecutor {
        async fn execute(&self, call: &ToolCall) -> Result<String, AgentError> {
            if let Ok(mut calls) = self.executed_calls.lock() {
                calls.push(call.clone());
            }
            let next = self.outcomes.lock().ok().and_then(|mut q| q.pop_front());
            next.unwrap_or_else(|| Ok(format!("ok: {}", call.name)))
        }
    }

    fn raw_node(backend_node_id: i64, role: &str, name: &str) -> RawNodeInput {
        RawNodeInput {
            backend_node_id,
            frame_id: "frame-1".to_string(),
            role: role.to_string(),
            name: name.to_string(),
            bbox: Some(BoundingBox::new(10.0, 20.0, 120.0, 36.0)),
            ..RawNodeInput::default()
        }
    }

    #[test]
    fn default_browser_tools_contains_all_expected_schemas() {
        let tools = default_browser_tools();
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "navigate",
                "snapshot",
                "click",
                "fill",
                "select",
                "press",
                "assert_url",
                "finish"
            ]
        );
        for tool in &tools {
            assert!(!tool.description.is_empty());
            assert_eq!(
                tool.parameters.get("type").and_then(|v| v.as_str()),
                Some("object")
            );
        }
    }

    #[test]
    fn loop_guard_detects_repeated_identical_calls() {
        let mut guard = LoopGuard::new(10, 3, 5);
        let click_e1 = ToolCall::new("1", "click", json!({ "ref_id": "@e1" }));
        let click_e2 = ToolCall::new("2", "click", json!({ "ref_id": "@e2" }));

        assert!(guard.record_step(&click_e1).is_ok());
        assert_eq!(guard.consecutive_repeats(), 1);
        assert!(guard.record_step(&click_e1).is_ok());
        assert_eq!(guard.consecutive_repeats(), 2);

        // Different call resets repeat counter
        assert!(guard.record_step(&click_e2).is_ok());
        assert_eq!(guard.consecutive_repeats(), 1);

        // Repeat e2 twice more -> triggers LoopDetected on 3rd consecutive call
        assert!(guard.record_step(&click_e2).is_ok());
        let err = guard.record_step(&click_e2);
        assert!(matches!(
            err,
            Err(AgentError::LoopDetected { repeats: 3, .. })
        ));
    }

    #[test]
    fn loop_guard_canonical_signature_is_key_order_independent() {
        let mut guard = LoopGuard::new(10, 2, 5);
        let c1 = ToolCall::new("1", "fill", json!({ "ref_id": "@e1", "value": "hi" }));
        let c2 = ToolCall::new("2", "fill", json!({ "value": "hi", "ref_id": "@e1" }));

        assert!(guard.record_step(&c1).is_ok());
        let err = guard.record_step(&c2);
        assert!(matches!(err, Err(AgentError::LoopDetected { .. })));
    }

    #[test]
    fn loop_guard_enforces_max_step_budget() {
        let mut guard = LoopGuard::new(2, 5, 5);
        let nav = ToolCall::new("1", "navigate", json!({ "url": "https://example.com" }));
        let snap = ToolCall::new("2", "snapshot", json!({}));

        assert!(guard.record_step(&nav).is_ok());
        assert_eq!(guard.remaining_steps(), 1);
        assert!(guard.record_step(&snap).is_ok());
        assert_eq!(guard.remaining_steps(), 0);

        let err = guard.record_step(&nav);
        assert!(matches!(
            err,
            Err(AgentError::BudgetExhausted { max_steps: 2 })
        ));
    }

    #[test]
    fn loop_guard_tracks_stall_streaks_and_resets_on_progress() {
        let mut guard = LoopGuard::new(10, 5, 3);
        assert!(guard.record_outcome(false).is_ok());
        assert_eq!(guard.stall_streak(), 1);
        assert!(guard.record_outcome(false).is_ok());
        assert_eq!(guard.stall_streak(), 2);

        // Progress resets streak
        assert!(guard.record_outcome(true).is_ok());
        assert_eq!(guard.stall_streak(), 0);

        // Three consecutive stalls trigger error
        assert!(guard.record_outcome(false).is_ok());
        assert!(guard.record_outcome(false).is_ok());
        let err = guard.record_outcome(false);
        assert!(matches!(err, Err(AgentError::Stalled { streak: 3 })));

        guard.reset();
        assert_eq!(guard.steps(), 0);
        assert_eq!(guard.stall_streak(), 0);
        assert_eq!(guard.consecutive_repeats(), 0);
    }

    #[tokio::test]
    async fn agent_runner_completes_happy_path_with_mock_provider_and_executor() {
        let mut r1 = LlmResponse::with_tool_calls(vec![ToolCall::new(
            "call-1",
            "navigate",
            json!({ "url": "https://example.com/login" }),
        )]);
        r1.input_tokens = Some(100);
        r1.output_tokens = Some(25);

        let mut r2 =
            LlmResponse::with_tool_calls(vec![ToolCall::new("call-2", "snapshot", json!({}))]);
        r2.input_tokens = Some(120);
        r2.output_tokens = Some(15);

        let mut r3 = LlmResponse::with_tool_calls(vec![
            ToolCall::new(
                "call-3",
                "fill",
                json!({ "ref_id": "@e1", "value": "alice" }),
            ),
            ToolCall::new("call-4", "click", json!({ "ref_id": "@e2" })),
        ]);
        r3.input_tokens = Some(140);
        r3.output_tokens = Some(30);

        let mut r4 = LlmResponse::with_tool_calls(vec![ToolCall::new(
            "call-5",
            "finish",
            json!({ "status": "completed", "summary": "Signed in successfully" }),
        )]);
        r4.input_tokens = Some(90);
        r4.output_tokens = Some(20);

        let provider = MockProvider::new(vec![Ok(r1), Ok(r2), Ok(r3), Ok(r4)]);
        let executor = MockExecutor::new(vec![
            Ok("Navigated to https://example.com/login".to_string()),
            Ok("[e1] textbox \"Username\"\n[e2] button \"Sign in\"".to_string()),
            Ok("Filled @e1".to_string()),
            Ok("Clicked @e2".to_string()),
        ]);

        let runner = AgentRunner::new(AgentConfig::default());
        let result = runner.run("Sign in as alice", &provider, &executor).await;
        assert!(result.is_ok());

        if let Ok(run) = result {
            assert!(run.finished);
            assert!(run.success);
            assert_eq!(run.summary, "Signed in successfully");
            assert_eq!(run.steps_taken, 5);
            assert_eq!(run.step_logs.len(), 5);
            assert_eq!(run.total_input_tokens, 450);
            assert_eq!(run.total_output_tokens, 90);
            assert!(run.terminated_reason.is_none());
            assert_eq!(provider.call_count(), 4);
            assert_eq!(
                executor.executed_names(),
                vec!["navigate", "snapshot", "fill", "click"]
            );
        }
    }

    #[tokio::test]
    async fn agent_runner_recovers_from_tool_error_when_enabled() {
        let provider = MockProvider::new(vec![
            Ok(LlmResponse::with_tool_calls(vec![ToolCall::new(
                "c1",
                "click",
                json!({ "ref_id": "@e99" }),
            )])),
            Ok(LlmResponse::with_tool_calls(vec![ToolCall::new(
                "c2",
                "click",
                json!({ "ref_id": "@e1" }),
            )])),
            Ok(LlmResponse::with_tool_calls(vec![ToolCall::new(
                "c3",
                "finish",
                json!({ "status": "completed", "summary": "Recovered and clicked @e1" }),
            )])),
        ]);

        let executor = MockExecutor::new(vec![
            Err(AgentError::ToolExecution {
                tool: "click".to_string(),
                message: "stale ref @e99".to_string(),
            }),
            Ok("Clicked @e1".to_string()),
        ]);

        let config = AgentConfig {
            continue_on_tool_error: true,
            ..AgentConfig::default()
        };
        let runner = AgentRunner::new(config);
        let result = runner.run("Click submit", &provider, &executor).await;
        assert!(result.is_ok());

        if let Ok(run) = result {
            assert!(run.finished);
            assert!(run.success);
            assert!(run.step_logs[0].is_error);
            assert!(!run.step_logs[1].is_error);
            assert_eq!(run.steps_taken, 3);
        }
    }

    #[tokio::test]
    async fn agent_runner_stops_on_loop_detected() {
        let repeated = || {
            Ok(LlmResponse::with_tool_calls(vec![ToolCall::new(
                "c",
                "click",
                json!({ "ref_id": "@e1" }),
            )]))
        };
        let provider = MockProvider::new(vec![repeated(), repeated(), repeated()]);
        let executor = MockExecutor::new(vec![
            Ok("clicked".to_string()),
            Ok("clicked".to_string()),
            Ok("clicked".to_string()),
        ]);

        let config = AgentConfig {
            max_identical_calls: 3,
            ..AgentConfig::default()
        };
        let runner = AgentRunner::new(config);
        let result = runner.run("Do something", &provider, &executor).await;
        assert!(result.is_ok());

        if let Ok(run) = result {
            assert!(!run.finished);
            assert!(!run.success);
            assert!(run
                .terminated_reason
                .as_deref()
                .is_some_and(|r| r.contains("loop detected")));
        }
    }

    #[tokio::test]
    async fn agent_runner_stops_on_budget_exhaustion() {
        let provider = MockProvider::new(vec![
            Ok(LlmResponse::with_tool_calls(vec![ToolCall::new(
                "c1",
                "navigate",
                json!({ "url": "https://a.example" }),
            )])),
            Ok(LlmResponse::with_tool_calls(vec![ToolCall::new(
                "c2",
                "snapshot",
                json!({}),
            )])),
            Ok(LlmResponse::with_tool_calls(vec![ToolCall::new(
                "c3",
                "click",
                json!({ "ref_id": "@e1" }),
            )])),
        ]);
        let executor = MockExecutor::new(vec![Ok("nav".to_string()), Ok("snap".to_string())]);

        let config = AgentConfig {
            max_steps: 2,
            ..AgentConfig::default()
        };
        let runner = AgentRunner::new(config);
        let result = runner.run("Explore", &provider, &executor).await;
        assert!(result.is_ok());

        if let Ok(run) = result {
            assert!(!run.finished);
            assert!(!run.success);
            assert!(run
                .terminated_reason
                .as_deref()
                .is_some_and(|r| r.contains("budget exhausted")));
            assert_eq!(run.steps_taken, 2);
        }
    }

    #[tokio::test]
    async fn agent_runner_stops_on_stall_streak() {
        let fail_call = |id: &str, ref_id: &str| {
            Ok(LlmResponse::with_tool_calls(vec![ToolCall::new(
                id,
                "click",
                json!({ "ref_id": ref_id }),
            )]))
        };
        let provider = MockProvider::new(vec![
            fail_call("c1", "@e1"),
            fail_call("c2", "@e2"),
            fail_call("c3", "@e3"),
        ]);
        let executor = MockExecutor::new(vec![
            Err(AgentError::ToolExecution {
                tool: "click".to_string(),
                message: "fail 1".to_string(),
            }),
            Err(AgentError::ToolExecution {
                tool: "click".to_string(),
                message: "fail 2".to_string(),
            }),
            Err(AgentError::ToolExecution {
                tool: "click".to_string(),
                message: "fail 3".to_string(),
            }),
        ]);

        let config = AgentConfig {
            max_stall_streak: 3,
            continue_on_tool_error: true,
            ..AgentConfig::default()
        };
        let runner = AgentRunner::new(config);
        let result = runner.run("Click button", &provider, &executor).await;
        assert!(result.is_ok());

        if let Ok(run) = result {
            assert!(!run.finished);
            assert!(!run.success);
            assert!(run
                .terminated_reason
                .as_deref()
                .is_some_and(|r| r.contains("stalled")));
        }
    }

    #[tokio::test]
    async fn agent_runner_rejects_zero_max_steps() {
        let provider = MockProvider::new(Vec::new());
        let executor = MockExecutor::new(Vec::new());
        let config = AgentConfig {
            max_steps: 0,
            ..AgentConfig::default()
        };
        let runner = AgentRunner::new(config);
        let result = runner.run("Impossible", &provider, &executor).await;
        assert!(matches!(result, Err(AgentError::InvalidConfig(_))));
    }

    #[test]
    fn heal_ranks_candidates_and_prefers_best_semantic_match() {
        let mut builder = SnapshotBuilder::new("https://example.com/signup", "Signup", "frame-1");
        builder.push_node(raw_node(1, "link", "Cancel"));
        let mut email = raw_node(2, "textbox", "Email Address");
        email.label = Some("Work Email".to_string());
        builder.push_node(email);
        builder.push_node(raw_node(3, "button", "Create Account"));
        let mut submit = raw_node(4, "button", "Sign in now");
        submit.test_id = Some("signin-btn".to_string());
        builder.push_node(submit);
        let snapshot = builder.build();

        let broken = BrokenLocator::from_locator(
            "tests/login.spec.ts",
            14,
            PlaywrightLocator::Role {
                role: "button".to_string(),
                name: Some("Sign in".to_string()),
                exact: true,
            },
        );

        let proposals = propose_heals(&broken, &snapshot, 3);
        assert!(!proposals.is_empty());
        assert_eq!(proposals[0].node_ref.as_str(), "@e4");
        assert!(proposals[0].score > 0.7);
        assert_eq!(
            proposals[0].replacement_ts,
            "page.getByRole('button', { name: 'Sign in now', exact: true })"
        );
    }

    #[test]
    fn heal_locator_generates_unified_diff_and_rejects_low_scores() {
        let mut builder = SnapshotBuilder::new("https://example.com/form", "Form", "frame-1");
        let mut email = raw_node(1, "textbox", "Email");
        email.label = Some("Email Address".to_string());
        builder.push_node(email);
        let snapshot = builder.build();

        let broken = BrokenLocator::from_locator(
            "tests/form.spec.ts",
            9,
            PlaywrightLocator::Label {
                text: "Email".to_string(),
                exact: true,
            },
        );

        let patch = heal_locator(&broken, &snapshot, 0.6);
        assert!(patch.is_ok());

        if let Ok(patch) = patch {
            assert!(patch.unified_diff.contains("--- a/tests/form.spec.ts"));
            assert!(patch.unified_diff.contains("+++ b/tests/form.spec.ts"));
            assert!(patch.unified_diff.contains("@@ -9,1 +9,1 @@"));
            assert!(patch
                .unified_diff
                .contains("-page.getByLabel('Email', { exact: true })"));
            assert!(patch
                .unified_diff
                .contains("+page.getByRole('textbox', { name: 'Email', exact: true })"));
        }

        let unrelated = BrokenLocator::from_locator(
            "tests/form.spec.ts",
            22,
            PlaywrightLocator::Role {
                role: "dialog".to_string(),
                name: Some("Confirm Deletion".to_string()),
                exact: true,
            },
        );
        let failed = heal_locator(&unrelated, &snapshot, 0.7);
        assert!(matches!(failed, Err(AgentError::NoCandidates(_))));
    }

    #[test]
    fn format_unified_diff_handles_single_and_multiline_snippets() {
        let single = format_unified_diff("a.spec.ts", 5, "old()", "new()");
        assert_eq!(
            single,
            "--- a/a.spec.ts\n+++ b/a.spec.ts\n@@ -5,1 +5,1 @@\n-old()\n+new()\n"
        );

        let multi = format_unified_diff("b.spec.ts", 10, "line1\nline2", "line1\nline2\nline3");
        assert!(multi.contains("@@ -10,2 +10,3 @@"));
        assert!(multi.contains("-line1\n-line2\n+line1\n+line2\n+line3\n"));
    }
}
