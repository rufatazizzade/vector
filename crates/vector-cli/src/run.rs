//! End-to-end autonomous agent runner (`vector run "<goal>"`).

use std::sync::Arc;
use std::time::Instant;

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use tokio::sync::Mutex;
use vector_agent::{
    AgentConfig, AgentError, AgentRunner, OpenAiCompatibleConfig, OpenAiCompatibleProvider,
    ToolCall, ToolExecutor,
};
use vector_browser::LaunchConfig;
use vector_compile::{compile_trace, CompileOptions};
use vector_daemon::{
    flush_screencast_frames, LiveBrowser, StartScreencastParams, DEFAULT_SCREENCAST_CAPACITY,
};
use vector_dom::{format_snapshot, synthesize_locators, ElementRef};
use vector_trace::{StepOutcome, TraceDocument, TraceHeader, TraceOperation, TraceStep};

/// Configuration for `vector run`.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub goal: String,
    pub start_url: Option<String>,
    pub provider: String,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub max_steps: usize,
    pub headful: bool,
    pub out_spec: Option<String>,
    pub out_trace: Option<String>,
    pub record_on_failure: Option<String>,
}

struct LiveToolExecutor {
    browser: Arc<Mutex<LiveBrowser>>,
    trace: Arc<Mutex<TraceDocument>>,
}

#[async_trait]
impl ToolExecutor for LiveToolExecutor {
    async fn execute(&self, call: &ToolCall) -> Result<String, AgentError> {
        let started = Instant::now();
        let mut browser = self.browser.lock().await;
        let url_before = browser.current_url().await.unwrap_or_default();

        let (obs, recorded) = match call.name.as_str() {
            "navigate" => {
                let url = call
                    .arguments
                    .get("url")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| AgentError::ToolExecution {
                        tool: call.name.clone(),
                        message: "missing string argument 'url'".to_string(),
                    })?;
                let final_url =
                    browser
                        .navigate(url)
                        .await
                        .map_err(|e| AgentError::ToolExecution {
                            tool: call.name.clone(),
                            message: e.to_string(),
                        })?;
                let snap = browser
                    .snapshot()
                    .await
                    .map_err(|e| AgentError::ToolExecution {
                        tool: call.name.clone(),
                        message: e.to_string(),
                    })?;
                (
                    format!("Navigated to {final_url}\n{}", format_snapshot(&snap)),
                    Some((
                        TraceOperation::Navigate { url: final_url },
                        None,
                        Vec::new(),
                    )),
                )
            }
            "snapshot" => {
                let snap = browser
                    .snapshot()
                    .await
                    .map_err(|e| AgentError::ToolExecution {
                        tool: call.name.clone(),
                        message: e.to_string(),
                    })?;
                (format_snapshot(&snap), None)
            }
            "click" => {
                let ref_id = call
                    .arguments
                    .get("ref")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| AgentError::ToolExecution {
                        tool: call.name.clone(),
                        message: "missing string argument 'ref'".to_string(),
                    })?;
                let locators = browser
                    .last_snapshot()
                    .and_then(|s| s.get_node(&ElementRef::new(ref_id)))
                    .map_or_default(synthesize_locators);
                browser
                    .click(ref_id)
                    .await
                    .map_err(|e| AgentError::ToolExecution {
                        tool: call.name.clone(),
                        message: e.to_string(),
                    })?;
                let snap = browser
                    .snapshot()
                    .await
                    .map_err(|e| AgentError::ToolExecution {
                        tool: call.name.clone(),
                        message: e.to_string(),
                    })?;
                (
                    format!("Clicked {ref_id}\n{}", format_snapshot(&snap)),
                    Some((
                        TraceOperation::Click { button: None },
                        Some(ref_id.to_string()),
                        locators,
                    )),
                )
            }
            "fill" => {
                let ref_id = call
                    .arguments
                    .get("ref")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| AgentError::ToolExecution {
                        tool: call.name.clone(),
                        message: "missing string argument 'ref'".to_string(),
                    })?;
                let value = call
                    .arguments
                    .get("value")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| AgentError::ToolExecution {
                        tool: call.name.clone(),
                        message: "missing string argument 'value'".to_string(),
                    })?;
                let locators = browser
                    .last_snapshot()
                    .and_then(|s| s.get_node(&ElementRef::new(ref_id)))
                    .map_or_default(synthesize_locators);
                browser
                    .fill(ref_id, value)
                    .await
                    .map_err(|e| AgentError::ToolExecution {
                        tool: call.name.clone(),
                        message: e.to_string(),
                    })?;
                let snap = browser
                    .snapshot()
                    .await
                    .map_err(|e| AgentError::ToolExecution {
                        tool: call.name.clone(),
                        message: e.to_string(),
                    })?;
                (
                    format!("Filled {ref_id}\n{}", format_snapshot(&snap)),
                    Some((
                        TraceOperation::Fill {
                            value: value.to_string(),
                        },
                        Some(ref_id.to_string()),
                        locators,
                    )),
                )
            }
            "finish" => {
                let summary = call
                    .arguments
                    .get("summary")
                    .and_then(|v| v.as_str())
                    .unwrap_or("done");
                (summary.to_string(), None)
            }
            other => {
                return Err(AgentError::ToolExecution {
                    tool: other.to_string(),
                    message: format!("unsupported tool '{other}'"),
                });
            }
        };

        if let Some((op, target_ref, locators)) = recorded {
            let url_after = browser.current_url().await.unwrap_or(url_before.clone());
            let mut doc = self.trace.lock().await;
            let seq = u64::try_from(doc.steps.len()).unwrap_or(u64::MAX);
            let mut step = TraceStep::new(seq, op, url_before, url_after, StepOutcome::Passed)
                .with_locators(locators)
                .with_duration_ms(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
            if let Some(r) = target_ref {
                step = step.with_target_ref(r);
            }
            doc.push_step(step);
        }

        Ok(obs)
    }
}

