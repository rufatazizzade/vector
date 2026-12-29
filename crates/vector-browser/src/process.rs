//! Chromium subprocess lifecycle management and DevTools WebSocket discovery.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;
use tracing::{debug, trace, warn};
use url::Url;

use crate::config::LaunchConfig;
use crate::discovery::find_chrome;
use crate::error::BrowserError;

/// Prefix emitted by Chromium on stderr when its DevTools WebSocket server is ready.
pub const DEVTOOLS_LISTENING_PREFIX: &str = "DevTools listening on ";

/// Parse a Chromium stderr line for `DevTools listening on ws://...`.
///
/// Returns `None` if the line does not contain the DevTools marker.
/// Returns `Some(Err(..))` if the marker is present but the URL is invalid or not `ws`/`wss`.
pub fn parse_devtools_ws_url(line: &str) -> Option<Result<Url, BrowserError>> {
    let start = line.find(DEVTOOLS_LISTENING_PREFIX)?;
    let raw = line[start + DEVTOOLS_LISTENING_PREFIX.len()..].trim();
    if raw.is_empty() {
        return None;
    }

    match Url::parse(raw) {
        Ok(url) if url.scheme() == "ws" || url.scheme() == "wss" => Some(Ok(url)),
        Ok(url) => Some(Err(BrowserError::InvalidWsUrl {
            raw: url.to_string(),
            source: url::ParseError::RelativeUrlWithoutBase,
        })),
        Err(source) => Some(Err(BrowserError::InvalidWsUrl {
            raw: raw.to_string(),
            source,
        })),
    }
}

/// Running Chromium subprocess exposing its DevTools WebSocket URL.
///
/// Dropping a `BrowserProcess` triggers a best-effort kill of the subprocess.
/// Prefer calling [`Self::close`] in async contexts to wait for clean termination.
#[derive(Debug)]
pub struct BrowserProcess {
    child: Option<Child>,
    ws_url: Url,
    executable_path: PathBuf,
    stderr_drain: Option<JoinHandle<()>>,
    temp_profile_dir: Option<PathBuf>,
}

impl BrowserProcess {
    /// Launch a Chromium process according to `config` and wait until its
    /// DevTools WebSocket endpoint is ready.
    pub async fn launch(config: &LaunchConfig) -> Result<Self, BrowserError> {
        let executable_path = match &config.executable_path {
            Some(path) => {
                if !path.is_file() {
                    return Err(BrowserError::InvalidBinaryPath { path: path.clone() });
                }
                path.clone()
            }
            None => find_chrome()?,
        };

        let mut args = config.build_args();
        let temp_profile_dir = if config.user_data_dir.is_none() {
            static PROFILE_COUNTER: std::sync::atomic::AtomicU64 =
                std::sync::atomic::AtomicU64::new(0);
            let seq = PROFILE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let dir = std::env::temp_dir().join(format!(
                "vector-chrome-{}-{seq}-{stamp}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).map_err(BrowserError::Io)?;
            let insert_at = args.len().saturating_sub(1);
            args.insert(insert_at, format!("--user-data-dir={}", dir.display()));
            Some(dir)
        } else {
            None
        };
        debug!(
            executable = %executable_path.display(),
            args = ?args,
            "launching Chromium process"
        );

        let mut command = Command::new(&executable_path);
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = command
            .spawn()
            .map_err(|source| BrowserError::SpawnFailed {
                path: executable_path.clone(),
                source,
            })?;

        let stderr = child.stderr.take().ok_or(BrowserError::MissingStderr)?;
        let mut lines = BufReader::new(stderr).lines();
        let timeout = config.startup_timeout();

        let ws_url = match tokio::time::timeout(timeout, async {
            while let Some(line) = lines.next_line().await.map_err(BrowserError::Io)? {
                trace!(line = %line, "chromium stderr");
                if let Some(parsed) = parse_devtools_ws_url(&line) {
                    return parsed;
                }
            }

            let status = child.try_wait().ok().flatten();
            Err(BrowserError::ExitedBeforeReady { status })
        })
        .await
        {
            Ok(Ok(url)) => url,
            Ok(Err(err)) => {
                let _ = child.start_kill();
                return Err(err);
            }
            Err(_elapsed) => {
                let _ = child.start_kill();
                return Err(BrowserError::DevToolsTimeout {
                    timeout_secs: config.startup_timeout_secs,
                });
            }
        };

        debug!(ws_url = %ws_url, pid = ?child.id(), "Chromium DevTools endpoint ready");

        // Keep draining stderr in the background so Chromium never stalls on a full pipe.
        let stderr_drain = tokio::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                trace!(line = %line, "chromium stderr");
            }
        });

