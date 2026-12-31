//! Automatic secret redaction for Vector trace steps.
//!
//! Ensures plaintext credentials (passwords, API keys, tokens, session cookies,
//! and sensitive URL query parameters) are never persisted to JSONL traces,
//! replacing sensitive input fields with `${TEST_*}` placeholders that compile
//! cleanly to `process.env.TEST_* ?? ''` in Playwright `.spec.ts` files and
//! scrubbing embedded secret patterns with `[REDACTED]`.

use serde_json::Value;
use vector_dom::PlaywrightLocator;

use crate::schema::{StepOutcome, TraceAssertion, TraceDocument, TraceOperation, TraceStep};

const REDACTED_MARKER: &str = "[REDACTED]";
const STRICT_PLACEHOLDER: &str = "${TEST_REDACTED}";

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
    "cookie",
    "session",
    "credit_card",
    "credit card",
    "cvv",
    "ssn",
];

/// Case-insensitive key names redacted in `key=value` contexts (URL query
/// parameters, cookies, and session strings).
const SENSITIVE_KV_KEYS: &[&str] = &[
    "access_token",
    "refresh_token",
    "auth_token",
    "id_token",
    "client_secret",
    "session_id",
    "sessionid",
    "session",
    "api_key",
    "apikey",
    "password",
    "passwd",
    "secret",
    "token",
    "sid",
    "jwt",
    "csrf",
    "xsrf",
];

/// Case-sensitive API key prefixes matched at word boundaries.
const API_KEY_PREFIXES: &[(&str, bool, usize)] = &[
    // (prefix, case_sensitive, min_suffix_len)
    ("sk-", true, 8),
    ("ghp_", true, 8),
    ("gho_", true, 8),
    ("ghu_", true, 8),
    ("ghs_", true, 8),
    ("ghr_", true, 8),
    ("AKIA", true, 8),
];

/// Options controlling trace secret redaction behavior.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RedactionOptions {
    /// When `true`, masks all unknown non-placeholder `Fill` and `Type` input
    /// values with `${TEST_REDACTED}` even when the field label does not match
    /// a known sensitive keyword.
    pub strict: bool,
}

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

/// Scrubs secret patterns from an arbitrary string in place.
///
/// Covers:
/// - `Bearer <token>` and `Authorization: <scheme?> <token>` headers
/// - API key prefixes (`sk-...`, `ghp_...`, `gho_...`, `ghu_...`, `ghs_...`, `ghr_...`, `AKIA...`)
/// - Cookie/session and sensitive URL query `key=value` pairs (`session=...`, `sid=...`, `token=...`,
///   `api_key=...`, `password=...`, `access_token=...`, `secret=...`, etc.)
///
/// Already-redacted `[REDACTED]` values and `${VAR}` placeholders are left untouched.
/// Returns `true` if `input` was modified.
pub fn redact_text_secrets(input: &mut String) -> bool {
    let redacted = scrub_patterns(input);
    if redacted == *input {
        false
    } else {
        *input = redacted;
        true
    }
}

fn scrub_patterns(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let prev = if i > 0 { Some(bytes[i - 1]) } else { None };
        let at_word_boundary = prev.is_none_or(|b| !b.is_ascii_alphanumeric());

        // 1. Authorization: <scheme?> <token>
        if at_word_boundary {
            if let Some((prefix_end, val_end)) = match_authorization_header(input, i) {
                let value = &input[prefix_end..val_end];
                if !value.is_empty() && !is_already_redacted(value) {
                    out.push_str(&input[i..prefix_end]);
                    out.push_str(REDACTED_MARKER);
                    i = val_end;
                    continue;
                }
            }
        }

        // 2. Bearer <token>
        if at_word_boundary {
            if let Some((prefix_end, val_end)) = match_bearer_token(input, i) {
                let token = &input[prefix_end..val_end];
                if !token.is_empty() && !is_already_redacted(token) {
                    out.push_str(&input[i..prefix_end]);
                    out.push_str(REDACTED_MARKER);
                    i = val_end;
                    continue;
                }
            }
        }

        // 3. Sensitive key=value (cookies, session strings, URL query parameters)
        if at_word_boundary {
            if let Some((eq_end, val_end)) = match_sensitive_kv(input, i) {
                let value = &input[eq_end..val_end];
                if !value.is_empty() && !is_already_redacted(value) {
                    out.push_str(&input[i..eq_end]);
                    out.push_str(REDACTED_MARKER);
                    i = val_end;
                    continue;
                }
            }
        }

        // 4. API key prefixes (sk-..., ghp_..., AKIA...)
        if at_word_boundary {
            if let Some(end) = match_api_key(input, i) {
                out.push_str(REDACTED_MARKER);
                i = end;
                continue;
            }
        }

        let ch_len = input[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&input[i..i + ch_len]);
        i += ch_len;
    }

    out
}

