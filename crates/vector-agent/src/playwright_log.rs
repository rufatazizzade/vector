//! Parser for extracting broken Playwright locators and source locations from CI failure output.

use vector_dom::PlaywrightLocator;

use crate::heal::BrokenLocator;

/// A single broken locator parsed from Playwright test output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFailure {
    /// Extracted broken locator metadata (file, line, parsed strategy, hints).
    pub broken: BrokenLocator,
    /// Raw locator expression snippet matched in the failure output.
    pub raw_expression: String,
}

/// Parses Playwright CLI/CI failure logs and returns every recognizable broken locator.
///
/// Recognizes common Playwright locator formats including:
/// - `getByRole('button', { name: 'Submit' })`
/// - `getByLabel('Email')`
/// - `getByPlaceholder('Enter email')`
/// - `getByTestId('submit-btn')`
/// - `getByText('Continue')`
/// - `locator('#old-id')`
///
/// Also captures the first matching `path/to/file.spec.ts:LINE:COL` stack frame when present.
pub fn parse_playwright_failures(output: &str) -> Vec<ParsedFailure> {
    let mut results = Vec::new();
    let default_loc =
        find_first_spec_location(output).unwrap_or_else(|| ("test.spec.ts".to_string(), 1));

    let mut current_file = default_loc.0;
    let mut current_line = default_loc.1;

    for line in output.lines() {
        if let Some((file, line_no)) = extract_spec_location(line) {
            current_file = file;
            current_line = line_no;
        }

        if let Some(frame_line) = extract_code_frame_line(line) {
            current_line = frame_line;
        } else if is_code_frame_context_line(line) {
            // Skip surrounding passing source lines shown in Playwright error frames
            // (e.g. `   6 |   await page.getByLabel('Work email').fill(...);`).
            continue;
        }

        if let Some((locator, raw)) = extract_locator_from_line(line) {
            let duplicate = results.iter().any(|f: &ParsedFailure| {
                f.raw_expression == raw && f.broken.file_path == current_file
            });
            if !duplicate {
                let broken =
                    BrokenLocator::from_locator(current_file.clone(), current_line, locator);
                results.push(ParsedFailure {
                    broken,
                    raw_expression: raw,
                });
            }
        }
    }

    results
}

/// Returns the line number when `line` is the highlighted failing line (`>  7 | ...`)
/// of a Playwright code frame.
pub(crate) fn extract_code_frame_line(line: &str) -> Option<usize> {
    let after_marker = line.trim_start().strip_prefix('>')?;
    let (num_part, _) = after_marker.split_once('|')?;
    let num_str = num_part.trim();
    if num_str.is_empty() || !num_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    num_str.parse::<usize>().ok()
}

/// Returns `true` for non-failing Playwright code-frame context lines (`   6 | ...`).
pub(crate) fn is_code_frame_context_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with('>') {
        return false;
    }
    let Some((prefix, _)) = trimmed.split_once('|') else {
        return false;
    };
    let num_str = prefix.trim();
    !num_str.is_empty() && num_str.chars().all(|c| c.is_ascii_digit())
}

fn find_first_spec_location(output: &str) -> Option<(String, usize)> {
    for line in output.lines() {
        if let Some(loc) = extract_spec_location(line) {
            return Some(loc);
        }
    }
    None
}

fn extract_spec_location(line: &str) -> Option<(String, usize)> {
    let trimmed = line.trim();
    for ext in [".spec.ts:", ".spec.js:", ".test.ts:", ".test.js:"] {
        if let Some(idx) = trimmed.find(ext) {
            let end_of_path = idx + ext.len() - 1;
            let prefix = &trimmed[..end_of_path];
            let path_start = prefix
                .rfind(|c: char| c.is_whitespace() || c == '(' || c == '[' || c == '›')
                .map_or(0, |p| p + 1);
            let file_path = prefix[path_start..].trim().to_string();
            let rest = &trimmed[end_of_path + 1..];
            let line_digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(line_no) = line_digits.parse::<usize>() {
                if !file_path.is_empty() {
                    return Some((file_path, line_no));
                }
            }
        }
    }
    None
}

