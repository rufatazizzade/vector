//! Trace schema, append-only JSONL persistence, and replay verification for Vector.

pub mod error;
pub mod io;
pub mod redact;
pub mod replay;
pub mod schema;

pub use error::TraceError;
pub use io::{
    parse_trace_jsonl, read_trace_jsonl, read_trace_jsonl_async, serialize_trace_jsonl,
    write_trace_jsonl, write_trace_jsonl_async, AsyncTraceWriter, TraceWriter,
};
pub use redact::{
    env_var_for_field, is_sensitive_field, redact_step_secrets, redact_step_secrets_with_options,
    redact_text_secrets, redact_trace_secrets, redact_trace_secrets_with_options, RedactionOptions,
};
pub use replay::{verify_replay_plan, ReplayReport, ReplayStepOutcome, ReplayStepStatus};
pub use schema::{
    StepOutcome, TraceAssertion, TraceDocument, TraceEvent, TraceHeader, TraceOperation, TraceStep,
    SCHEMA_VERSION,
};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use vector_dom::PlaywrightLocator;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_trace_path(label: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        std::env::temp_dir().join(format!("vector_trace_{pid}_{id}_{label}.jsonl"))
    }

    fn sample_doc() -> TraceDocument {
        let header = TraceHeader::new("login-flow")
            .with_goal("Sign in as demo user")
            .with_start_url("https://example.com/login")
            .with_metadata("browser", "chromium");

        let mut doc = TraceDocument::new(header);

        let nav = TraceStep::new(
            0,
            TraceOperation::Navigate {
                url: "https://example.com/login".to_string(),
            },
            "about:blank",
            "https://example.com/login",
            StepOutcome::Passed,
        )
        .with_diff_text("+ [e1] textbox \"Email\"\n+ [e2] button \"Sign in\"")
        .with_duration_ms(120);

        let fill = TraceStep::new(
            1,
            TraceOperation::Fill {
                value: "demo@example.com".to_string(),
            },
            "https://example.com/login",
            "https://example.com/login",
            StepOutcome::Passed,
        )
        .with_target_ref("@e1")
        .with_locators(vec![
            PlaywrightLocator::Label {
                text: "Email".to_string(),
                exact: true,
            },
            PlaywrightLocator::Css {
                selector: "input[name='email']".to_string(),
            },
        ])
        .with_diff_text("~ [e1] value: \"\" -> \"demo@example.com\"")
        .with_duration_ms(45)
        .with_console_errors(1);

        let click = TraceStep::new(
            2,
            TraceOperation::Click {
                button: Some("left".to_string()),
            },
            "https://example.com/login",
            "https://example.com/dashboard",
            StepOutcome::Healed {
                strategy: "fallback_locator:1".to_string(),
                original_error: "primary locator timed out".to_string(),
            },
        )
        .with_target_ref("@e2")
        .with_locators(vec![
            PlaywrightLocator::Role {
                role: "button".to_string(),
                name: Some("Sign in".to_string()),
                exact: true,
            },
            PlaywrightLocator::TestId {
                test_id: "login-submit".to_string(),
            },
        ])
        .with_duration_ms(210)
        .with_failed_requests(2)
        .with_screenshot_path("artifacts/step-2.png");

        doc.push_step(nav);
        doc.push_step(fill);
        doc.push_step(click);
        doc
    }

    #[test]
    fn sync_append_and_read_roundtrip() -> TestResult {
        let path = temp_trace_path("sync_roundtrip");
        let doc = sample_doc();

        {
            let mut writer = TraceWriter::create(&path, &doc.header)?;
            for step in &doc.steps {
                writer.append_step(step)?;
            }
            writer.flush()?;
        }

        // Re-open in append mode and add one more step.
        let extra = TraceStep::new(
            3,
            TraceOperation::Assert {
                assertion: TraceAssertion::UrlContains {
                    substring: "/dashboard".to_string(),
                },
            },
            "https://example.com/dashboard",
            "https://example.com/dashboard",
            StepOutcome::Passed,
        )
        .with_duration_ms(15);

        {
            let mut appender = TraceWriter::open_append(&path)?;
            appender.append_step(&extra)?;
        }

        let loaded = read_trace_jsonl(&path)?;
        let _ = std::fs::remove_file(&path);

        assert_eq!(loaded.header, doc.header);
        assert_eq!(loaded.steps.len(), 4);
        assert_eq!(loaded.steps[0], doc.steps[0]);
        assert_eq!(loaded.steps[1], doc.steps[1]);
        assert_eq!(loaded.steps[2], doc.steps[2]);
        assert_eq!(loaded.steps[3], extra);
        assert_eq!(loaded.total_duration_ms(), 390);
        assert_eq!(loaded.total_console_errors(), 1);
        assert_eq!(loaded.total_failed_requests(), 2);
        loaded.validate()?;
        Ok(())
    }

    #[test]
    fn sync_write_and_read_jsonl_roundtrip() -> TestResult {
        let path = temp_trace_path("sync_write_read");
        let doc = sample_doc();

        write_trace_jsonl(&path, &doc)?;
        let loaded = read_trace_jsonl(&path)?;
        let _ = std::fs::remove_file(&path);

        assert_eq!(loaded, doc);
        Ok(())
    }

    #[tokio::test]
    async fn async_append_and_read_roundtrip() -> TestResult {
        let path = temp_trace_path("async_roundtrip");
        let doc = sample_doc();

        let mut writer = AsyncTraceWriter::create(&path, &doc.header).await?;
        for step in &doc.steps {
            writer.append_step(step).await?;
        }
        writer.flush().await?;

        let loaded = read_trace_jsonl_async(&path).await?;
        assert_eq!(loaded, doc);

        let path2 = temp_trace_path("async_write_read");
        write_trace_jsonl_async(&path2, &doc).await?;
        let loaded2 = read_trace_jsonl_async(&path2).await?;
        assert_eq!(loaded2, doc);

        let _ = tokio::fs::remove_file(&path).await;
        let _ = tokio::fs::remove_file(&path2).await;
        Ok(())
    }

    #[test]
    fn rejects_malformed_jsonl_line_with_line_number() -> TestResult {
        let doc = sample_doc();
        let mut jsonl = serialize_trace_jsonl(&doc)?;
        jsonl.push_str("\n{not valid json}\n");

        let err = parse_trace_jsonl(&jsonl).err();
        match err {
            Some(TraceError::MalformedLine { line, .. }) => assert_eq!(line, 6),
            other => return Err(format!("expected MalformedLine on line 6, got {other:?}").into()),
        }
        Ok(())
    }

    #[test]
    fn rejects_empty_missing_and_duplicate_header() -> TestResult {
        assert!(matches!(
            parse_trace_jsonl(""),
            Err(TraceError::MissingHeader)
        ));
        assert!(matches!(
            parse_trace_jsonl("   \n\t\n"),
            Err(TraceError::MissingHeader)
        ));

        let doc = sample_doc();
        let step_only = serde_json::to_string(&TraceEvent::Step(doc.steps[0].clone()))?;
        assert!(matches!(
            parse_trace_jsonl(&step_only),
            Err(TraceError::InvalidRecord { line: 1, .. })
        ));

        let header_line = serde_json::to_string(&TraceEvent::Header(doc.header.clone()))?;
        let duplicate = format!("{header_line}\n{header_line}\n");
        assert!(matches!(
            parse_trace_jsonl(&duplicate),
            Err(TraceError::UnexpectedHeader { line: 2 })
        ));
        Ok(())
    }

    #[test]
    fn rejects_unsupported_schema_version() -> TestResult {
        let mut header = TraceHeader::new("future-trace");
        header.schema_version = SCHEMA_VERSION + 99;
        let line = serde_json::to_string(&TraceEvent::Header(header.clone()))?;

        match parse_trace_jsonl(&line) {
            Err(TraceError::UnsupportedSchemaVersion { expected, found }) => {
                assert_eq!(expected, SCHEMA_VERSION);
                assert_eq!(found, SCHEMA_VERSION + 99);
            }
            other => return Err(format!("expected UnsupportedSchemaVersion, got {other:?}").into()),
        }

        let path = temp_trace_path("bad_version");
        assert!(matches!(
            TraceWriter::create(&path, &header),
            Err(TraceError::UnsupportedSchemaVersion { .. })
        ));
        Ok(())
    }

    #[test]
    fn validates_step_sequence_continuity() {
        let mut doc = sample_doc();
        doc.steps[2].seq = 5;
        assert!(matches!(
            doc.validate(),
            Err(TraceError::InvalidSequence {
                expected: 2,
                found: 5
            })
        ));
    }

    #[test]
    fn replay_summary_clean_pass_with_healing() -> TestResult {
        let doc = sample_doc();
        let outcomes = vec![
            ReplayStepOutcome::passed(0, 100).with_url_actual("https://example.com/login"),
            ReplayStepOutcome::passed(1, 50)
                .with_url_actual("https://example.com/login")
                .with_console_errors(1),
            ReplayStepOutcome::healed(
                2,
                180,
                PlaywrightLocator::TestId {
                    test_id: "login-submit".to_string(),
                },
                1,
            )
            .with_url_actual("https://example.com/dashboard")
            .with_failed_requests(2),
        ];

        let report = verify_replay_plan(&doc, &outcomes)?;
        assert!(report.success);
        assert!(report.issues.is_empty());
        assert_eq!(report.total_steps, 3);
        assert_eq!(report.passed_steps, 2);
        assert_eq!(report.healed_steps, 1);
        assert_eq!(report.failed_steps, 0);
        assert_eq!(report.skipped_steps, 0);
        assert_eq!(report.total_duration_ms, 330);
        assert_eq!(report.total_console_errors, 1);
        assert_eq!(report.total_failed_requests, 2);
        assert!((report.pass_rate() - 1.0).abs() < f64::EPSILON);
        Ok(())
    }

    #[test]
    fn replay_summary_detects_failures_skips_and_plan_issues() -> TestResult {
        let doc = sample_doc();
        let outcomes = vec![
            ReplayStepOutcome::passed(0, 80).with_url_actual("https://example.com/wrong"),
            ReplayStepOutcome::failed(1, 40, "element detached"),
            // Step 2 intentionally omitted, extra step 99 added.
            ReplayStepOutcome::skipped(99),
        ];

        let report = verify_replay_plan(&doc, &outcomes)?;
        assert!(!report.success);
        assert_eq!(report.total_steps, 3);
        assert_eq!(report.passed_steps, 1);
        assert_eq!(report.healed_steps, 0);
        assert_eq!(report.failed_steps, 1);
        assert_eq!(report.skipped_steps, 0);
        assert_eq!(report.total_duration_ms, 120);
        assert!((report.pass_rate() - (1.0 / 3.0)).abs() < 1e-9);
        assert_eq!(report.issues.len(), 3);
        assert!(report.issues.iter().any(|i| i.contains("URL mismatch")));
        assert!(report
            .issues
            .iter()
            .any(|i| i.contains("missing replay outcome for step 2")));
        assert!(report
            .issues
            .iter()
            .any(|i| i.contains("unexpected replay outcome for unknown step 99")));
        Ok(())
    }

    #[test]
    fn replay_empty_trace_has_full_pass_rate() -> TestResult {
        let doc = TraceDocument::new(TraceHeader::new("empty"));
        let report = verify_replay_plan(&doc, &[])?;
        assert!(report.success);
        assert_eq!(report.total_steps, 0);
        assert!((report.pass_rate() - 1.0).abs() < f64::EPSILON);
        Ok(())
    }

    #[test]
    fn all_operations_and_assertions_serde_roundtrip() -> TestResult {
        let locator = PlaywrightLocator::Role {
            role: "button".to_string(),
            name: Some("Save".to_string()),
            exact: true,
        };
        let ops = vec![
            TraceOperation::Navigate {
                url: "https://example.com".to_string(),
            },
            TraceOperation::Click { button: None },
            TraceOperation::Type {
                text: "hello".to_string(),
                clear_first: true,
            },
            TraceOperation::Fill {
                value: "world".to_string(),
            },
            TraceOperation::Press {
                key: "Enter".to_string(),
            },
            TraceOperation::Select {
                values: vec!["a".to_string(), "b".to_string()],
            },
            TraceOperation::Check,
            TraceOperation::Uncheck,
            TraceOperation::Hover,
            TraceOperation::Scroll {
                delta_x: 0,
                delta_y: 400,
            },
            TraceOperation::WaitFor {
                condition: "network_idle".to_string(),
                timeout_ms: Some(5000),
            },
            TraceOperation::Assert {
                assertion: TraceAssertion::ElementVisible {
                    locator: locator.clone(),
                },
            },
            TraceOperation::Assert {
                assertion: TraceAssertion::ElementValueEquals {
                    locator,
                    expected: "ok".to_string(),
                },
            },
            TraceOperation::Screenshot {
                path: "shot.png".to_string(),
            },
            TraceOperation::Custom {
                action: "drag_and_drop".to_string(),
                payload: serde_json::json!({ "from": "@e1", "to": "@e2" }),
            },
        ];

        for op in ops {
            let encoded = serde_json::to_string(&op)?;
            let decoded: TraceOperation = serde_json::from_str(&encoded)?;
            assert_eq!(decoded, op);
        }

        let assertions = vec![
            TraceAssertion::UrlContains {
                substring: "home".to_string(),
            },
            TraceAssertion::UrlEquals {
                url: "https://example.com/home".to_string(),
            },
            TraceAssertion::TextVisible {
                text: "Welcome".to_string(),
            },
            TraceAssertion::ElementHidden {
                locator: PlaywrightLocator::Css {
                    selector: ".spinner".to_string(),
                },
            },
            TraceAssertion::ElementChecked {
                locator: PlaywrightLocator::Label {
                    text: "Agree".to_string(),
                    exact: true,
                },
                expected: true,
            },
            TraceAssertion::NoConsoleErrors,
            TraceAssertion::NoFailedRequests,
            TraceAssertion::Custom {
                description: "badge count is 3".to_string(),
            },
        ];

        for assertion in assertions {
            let encoded = serde_json::to_string(&assertion)?;
            let decoded: TraceAssertion = serde_json::from_str(&encoded)?;
            assert_eq!(decoded, assertion);
        }

        Ok(())
    }
}
