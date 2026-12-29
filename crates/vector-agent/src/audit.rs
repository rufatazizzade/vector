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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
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
            screenshots: Vec::new(),
        }
    }

    /// Attaches captured screenshot file paths to the report.
    pub fn with_screenshots(mut self, screenshots: Vec<String>) -> Self {
        self.screenshots = screenshots;
        self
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
        if !self.screenshots.is_empty() {
            out.push_str("Screenshots:\n");
            for path in &self.screenshots {
                out.push_str(&format!("  - {path}\n"));
            }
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
            let msg = f
                .message
                .replace('|', "\\|")
                .replace("\r\n", "<br>")
                .replace('\n', "<br>");
            let target = f
                .target
                .as_deref()
                .unwrap_or("—")
                .replace('|', "\\|")
                .replace("\r\n", " ")
                .replace('\n', " ");
            out.push_str(&format!(
                "| {sev} | `{:?}` | {msg} | `{target}` |\n",
                f.kind
            ));
        }
        if !self.screenshots.is_empty() {
            out.push_str("\n## Error Screenshots\n");
            for path in &self.screenshots {
                out.push_str(&format!("\n- `{path}`\n"));
            }
        }
        out
    }

    /// Formats the report as Jenkins / GitHub Actions compatible JUnit XML.
    pub fn to_junit_xml(&self) -> String {
        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"vector-audit\" tests=\"{}\" failures=\"{}\">\n",
            self.findings.len().max(1),
            self.summary.errors
        );
        if self.findings.is_empty() {
            out.push_str(&format!(
                "  <testcase classname=\"vector.audit\" name=\"{}\" />\n",
                xml_escape(&self.url)
            ));
        } else {
            for f in &self.findings {
                let name = xml_escape(&format!(
                    "{:?}: {}",
                    f.kind,
                    f.target.as_deref().unwrap_or(&self.url)
                ));
                if f.severity == AuditSeverity::Error {
                    let first_line = f.message.lines().next().unwrap_or(&f.message);
                    let attr = xml_escape(first_line);
                    let body = xml_escape(&f.message);
                    out.push_str(&format!(
                        "  <testcase classname=\"vector.audit\" name=\"{name}\">\n    <failure message=\"{attr}\">{body}</failure>\n  </testcase>\n"
                    ));
                } else {
                    out.push_str(&format!(
                        "  <testcase classname=\"vector.audit\" name=\"{name}\" />\n"
                    ));
                }
            }
        }
        out.push_str("</testsuite>\n");
        out
    }

    /// Emits a zero-LLM Playwright regression `.spec.ts` covering every audited route,
    /// asserting zero console errors, zero page exceptions, zero HTTP >= 400 responses,
    /// and zero broken images (`naturalWidth === 0`).
    pub fn to_playwright_spec(&self, routes: &[String]) -> String {
        let mut out = String::from(
            "// Auto-generated by `vector audit --emit-regression`\n\
             import { expect, test } from '@playwright/test';\n\n\
             const ROUTES = [\n",
        );
        if routes.is_empty() {
            let escaped = self.url.replace('\\', "\\\\").replace('\'', "\\'");
            out.push_str(&format!("  '{escaped}',\n"));
        } else {
            for route in routes {
                let escaped = route.replace('\\', "\\\\").replace('\'', "\\'");
                out.push_str(&format!("  '{escaped}',\n"));
            }
        }
        out.push_str(
            "];\n\n\
             for (const url of ROUTES) {\n\
               test(`audit: ${url}`, async ({ page }) => {\n\
                 const consoleErrors: string[] = [];\n\
                 const pageErrors: string[] = [];\n\
                 const badResponses: string[] = [];\n\n\
                 page.on('console', (msg) => {\n\
                   if (msg.type() === 'error') consoleErrors.push(msg.text());\n\
                 });\n\
                 page.on('pageerror', (err) => pageErrors.push(err.message));\n\
                 page.on('response', (res) => {\n\
                   if (res.status() >= 400) badResponses.push(`${res.status()} ${res.url()}`);\n\
                 });\n\n\
                 await page.goto(url, { waitUntil: 'networkidle' });\n\n\
                 const brokenImages = await page.evaluate(() =>\n\
                   Array.from(document.querySelectorAll('img'))\n\
                     .filter((img) => img.complete && img.naturalWidth === 0)\n\
                     .map((img) => img.getAttribute('src') || '<inline-img>')\n\
                 );\n\n\
                 expect(consoleErrors, 'console errors').toEqual([]);\n\
                 expect(pageErrors, 'uncaught page errors').toEqual([]);\n\
                 expect(badResponses, 'HTTP >= 400 responses').toEqual([]);\n\
                 expect(brokenImages, 'broken images').toEqual([]);\n\
               });\n\
             }\n",
        );
        out
    }
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Returns a canonicalized same-origin crawl URL (stripping `#fragment`),
/// or `None` if `candidate` is off-origin, non-HTTP(S), or points to a static asset.
pub fn normalize_same_origin_url(base_origin: &str, candidate: &str) -> Option<String> {
    let trimmed = candidate.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("tel:")
        || trimmed.starts_with("javascript:")
        || trimmed.starts_with("data:")
    {
        return None;
    }

    let without_hash = trimmed.split('#').next().unwrap_or(trimmed);
    let origin_prefix = base_origin.trim_end_matches('/');
    let (cand_scheme, cand_rest) = without_hash.split_once("://")?;
    let (base_scheme, base_rest) = origin_prefix.split_once("://")?;
    if !cand_scheme.eq_ignore_ascii_case(base_scheme) || !cand_rest.starts_with(base_rest) {
        return None;
    }
    let after_origin = &cand_rest[base_rest.len()..];
    if !after_origin.is_empty() && !after_origin.starts_with('/') && !after_origin.starts_with('?')
    {
        return None;
    }

    let normalized = if after_origin.is_empty() || after_origin.starts_with('?') {
        format!(
            "{}://{base_rest}/{after_origin}",
            base_scheme.to_ascii_lowercase()
        )
    } else {
        format!(
            "{}://{base_rest}{after_origin}",
            base_scheme.to_ascii_lowercase()
        )
    };

    let path_only = normalized
        .split('?')
        .next()
        .unwrap_or(&normalized)
        .to_ascii_lowercase();
    for ext in [
        ".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".ico", ".pdf", ".zip", ".tar", ".gz",
        ".css", ".js", ".woff", ".woff2", ".mp4", ".mp3",
    ] {
        if path_only.ends_with(ext) {
            return None;
        }
    }

    Some(normalized)
}

