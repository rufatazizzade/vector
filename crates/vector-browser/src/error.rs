//! Error types for browser discovery, launch, process management, and storage.

use std::path::PathBuf;

/// Errors produced by `vector-browser`.
#[derive(Debug, thiserror::Error)]
pub enum BrowserError {
    /// No suitable Chrome/Chromium executable could be located.
    #[error("chrome/chromium binary not found; set {env_var} or install Chrome/Chromium")]
    BinaryNotFound {
        /// Environment variable checked for an explicit binary path override.
        env_var: &'static str,
    },

    /// The path configured via environment variable or launch config does not exist.
    #[error("configured browser binary does not exist: {path}")]
    InvalidBinaryPath {
        /// Invalid executable path.
        path: PathBuf,
    },

    /// Failed to spawn the Chromium subprocess.
    #[error("failed to spawn browser process at {path}: {source}")]
    SpawnFailed {
        /// Executable path attempted.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// Chromium did not expose a stderr handle for reading the DevTools URL.
    #[error("browser process stderr pipe was unavailable")]
    MissingStderr,

    /// Chromium exited before emitting its DevTools WebSocket URL.
    #[error("browser process exited prematurely before emitting DevTools WebSocket URL (status: {status:?})")]
    ExitedBeforeReady {
        /// Exit status if available.
        status: Option<std::process::ExitStatus>,
    },

    /// Timed out waiting for Chromium to emit `DevTools listening on ws://...`.
    #[error("timed out after {timeout_secs}s waiting for DevTools WebSocket URL")]
    DevToolsTimeout {
        /// Timeout duration in seconds.
        timeout_secs: u64,
    },

    /// Failed to parse the DevTools WebSocket URL reported by Chromium.
    #[error("invalid DevTools WebSocket URL '{raw}': {source}")]
    InvalidWsUrl {
        /// Raw URL string extracted from stderr.
        raw: String,
        /// Underlying URL parse error.
        #[source]
        source: url::ParseError,
    },

    /// Failed while shutting down or waiting on the browser subprocess.
    #[error("failed to shut down browser process: {0}")]
    ShutdownFailed(#[source] std::io::Error),

    /// Failed to read or write storage state files.
    #[error("storage I/O error at {path}: {source}")]
    StorageIo {
        /// File path involved.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// Failed to serialize or deserialize storage state JSON.
    #[error("storage JSON error: {0}")]
    StorageJson(#[from] serde_json::Error),

    /// Generic I/O error.
    #[error("browser I/O error: {0}")]
    Io(#[from] std::io::Error),
}
