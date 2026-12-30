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
                if opts.apply {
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
