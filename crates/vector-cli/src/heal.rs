//! Self-healing command for broken Playwright locators (`vector heal`).

use anyhow::{bail, Result};
use vector_agent::{
    heal_locator, parse_playwright_failures, parse_playwright_json, BrokenLocator, HealEvidence,
    DEFAULT_AMBIGUITY_MARGIN,
};
use vector_browser::LaunchConfig;
use vector_daemon::{LiveBrowser, StorageState};
use vector_dom::PlaywrightLocator;

/// Options for `vector heal`.
#[derive(Debug, Clone)]
pub struct HealOptions {
    pub url: String,
    pub from_log: Option<String>,
    pub from_json: Option<String>,
    pub apply: bool,
    pub allow_ambiguous: bool,
    pub file: String,
    pub line: usize,
    pub role: Option<String>,
    pub name: Option<String>,
    pub label: Option<String>,
    pub test_id: Option<String>,
    pub selector: Option<String>,
    pub min_score: f64,
    pub headful: bool,
    pub storage_state: Option<String>,
}

/// Returns `true` when a healed patch may be written to disk automatically.
///
/// Ambiguous candidates are blocked unless `allow_ambiguous` is explicitly set.
pub(crate) fn should_apply_heal(apply: bool, ambiguous: bool, allow_ambiguous: bool) -> bool {
    apply && (!ambiguous || allow_ambiguous)
}

/// Returns a human-readable rejection reason when `--apply` is blocked due to
/// ambiguous candidates, or `None` when the ambiguity guard did not trigger.
pub(crate) fn heal_rejection_reason(
    apply: bool,
    ambiguous: bool,
    allow_ambiguous: bool,
    margin: Option<f64>,
) -> Option<String> {
    if apply && ambiguous && !allow_ambiguous {
        let detail = margin.map_or_else(
            || "multiple equally plausible matches".to_string(),
            |m| format!("top candidates are within score margin {m:.3}"),
        );
        Some(format!(
            "ambiguous candidates ({detail}); pass --allow-ambiguous to override"
        ))
    } else {
        None
    }
}