fn starts_with_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack.len() >= needle.len()
        && haystack.is_char_boundary(needle.len())
        && haystack[..needle.len()].eq_ignore_ascii_case(needle)
}

fn is_header_value_end(b: u8) -> bool {
    matches!(b, b'\r' | b'\n' | b'"' | b'\'' | b',' | b';')
}

fn is_token_end(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(
            b,
            b'&' | b';' | b'#' | b'"' | b'\'' | b',' | b')' | b']' | b'}'
        )
}

fn is_api_key_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn scan_value_end(input: &str, start: usize) -> usize {
    let rest = &input[start..];
    if rest.starts_with(REDACTED_MARKER) {
        return start + REDACTED_MARKER.len();
    }
    if rest.starts_with("${") {
        if let Some(rel_close) = rest.find('}') {
            return start + rel_close + 1;
        }
    }
    let bytes = input.as_bytes();
    let mut end = start;
    while end < bytes.len() && !is_token_end(bytes[end]) {
        end += 1;
    }
    end
}

fn match_authorization_header(input: &str, start: usize) -> Option<(usize, usize)> {
    let rest = &input[start..];
    let key = "authorization";
    if !starts_with_ignore_ascii_case(rest, key) {
        return None;
    }
    let bytes = input.as_bytes();
    let mut pos = start + key.len();
    if pos >= bytes.len() || bytes[pos] != b':' {
        return None;
    }
    pos += 1;
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
        pos += 1;
    }
    if pos >= bytes.len() {
        return None;
    }

    // Preserve scheme prefix if present (e.g. "Bearer " or "Basic ").
    for scheme in ["bearer", "basic"] {
        let after_colon = &input[pos..];
        if starts_with_ignore_ascii_case(after_colon, scheme) {
            let mut after_scheme = pos + scheme.len();
            if after_scheme < bytes.len() && matches!(bytes[after_scheme], b' ' | b'\t') {
                while after_scheme < bytes.len() && matches!(bytes[after_scheme], b' ' | b'\t') {
                    after_scheme += 1;
                }
                let val_end = scan_value_end(input, after_scheme);
                if val_end > after_scheme {
                    return Some((after_scheme, val_end));
                }
            }
        }
    }

    let mut val_end = pos;
    while val_end < bytes.len() && !is_header_value_end(bytes[val_end]) {
        val_end += 1;
    }
    while val_end > pos && bytes[val_end - 1].is_ascii_whitespace() {
        val_end -= 1;
    }
    if val_end > pos {
        Some((pos, val_end))
    } else {
        None
    }
}

fn match_bearer_token(input: &str, start: usize) -> Option<(usize, usize)> {
    let rest = &input[start..];
    let prefix = "bearer";
    if !starts_with_ignore_ascii_case(rest, prefix) {
        return None;
    }
    let bytes = input.as_bytes();
    let mut pos = start + prefix.len();
    if pos >= bytes.len() || !matches!(bytes[pos], b' ' | b'\t') {
        return None;
    }
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
        pos += 1;
    }
    let val_end = scan_value_end(input, pos);
    if val_end > pos {
        Some((pos, val_end))
    } else {
        None
    }
}

fn match_sensitive_kv(input: &str, start: usize) -> Option<(usize, usize)> {
    let rest = &input[start..];
    let bytes = input.as_bytes();
    for key in SENSITIVE_KV_KEYS {
        if starts_with_ignore_ascii_case(rest, key) {
            let eq_pos = start + key.len();
            if eq_pos < bytes.len() && bytes[eq_pos] == b'=' {
                // Ignore comparison operators (`==`).
                if eq_pos + 1 < bytes.len() && bytes[eq_pos + 1] == b'=' {
                    continue;
                }
                let val_start = eq_pos + 1;
                let val_end = scan_value_end(input, val_start);
                if val_end > val_start {
                    return Some((val_start, val_end));
                }
            }
        }
    }
    None
}

