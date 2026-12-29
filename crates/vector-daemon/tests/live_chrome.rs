//! Live headless Chrome end-to-end integration test against `vector-fixtures`.

use vector_daemon::LiveBrowser;
use vector_dom::SemanticRole;
use vector_fixtures::FixtureServer;

#[tokio::test]
#[ignore = "requires local Chrome/Chromium; run with cargo test -p vector-daemon --test live_chrome -- --ignored"]
async fn live_chrome_checkout_flow() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = FixtureServer::start().await?;
    let mut browser = LiveBrowser::launch_headless().await?;

    let url = fixtures.url("/checkout");
    let current = browser.navigate(&url).await?;
    assert!(
        current.contains("/checkout"),
        "expected /checkout URL, got {current}"
    );

    let snap = browser.snapshot().await?;
    assert!(
        !snap.nodes.is_empty(),
        "expected non-empty semantic snapshot from live Chrome"
    );

    let email_node = snap
        .nodes
        .iter()
        .find(|n| matches!(n.role, SemanticRole::Textbox | SemanticRole::Searchbox))
        .ok_or("expected email textbox in /checkout snapshot")?;
    let email_ref = email_node.ref_id.to_string();

    browser.fill(&email_ref, "alex@company.com").await?;

    let after_fill = browser.snapshot().await?;
    let btn_node = after_fill
        .nodes
        .iter()
        .find(|n| n.role == SemanticRole::Button && n.state.enabled)
        .ok_or("expected enabled submit button after filling email")?;
    let btn_ref = btn_node.ref_id.to_string();

    browser.click(&btn_ref).await?;

    let page_text = browser.eval_string("document.body.innerText").await?;
    assert!(
        page_text.contains("alex@company.com") || page_text.to_lowercase().contains("confirm"),
        "expected confirmation text after checkout click, got: {page_text}"
    );

    browser.close().await?;
    fixtures.shutdown().await?;
    Ok(())
}
