//! Launch and browser context configuration with hardened Chromium CLI arg generation.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Default timeout while waiting for Chromium to emit its DevTools WebSocket URL.
pub const DEFAULT_STARTUP_TIMEOUT_SECS: u64 = 30;

/// Viewport dimensions and pixel scale factor for a browser context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    /// Viewport width in CSS pixels.
    pub width: u32,
    /// Viewport height in CSS pixels.
    pub height: u32,
    /// Device scale factor (e.g., `1.0` or `2.0` for Retina).
    #[serde(default = "default_device_scale_factor")]
    pub device_scale_factor: f64,
}

fn default_device_scale_factor() -> f64 {
    1.0
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            device_scale_factor: 1.0,
        }
    }
}

/// Configuration for a browser context (emulation, locale, timezone, headers).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextConfig {
    /// Initial viewport dimensions. Defaults to `1280x720`.
    #[serde(default = "default_viewport")]
    pub viewport: Option<Viewport>,
    /// Custom `User-Agent` string override.
    #[serde(default)]
    pub user_agent: Option<String>,
    /// Locale tag (e.g., `"en-US"`).
    #[serde(default)]
    pub locale: Option<String>,
    /// IANA timezone identifier (e.g., `"America/New_York"` or `"UTC"`).
    #[serde(default)]
    pub timezone: Option<String>,
    /// Ignore TLS/HTTPS certificate errors.
    #[serde(default)]
    pub ignore_https_errors: bool,
    /// Additional HTTP headers sent with requests.
    #[serde(default)]
    pub extra_headers: BTreeMap<String, String>,
}

#[allow(clippy::unnecessary_wraps)] // Required by serde(default = "...").
fn default_viewport() -> Option<Viewport> {
    Some(Viewport::default())
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            viewport: default_viewport(),
            user_agent: None,
            locale: None,
            timezone: None,
            ignore_https_errors: false,
            extra_headers: BTreeMap::new(),
        }
    }
}

/// Configuration for launching a Chromium browser subprocess.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct LaunchConfig {
    /// Explicit path to Chrome/Chromium. If `None`, automatic discovery is used.
    #[serde(default)]
    pub executable_path: Option<PathBuf>,
    /// Run Chromium in headless mode (`--headless=new`).
    #[serde(default = "default_true")]
    pub headless: bool,
    /// Optional profile/user-data directory path.
    #[serde(default)]
    pub user_data_dir: Option<PathBuf>,
    /// Optional HTTP/SOCKS proxy server URL (e.g., `"http://127.0.0.1:8080"`).
    #[serde(default)]
    pub proxy_server: Option<String>,
    /// Maximum seconds to wait for `DevTools listening on ws://...`.
    #[serde(default = "default_startup_timeout_secs")]
    pub startup_timeout_secs: u64,
    /// Disable GPU hardware acceleration.
    #[serde(default = "default_true")]
    pub disable_gpu: bool,
    /// Pass `--no-sandbox` (commonly required inside containers/CI).
    #[serde(default)]
    pub no_sandbox: bool,
    /// Disable `/dev/shm` usage (prevents crashes in small container shm mounts).
    #[serde(default = "default_true")]
    pub disable_dev_shm_usage: bool,
    /// Additional raw Chromium CLI flags appended after defaults.
    #[serde(default)]
    pub extra_args: Vec<String>,
    /// Default browser context settings applied at launch where supported via CLI flags.
    #[serde(default)]
    pub context: ContextConfig,
}

fn default_true() -> bool {
    true
}

fn default_startup_timeout_secs() -> u64 {
    DEFAULT_STARTUP_TIMEOUT_SECS
}

impl Default for LaunchConfig {
    fn default() -> Self {
        Self {
            executable_path: None,
            headless: true,
            user_data_dir: None,
            proxy_server: None,
            startup_timeout_secs: DEFAULT_STARTUP_TIMEOUT_SECS,
            disable_gpu: true,
            no_sandbox: false,
            disable_dev_shm_usage: true,
            extra_args: Vec::new(),
            context: ContextConfig::default(),
        }
    }
}

impl LaunchConfig {
    /// Returns the startup timeout as a [`Duration`].
    pub fn startup_timeout(&self) -> Duration {
        Duration::from_secs(self.startup_timeout_secs)
    }

