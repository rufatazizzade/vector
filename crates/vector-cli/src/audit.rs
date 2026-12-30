//! Objective bug-oracle audit command (`vector audit`).

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use anyhow::{bail, Result};
use chrono::Utc;
use serde::Deserialize;
use vector_agent::{
    extract_origin, normalize_same_origin_url, AuditFinding, AuditFindingKind, AuditReport,
    AuditSeverity,
};
use vector_browser::{ConsoleLevel, LaunchConfig};
use vector_daemon::{
    flush_screencast_frames, LiveBrowser, StartScreencastParams, StorageState,
    DEFAULT_SCREENCAST_CAPACITY,
};

/// Output format for `vector audit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditFormat {
    Text,
    Json,
    Markdown,
    Junit,
}

impl AuditFormat {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            "markdown" | "md" => Ok(Self::Markdown),
            "junit" | "xml" => Ok(Self::Junit),
            other => {
                bail!("unsupported audit format '{other}' (use text, json, markdown, or junit)")
            }
        }
    }
}

/// Options for `vector audit`.
#[derive(Debug, Clone)]
pub struct AuditOptions {
    pub url: String,
    pub storage_state: Option<String>,
    pub format: AuditFormat,
    pub fail_on_error: bool,
    pub settle_ms: u64,
    pub crawl: bool,
    pub max_pages: usize,
    pub emit_regression: Option<String>,
    pub screenshot_dir: Option<String>,
    pub record_on_failure: Option<String>,
    pub report_out: Option<String>,
    pub headful: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DomAuditPayload {
    #[serde(default)]
    broken_images: Vec<String>,
    #[serde(default)]
    horizontal_overflow: Option<String>,
    #[serde(default)]
    unlabeled_controls: Vec<String>,
    #[serde(default)]
    links: Vec<String>,
}

const DOM_AUDIT_JS: &str = r"JSON.stringify((() => {
  const brokenImages = [];
  for (const img of document.querySelectorAll('img')) {
    if (img.complete && img.naturalWidth === 0) {
      brokenImages.push(img.getAttribute('src') || '<inline-img>');
    }
  }
  const sw = document.documentElement.scrollWidth;
  const iw = window.innerWidth;
  const horizontalOverflow = sw > iw + 1 ? `scrollWidth ${sw}px > innerWidth ${iw}px` : null;

  const unlabeledControls = [];
  for (const el of document.querySelectorAll('button, a[href]')) {
    const style = window.getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden') continue;
    const text = (el.innerText || el.textContent || '').trim();
    const aria = (el.getAttribute('aria-label') || '').trim();
    const title = (el.getAttribute('title') || '').trim();
    const imgAlt = Array.from(el.querySelectorAll('img')).some(i => (i.getAttribute('alt') || '').trim().length > 0);
    if (!text && !aria && !title && !imgAlt) {
      const id = el.id ? `#${el.id}` : el.tagName.toLowerCase();
      unlabeledControls.push(id);
    }
  }
  const links = Array.from(document.querySelectorAll('a[href]')).map(a => a.href);
  return { brokenImages, horizontalOverflow, unlabeledControls, links };
})())";

