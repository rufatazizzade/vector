//! Structured result type returned after executing an action.

use serde::{Deserialize, Serialize};
use vector_dom::SnapshotDiff;

use crate::checks::ActionabilityReport;

/// Record of a network request that failed during an action's execution window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedRequest {
    /// Request URL.
    pub url: String,
    /// HTTP method, if known.
    pub method: Option<String>,
    /// HTTP status code, if a response was received.
    pub status: Option<u16>,
    /// Failure description (e.g. `"HTTP 500"`, `"net::ERR_CONNECTION_REFUSED"`).
    pub reason: String,
}

/// Complete outcome and diagnostics of a single executed action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionResult {
    /// Whether the action completed successfully.
    pub success: bool,
    /// Total wall-clock duration in milliseconds.
    pub duration_ms: u64,
    /// Page URL captured immediately before executing the action.
    pub url_before: String,
    /// Page URL captured after the action settled.
    pub url_after: String,
    /// Semantic snapshot delta between before and after the action.
    pub diff: SnapshotDiff,
    /// Console errors emitted during execution and settlement.
    pub console_errors: Vec<String>,
    /// Network requests that failed during execution and settlement.
    pub failed_requests: Vec<FailedRequest>,
    /// Actionability check report when the action targeted an element ref.
    pub actionability: Option<ActionabilityReport>,
}

impl ActionResult {
    /// Returns `true` if the action caused a URL change.
    pub fn navigated(&self) -> bool {
        self.url_before != self.url_after
    }

    /// Returns `true` if any console errors or failed network requests were recorded.
    pub fn has_errors(&self) -> bool {
        !self.console_errors.is_empty() || !self.failed_requests.is_empty()
    }

    /// Formats a compact single-block summary suitable for logs or agent feedback.
    pub fn format_summary(&self) -> String {
        let status = if self.success { "ok" } else { "failed" };
        let nav = if self.navigated() {
            format!(" {} -> {}", self.url_before, self.url_after)
        } else {
            String::new()
        };
        format!(
            "[{status}] {}ms{nav} | diff: +{} -{} ~{} | console_errors: {} | failed_requests: {}",
            self.duration_ms,
            self.diff.added_count(),
            self.diff.removed_count(),
            self.diff.changed_count(),
            self.console_errors.len(),
            self.failed_requests.len(),
        )
    }
}
