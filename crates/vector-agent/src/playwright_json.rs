//! Parser for structured Playwright JSON reporter output (`--reporter=json`).

use serde::Deserialize;

use crate::error::AgentError;
use crate::heal::BrokenLocator;
use crate::playwright_log::{
    extract_code_frame_line, extract_locator_from_line, is_code_frame_context_line, ParsedFailure,
};

#[derive(Debug, Deserialize, Default)]
struct PlaywrightReport {
    #[serde(default)]
    suites: Vec<Suite>,
}

#[derive(Debug, Deserialize, Default)]
struct Suite {
    #[serde(default)]
    suites: Vec<Suite>,
    #[serde(default)]
    specs: Vec<Spec>,
}

#[derive(Debug, Deserialize, Default)]
struct Spec {
    #[serde(default)]
    file: String,
    #[serde(default)]
    line: usize,
    #[serde(default)]
    tests: Vec<TestEntry>,
}

#[derive(Debug, Deserialize, Default)]
struct TestEntry {
    #[serde(default)]
    status: String,
    #[serde(default)]
    results: Vec<TestResult>,
}

#[derive(Debug, Deserialize, Default)]
struct TestResult {
    #[serde(default)]
    status: String,
    #[serde(default)]
    errors: Vec<TestError>,
}

#[derive(Debug, Deserialize, Default)]
struct TestError {
    #[serde(default)]
    message: String,
    #[serde(default)]
    snippet: Option<String>,
    #[serde(default)]
    location: Option<ErrorLocation>,
}

#[derive(Debug, Deserialize, Default)]
struct ErrorLocation {
    #[serde(default)]
    file: String,
    #[serde(default)]
    line: usize,
}

/// Parses structured Playwright JSON reporter output (`playwright test --reporter=json`)
/// and extracts failing locators with exact file/line locations.
///
/// Passed, skipped, and flaky tests (tests whose final status is `"expected"`,
/// `"skipped"`, or `"flaky"`) are ignored so only genuine failures are proposed.
pub fn parse_playwright_json(json: &str) -> Result<Vec<ParsedFailure>, AgentError> {
    let report: PlaywrightReport = serde_json::from_str(json)
        .map_err(|err| AgentError::Provider(format!("invalid Playwright JSON report: {err}")))?;

    let mut results = Vec::new();
    for suite in &report.suites {
        collect_suite(suite, &mut results);
    }
    Ok(results)
}

fn collect_suite(suite: &Suite, out: &mut Vec<ParsedFailure>) {
    for nested in &suite.suites {
        collect_suite(nested, out);
    }
    for spec in &suite.specs {
        for test in &spec.tests {
            // Skip passed, skipped, and flaky tests that succeeded on retry.
            if matches!(test.status.as_str(), "expected" | "skipped" | "flaky") {
                continue;
            }
            for result in &test.results {
                if !matches!(
                    result.status.as_str(),
                    "failed" | "timedOut" | "interrupted"
                ) {
                    continue;
                }
                for error in &result.errors {
                    let file = error
                        .location
                        .as_ref()
                        .filter(|l| !l.file.is_empty())
                        .map_or_else(|| spec.file.clone(), |l| l.file.clone());
                    let fallback_line = error
                        .location
                        .as_ref()
                        .filter(|l| l.line > 0)
                        .map_or(spec.line, |l| l.line)
                        .max(1);

                    let combined = match &error.snippet {
                        Some(snippet) => format!("{}\n{}", error.message, snippet),
                        None => error.message.clone(),
                    };
                    let cleaned = strip_ansi(&combined);
                    let mut current_line = fallback_line;

                    for line in cleaned.lines() {
                        if let Some(frame_line) = extract_code_frame_line(line) {
                            current_line = frame_line;
                        } else if is_code_frame_context_line(line) {
                            continue;
                        }
                        if let Some((locator, raw)) = extract_locator_from_line(line) {
                            let duplicate = out
                                .iter()
                                .any(|f| f.raw_expression == raw && f.broken.file_path == file);
                            if !duplicate {
                                let broken = BrokenLocator::from_locator(
                                    file.clone(),
                                    current_line,
                                    locator,
                                );
                                out.push(ParsedFailure {
                                    broken,
                                    raw_expression: raw,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Removes ANSI SGR escape sequences (`ESC [ ... m`) from Playwright error strings.
fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use vector_dom::PlaywrightLocator;

    #[test]
    fn parses_nested_suites_strips_ansi_and_skips_flaky_and_passed() {
        let json = r#"{
          "suites": [
            {
              "suites": [
                {
                  "specs": [
                    {
                      "file": "tests/checkout.spec.ts",
                      "line": 3,
                      "tests": [
                        {
                          "status": "unexpected",
                          "results": [
                            {
                              "status": "timedOut",
                              "errors": [
                                {
                                  "message": "\u001b[31mError:\u001b[39m locator.click: Test timeout exceeded.\nCall log:\n  - waiting for getByRole('button', { name: 'Continue to payment' })",
                                  "snippet": "   6 |   await page.getByLabel('Work email').fill('alex@acme.dev');\n>  7 |   await page.getByRole('button', { name: 'Continue to payment' }).click();",
                                  "location": {
                                    "file": "tests/checkout.spec.ts",
                                    "line": 7
                                  }
                                }
                              ]
                            }
                          ]
                        }
                      ]
                    },
                    {
                      "file": "tests/flaky.spec.ts",
                      "line": 10,
                      "tests": [
                        {
                          "status": "flaky",
                          "results": [
                            {
                              "status": "failed",
                              "errors": [
                                {
                                  "message": "waiting for getByRole('button', { name: 'Retry me' })"
                                }
                              ]
                            }
                          ]
                        }
                      ]
                    },
                    {
                      "file": "tests/ok.spec.ts",
                      "line": 1,
                      "tests": [
                        {
                          "status": "expected",
                          "results": [{ "status": "passed", "errors": [] }]
                        }
                      ]
                    }
                  ]
                }
              ]
            }
          ]
        }"#;

        let failures = parse_playwright_json(json).unwrap_or_default();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].broken.file_path, "tests/checkout.spec.ts");
        assert_eq!(failures[0].broken.line, 7);
        assert_eq!(
            failures[0].broken.locator,
            PlaywrightLocator::Role {
                role: "button".to_string(),
                name: Some("Continue to payment".to_string()),
                exact: false,
            }
        );
    }

    #[test]
    fn returns_empty_for_all_passing_report() {
        let json = r#"{ "suites": [] }"#;
        let failures = parse_playwright_json(json).unwrap_or_default();
        assert!(failures.is_empty());
    }

    #[test]
    fn rejects_malformed_json() {
        let err = parse_playwright_json("{ not valid json");
        assert!(err.is_err());
    }
}