/// Launches Chrome, navigates to `opts.url`, collects CDP telemetry + DOM/layout
/// bug-oracle checks, prints the report, and optionally exits non-zero on errors.
pub async fn run_audit(opts: AuditOptions) -> Result<()> {
    let mut browser = LiveBrowser::launch(LaunchConfig {
        headless: !opts.headful,
        ..LaunchConfig::default()
    })
    .await?;

    if let Some(state_path) = &opts.storage_state {
        let state = StorageState::load_from_file(state_path).await?;
        browser.import_storage_state(&state).await?;
    }

    if opts.record_on_failure.is_some() {
        let sc_params = StartScreencastParams {
            format: Some("jpeg".to_string()),
            quality: Some(70),
            every_nth_frame: Some(1),
            ..StartScreencastParams::default()
        };
        if let Err(err) = browser
            .start_screencast(sc_params, DEFAULT_SCREENCAST_CAPACITY)
            .await
        {
            eprintln!("Warning: failed to start screencast recording: {err}");
        }
    }

    let origin = extract_origin(&opts.url);
    let max_pages = if opts.crawl { opts.max_pages.max(1) } else { 1 };
    let start_url = origin
        .as_deref()
        .and_then(|o| normalize_same_origin_url(o, &opts.url))
        .unwrap_or_else(|| opts.url.split('#').next().unwrap_or(&opts.url).to_string());

    let mut queue: VecDeque<String> = VecDeque::from([start_url.clone()]);
    let mut visited: HashSet<String> = HashSet::from([start_url]);
    let mut findings: Vec<AuditFinding> = Vec::new();
    let mut screenshots: Vec<String> = Vec::new();
    let mut first_url = opts.url.clone();
    let mut first_title = String::new();
    let mut audited_routes: Vec<String> = Vec::new();
    let mut pages_audited: usize = 0;

    while let Some(target_url) = queue.pop_front() {
        if pages_audited >= max_pages {
            break;
        }
        let errors_before = findings
            .iter()
            .filter(|f| f.severity == AuditSeverity::Error)
            .count();
        browser.navigate(&target_url).await?;
        if opts.settle_ms > 0 {
            tokio::time::sleep(Duration::from_millis(opts.settle_ms)).await;
        }

        let current_url = browser
            .current_url()
            .await
            .unwrap_or_else(|_| target_url.clone());
        let normalized_current = origin
            .as_deref()
            .and_then(|o| normalize_same_origin_url(o, &current_url))
            .unwrap_or_else(|| current_url.clone());
        visited.insert(normalized_current.clone());
        let title = browser.title().await.unwrap_or_default();
        if pages_audited == 0 {
            first_url.clone_from(&current_url);
            first_title = title;
        }
        if !audited_routes.contains(&normalized_current) {
            audited_routes.push(normalized_current);
        }
        pages_audited += 1;

        let telemetry = browser.drain_telemetry().await;
        let dom_raw = browser.eval_string(DOM_AUDIT_JS).await.unwrap_or_default();

        for entry in telemetry.console {
            if entry.level == ConsoleLevel::Error {
                findings.push(AuditFinding {
                    kind: AuditFindingKind::ConsoleError,
                    severity: AuditSeverity::Error,
                    message: entry.text,
                    target: entry.url.or_else(|| Some(current_url.clone())),
                });
            }
        }

        for exc in telemetry.exceptions {
            findings.push(AuditFinding {
                kind: AuditFindingKind::PageException,
                severity: AuditSeverity::Error,
                message: exc.message,
                target: exc.url.or_else(|| Some(current_url.clone())),
            });
        }

        for req in telemetry.network {
            if req.failed {
                findings.push(AuditFinding {
                    kind: AuditFindingKind::NetworkFailure,
                    severity: AuditSeverity::Error,
                    message: format!(
                        "{} {} failed ({})",
                        req.method,
                        req.url,
                        req.error_text.as_deref().unwrap_or("network error")
                    ),
                    target: Some(req.url),
                });
            } else if let Some(status) = req.status {
                if status >= 400 {
                    findings.push(AuditFinding {
                        kind: AuditFindingKind::NetworkFailure,
                        severity: AuditSeverity::Error,
                        message: format!("HTTP {status} on {} {}", req.method, req.url),
                        target: Some(req.url),
                    });
                }
            }
        }

        if let Ok(dom) = serde_json::from_str::<DomAuditPayload>(&dom_raw) {
            for src in dom.broken_images {
                findings.push(AuditFinding {
                    kind: AuditFindingKind::BrokenImage,
                    severity: AuditSeverity::Error,
                    message: format!("Broken image (naturalWidth === 0): {src}"),
                    target: Some(format!("{current_url} :: {src}")),
                });
            }
            if let Some(msg) = dom.horizontal_overflow {
                findings.push(AuditFinding {
                    kind: AuditFindingKind::HorizontalOverflow,
                    severity: AuditSeverity::Warning,
                    message: msg,
                    target: Some(current_url.clone()),
                });
            }
            for sel in dom.unlabeled_controls {
                findings.push(AuditFinding {
                    kind: AuditFindingKind::UnlabeledControl,
                    severity: AuditSeverity::Warning,
                    message: "Interactive control missing text, aria-label, title, or img alt"
                        .to_string(),
                    target: Some(format!("{current_url} :: {sel}")),
                });
            }

            if opts.crawl {
                if let Some(ref base_origin) = origin {
                    for href in dom.links {
                        if visited.len() >= max_pages {
                            break;
                        }
                        if let Some(norm) = normalize_same_origin_url(base_origin, &href) {
                            if visited.insert(norm.clone()) {
                                queue.push_back(norm);
                            }
                        }
                    }
                }
            }
        }

        let errors_after = findings
            .iter()
            .filter(|f| f.severity == AuditSeverity::Error)
            .count();
        if errors_after > errors_before {
            if let Some(dir) = &opts.screenshot_dir {
                match browser.capture_screenshot_base64().await {
                    Ok(b64) => match decode_base64(&b64) {
                        Ok(bytes) => {
                            tokio::fs::create_dir_all(dir).await?;
                            let path = std::path::Path::new(dir)
                                .join(format!("audit-page-{pages_audited}.png"));
                            tokio::fs::write(&path, bytes).await?;
                            screenshots.push(path.display().to_string());
                        }
                        Err(err) => {
                            eprintln!(
                                "Warning: failed to decode screenshot for {current_url}: {err}"
                            );
                        }
                    },
                    Err(err) => {
                        eprintln!("Warning: failed to capture screenshot for {current_url}: {err}");
                    }
                }
            }
        }
    }

    let recorded_frames = if opts.record_on_failure.is_some() {
        browser.stop_screencast().await.unwrap_or_default()
    } else {
        Vec::new()
    };

    let _ = browser.close().await;

    let title_label = if opts.crawl {
        format!("{first_title} ({pages_audited} page(s) crawled)")
    } else {
        first_title
    };
    let report = AuditReport::new(first_url, title_label, Utc::now().to_rfc3339(), findings)
        .with_screenshots(screenshots);

    if let Some(dir) = &opts.record_on_failure {
        if !report.is_clean() {
            match flush_screencast_frames(dir, &recorded_frames).await {
                Ok(written) if !written.is_empty() => {
                    eprintln!(
                        "Saved {} screencast frame(s) + manifest to {dir}",
                        recorded_frames.len()
                    );
                }
                Ok(_) => {}
                Err(err) => {
                    eprintln!("Warning: failed to flush screencast frames to {dir}: {err}");
                }
            }
        }
    }

    if let Some(spec_path) = &opts.emit_regression {
        let path = std::path::Path::new(spec_path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent).await?;
            }
        }
        tokio::fs::write(path, report.to_playwright_spec(&audited_routes)).await?;
        eprintln!("Wrote Playwright regression spec to {spec_path}");
    }

    let rendered = match opts.format {
        AuditFormat::Text => report.to_text(),
        AuditFormat::Json => format!("{}\n", serde_json::to_string_pretty(&report)?),
        AuditFormat::Markdown => report.to_markdown(),
        AuditFormat::Junit => report.to_junit_xml(),
    };

    if let Some(report_path) = &opts.report_out {
        let path = std::path::Path::new(report_path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent).await?;
            }
        }
        tokio::fs::write(path, &rendered).await?;
        eprintln!("Wrote audit report to {report_path}");
    } else {
        print!("{rendered}");
    }

    if opts.fail_on_error && !report.is_clean() {
        bail!("audit found {} error-level issue(s)", report.summary.errors);
    }

    Ok(())
}

/// Minimal dependency-free base64 decoder for CDP `Page.captureScreenshot` payloads.
fn decode_base64(input: &str) -> Result<Vec<u8>> {
    fn val(b: u8) -> Result<u8> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => bail!("invalid base64 byte: {b}"),
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    let (chunks, rem) = clean.as_chunks::<4>();
    if !rem.is_empty() {
        bail!(
            "invalid base64 length: expected multiple of 4, got {} trailing byte(s)",
            rem.len()
        );
    }
    for chunk in chunks {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}