pub(crate) fn extract_locator_from_line(line: &str) -> Option<(PlaywrightLocator, String)> {
    if let Some(args) = slice_call_args(line, "getByRole(") {
        let role = extract_quoted_arg(args)?;
        let name = extract_name_option(args);
        let exact = args.contains("exact: true");
        let raw = format!("getByRole({args})");
        return Some((PlaywrightLocator::Role { role, name, exact }, raw));
    }
    if let Some(args) = slice_call_args(line, "getByLabel(") {
        let text = extract_quoted_arg(args)?;
        let exact = args.contains("exact: true");
        let raw = format!("getByLabel({args})");
        return Some((PlaywrightLocator::Label { text, exact }, raw));
    }
    if let Some(args) = slice_call_args(line, "getByPlaceholder(") {
        let text = extract_quoted_arg(args)?;
        let exact = args.contains("exact: true");
        let raw = format!("getByPlaceholder({args})");
        return Some((PlaywrightLocator::Placeholder { text, exact }, raw));
    }
    if let Some(args) = slice_call_args(line, "getByTestId(") {
        let test_id = extract_quoted_arg(args)?;
        let raw = format!("getByTestId({args})");
        return Some((PlaywrightLocator::TestId { test_id }, raw));
    }
    if let Some(args) = slice_call_args(line, "getByText(") {
        let text = extract_quoted_arg(args)?;
        let exact = args.contains("exact: true");
        let raw = format!("getByText({args})");
        return Some((PlaywrightLocator::Text { text, exact }, raw));
    }
    if let Some(args) = slice_call_args(line, "locator(") {
        let selector = extract_quoted_arg(args)?;
        let raw = format!("locator({args})");
        return Some((PlaywrightLocator::Css { selector }, raw));
    }
    None
}

fn slice_call_args<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let start = line.find(marker)? + marker.len();
    let rest = &line[start..];
    let mut depth: usize = 1;
    let mut in_quote: Option<char> = None;
    let mut escaped = false;

    for (idx, ch) in rest.char_indices() {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => in_quote = Some(ch),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&rest[..idx]);
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_quoted_arg(s: &str) -> Option<String> {
    let trimmed = s.trim_start();
    let quote = trimmed.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let rest = &trimmed[quote.len_utf8()..];
    let mut out = String::new();
    let mut escaped = false;
    for ch in rest.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_name_option(args: &str) -> Option<String> {
    let idx = args.find("name:")?;
    let after = args[idx + "name:".len()..].trim_start();
    extract_quoted_arg(after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_typical_playwright_role_timeout_failure() {
        let log = r"
  1) tests/signup.spec.ts:14:5 › creates attendee account
     Error: locator.click: Timeout 30000ms exceeded.
     Call log:
       - waiting for getByRole('button', { name: 'Create Account', exact: true })
        ";

        let failures = parse_playwright_failures(log);
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].broken.file_path, "tests/signup.spec.ts");
        assert_eq!(failures[0].broken.line, 14);
        assert_eq!(
            failures[0].broken.locator,
            PlaywrightLocator::Role {
                role: "button".to_string(),
                name: Some("Create Account".to_string()),
                exact: true,
            }
        );
    }

    #[test]
    fn parses_label_testid_and_css_locators_and_dedups() {
        let log = r#"
  at tests/checkout.spec.ts:22:3
  waiting for getByLabel("Work email")
  waiting for getByLabel("Work email")
  waiting for getByTestId('submit-order')
  waiting for page.locator('#legacy-btn')
        "#;

        let failures = parse_playwright_failures(log);
        assert_eq!(failures.len(), 3);
        assert_eq!(
            failures[0].broken.locator,
            PlaywrightLocator::Label {
                text: "Work email".to_string(),
                exact: false,
            }
        );
        assert_eq!(
            failures[1].broken.locator,
            PlaywrightLocator::TestId {
                test_id: "submit-order".to_string(),
            }
        );
        assert_eq!(
            failures[2].broken.locator,
            PlaywrightLocator::Css {
                selector: "#legacy-btn".to_string(),
            }
        );
    }

    #[test]
    fn ignores_non_failing_code_frame_context_lines() {
        let log = r"
  1) tests/checkout.spec.ts:3:1 › checkout flow ────────────────────────────────────────────────────

    Test timeout of 15000ms exceeded.

    Error: locator.click: Test timeout of 15000ms exceeded.
    Call log:
      - waiting for getByRole('button', { name: 'Continue to payment' })


       5 |
       6 |   await page.getByLabel('Work email').fill('alex@acme.dev');
    >  7 |   await page.getByRole('button', { name: 'Continue to payment' }).click();
         |                                                                   ^
       8 |
       9 |   await expect(page.getByRole('status')).toContainText('Order confirmed');
      10 | });
        at /home/runner/work/vector-heal-demo/vector-heal-demo/tests/checkout.spec.ts:7:67
        ";

        let failures = parse_playwright_failures(log);
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].broken.file_path, "tests/checkout.spec.ts");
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
    fn returns_empty_when_no_locator_present() {
        let failures = parse_playwright_failures("All tests passed (12/12)");
        assert!(failures.is_empty());
    }
}
