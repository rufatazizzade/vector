//! Flake root-cause diagnosis correlating trace failures, network timing, and console errors.

use serde::{Deserialize, Serialize};

/// Classified root cause for a flaky or failed browser step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlakeCause {
    BackendError,
    ClientException,
    NetworkTimeout,
    SelectorDrift,
    RaceOrTiming,
    Unknown,
}

/// Correlated runtime signals collected around a failing test or trace step.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlakeSignals {
    #[serde(default)]
    pub failure_message: String,
    #[serde(default)]
    pub failed_http_statuses: Vec<u16>,
    #[serde(default)]
    pub max_request_ms: Option<u64>,
    #[serde(default)]
    pub console_errors: Vec<String>,
    #[serde(default)]
    pub page_exceptions: Vec<String>,
    #[serde(default)]
    pub dom_changed_after_wait: bool,
    #[serde(default)]
    pub candidate_locator_available: bool,
}

/// Single root-cause diagnosis with supporting evidence and one actionable recommendation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlakeDiagnosis {
    pub cause: FlakeCause,
    pub confidence: f64,
    pub summary: String,
    pub evidence: Vec<String>,
    pub recommendation: String,
}

impl FlakeDiagnosis {
    /// Renders a concise PR/CI-ready Markdown diagnosis block.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "### Flake Diagnosis: `{:?}` ({:.0}% confidence)\n\n{}\n\n**Recommendation:** {}\n",
            self.cause,
            self.confidence * 100.0,
            self.summary,
            self.recommendation
        );
        if !self.evidence.is_empty() {
            out.push_str("\n**Evidence:**\n");
            for item in &self.evidence {
                out.push_str(&format!("- {item}\n"));
            }
        }
        out
    }
}