/// Runs the autonomous browser agent and optionally writes JSONL trace and Playwright `.spec.ts`.
pub async fn run_agent(opts: RunOptions) -> Result<()> {
    let llm_config = match opts.provider.to_lowercase().as_str() {
        "gemini" => {
            let key = opts
                .api_key
                .or_else(|| std::env::var("GEMINI_API_KEY").ok())
                .ok_or_else(|| anyhow!("missing API key; pass --api-key or set GEMINI_API_KEY"))?;
            OpenAiCompatibleConfig::gemini(key, opts.model)
        }
        "ollama" => OpenAiCompatibleConfig::ollama(opts.model),
        _ => {
            let key = opts
                .api_key
                .or_else(|| std::env::var("OPENAI_API_KEY").ok())
                .ok_or_else(|| anyhow!("missing API key; pass --api-key or set OPENAI_API_KEY"))?;
            let mut cfg = OpenAiCompatibleConfig::openai(key, opts.model);
            if let Some(base) = opts.base_url {
                cfg.base_url = base;
            }
            cfg
        }
    };

    let provider = OpenAiCompatibleProvider::new(llm_config)?;
    let mut browser = LiveBrowser::launch(LaunchConfig {
        headless: !opts.headful,
        ..LaunchConfig::default()
    })
    .await?;

    let mut header = TraceHeader::new("vector-run").with_goal(&opts.goal);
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
    if let Some(url) = &opts.start_url {
        browser.navigate(url).await?;
        header = header.with_start_url(url);
    }

    let browser = Arc::new(Mutex::new(browser));
    let trace = Arc::new(Mutex::new(TraceDocument::new(header)));
    let executor = LiveToolExecutor {
        browser: Arc::clone(&browser),
        trace: Arc::clone(&trace),
    };

    let runner = AgentRunner::new(AgentConfig {
        max_steps: opts.max_steps,
        ..AgentConfig::default()
    });
    let result = runner.run(&opts.goal, &provider, &executor).await?;

    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "success": result.success,
            "finished": result.finished,
            "steps_taken": result.steps_taken,
            "summary": result.summary,
            "input_tokens": result.total_input_tokens,
            "output_tokens": result.total_output_tokens,
            "terminated_reason": result.terminated_reason,
        }))?
    );

    let doc = trace.lock().await.clone();
    if let Some(trace_path) = opts.out_trace {
        vector_trace::write_trace_jsonl(&trace_path, &doc)?;
        eprintln!("Saved trace to {trace_path}");
    }
    if let Some(spec_path) = opts.out_spec {
        if !doc.steps.is_empty() {
            let spec = compile_trace(&doc, &CompileOptions::default())?;
            tokio::fs::write(&spec_path, spec).await?;
            eprintln!("Compiled Playwright spec to {spec_path}");
        }
    }

    let recorded_frames = if opts.record_on_failure.is_some() {
        let mut b = browser.lock().await;
        b.stop_screencast().await.unwrap_or_default()
    } else {
        Vec::new()
    };

    if let Some(dir) = &opts.record_on_failure {
        if !result.success {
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

    if let Ok(b) = Arc::try_unwrap(browser) {
        let _ = b.into_inner().close().await;
    }

    if !result.success {
        return Err(anyhow!("agent run did not succeed: {}", result.summary));
    }
    Ok(())
}
