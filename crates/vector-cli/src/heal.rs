//! Self-healing command for broken Playwright locators (`vector heal`).

use anyhow::Result;
use vector_agent::{heal_locator, BrokenLocator};
use vector_browser::LaunchConfig;
use vector_daemon::LiveBrowser;
use vector_dom::PlaywrightLocator;

/// Options for `vector heal`.
#[derive(Debug, Clone)]
pub struct HealOptions {
    pub url: String,
    pub file: String,
    pub line: usize,
    pub role: Option<String>,
    pub name: Option<String>,
    pub label: Option<String>,
    pub test_id: Option<String>,
    pub selector: Option<String>,
    pub min_score: f64,
    pub headful: bool,
}

/// Navigates to `opts.url`, snapshots the live DOM, and prints a unified diff patch
/// for the best replacement Playwright locator.
pub async fn run_heal(opts: HealOptions) -> Result<()> {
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
        anyhow::bail!("provide one of --role, --label, --test-id, --selector, or --name");
    };

    let broken = BrokenLocator::from_locator(&opts.file, opts.line, locator);
    let mut browser = LiveBrowser::launch(LaunchConfig {
        headless: !opts.headful,
        ..LaunchConfig::default()
    })
    .await?;

    browser.navigate(&opts.url).await?;
    let snapshot = browser.snapshot().await?;
    let patch = heal_locator(&broken, &snapshot, opts.min_score)?;
    let _ = browser.close().await;

    println!("{}", patch.unified_diff);
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "original": patch.broken.original_ts,
            "replacement": patch.proposal.replacement_ts,
            "node_ref": patch.proposal.node_ref.as_str(),
            "score": patch.proposal.score,
            "reason": patch.proposal.reason,
        }))?
    );
    Ok(())
}
