//! Command-line interface for the Vector AI-native browser runtime.

mod audit;
mod heal;
mod mcp;
mod run;
mod self_update;
mod update_check;

use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use std::sync::Arc;
use tokio::sync::Mutex;
use vector_browser::LaunchConfig;
use vector_daemon::{
    run_live_server, DaemonClient, DaemonCommand, DaemonResponse, DaemonState, LiveBrowser,
    DEFAULT_SOCKET_PATH,
};

/// Top-level CLI arguments for `vector`.
#[derive(Debug, Parser)]
#[command(name = "vector", version, about = "AI-native browser runtime CLI")]
struct Cli {
    /// Path to the Vector daemon Unix domain socket.
    #[arg(long, global = true, default_value = DEFAULT_SOCKET_PATH)]
    socket: String,

    /// Subcommand to execute.
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Manage the Vector background daemon.
    Daemon {
        /// Daemon lifecycle action.
        #[command(subcommand)]
        action: DaemonAction,
    },
    /// Open a URL in the active session.
    Open {
        /// Destination URL.
        url: String,
    },
    /// Capture a semantic DOM snapshot of the current page.
    Snap,
    /// Click an element by its semantic ref (e.g. `@e1`).
    Click {
        /// Target element reference.
        r#ref: String,
    },
    /// Fill an input element by its semantic ref.
    Fill {
        /// Target element reference.
        r#ref: String,
        /// Value to enter.
        value: String,
    },
    /// Start or record a trace at the given path.
    Trace {
        /// Output trace file path.
        path: String,
    },
    /// Compile a recorded trace into an executable workflow spec.
    Compile {
        /// Input trace file path.
        trace: String,
        /// Output workflow spec file path.
        #[arg(long)]
        out: String,
    },
    /// Replay a recorded trace.
    Replay {
        /// Input trace file path.
        trace: String,
    },
    /// Diagnose likely flake root cause from a recorded JSONL trace.
    Diagnose {
        /// Input JSONL trace file path.
        trace: String,
        /// Output format: `markdown` or `json`.
        #[arg(long, default_value = "markdown")]
        format: String,
    },
    /// Run the MCP JSON-RPC 2.0 server over stdio.
    Mcp,
    /// Run an autonomous LLM agent toward a goal and optionally emit a Playwright `.spec.ts`.
    Run {
        /// Natural-language goal to achieve.
        goal: String,
        /// Optional starting URL.
        #[arg(long)]
        url: Option<String>,
        /// LLM provider (`openai`, `gemini`, or `ollama`).
        #[arg(long, default_value = "openai")]
        provider: String,
        /// Model name.
        #[arg(long, default_value = "gpt-4o-mini")]
        model: String,
        /// Optional custom OpenAI-compatible base URL.
        #[arg(long)]
        base_url: Option<String>,
        /// Optional API key override (defaults to env var).
        #[arg(long)]
        api_key: Option<String>,
        /// Maximum number of agent steps.
        #[arg(long, default_value_t = 20)]
        max_steps: usize,
        /// Run Chrome visibly instead of headless.
        #[arg(long)]
        headful: bool,
        /// Output path for compiled Playwright `.spec.ts`.
        #[arg(long)]
        out: Option<String>,
        /// Output path for recorded JSONL trace.
        #[arg(long)]
        trace_out: Option<String>,
        /// Save CDP screencast JPEG frames + manifest.json to this directory on failure.
        #[arg(long)]
        record_on_failure: Option<String>,
    },
    /// Propose a healed replacement for a broken Playwright locator against a live page.
    Heal {
        /// Page URL to inspect.
        url: String,
        /// Optional Playwright CI failure log file to parse broken locators from.
        #[arg(long)]
        from_log: Option<String>,
        /// Optional Playwright JSON reporter file (`--reporter=json`) to parse failures from.
        #[arg(long)]
        from_json: Option<String>,
        /// Automatically apply verified replacements to spec files on disk.
        #[arg(long)]
        apply: bool,
        /// Allow `--apply` to overwrite spec files even when candidate matches are ambiguous.
        #[arg(long)]
        allow_ambiguous: bool,
        /// Source spec file path (for unified diff header).
        #[arg(long, default_value = "test.spec.ts")]
        file: String,
        /// 1-based line number of the broken locator.
        #[arg(long, default_value_t = 1)]
        line: usize,
        /// Broken ARIA role.
        #[arg(long)]
        role: Option<String>,
        /// Broken accessible name or visible text.
        #[arg(long)]
        name: Option<String>,
        /// Broken label text.
        #[arg(long)]
        label: Option<String>,
        /// Broken `data-testid`.
        #[arg(long)]
        test_id: Option<String>,
        /// Broken CSS selector.
        #[arg(long)]
        selector: Option<String>,
        /// Minimum confidence score in `[0.0, 1.0]`.
        #[arg(long, default_value_t = 0.25)]
        min_score: f64,
        /// Run Chrome visibly instead of headless.
        #[arg(long)]
        headful: bool,
        /// Optional Playwright `storageState.json` file for authenticated routes.
        #[arg(long)]
        storage_state: Option<String>,
    },
    /// Run objective bug oracles (console, exceptions, network, layout) against a URL.
    Audit {
        /// Page URL to audit.
        url: String,
        /// Optional Playwright `storageState.json` file for authenticated routes.
        #[arg(long)]
        storage_state: Option<String>,
        /// Output format: `text`, `json`, `markdown`, or `junit`.
        #[arg(long, default_value = "text")]
        format: String,
        /// Exit with non-zero status if any error-level finding is detected.
        #[arg(long)]
        fail_on_error: bool,
        /// Milliseconds to wait after navigation for async JS/network to settle.
        #[arg(long, default_value_t = 300)]
        settle_ms: u64,
        /// Follow same-origin links to audit multiple pages in one session.
        #[arg(long)]
        crawl: bool,
        /// Maximum number of pages to visit when `--crawl` is enabled.
        #[arg(long, default_value_t = 10)]
        max_pages: usize,
        /// Write a Playwright regression `.spec.ts` covering all audited routes.
        #[arg(long)]
        emit_regression: Option<String>,
        /// Save PNG screenshots to this directory for any page with error-level findings.
        #[arg(long)]
        screenshot_dir: Option<String>,
        /// Save CDP screencast JPEG frames + manifest.json to this directory on failure.
        #[arg(long)]
        record_on_failure: Option<String>,
        /// Optional file path to write the rendered audit report instead of stdout.
        #[arg(long)]
        report_out: Option<String>,
        /// Run Chrome visibly instead of headless.
        #[arg(long)]
        headful: bool,
    },
    /// Check for updates or replace the current `vector` binary from GitHub Releases.
    SelfUpdate {
        /// Only check if a newer release is available without modifying the binary.
        #[arg(long)]
        check: bool,
    },
    /// Serve the calm paper-light Vector local Web UI.
    Ui {
        /// Bind address for the UI server.
        #[arg(long, default_value = "127.0.0.1:4173")]
        addr: String,
        /// Attach a live Chromium browser to the UI.
        #[arg(long)]
        live: bool,
        /// Show the Chrome browser window visibly (implies --live).
        #[arg(long)]
        headful: bool,
    },
}