/// Extracts the scheme+host(+port) origin from an HTTP(S) URL.
pub fn extract_origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();
    if scheme_lower != "http" && scheme_lower != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    Some(format!("{scheme_lower}://{authority}"))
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

    #[test]
    fn normalizes_same_origin_crawl_urls_and_skips_assets_and_external() {
        let origin = extract_origin("http://127.0.0.1:4174/docs?a=1#top");
        assert_eq!(origin.as_deref(), Some("http://127.0.0.1:4174"));

        assert_eq!(
            normalize_same_origin_url("http://127.0.0.1:4174", "http://127.0.0.1:4174/about#team"),
            Some("http://127.0.0.1:4174/about".to_string())
        );
        // Reject external origins and sneaky prefix collisions
        assert_eq!(
            normalize_same_origin_url(
                "http://127.0.0.1:4174",
                "https://github.com/rufatazizzade/vector"
            ),
            None
        );
        assert_eq!(
            normalize_same_origin_url("http://example.com", "http://example.com.evil.test/x"),
            None
        );
        // Reject fragments, mailto, and binary assets
        assert_eq!(
            normalize_same_origin_url("http://127.0.0.1:4174", "#section"),
            None
        );
        assert_eq!(
            normalize_same_origin_url("http://127.0.0.1:4174", "mailto:hi@acme.dev"),
            None
        );
        assert_eq!(
            normalize_same_origin_url("http://127.0.0.1:4174", "http://127.0.0.1:4174/logo.svg"),
            None
        );
        // Normalize empty path to `/` and handle uppercase schemes
        assert_eq!(
            extract_origin("HTTPS://example.com/app"),
            Some("https://example.com".to_string())
        );
        assert_eq!(
            normalize_same_origin_url("https://example.com", "https://example.com"),
            Some("https://example.com/".to_string())
        );
        assert_eq!(
            normalize_same_origin_url("https://example.com", "HTTPS://example.com?tab=1"),
            Some("https://example.com/?tab=1".to_string())
        );
    }

    #[test]
    fn emits_playwright_regression_spec_for_audited_routes() {
        let report = AuditReport::new("https://example.com/", "Home", "0", vec![]);
        let spec = report.to_playwright_spec(&[
            "https://example.com/".to_string(),
            "https://example.com/checkout".to_string(),
        ]);
        assert!(spec.contains("import { expect, test } from '@playwright/test';"));
        assert!(spec.contains("'https://example.com/'"));
        assert!(spec.contains("'https://example.com/checkout'"));
        assert!(spec.contains("consoleErrors"));
        assert!(spec.contains("pageErrors"));
        assert!(spec.contains("badResponses"));
        assert!(spec.contains("brokenImages"));
    }

    #[test]
    fn formats_valid_junit_xml_with_escaping() {
        let clean = AuditReport::new("https://example.com/?a=1&b=2", "Home", "0", vec![]);
        let clean_xml = clean.to_junit_xml();
        assert!(clean_xml.contains("tests=\"1\" failures=\"0\""));
        assert!(clean_xml.contains("https://example.com/?a=1&amp;b=2"));

        let dirty = AuditReport::new(
            "https://example.com",
            "Home",
            "0",
            vec![AuditFinding {
                kind: AuditFindingKind::ConsoleError,
                severity: AuditSeverity::Error,
                message: "bad <script> & \"quote\"".to_string(),
                target: Some("https://example.com".to_string()),
            }],
        );
        let dirty_xml = dirty.to_junit_xml();
        assert!(dirty_xml.contains("failures=\"1\""));
        assert!(dirty_xml.contains("&lt;script&gt; &amp; &quot;quote&quot;"));
    }
}