/// Navigates to `opts.url`, snapshots the live DOM, and prints unified diff patches
/// for broken Playwright locators (from `--from-log` or explicit CLI flags).
pub async fn run_heal(opts: HealOptions) -> Result<()> {
    let targets: Vec<(BrokenLocator, Option<String>)> = if let Some(json_path) = &opts.from_json {
        let content = tokio::fs::read_to_string(json_path).await?;
        let parsed = parse_playwright_json(&content)?;
        if parsed.is_empty() {
            bail!("no failing Playwright locators found in {json_path}");
        }
        parsed
            .into_iter()
            .map(|p| (p.broken, Some(p.raw_expression)))
            .collect()
    } else if let Some(log_path) = &opts.from_log {
        let content = tokio::fs::read_to_string(log_path).await?;
        let parsed = parse_playwright_failures(&content);
        if parsed.is_empty() {
            bail!("no recognizable Playwright locators found in {log_path}");
        }
        parsed
            .into_iter()
            .map(|p| (p.broken, Some(p.raw_expression)))
            .collect()
    } else {
        let locator = if let Some(test_id) = opts.test_id {
            PlaywrightLocator::TestId { test_id }
        } else if let Some(text) = opts.label {
            PlaywrightLocator::Label { text, exact: false }
        } else if let Some(role) = opts.role {
            PlaywrightLocator::Role {
                role,
                name: opts.name,
                exact: false,
            }
        } else if let Some(selector) = opts.selector {
            PlaywrightLocator::Css { selector }
        } else if let Some(text) = opts.name {
            PlaywrightLocator::Text { text, exact: false }
        } else {
            bail!(
                "provide --from-json, --from-log, or one of --role, --label, --test-id, --selector, --name"
            );
        };
        vec![(
            BrokenLocator::from_locator(&opts.file, opts.line, locator),
            None,
        )]
    };

    let mut browser = LiveBrowser::launch(LaunchConfig {
        headless: !opts.headful,
        ..LaunchConfig::default()
    })
    .await?;

    if let Some(state_path) = &opts.storage_state {
        let state = StorageState::load_from_file(state_path).await?;
        browser.import_storage_state(&state).await?;
    }

    browser.navigate(&opts.url).await?;
    let snapshot = browser.snapshot().await?;
    let _ = browser.close().await;

    let mut results = Vec::new();
    for (broken, raw_expr) in targets {
        let evidence = HealEvidence::from_snapshot(&broken, &snapshot, 3, DEFAULT_AMBIGUITY_MARGIN);
        match heal_locator(&broken, &snapshot, opts.min_score) {
            Ok(patch) => {
                println!("{}", patch.unified_diff);
                let mut applied = false;
                let rejected_reason = heal_rejection_reason(
                    opts.apply,
                    evidence.ambiguous,
                    opts.allow_ambiguous,
                    evidence.margin,
                );
                if let Some(reason) = &rejected_reason {
                    eprintln!(
                        "Warning: refusing to auto-apply heal for {}:{} ({}): {reason}",
                        patch.broken.file_path, patch.broken.line, patch.broken.original_ts
                    );
                }
                if should_apply_heal(opts.apply, evidence.ambiguous, opts.allow_ambiguous) {
                    let needle = raw_expr.as_deref().unwrap_or(&patch.broken.original_ts);
                    let replacement = patch
                        .proposal
                        .replacement_ts
                        .strip_prefix("page.")
                        .unwrap_or(&patch.proposal.replacement_ts);
                    let clean_needle = needle.strip_prefix("page.").unwrap_or(needle);
                    if let Ok(source) = tokio::fs::read_to_string(&patch.broken.file_path).await {
                        if source.contains(clean_needle) {
                            let updated = source.replacen(clean_needle, replacement, 1);
                            tokio::fs::write(&patch.broken.file_path, updated).await?;
                            applied = true;
                        }
                    }
                }
                results.push(serde_json::json!({
                    "file": patch.broken.file_path,
                    "line": patch.broken.line,
                    "original": patch.broken.original_ts,
                    "replacement": patch.proposal.replacement_ts,
                    "node_ref": patch.proposal.node_ref.as_str(),
                    "score": patch.proposal.score,
                    "reason": patch.proposal.reason,
                    "applied": applied,
                    "rejected_reason": rejected_reason,
                    "ambiguous": evidence.ambiguous,
                    "evidence_margin": evidence.margin,
                    "evidence_markdown": evidence.to_markdown(),
                }));
            }
            Err(err) => {
                eprintln!(
                    "Could not heal {}:{} ({}): {err}",
                    broken.file_path, broken.line, broken.original_ts
                );
            }
        }
    }

    if results.is_empty() {
        bail!(
            "no locator could be healed above min_score {}",
            opts.min_score
        );
    }

    println!("{}", serde_json::to_string_pretty(&results)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_proposal_rejected_when_apply_without_override() {
        assert!(!should_apply_heal(true, true, false));
        let reason = heal_rejection_reason(true, true, false, Some(0.0));
        assert!(reason.is_some());
        let text = reason.unwrap_or_default();
        assert!(text.contains("ambiguous candidates"));
        assert!(text.contains("0.000"));
        assert!(text.contains("pass --allow-ambiguous to override"));
    }

    #[test]
    fn non_ambiguous_proposal_applied_when_apply_true() {
        assert!(should_apply_heal(true, false, false));
        assert!(should_apply_heal(true, false, true));
        assert_eq!(heal_rejection_reason(true, false, false, Some(0.42)), None);
        assert_eq!(heal_rejection_reason(true, false, true, Some(0.42)), None);
    }

    #[test]
    fn ambiguous_proposal_allowed_only_with_allow_ambiguous() {
        assert!(should_apply_heal(true, true, true));
        assert_eq!(heal_rejection_reason(true, true, true, Some(0.02)), None);
    }

    #[test]
    fn apply_false_never_applies() {
        assert!(!should_apply_heal(false, false, false));
        assert!(!should_apply_heal(false, false, true));
        assert!(!should_apply_heal(false, true, false));
        assert!(!should_apply_heal(false, true, true));
        assert_eq!(heal_rejection_reason(false, true, false, Some(0.0)), None);
    }

    #[test]
    fn rejection_reason_without_margin_is_clear() {
        let reason = heal_rejection_reason(true, true, false, None).unwrap_or_default();
        assert!(reason.contains("ambiguous candidates"));
        assert!(reason.contains("multiple equally plausible matches"));
        assert!(reason.contains("pass --allow-ambiguous to override"));
    }
}