#[derive(Debug, Subcommand)]
enum DaemonAction {
    /// Start the daemon Unix-socket server with a live Chromium instance.
    Start {
        /// Run Chrome with a visible browser window instead of headless mode.
        #[arg(long)]
        headful: bool,
    },
    /// Request graceful daemon shutdown.
    Stop,
    /// Show daemon status.
    Status,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    let is_mcp = matches!(cli.command, Commands::Mcp);
    let is_self_update = matches!(cli.command, Commands::SelfUpdate { .. });
    let is_json_format = matches!(
        &cli.command,
        Commands::Audit { format, .. } | Commands::Diagnose { format, .. }
            if format.eq_ignore_ascii_case("json")
    );
    if !is_self_update {
        update_check::maybe_notify_update(env!("CARGO_PKG_VERSION"), is_mcp, is_json_format).await;
    }
    let client = DaemonClient::new(&cli.socket);

    match cli.command {
        Commands::Daemon { action } => match action {
            DaemonAction::Start { headful } => {
                let config = LaunchConfig {
                    headless: !headful,
                    ..LaunchConfig::default()
                };
                run_live_server(&cli.socket, config).await?;
            }
            DaemonAction::Stop => {
                let resp = client.send(DaemonCommand::Shutdown).await?;
                print_response(&resp)?;
            }
            DaemonAction::Status => {
                let resp = client.send(DaemonCommand::Status).await?;
                print_response(&resp)?;
            }
        },
        Commands::Open { url } => {
            let resp = client.send(DaemonCommand::Open { url }).await?;
            print_response(&resp)?;
        }
        Commands::Snap => {
            let resp = client.send(DaemonCommand::Snapshot).await?;
            print_response(&resp)?;
        }
        Commands::Click { r#ref } => {
            let resp = client.send(DaemonCommand::Click { r#ref }).await?;
            print_response(&resp)?;
        }
        Commands::Fill { r#ref, value } => {
            let resp = client.send(DaemonCommand::Fill { r#ref, value }).await?;
            print_response(&resp)?;
        }
        Commands::Trace { path } => {
            let resp = client.send(DaemonCommand::Trace { path }).await?;
            print_response(&resp)?;
        }
        Commands::Compile { trace, out } => {
            let resp = client.send(DaemonCommand::Compile { trace, out }).await?;
            print_response(&resp)?;
        }
        Commands::Replay { trace } => {
            let resp = client.send(DaemonCommand::Replay { trace }).await?;
            print_response(&resp)?;
        }
        Commands::Diagnose { trace, format } => {
            let doc = vector_trace::read_trace_jsonl(&trace)?;
            let mut signals = vector_agent::FlakeSignals::default();
            for step in &doc.steps {
                if let vector_trace::StepOutcome::Failed { reason } = &step.outcome {
                    if signals.failure_message.is_empty() {
                        signals.failure_message.clone_from(reason);
                    }
                }
                if step.console_errors > 0 {
                    signals.console_errors.push(format!(
                        "step {}: {} console error(s)",
                        step.seq, step.console_errors
                    ));
                }
                if step.failed_requests > 0 {
                    signals.failed_http_statuses.push(500);
                }
                if step.duration_ms >= 5_000 {
                    signals.max_request_ms = Some(
                        signals
                            .max_request_ms
                            .map_or(step.duration_ms, |m| m.max(step.duration_ms)),
                    );
                }
            }
            let diagnosis = vector_agent::diagnose_flake(&signals);
            if format.eq_ignore_ascii_case("json") {
                println!("{}", serde_json::to_string_pretty(&diagnosis)?);
            } else {
                println!("{}", diagnosis.to_markdown());
            }
        }
        Commands::Mcp => {
            mcp::run_mcp_stdio(&cli.socket).await?;
        }
        Commands::Run {
            goal,
            url,
            provider,
            model,
            base_url,
            api_key,
            max_steps,
            headful,
            out,
            trace_out,
            record_on_failure,
        } => {
            run::run_agent(run::RunOptions {
                goal,
                start_url: url,
                provider,
                model,
                base_url,
                api_key,
                max_steps,
                headful,
                out_spec: out,
                out_trace: trace_out,
                record_on_failure,
            })
            .await?;
        }
        Commands::Heal {
            url,
            from_log,
            from_json,
            apply,
            allow_ambiguous,
            file,
            line,
            role,
            name,
            label,
            test_id,
            selector,
            min_score,
            headful,
            storage_state,
        } => {
            heal::run_heal(heal::HealOptions {
                url,
                from_log,
                from_json,
                apply,
                allow_ambiguous,
                file,
                line,
                role,
                name,
                label,
                test_id,
                selector,
                min_score,
                headful,
                storage_state,
            })
            .await?;
        }
        Commands::Audit {
            url,
            storage_state,
            format,
            fail_on_error,
            settle_ms,
            crawl,
            max_pages,
            emit_regression,
            screenshot_dir,
            record_on_failure,
            report_out,
            headful,
        } => {
            let format = audit::AuditFormat::parse(&format)?;
            audit::run_audit(audit::AuditOptions {
                url,
                storage_state,
                format,
                fail_on_error,
                settle_ms,
                crawl,
                max_pages,
                emit_regression,
                screenshot_dir,
                record_on_failure,
                report_out,
                headful,
            })
            .await?;
        }
        Commands::SelfUpdate { check } => {
            self_update::run_self_update(check).await?;
        }
        Commands::Ui {
            addr,
            live,
            headful,
        } => {
            let mut state = DaemonState::new();
            if live || headful {
                let config = LaunchConfig {
                    headless: !headful,
                    ..LaunchConfig::default()
                };
                state.browser = Some(LiveBrowser::launch(config).await?);
            }
            println!("Vector UI running at http://{addr}");
            vector_daemon::ui::serve_ui(&addr, Arc::new(Mutex::new(state))).await?;
        }
    }

    Ok(())
}

fn print_response(resp: &DaemonResponse) -> Result<()> {
    let encoded = serde_json::to_string_pretty(resp)?;
    println!("{encoded}");
    if !resp.ok {
        return Err(anyhow!(
            "{}",
            resp.error.as_deref().unwrap_or("daemon command failed")
        ));
    }
    Ok(())
}
