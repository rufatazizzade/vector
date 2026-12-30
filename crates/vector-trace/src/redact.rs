//! Automatic secret redaction for Vector trace steps.
//!
//! Ensures plaintext credentials (passwords, API keys, tokens) are never persisted
//! to JSONL traces, replacing them with `${TEST_*}` placeholders that compile cleanly
//! to `process.env.TEST_* ?? ''` in Playwright `.spec.ts` files.

use vector_dom::PlaywrightLocator;

use crate::schema::{TraceDocument, TraceOperation, TraceStep};

const SENSITIVE_KEYWORDS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "api_key",
    "apikey",
    "api key",
    "authorization",
    "bearer",
    "credit_card",
    "credit card",
    "cvv",
    "ssn",
];

/// Returns `true` when `field_hint` looks like a credential or secret input.
pub fn is_sensitive_field(field_hint: &str) -> bool {
    let lower = field_hint.to_ascii_lowercase();
    SENSITIVE_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

/// Converts a sensitive field label into a deterministic uppercase env-var name
/// prefixed with `TEST_` (e.g. `"Password"` -> `"TEST_PASSWORD"`).
pub fn env_var_for_field(field_hint: &str) -> String {
    let mut slug = String::new();
    let mut last_underscore = false;
    for ch in field_hint.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_uppercase());
            last_underscore = false;
        } else if !last_underscore && !slug.is_empty() {
            slug.push('_');
            last_underscore = true;
        }
    }
    let trimmed = slug.trim_matches('_');
    if trimmed.is_empty() {
        "TEST_SECRET".to_string()
    } else if trimmed.starts_with("TEST_") {
        trimmed.to_string()
    } else {
        format!("TEST_{trimmed}")
    }
}

/// Extracts a field hint from a step's ranked Playwright locators (label, placeholder, name, test_id).
fn infer_field_hint(step: &TraceStep) -> Option<&str> {
    for loc in &step.locators {
        match loc {
            PlaywrightLocator::Label { text, .. }
            | PlaywrightLocator::Placeholder { text, .. }
            | PlaywrightLocator::Text { text, .. } => {
                if is_sensitive_field(text) {
                    return Some(text.as_str());
                }
            }
            PlaywrightLocator::Role {
                name: Some(name), ..
            } => {
                if is_sensitive_field(name) {
                    return Some(name.as_str());
                }
            }
            PlaywrightLocator::TestId { test_id } => {
                if is_sensitive_field(test_id) {
                    return Some(test_id.as_str());
                }
            }
            PlaywrightLocator::Css { selector } => {
                if is_sensitive_field(selector) {
                    return Some(selector.as_str());
                }
            }
            PlaywrightLocator::Role { name: None, .. } => {}
        }
    }
    None
}

/// Redacts plaintext values inside `Fill` or `Type` operations when `field_hint`
/// (or the step's locator metadata) indicates a sensitive input.
///
/// Already-parameterized `${VAR}` values are left untouched. Returns `true` if redacted.
pub fn redact_step_secrets(step: &mut TraceStep, field_hint: Option<&str>) -> bool {
    let sensitive_hint = field_hint
        .filter(|h| is_sensitive_field(h))
        .map(str::to_string)
        .or_else(|| infer_field_hint(step).map(str::to_string));

    let Some(hint) = sensitive_hint else {
        return false;
    };
    let placeholder = format!("${{{}}}", env_var_for_field(&hint));

    match &mut step.operation {
        TraceOperation::Fill { value } if !is_env_placeholder(value) => {
            *value = placeholder;
            true
        }
        TraceOperation::Type { text, .. } if !is_env_placeholder(text) => {
            *text = placeholder;
            true
        }
        _ => false,
    }
}

/// Redacts sensitive `Fill` and `Type` values across an entire [`TraceDocument`].
/// Returns the number of steps redacted.
pub fn redact_trace_secrets(doc: &mut TraceDocument) -> usize {
    let mut count = 0;
    for step in &mut doc.steps {
        if redact_step_secrets(step, None) {
            count += 1;
        }
    }
    count
}

fn is_env_placeholder(value: &str) -> bool {
    value.starts_with("${") && value.ends_with('}') && value.len() > 3
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{StepOutcome, TraceHeader};

    #[test]
    fn detects_sensitive_fields_and_generates_env_vars() {
        assert!(is_sensitive_field("Password"));
        assert!(is_sensitive_field("Confirm API Key"));
        assert!(is_sensitive_field("bearer_token"));
        assert!(!is_sensitive_field("Work email"));

        assert_eq!(env_var_for_field("Password"), "TEST_PASSWORD");
        assert_eq!(env_var_for_field("API Key"), "TEST_API_KEY");
        assert_eq!(env_var_for_field("TEST_TOKEN"), "TEST_TOKEN");
        assert_eq!(env_var_for_field("!!!"), "TEST_SECRET");
    }

    #[test]
    fn redacts_password_fill_and_leaves_non_sensitive_and_placeholders() {
        let mut pw_step = TraceStep::new(
            0,
            TraceOperation::Fill {
                value: "super-secret-123".to_string(),
            },
            "https://app.example.com/login",
            "https://app.example.com/login",
            StepOutcome::Passed,
        )
        .with_locators(vec![PlaywrightLocator::Label {
            text: "Password".to_string(),
            exact: true,
        }]);

        assert!(redact_step_secrets(&mut pw_step, None));
        assert_eq!(
            pw_step.operation,
            TraceOperation::Fill {
                value: "${TEST_PASSWORD}".to_string()
            }
        );
        // Second pass leaves placeholder untouched
        assert!(!redact_step_secrets(&mut pw_step, None));

        let mut doc = TraceDocument::new(TraceHeader::new("Login"));
        let mut email_step = TraceStep::new(
            0,
            TraceOperation::Fill {
                value: "alex@acme.dev".to_string(),
            },
            "https://app.example.com/login",
            "https://app.example.com/login",
            StepOutcome::Passed,
        )
        .with_locators(vec![PlaywrightLocator::Label {
            text: "Work email".to_string(),
            exact: true,
        }]);
        email_step.seq = 1;
        pw_step.operation = TraceOperation::Fill {
            value: "another-secret".to_string(),
        };
        doc.push_step(pw_step);
        doc.push_step(email_step);

        assert_eq!(redact_trace_secrets(&mut doc), 1);
        let serialized = serde_json::to_string(&doc).unwrap_or_default();
        assert!(!serialized.contains("another-secret"));
        assert!(serialized.contains("${TEST_PASSWORD}"));
        assert!(serialized.contains("alex@acme.dev"));
    }
}