/// Correlates failure message, HTTP status/timing, console/page errors, and DOM stability
/// into one prioritized root-cause diagnosis.
pub fn diagnose_flake(signals: &FlakeSignals) -> FlakeDiagnosis {
    let lower = signals.failure_message.to_ascii_lowercase();
    let mut evidence = Vec::new();

    // 1. Server-side 5xx errors take top priority (test isn't the root cause).
    let server_errors: Vec<u16> = signals
        .failed_http_statuses
        .iter()
        .copied()
        .filter(|&s| s >= 500)
        .collect();
    if !server_errors.is_empty() {
        evidence.push(format!("HTTP 5xx response(s): {server_errors:?}"));
        if !signals.console_errors.is_empty() {
            evidence.push(format!(
                "{} console error(s) emitted",
                signals.console_errors.len()
            ));
        }
        return FlakeDiagnosis {
            cause: FlakeCause::BackendError,
            confidence: 0.92,
            summary: "Backend returned a server error (HTTP 5xx) during the step.".to_string(),
            evidence,
            recommendation:
                "Inspect server/API logs for the failing 5xx endpoint before changing the test."
                    .to_string(),
        };
    }

    // 2. Uncaught client-side exception.
    if let Some(first_exc) = signals.page_exceptions.first() {
        evidence.push(format!("Uncaught page exception: {first_exc}"));
        return FlakeDiagnosis {
            cause: FlakeCause::ClientException,
            confidence: 0.88,
            summary: "An uncaught JavaScript exception interrupted page execution.".to_string(),
            evidence,
            recommendation:
                "Fix the runtime exception (or add a regression assertion via `vector audit --emit-regression`)."
                    .to_string(),
        };
    }

    // 3. Slow network request / timeout.
    if let Some(ms) = signals.max_request_ms {
        if ms >= 5_000 {
            evidence.push(format!("Slowest request took {ms} ms"));
            return FlakeDiagnosis {
                cause: FlakeCause::NetworkTimeout,
                confidence: 0.82,
                summary: "A slow or stalled network request likely caused the step to time out."
                    .to_string(),
                evidence,
                recommendation:
                    "Check API latency or wait explicitly on the network response/loading state instead of a fixed timeout."
                        .to_string(),
            };
        }
    }

    // 4. Selector drift (missing locator with a replacement candidate available).
    let locator_timeout = lower.contains("waiting for")
        || lower.contains("locator")
        || lower.contains("not found")
        || lower.contains("strict mode");
    if signals.candidate_locator_available && locator_timeout {
        evidence.push("Replacement locator candidate matched the live semantic tree".to_string());
        if !signals.failure_message.is_empty() {
            evidence.push(format!("Failure: {}", signals.failure_message));
        }
        return FlakeDiagnosis {
            cause: FlakeCause::SelectorDrift,
            confidence: 0.85,
            summary: "Target element appears to have been renamed or restructured.".to_string(),
            evidence,
            recommendation:
                "Run `vector heal --from-json <report.json>` and review the ranked candidate diff."
                    .to_string(),
        };
    }

    // 5. Race / timing issue (DOM changed after settling).
    if signals.dom_changed_after_wait || lower.contains("timeout") || lower.contains("detached") {
        if signals.dom_changed_after_wait {
            evidence.push("Semantic DOM changed after settling wait".to_string());
        }
        if !signals.console_errors.is_empty() {
            evidence.push(format!(
                "{} console error(s) emitted",
                signals.console_errors.len()
            ));
        }
        return FlakeDiagnosis {
            cause: FlakeCause::RaceOrTiming,
            confidence: 0.70,
            summary: "UI state settled after the action or assertion window elapsed.".to_string(),
            evidence,
            recommendation:
                "Use an explicit `wait_for` or Playwright auto-retrying web-first assertion (`expect(...).toBeVisible()`)."
                    .to_string(),
        };
    }

    if !signals.failure_message.is_empty() {
        evidence.push(signals.failure_message.clone());
    }
    FlakeDiagnosis {
        cause: FlakeCause::Unknown,
        confidence: 0.30,
        summary: "Insufficient correlated signals to classify the failure automatically."
            .to_string(),
        evidence,
        recommendation: "Re-run with `vector audit --screenshot-dir` to capture visual evidence."
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnoses_backend_5xx_first() {
        let diag = diagnose_flake(&FlakeSignals {
            failure_message: "Timeout waiting for button".to_string(),
            failed_http_statuses: vec![500],
            candidate_locator_available: true,
            ..FlakeSignals::default()
        });
        assert_eq!(diag.cause, FlakeCause::BackendError);
        assert!(diag.to_markdown().contains("BackendError"));
    }

    #[test]
    fn diagnoses_client_exception() {
        let diag = diagnose_flake(&FlakeSignals {
            page_exceptions: vec!["TypeError: Cannot read properties of undefined".to_string()],
            ..FlakeSignals::default()
        });
        assert_eq!(diag.cause, FlakeCause::ClientException);
    }

    #[test]
    fn diagnoses_network_timeout() {
        let diag = diagnose_flake(&FlakeSignals {
            max_request_ms: Some(8_200),
            ..FlakeSignals::default()
        });
        assert_eq!(diag.cause, FlakeCause::NetworkTimeout);
    }

    #[test]
    fn diagnoses_selector_drift() {
        let diag = diagnose_flake(&FlakeSignals {
            failure_message: "waiting for getByRole('button', { name: 'Continue' })".to_string(),
            candidate_locator_available: true,
            ..FlakeSignals::default()
        });
        assert_eq!(diag.cause, FlakeCause::SelectorDrift);
    }

    #[test]
    fn diagnoses_race_or_timing() {
        let diag = diagnose_flake(&FlakeSignals {
            failure_message: "element detached from DOM".to_string(),
            dom_changed_after_wait: true,
            ..FlakeSignals::default()
        });
        assert_eq!(diag.cause, FlakeCause::RaceOrTiming);
    }

    #[test]
    fn falls_back_to_unknown() {
        let diag = diagnose_flake(&FlakeSignals::default());
        assert_eq!(diag.cause, FlakeCause::Unknown);
    }
}