fn match_api_key(input: &str, start: usize) -> Option<usize> {
    let rest = &input[start..];
    let bytes = input.as_bytes();
    for &(prefix, case_sensitive, min_suffix) in API_KEY_PREFIXES {
        let matched = if case_sensitive {
            rest.starts_with(prefix)
        } else {
            starts_with_ignore_ascii_case(rest, prefix)
        };
        if matched {
            let mut end = start + prefix.len();
            while end < bytes.len() && is_api_key_char(bytes[end]) {
                end += 1;
            }
            if end - (start + prefix.len()) >= min_suffix {
                return Some(end);
            }
        }
    }
    None
}

fn redact_json_value(value: &mut Value) -> bool {
    let mut changed = false;
    match value {
        Value::String(s) => {
            if redact_text_secrets(s) {
                changed = true;
            }
        }
        Value::Array(items) => {
            for item in items {
                if redact_json_value(item) {
                    changed = true;
                }
            }
        }
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if let Value::String(s) = v {
                    if redact_text_secrets(s) {
                        changed = true;
                    } else if is_sensitive_field(k)
                        && !is_already_redacted(s)
                        && !s.contains(REDACTED_MARKER)
                    {
                        *s = format!("${{{}}}", env_var_for_field(k));
                        changed = true;
                    }
                } else if redact_json_value(v) {
                    changed = true;
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
    changed
}

fn redact_assertion(assertion: &mut TraceAssertion) -> bool {
    match assertion {
        TraceAssertion::UrlContains { substring } => redact_text_secrets(substring),
        TraceAssertion::UrlEquals { url } => redact_text_secrets(url),
        TraceAssertion::TextVisible { text } => redact_text_secrets(text),
        TraceAssertion::ElementValueEquals { expected, .. } => redact_text_secrets(expected),
        TraceAssertion::Custom { description } => redact_text_secrets(description),
        TraceAssertion::ElementVisible { .. }
        | TraceAssertion::ElementHidden { .. }
        | TraceAssertion::ElementChecked { .. }
        | TraceAssertion::NoConsoleErrors
        | TraceAssertion::NoFailedRequests => false,
    }
}

fn redact_input_value(
    target: &mut String,
    sensitive_hint: Option<&str>,
    options: RedactionOptions,
) -> bool {
    if is_already_redacted(target) {
        return false;
    }
    if let Some(hint) = sensitive_hint {
        *target = format!("${{{}}}", env_var_for_field(hint));
        return true;
    }
    if redact_text_secrets(target) {
        return true;
    }
    if options.strict {
        *target = STRICT_PLACEHOLDER.to_string();
        return true;
    }
    false
}

/// Redacts plaintext secrets inside a [`TraceStep`] using the supplied [`RedactionOptions`].
///
/// Handles sensitive field hints, secret patterns in URLs/diffs/operations/assertions/outcomes,
/// and strict masking of all unknown `Fill` and `Type` values when `options.strict` is `true`.
/// Already-parameterized `${VAR}` values and `[REDACTED]` markers are left untouched.
/// Returns `true` if any part of the step was redacted.
pub fn redact_step_secrets_with_options(
    step: &mut TraceStep,
    field_hint: Option<&str>,
    options: RedactionOptions,
) -> bool {
    let sensitive_hint = field_hint
        .filter(|h| is_sensitive_field(h))
        .map(str::to_string)
        .or_else(|| infer_field_hint(step).map(str::to_string));

    let mut changed = false;

    changed |= redact_text_secrets(&mut step.url_before);
    changed |= redact_text_secrets(&mut step.url_after);
    changed |= redact_text_secrets(&mut step.diff_text);

    match &mut step.operation {
        TraceOperation::Fill { value } => {
            changed |= redact_input_value(value, sensitive_hint.as_deref(), options);
        }
        TraceOperation::Type { text, .. } => {
            changed |= redact_input_value(text, sensitive_hint.as_deref(), options);
        }
        TraceOperation::Navigate { url } => {
            changed |= redact_text_secrets(url);
        }
        TraceOperation::Select { values } => {
            for val in values {
                changed |= redact_text_secrets(val);
            }
        }
        TraceOperation::WaitFor { condition, .. } => {
            changed |= redact_text_secrets(condition);
        }
        TraceOperation::Assert { assertion } => {
            changed |= redact_assertion(assertion);
        }
        TraceOperation::Custom { payload, .. } => {
            changed |= redact_json_value(payload);
        }
        TraceOperation::Click { .. }
        | TraceOperation::Press { .. }
        | TraceOperation::Check
        | TraceOperation::Uncheck
        | TraceOperation::Hover
        | TraceOperation::Scroll { .. }
        | TraceOperation::Screenshot { .. } => {}
    }

    match &mut step.outcome {
        StepOutcome::Failed { reason } => {
            changed |= redact_text_secrets(reason);
        }
        StepOutcome::Healed { original_error, .. } => {
            changed |= redact_text_secrets(original_error);
        }
        StepOutcome::Passed => {}
    }

    changed
}

/// Redacts plaintext values inside `Fill` or `Type` operations when `field_hint`
/// (or the step's locator metadata) indicates a sensitive input, and scrubs secret
/// patterns across URLs, diffs, operations, assertions, and failure messages.
///
/// Already-parameterized `${VAR}` values are left untouched. Returns `true` if redacted.
pub fn redact_step_secrets(step: &mut TraceStep, field_hint: Option<&str>) -> bool {
    redact_step_secrets_with_options(step, field_hint, RedactionOptions::default())
}

/// Redacts sensitive data across an entire [`TraceDocument`] (header and all steps)
/// using the supplied [`RedactionOptions`]. Returns the number of redacted records
/// (steps plus 1 if the header was modified).
pub fn redact_trace_secrets_with_options(
    doc: &mut TraceDocument,
    options: RedactionOptions,
) -> usize {
    let mut count = 0;

    let mut header_changed = false;
    if let Some(goal) = &mut doc.header.goal {
        header_changed |= redact_text_secrets(goal);
    }
    if let Some(start_url) = &mut doc.header.start_url {
        header_changed |= redact_text_secrets(start_url);
    }
    for (key, value) in &mut doc.header.metadata {
        if redact_text_secrets(value) {
            header_changed = true;
        } else if is_sensitive_field(key)
            && !is_already_redacted(value)
            && !value.contains(REDACTED_MARKER)
        {
            *value = format!("${{{}}}", env_var_for_field(key));
            header_changed = true;
        }
    }
    if header_changed {
        count += 1;
    }

    for step in &mut doc.steps {
        if redact_step_secrets_with_options(step, None, options) {
            count += 1;
        }
    }
    count
}

/// Redacts sensitive `Fill` and `Type` values and embedded secret patterns across
/// an entire [`TraceDocument`]. Returns the number of redacted records.
pub fn redact_trace_secrets(doc: &mut TraceDocument) -> usize {
    redact_trace_secrets_with_options(doc, RedactionOptions::default())
}

fn is_env_placeholder(value: &str) -> bool {
    value.starts_with("${") && value.ends_with('}') && value.len() > 3
}

fn is_already_redacted(value: &str) -> bool {
    value == REDACTED_MARKER || is_env_placeholder(value)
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
        assert!(is_sensitive_field("Cookie"));
        assert!(is_sensitive_field("session_id"));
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

    #[test]
    fn redacts_bearer_and_authorization_tokens() {
        let fake_jwt = ["demo_hdr", "demo_payload", "demo_sig"].join(".");
        let mut bearer = format!("Bearer {fake_jwt}");
        assert!(redact_text_secrets(&mut bearer));
        assert_eq!(bearer, "Bearer [REDACTED]");
        assert!(!redact_text_secrets(&mut bearer));

        let fake_hdr_tok = ["demo", "secret", "value"].join("_");
        let mut header = format!("Authorization: Bearer {fake_hdr_tok}");
        assert!(redact_text_secrets(&mut header));
        assert_eq!(header, "Authorization: Bearer [REDACTED]");
        assert!(!redact_text_secrets(&mut header));

        let mut basic = "Authorization: Basic dXNlcjpwYXNz".to_string();
        assert!(redact_text_secrets(&mut basic));
        assert_eq!(basic, "Authorization: Basic [REDACTED]");

        let mut raw_auth = "Authorization: raw-api-token-value".to_string();
        assert!(redact_text_secrets(&mut raw_auth));
        assert_eq!(raw_auth, "Authorization: [REDACTED]");
    }

    #[test]
    fn redacts_api_key_prefixes_with_word_boundaries() {
        let mut sk = "using key sk-proj-1234567890abcdef in call".to_string();
        assert!(redact_text_secrets(&mut sk));
        assert_eq!(sk, "using key [REDACTED] in call");

        let mut ghp = "token=ghp_1234567890abcdef1234".to_string();
        assert!(redact_text_secrets(&mut ghp));
        assert_eq!(ghp, "token=[REDACTED]");

        let mut ghp_bare = "ghp_1234567890abcdef1234".to_string();
        assert!(redact_text_secrets(&mut ghp_bare));
        assert_eq!(ghp_bare, "[REDACTED]");

        let mut aws = "AKIAIOSFODNN7EXAMPLE".to_string();
        assert!(redact_text_secrets(&mut aws));
        assert_eq!(aws, "[REDACTED]");

        // Word boundary prevents false positive on words ending in "sk-"
        let mut innocent = "task-1234567890abcdef".to_string();
        assert!(!redact_text_secrets(&mut innocent));
        assert_eq!(innocent, "task-1234567890abcdef");
    }

    #[test]
    fn redacts_cookies_and_sensitive_url_query_params() {
        let mut cookie = "session=abc123; sid=xyz789; token=tok456; theme=dark".to_string();
        assert!(redact_text_secrets(&mut cookie));
        assert_eq!(
            cookie,
            "session=[REDACTED]; sid=[REDACTED]; token=[REDACTED]; theme=dark"
        );
        assert!(!redact_text_secrets(&mut cookie));

        let mut url = "https://app.example.com/callback?token=t1&api_key=k2&password=p3&access_token=a4&secret=s5&page=2".to_string();
        assert!(redact_text_secrets(&mut url));
        assert_eq!(
            url,
            "https://app.example.com/callback?token=[REDACTED]&api_key=[REDACTED]&password=[REDACTED]&access_token=[REDACTED]&secret=[REDACTED]&page=2"
        );
        assert!(!redact_text_secrets(&mut url));

        let mut safe_url = "https://app.example.com/search?q=vector&page=2".to_string();
        assert!(!redact_text_secrets(&mut safe_url));
    }

    #[test]
    fn redacts_headers_urls_fill_and_diffs_in_document() {
        let header = TraceHeader::new("Auth Flow")
            .with_start_url("https://app.example.com/login?token=secret_tok&next=/home")
            .with_goal("Use Bearer my_goal_token to verify")
            .with_metadata("Authorization", "raw-secret-header")
            .with_metadata("Cookie", "session=sess_123; lang=en")
            .with_metadata("browser", "chromium");

        let mut doc = TraceDocument::new(header);
        let step = TraceStep::new(
            0,
            TraceOperation::Fill {
                value: "sk-live-1234567890abcdef".to_string(),
            },
            "https://app.example.com/settings?api_key=key123",
            "https://app.example.com/settings?access_token=acc456",
            StepOutcome::Failed {
                reason: "rejected ghp_abcdef1234567890".to_string(),
            },
        )
        .with_locators(vec![PlaywrightLocator::Label {
            text: "Note".to_string(),
            exact: true,
        }])
        .with_diff_text("~ [e1] value: \"\" -> \"AKIAIOSFODNN7EXAMPLE\"");
        doc.push_step(step);

        assert_eq!(redact_trace_secrets(&mut doc), 2);
        // Second pass must be idempotent.
        assert_eq!(redact_trace_secrets(&mut doc), 0);

        let serialized = serde_json::to_string(&doc).unwrap_or_default();
        for leak in [
            "secret_tok",
            "my_goal_token",
            "raw-secret-header",
            "sess_123",
            "sk-live-1234567890abcdef",
            "key123",
            "acc456",
            "ghp_abcdef1234567890",
            "AKIAIOSFODNN7EXAMPLE",
        ] {
            assert!(!serialized.contains(leak), "leaked secret: {leak}");
        }
        assert!(serialized.contains("lang=en"));
        assert!(serialized.contains("chromium"));
        assert!(serialized.contains("next=/home"));
    }

    #[test]
    fn strict_mode_masks_unknown_fill_and_type_values() {
        let mut doc = TraceDocument::new(TraceHeader::new("Strict"));

        let fill_step = TraceStep::new(
            0,
            TraceOperation::Fill {
                value: "alice@example.com".to_string(),
            },
            "https://app.example.com/login",
            "https://app.example.com/login",
            StepOutcome::Passed,
        )
        .with_locators(vec![PlaywrightLocator::Label {
            text: "Email".to_string(),
            exact: true,
        }]);

        let type_step = TraceStep::new(
            1,
            TraceOperation::Type {
                text: "42 Main St".to_string(),
                clear_first: false,
            },
            "https://app.example.com/profile",
            "https://app.example.com/profile",
            StepOutcome::Passed,
        );

        let placeholder_step = TraceStep::new(
            2,
            TraceOperation::Fill {
                value: "${CUSTOM_USER}".to_string(),
            },
            "https://app.example.com/login",
            "https://app.example.com/login",
            StepOutcome::Passed,
        );

        let pw_step = TraceStep::new(
            3,
            TraceOperation::Fill {
                value: "hunter2".to_string(),
            },
            "https://app.example.com/login",
            "https://app.example.com/login",
            StepOutcome::Passed,
        )
        .with_locators(vec![PlaywrightLocator::Label {
            text: "Password".to_string(),
            exact: true,
        }]);

        doc.push_step(fill_step);
        doc.push_step(type_step);
        doc.push_step(placeholder_step);
        doc.push_step(pw_step);

        let redacted =
            redact_trace_secrets_with_options(&mut doc, RedactionOptions { strict: true });
        assert_eq!(redacted, 3);
        assert_eq!(
            doc.steps[0].operation,
            TraceOperation::Fill {
                value: "${TEST_REDACTED}".to_string(),
            }
        );
        assert_eq!(
            doc.steps[1].operation,
            TraceOperation::Type {
                text: "${TEST_REDACTED}".to_string(),
                clear_first: false,
            }
        );
        assert_eq!(
            doc.steps[2].operation,
            TraceOperation::Fill {
                value: "${CUSTOM_USER}".to_string(),
            }
        );
        assert_eq!(
            doc.steps[3].operation,
            TraceOperation::Fill {
                value: "${TEST_PASSWORD}".to_string(),
            }
        );

        // Idempotent on second strict pass
        assert_eq!(
            redact_trace_secrets_with_options(&mut doc, RedactionOptions { strict: true }),
            0
        );
    }

    #[test]
    fn redacts_custom_payload_json_and_assertions() {
        let mut step = TraceStep::new(
            0,
            TraceOperation::Custom {
                action: "api_call".to_string(),
                payload: serde_json::json!({
                    "headers": {
                        "Authorization": "Bearer json_secret_token",
                        "Cookie": "sid=cookie_secret; mode=compact"
                    },
                    "url": "https://api.example.com/v1?secret=query_secret",
                    "password": "plain_json_password",
                    "label": "harmless"
                }),
            },
            "https://api.example.com",
            "https://api.example.com",
            StepOutcome::Passed,
        );

        assert!(redact_step_secrets(&mut step, None));
        let serialized = serde_json::to_string(&step).unwrap_or_default();
        assert!(!serialized.contains("json_secret_token"));
        assert!(!serialized.contains("cookie_secret"));
        assert!(!serialized.contains("query_secret"));
        assert!(!serialized.contains("plain_json_password"));
        assert!(serialized.contains("mode=compact"));
        assert!(serialized.contains("harmless"));

        let mut assert_step = TraceStep::new(
            1,
            TraceOperation::Assert {
                assertion: TraceAssertion::UrlEquals {
                    url: "https://app.example.com/ok?token=assert_tok".to_string(),
                },
            },
            "https://app.example.com",
            "https://app.example.com",
            StepOutcome::Passed,
        );
        assert!(redact_step_secrets(&mut assert_step, None));
        assert_eq!(
            assert_step.operation,
            TraceOperation::Assert {
                assertion: TraceAssertion::UrlEquals {
                    url: "https://app.example.com/ok?token=[REDACTED]".to_string(),
                },
            }
        );
    }
}
