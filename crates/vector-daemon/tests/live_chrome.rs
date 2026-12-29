//! Live headless Chrome end-to-end integration tests against `vector-fixtures`.

use std::time::Duration;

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

#[tokio::test]
#[ignore = "requires local Chrome/Chromium; run with cargo test -p vector-daemon --test live_chrome -- --ignored"]
async fn live_chrome_delayed_button() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = FixtureServer::start().await?;
    let mut browser = LiveBrowser::launch_headless().await?;

    let url = fixtures.url("/delayed");
    let current = browser.navigate(&url).await?;
    assert!(
        current.contains("/delayed"),
        "expected /delayed URL, got {current}"
    );

    let mut delayed_btn_ref = None;
    for _ in 0..40 {
        let snap = browser.snapshot().await?;
        if let Some(btn) = snap.nodes.iter().find(|n| {
            n.role == SemanticRole::Button && n.name.to_lowercase().contains("continue after delay")
        }) {
            delayed_btn_ref = Some(btn.ref_id.to_string());
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let btn_ref = delayed_btn_ref.ok_or("delayed button did not mount in time on /delayed")?;
    browser.click(&btn_ref).await?;

    let page_text = browser.eval_string("document.body.innerText").await?;
    assert!(
        page_text.contains("Delayed button clicked"),
        "expected 'Delayed button clicked' after click, got: {page_text}"
    );

    browser.close().await?;
    fixtures.shutdown().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires local Chrome/Chromium; run with cargo test -p vector-daemon --test live_chrome -- --ignored"]
async fn live_chrome_overlay_hit_test() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = FixtureServer::start().await?;
    let mut browser = LiveBrowser::launch_headless().await?;

    let url = fixtures.url("/overlay");
    let current = browser.navigate(&url).await?;
    assert!(
        current.contains("/overlay"),
        "expected /overlay URL, got {current}"
    );

    let snap = browser.snapshot().await?;
    let target_node = snap
        .nodes
        .iter()
        .find(|n| {
            n.role == SemanticRole::Button && n.name.to_lowercase().contains("protected action")
        })
        .ok_or("expected Protected Action button in /overlay snapshot")?;
    let dismiss_node = snap
        .nodes
        .iter()
        .find(|n| {
            n.role == SemanticRole::Button && n.name.to_lowercase().contains("dismiss overlay")
        })
        .ok_or("expected Dismiss Overlay button in /overlay snapshot")?;

    let target_ref = target_node.ref_id.clone();
    let dismiss_ref = dismiss_node.ref_id.to_string();

    let blocked_probe = browser.probe_element(&target_ref).await?;
    assert!(
        !blocked_probe.hit_target_ok,
        "expected target button to be obscured while overlay is open, got: {blocked_probe:?}"
    );
    assert!(
        blocked_probe.obscured_by.is_some(),
        "expected obscured_by to be populated while overlay is open, got: {blocked_probe:?}"
    );

    browser.click(&dismiss_ref).await?;

    let after_dismiss = browser.snapshot().await?;
    let clear_target = after_dismiss
        .nodes
        .iter()
        .find(|n| {
            n.role == SemanticRole::Button && n.name.to_lowercase().contains("protected action")
        })
        .ok_or("expected Protected Action button after dismissing overlay")?;
    let clear_target_ref = clear_target.ref_id.clone();

    let clear_probe = browser.probe_element(&clear_target_ref).await?;
    assert!(
        clear_probe.hit_target_ok,
        "expected target button to be clickable after dismissing overlay, got: {clear_probe:?}"
    );

    browser.click(clear_target_ref.as_str()).await?;

    let page_text = browser.eval_string("document.body.innerText").await?;
    assert!(
        page_text.contains("Protected action triggered"),
        "expected 'Protected action triggered' after clicking target button, got: {page_text}"
    );

    browser.close().await?;
    fixtures.shutdown().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires local Chrome/Chromium; run with cargo test -p vector-daemon --test live_chrome -- --ignored"]
async fn live_chrome_spa_navigation() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = FixtureServer::start().await?;
    let mut browser = LiveBrowser::launch_headless().await?;

    let url = fixtures.url("/spa");
    let current = browser.navigate(&url).await?;
    assert!(current.contains("/spa"), "expected /spa URL, got {current}");

    let marker = browser
        .eval_string(
            "(() => { window.__vectorSpaMarker = 'alive'; return window.__vectorSpaMarker; })()",
        )
        .await?;
    assert_eq!(marker, "alive");

    let snap = browser.snapshot().await?;
    let settings_btn = snap
        .nodes
        .iter()
        .find(|n| n.role == SemanticRole::Button && n.name.to_lowercase().contains("settings"))
        .ok_or("expected Settings button in /spa snapshot")?;
    let settings_ref = settings_btn.ref_id.to_string();

    browser.click(&settings_ref).await?;

    let updated_url = browser.current_url().await?;
    assert!(
        updated_url.contains("/spa#settings"),
        "expected URL to update to /spa#settings, got: {updated_url}"
    );

    let page_text = browser.eval_string("document.body.innerText").await?;
    assert!(
        page_text.contains("Configure runtime timeouts"),
        "expected Settings view content in DOM, got: {page_text}"
    );

    let marker_after = browser.eval_string("window.__vectorSpaMarker").await?;
    assert_eq!(
        marker_after, "alive",
        "expected SPA navigation without full page reload"
    );

    browser.close().await?;
    fixtures.shutdown().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires local Chrome/Chromium; run with cargo test -p vector-daemon --test live_chrome -- --ignored"]
async fn live_chrome_auth_cookie_flow() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = FixtureServer::start().await?;
    let mut browser = LiveBrowser::launch_headless().await?;

    let url = fixtures.url("/auth/login");
    let current = browser.navigate(&url).await?;
    assert!(
        current.contains("/auth/login"),
        "expected /auth/login URL, got {current}"
    );

    let snap = browser.snapshot().await?;
    let email_node = snap
        .nodes
        .iter()
        .find(|n| n.role == SemanticRole::Textbox && n.name.to_lowercase().contains("email"))
        .ok_or("expected email input on /auth/login")?;
    let password_node = snap
        .nodes
        .iter()
        .find(|n| n.role == SemanticRole::Textbox && n.name.to_lowercase().contains("password"))
        .ok_or("expected password input on /auth/login")?;
    let submit_node = snap
        .nodes
        .iter()
        .find(|n| n.role == SemanticRole::Button && n.name.to_lowercase().contains("sign in"))
        .ok_or("expected Sign In button on /auth/login")?;

    let email_ref = email_node.ref_id.to_string();
    let password_ref = password_node.ref_id.to_string();
    let submit_ref = submit_node.ref_id.to_string();

    browser.fill(&email_ref, "demo@vector.local").await?;
    browser.fill(&password_ref, "vector-demo").await?;
    browser.click(&submit_ref).await?;

    let mut landed_url = String::new();
    for _ in 0..40 {
        landed_url = browser.current_url().await?;
        if landed_url.contains("/auth/dashboard") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        landed_url.contains("/auth/dashboard"),
        "expected redirect to /auth/dashboard, got: {landed_url}"
    );

    let page_text = browser.eval_string("document.body.innerText").await?;
    assert!(
        page_text.contains("Authenticated Dashboard"),
        "expected dashboard heading after login, got: {page_text}"
    );
    assert!(
        page_text.contains("active fixture session cookie"),
        "expected active session message on dashboard, got: {page_text}"
    );

    browser.close().await?;
    fixtures.shutdown().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires local Chrome/Chromium; run with cargo test -p vector-daemon --test live_chrome -- --ignored"]
async fn live_chrome_trace_to_playwright_spec() -> Result<(), Box<dyn std::error::Error>> {
    use vector_compile::{compile_trace, CompileOptions};
    use vector_dom::synthesize_locators;
    use vector_trace::{StepOutcome, TraceDocument, TraceHeader, TraceOperation, TraceStep};

    let fixtures = FixtureServer::start().await?;
    let mut browser = LiveBrowser::launch_headless().await?;
    let url = fixtures.url("/checkout");
    let mut doc = TraceDocument::new(TraceHeader::new("checkout-e2e").with_start_url(&url));

    browser.navigate(&url).await?;
    doc.push_step(TraceStep::new(
        0,
        TraceOperation::Navigate { url: url.clone() },
        "",
        &url,
        StepOutcome::Passed,
    ));

    let snap = browser.snapshot().await?;
    let email_node = snap
        .nodes
        .iter()
        .find(|n| matches!(n.role, SemanticRole::Textbox | SemanticRole::Searchbox))
        .ok_or("expected email textbox")?;
    let email_ref = email_node.ref_id.to_string();
    let email_locators = synthesize_locators(email_node);
    browser.fill(&email_ref, "alex@company.com").await?;
    doc.push_step(
        TraceStep::new(
            1,
            TraceOperation::Fill {
                value: "alex@company.com".to_string(),
            },
            &url,
            &url,
            StepOutcome::Passed,
        )
        .with_target_ref(email_ref)
        .with_locators(email_locators),
    );

    let after_fill = browser.snapshot().await?;
    let btn_node = after_fill
        .nodes
        .iter()
        .find(|n| n.role == SemanticRole::Button && n.state.enabled)
        .ok_or("expected enabled submit button")?;
    let btn_ref = btn_node.ref_id.to_string();
    let btn_locators = synthesize_locators(btn_node);
    browser.click(&btn_ref).await?;
    doc.push_step(
        TraceStep::new(
            2,
            TraceOperation::Click { button: None },
            &url,
            &url,
            StepOutcome::Passed,
        )
        .with_target_ref(btn_ref)
        .with_locators(btn_locators),
    );

    let spec = compile_trace(&doc, &CompileOptions::default())?;
    assert!(spec.contains("import { test, expect } from '@playwright/test';"));
    assert!(spec.contains("page.goto("));
    assert!(spec.contains("alex@company.com"));
    assert!(spec.contains(".click()"));

    let _telemetry = browser.drain_telemetry().await;
    browser.close().await?;
    fixtures.shutdown().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires local Chrome/Chromium; run with cargo test -p vector-daemon --test live_chrome -- --ignored"]
async fn live_chrome_shadow_dom_form() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = FixtureServer::start().await?;
    let mut browser = LiveBrowser::launch_headless().await?;

    let url = fixtures.url("/shadow");
    browser.navigate(&url).await?;
    let snap = browser.snapshot().await?;

    let input = snap
        .nodes
        .iter()
        .find(|n| {
            matches!(n.role, SemanticRole::Textbox | SemanticRole::Searchbox)
                && n.name.to_lowercase().contains("shadow")
        })
        .ok_or("expected Shadow Username input in AX tree")?;
    let submit = snap
        .nodes
        .iter()
        .find(|n| {
            n.role == SemanticRole::Button && n.name.to_lowercase().contains("submit shadow form")
        })
        .ok_or("expected Submit Shadow Form button in AX tree")?;

    let input_ref = input.ref_id.to_string();
    let submit_ref = submit.ref_id.to_string();

    browser.fill(&input_ref, "vector-shadow").await?;
    browser.click(&submit_ref).await?;

    let text = browser.eval_string("document.body.innerText").await?;
    assert!(
        text.contains("Shadow submitted: vector-shadow"),
        "expected shadow submit status, got: {text}"
    );

    browser.close().await?;
    fixtures.shutdown().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires local Chrome/Chromium; run with cargo test -p vector-daemon --test live_chrome -- --ignored"]
async fn live_chrome_iframe_loads_child_document() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = FixtureServer::start().await?;
    let mut browser = LiveBrowser::launch_headless().await?;

    let url = fixtures.url("/iframe");
    browser.navigate(&url).await?;

    let mut frame_src = String::new();
    for _ in 0..30 {
        frame_src = browser
            .eval_string("document.querySelector('iframe')?.contentDocument?.body?.innerText || ''")
            .await?;
        if !frame_src.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        !frame_src.is_empty(),
        "expected embedded /iframe-child document to load inside parent /iframe"
    );

    browser.close().await?;
    fixtures.shutdown().await?;
    Ok(())
}