        Ok(Self {
            child: Some(child),
            ws_url,
            executable_path,
            stderr_drain: Some(stderr_drain),
            temp_profile_dir,
        })
    }

    /// DevTools WebSocket URL reported by Chromium.
    pub fn ws_url(&self) -> &Url {
        &self.ws_url
    }

    /// DevTools WebSocket URL as a string slice.
    pub fn ws_url_str(&self) -> &str {
        self.ws_url.as_str()
    }

    /// Path to the Chromium executable that was launched.
    pub fn executable_path(&self) -> &Path {
        &self.executable_path
    }

    /// Operating system process ID if the subprocess is still owned and running.
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().and_then(Child::id)
    }

    /// Gracefully terminate the Chromium subprocess and wait for it to exit.
    ///
    /// Calling `close` more than once is a no-op and returns `Ok(())`.
    pub async fn close(&mut self) -> Result<(), BrowserError> {
        if let Some(mut child) = self.child.take() {
            debug!(pid = ?child.id(), "shutting down Chromium process");
            if let Err(err) = child.start_kill() {
                // If the process already exited, ignore the error and still wait.
                warn!(error = %err, "start_kill returned error during close");
            }
            child.wait().await.map_err(BrowserError::ShutdownFailed)?;
        }

        if let Some(handle) = self.stderr_drain.take() {
            handle.abort();
        }

        if let Some(dir) = self.temp_profile_dir.take() {
            let _ = tokio::fs::remove_dir_all(dir).await;
        }

        Ok(())
    }
}

impl Drop for BrowserProcess {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            if let Err(err) = child.start_kill() {
                warn!(error = %err, "failed to kill Chromium process on drop");
            }
        }
        if let Some(handle) = self.stderr_drain.take() {
            handle.abort();
        }
        if let Some(dir) = self.temp_profile_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_devtools_ws_url() {
        let line = "DevTools listening on ws://127.0.0.1:43219/devtools/browser/9f8e7d6c-5b4a";
        let result = parse_devtools_ws_url(line);
        assert!(result.is_some());
        if let Some(Ok(url)) = result {
            assert_eq!(url.scheme(), "ws");
            assert_eq!(url.host_str(), Some("127.0.0.1"));
            assert_eq!(url.port(), Some(43219));
            assert_eq!(url.path(), "/devtools/browser/9f8e7d6c-5b4a");
        } else {
            panic!("expected Ok(Url)");
        }
    }

    #[test]
    fn parses_wss_url_with_leading_noise_and_trailing_whitespace() {
        let line = "[12345:67890:INFO] DevTools listening on wss://localhost:9222/devtools/browser/abc  \r\n";
        let result = parse_devtools_ws_url(line);
        if let Some(Ok(url)) = result {
            assert_eq!(url.scheme(), "wss");
            assert_eq!(url.port(), Some(9222));
        } else {
            panic!("expected Ok(Url)");
        }
    }

    #[test]
    fn ignores_unrelated_stderr_lines() {
        assert!(parse_devtools_ws_url("ERROR:gpu_process_host.cc:999 GPU exited").is_none());
        assert!(parse_devtools_ws_url("DevTools listening on    ").is_none());
    }

    #[test]
    fn rejects_invalid_or_non_ws_urls() {
        let bad = parse_devtools_ws_url("DevTools listening on not-a-url");
        assert!(matches!(bad, Some(Err(BrowserError::InvalidWsUrl { .. }))));

        let http = parse_devtools_ws_url("DevTools listening on http://127.0.0.1:9222/json");
        assert!(matches!(http, Some(Err(BrowserError::InvalidWsUrl { .. }))));
    }
}
