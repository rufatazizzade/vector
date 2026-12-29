//! Command-line interface for the Vector AI-native browser runtime.

mod mcp;

use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use vector_browser::LaunchConfig;
use vector_daemon::{
    run_live_server, DaemonClient, DaemonCommand, DaemonResponse, DEFAULT_SOCKET_PATH,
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
    /// Run the MCP JSON-RPC 2.0 server over stdio.
    Mcp,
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
        Commands::Mcp => {
            mcp::run_mcp_stdio(&cli.socket).await?;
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
