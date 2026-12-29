//! Objective bug oracle types and report formatters for `vector audit`.
//!
//! Designed as the first building block for Vector as the browser execution layer
//! of an autonomous QA agent: high-signal, zero-LLM checks backed by CDP telemetry
//! and lightweight DOM/layout inspection.

use serde::{Deserialize, Serialize};

/// Severity level for an audit finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuditSeverity {
    /// Objective functional/runtime error (exceptions, 4xx/5xx, broken images, console errors).
    Error,
    /// UI or accessibility warning (horizontal overflow, unlabeled controls).
    Warning,
}

/// Category of objective bug detected by an audit oracle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditFindingKind {
    ConsoleError,
    PageException,
    NetworkFailure,
    BrokenImage,
    HorizontalOverflow,
    UnlabeledControl,
}

/// A single objective bug or UI warning reported by `vector audit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditFinding {
    pub kind: AuditFindingKind,
    pub severity: AuditSeverity,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

/// Aggregate counts for an [`AuditReport`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditSummary {
    pub total: usize,
    pub errors: usize,
    pub warnings: usize,
}

/// Structured output returned by `vector audit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReport {
    pub url: String,
    pub title: String,
    pub timestamp_utc: String,
    pub summary: AuditSummary,
    pub findings: Vec<AuditFinding>,
}

impl AuditReport {
    /// Builds a new [`AuditReport`] computing summary counts automatically.
    pub fn new(
        url: impl Into<String>,
        title: impl Into<String>,
        timestamp_utc: impl Into<String>,
        findings: Vec<AuditFinding>,
    ) -> Self {
        let errors = findings
            .iter()
            .filter(|f| f.severity == AuditSeverity::Error)
            .count();
        let warnings = findings
            .iter()
            .filter(|f| f.severity == AuditSeverity::Warning)
            .count();
        Self {
            url: url.into(),
            title: title.into(),
            timestamp_utc: timestamp_utc.into(),
            summary: AuditSummary {
                total: findings.len(),
                errors,
                warnings,
            },
            findings,
        }
    }

    /// Returns `true` when zero `Error`-severity findings were detected.
    pub fn is_clean(&self) -> bool {
        self.summary.errors == 0
    }

    /// Formats the report as concise human-readable terminal text.
    pub fn to_text(&self) -> String {
        let mut out = format!(
            "Audit: {} ({})\nResult: {} error(s), {} warning(s)\n",
            self.url, self.title, self.summary.errors, self.summary.warnings
        );
        if self.findings.is_empty() {
            out.push_str("  OK — no objective issues detected.\n");
            return out;
        }
        for f in &self.findings {
            let sev = match f.severity {
                AuditSeverity::Error => "ERROR",
                AuditSeverity::Warning => "WARN ",
            };
            let target = f.target.as_deref().map_or_default(|t| format!(" [{t}]"));
            out.push_str(&format!("  [{sev}] {:?}: {}{target}\n", f.kind, f.message));
        }
        out
    }

    /// Formats the report as GitHub-flavored Markdown (PR / CI friendly).
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# Vector Audit Report\n\n- **URL:** `{}`\n- **Title:** `{}`\n- **Timestamp (UTC):** `{}`\n- **Summary:** `{}` error(s), `{}` warning(s)\n",
            self.url, self.title, self.timestamp_utc, self.summary.errors, self.summary.warnings
        );
        if self.findings.is_empty() {
            out.push_str("\nNo objective issues detected.\n");
            return out;
        }
        out.push_str("\n| Severity | Kind | Message | Target |\n| --- | --- | --- | --- |\n");
        for f in &self.findings {
            let sev = match f.severity {
                AuditSeverity::Error => "ERROR",
                AuditSeverity::Warning => "WARN",
            };
            let msg = f.message.replace('|', "\\|");
            let target = f.target.as_deref().unwrap_or("—").replace('|', "\\|");
            out.push_str(&format!(
                "| {sev} | `{:?}` | {msg} | `{target}` |\n",
                f.kind
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_clean_report_with_zero_counts() {
        let report = AuditReport::new(
            "https://example.com",
            "Example",
            "2026-12-29T00:00:00Z",
            vec![],
        );
        assert!(report.is_clean());
        assert_eq!(report.summary.total, 0);
        assert!(report.to_text().contains("no objective issues"));
        assert!(report.to_markdown().contains("No objective issues"));
    }

    #[test]
    fn counts_errors_and_warnings_and_formats_markdown() {
        let report = AuditReport::new(
            "https://example.com/checkout",
            "Checkout",
            "2026-12-29T00:00:00Z",
            vec![
                AuditFinding {
                    kind: AuditFindingKind::NetworkFailure,
                    severity: AuditSeverity::Error,
                    message: "HTTP 500 on GET /api/cart".to_string(),
                    target: Some("https://example.com/api/cart".to_string()),
                },
                AuditFinding {
                    kind: AuditFindingKind::HorizontalOverflow,
                    severity: AuditSeverity::Warning,
                    message: "scrollWidth 1420 > innerWidth 1280".to_string(),
                    target: Some("document".to_string()),
                },
            ],
        );

        assert!(!report.is_clean());
        assert_eq!(report.summary.total, 2);
        assert_eq!(report.summary.errors, 1);
        assert_eq!(report.summary.warnings, 1);
        let md = report.to_markdown();
        assert!(md.contains("NetworkFailure"));
        assert!(md.contains("HorizontalOverflow"));
        assert!(md.contains("HTTP 500"));
    }
}