    /// Build a hardened list of Chromium command-line arguments.
    ///
    /// Always includes `--remote-debugging-port=0` so Chromium binds an ephemeral
    /// port and reports the exact WebSocket URL on stderr.
    pub fn build_args(&self) -> Vec<String> {
        let mut args: Vec<String> = vec![
            // Always bind an ephemeral DevTools port to avoid collisions.
            "--remote-debugging-port=0".to_string(),
            // Reduce background noise and deterministic automation interference.
            "--disable-background-networking".to_string(),
            "--disable-background-timer-throttling".to_string(),
            "--disable-backgrounding-occluded-windows".to_string(),
            "--disable-breakpad".to_string(),
            "--disable-client-side-phishing-detection".to_string(),
            "--disable-component-extensions-with-background-pages".to_string(),
            "--disable-default-apps".to_string(),
            "--disable-extensions".to_string(),
            "--disable-features=Translate,BackForwardCache,AcceptCHFrame,MediaRouter,OptimizationHints".to_string(),
            "--disable-hang-monitor".to_string(),
            "--disable-ipc-flooding-protection".to_string(),
            "--disable-popup-blocking".to_string(),
            "--disable-prompt-on-repost".to_string(),
            "--disable-renderer-backgrounding".to_string(),
            "--disable-sync".to_string(),
            "--enable-features=NetworkService,NetworkServiceInProcess".to_string(),
            "--force-color-profile=srgb".to_string(),
            "--metrics-recording-only".to_string(),
            "--no-first-run".to_string(),
            "--no-default-browser-check".to_string(),
            "--password-store=basic".to_string(),
            "--use-mock-keychain".to_string(),
            "--enable-automation".to_string(),
        ];

        if self.headless {
            args.push("--headless=new".to_string());
        }

        if self.disable_gpu {
            args.push("--disable-gpu".to_string());
        }

        if self.no_sandbox {
            args.push("--no-sandbox".to_string());
            args.push("--disable-setuid-sandbox".to_string());
        }

        if self.disable_dev_shm_usage {
            args.push("--disable-dev-shm-usage".to_string());
        }

        if let Some(ref dir) = self.user_data_dir {
            args.push(format!("--user-data-dir={}", dir.display()));
        }

        if let Some(ref proxy) = self.proxy_server {
            args.push(format!("--proxy-server={proxy}"));
        }

        if let Some(ref viewport) = self.context.viewport {
            args.push(format!(
                "--window-size={},{}",
                viewport.width, viewport.height
            ));
            if (viewport.device_scale_factor - 1.0).abs() > f64::EPSILON {
                args.push(format!(
                    "--force-device-scale-factor={}",
                    viewport.device_scale_factor
                ));
            }
        }

        if let Some(ref ua) = self.context.user_agent {
            args.push(format!("--user-agent={ua}"));
        }

        if let Some(ref locale) = self.context.locale {
            args.push(format!("--lang={locale}"));
        }

        if self.context.ignore_https_errors {
            args.push("--ignore-certificate-errors".to_string());
        }

        args.extend(self.extra_args.iter().cloned());
        args.push("about:blank".to_string());

        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_args_include_hardened_flags_and_ephemeral_port() {
        let config = LaunchConfig::default();
        let args = config.build_args();

        assert!(args.contains(&"--remote-debugging-port=0".to_string()));
        assert!(args.contains(&"--headless=new".to_string()));
        assert!(args.contains(&"--disable-gpu".to_string()));
        assert!(args.contains(&"--disable-dev-shm-usage".to_string()));
        assert!(args.contains(&"--no-first-run".to_string()));
        assert!(args.contains(&"--disable-extensions".to_string()));
        assert!(args.contains(&"--window-size=1280,720".to_string()));
        assert!(!args.contains(&"--no-sandbox".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("about:blank"));
    }

    #[test]
    fn default_viewport_is_1280x720_and_can_be_disabled() {
        let default_cfg = LaunchConfig::default();
        assert_eq!(
            default_cfg.context.viewport,
            Some(Viewport {
                width: 1280,
                height: 720,
                device_scale_factor: 1.0,
            })
        );
        assert!(default_cfg
            .build_args()
            .contains(&"--window-size=1280,720".to_string()));

        let no_vp_cfg = LaunchConfig {
            context: ContextConfig {
                viewport: None,
                ..ContextConfig::default()
            },
            ..LaunchConfig::default()
        };
        assert!(!no_vp_cfg
            .build_args()
            .iter()
            .any(|a| a.starts_with("--window-size=")));
    }

    #[test]
    fn headful_with_sandbox_disabled_and_context_options() {
        let config = LaunchConfig {
            headless: false,
            no_sandbox: true,
            disable_gpu: false,
            disable_dev_shm_usage: false,
            user_data_dir: Some(PathBuf::from("/tmp/vector-profile")),
            proxy_server: Some("http://127.0.0.1:8080".to_string()),
            extra_args: vec!["--mute-audio".to_string()],
            context: ContextConfig {
                viewport: Some(Viewport {
                    width: 1440,
                    height: 900,
                    device_scale_factor: 2.0,
                }),
                user_agent: Some("VectorBot/1.0".to_string()),
                locale: Some("en-GB".to_string()),
                timezone: Some("Europe/London".to_string()),
                ignore_https_errors: true,
                extra_headers: BTreeMap::new(),
            },
            ..LaunchConfig::default()
        };

        let args = config.build_args();

        assert!(!args.contains(&"--headless=new".to_string()));
        assert!(!args.contains(&"--disable-gpu".to_string()));
        assert!(!args.contains(&"--disable-dev-shm-usage".to_string()));
        assert!(args.contains(&"--no-sandbox".to_string()));
        assert!(args.contains(&"--disable-setuid-sandbox".to_string()));
        assert!(args.contains(&"--user-data-dir=/tmp/vector-profile".to_string()));
        assert!(args.contains(&"--proxy-server=http://127.0.0.1:8080".to_string()));
        assert!(args.contains(&"--window-size=1440,900".to_string()));
        assert!(args.contains(&"--force-device-scale-factor=2".to_string()));
        assert!(args.contains(&"--user-agent=VectorBot/1.0".to_string()));
        assert!(args.contains(&"--lang=en-GB".to_string()));
        assert!(args.contains(&"--ignore-certificate-errors".to_string()));
        assert!(args.contains(&"--mute-audio".to_string()));
    }

    #[test]
    fn default_scale_factor_omits_flag() {
        let config = LaunchConfig {
            context: ContextConfig {
                viewport: Some(Viewport::default()),
                ..ContextConfig::default()
            },
            ..LaunchConfig::default()
        };
        let args = config.build_args();
        assert!(args.contains(&"--window-size=1280,720".to_string()));
        assert!(!args
            .iter()
            .any(|a| a.starts_with("--force-device-scale-factor=")));
    }
}
