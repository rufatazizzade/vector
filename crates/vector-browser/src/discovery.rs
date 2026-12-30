//! Cross-browser binary discovery (Chromium, Firefox, WebKit) across macOS,
//! Linux, Windows, `PATH`, and env overrides.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::BrowserError;

/// Supported browser engine families for binary discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserKind {
    /// Chromium-based browsers (Chrome, Chromium, Brave, Edge, Canary).
    Chromium,
    /// Mozilla Firefox (Gecko).
    Firefox,
    /// WebKit-based browsers (Safari, MiniBrowser, WebKit).
    WebKit,
}

/// A discovered browser binary paired with its engine family.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredBrowser {
    /// Browser engine family.
    pub kind: BrowserKind,
    /// Filesystem path to the discovered browser executable.
    pub path: PathBuf,
}

/// Environment variable that overrides automatic Chrome/Chromium discovery.
pub const CHROME_PATH_ENV: &str = "VECTOR_CHROME_PATH";

/// Environment variable that overrides automatic Firefox discovery.
pub const FIREFOX_PATH_ENV: &str = "VECTOR_FIREFOX_PATH";

/// Environment variable that overrides automatic WebKit discovery.
pub const WEBKIT_PATH_ENV: &str = "VECTOR_WEBKIT_PATH";

/// Well-known Chrome/Chromium executable paths on macOS.
pub const MACOS_CANDIDATES: &[&str] = &[
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
];

/// Well-known Chrome/Chromium executable paths on Linux.
pub const LINUX_CANDIDATES: &[&str] = &[
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    "/snap/bin/chromium",
    "/usr/local/bin/chromium",
    "/usr/local/bin/google-chrome",
];

/// Well-known Chrome/Chromium executable paths on Windows.
pub const CHROME_WINDOWS_CANDIDATES: &[&str] = &[
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
];

/// Executable names searched on `PATH` via `which`.
pub const PATH_CANDIDATES: &[&str] = &[
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
];

/// Well-known Firefox executable paths on macOS.
pub const FIREFOX_MACOS_CANDIDATES: &[&str] = &[
    "/Applications/Firefox.app/Contents/MacOS/firefox",
    "/Applications/Firefox Developer Edition.app/Contents/MacOS/firefox",
    "/Applications/Firefox Nightly.app/Contents/MacOS/firefox",
];

/// Well-known Firefox executable paths on Linux.
pub const FIREFOX_LINUX_CANDIDATES: &[&str] = &[
    "/usr/bin/firefox",
    "/usr/bin/firefox-esr",
    "/snap/bin/firefox",
    "/usr/local/bin/firefox",
];

/// Well-known Firefox executable paths on Windows.
pub const FIREFOX_WINDOWS_CANDIDATES: &[&str] = &[
    r"C:\Program Files\Mozilla Firefox\firefox.exe",
    r"C:\Program Files (x86)\Mozilla Firefox\firefox.exe",
];

/// Firefox executable names searched on `PATH` via `which`.
pub const FIREFOX_PATH_CANDIDATES: &[&str] = &["firefox", "firefox-esr"];

/// Well-known WebKit executable paths on macOS.
pub const WEBKIT_MACOS_CANDIDATES: &[&str] = &[
    "/Applications/Safari.app/Contents/MacOS/Safari",
    "/Applications/Safari Technology Preview.app/Contents/MacOS/Safari Technology Preview",
];

/// Well-known WebKit executable paths on Linux.
pub const WEBKIT_LINUX_CANDIDATES: &[&str] = &[
    "/usr/bin/MiniBrowser",
    "/usr/lib/webkit2gtk-4.1/MiniBrowser",
    "/usr/lib/webkit2gtk-4.0/MiniBrowser",
    "/usr/local/bin/MiniBrowser",
    "/usr/bin/webkit",
];

/// WebKit executable names searched on `PATH` via `which`.
pub const WEBKIT_PATH_CANDIDATES: &[&str] = &["MiniBrowser", "webkit"];

/// Locate a Chrome/Chromium binary using:
/// 1. `VECTOR_CHROME_PATH` environment variable (fails immediately if set to a missing path)
/// 2. Platform-specific standard installation paths (macOS / Linux / Windows)
/// 3. Per-user installation paths (`~/Applications`, `~/.local/bin`, Flatpak user exports, `%LOCALAPPDATA%`)
/// 4. `PATH` lookup via [`which::which`]
pub fn find_chrome() -> Result<PathBuf, BrowserError> {
    let env_override = std::env::var_os(CHROME_PATH_ENV).map(PathBuf::from);
    let platform_candidates = platform_candidates();
    let user_paths = user_candidates(BrowserKind::Chromium);
    find_binary_with_user_paths(
        CHROME_PATH_ENV,
        env_override.as_deref(),
        platform_candidates,
        &user_paths,
        PATH_CANDIDATES,
    )
}

/// Locate a Firefox binary using:
/// 1. `VECTOR_FIREFOX_PATH` environment variable (fails immediately if set to a missing path)
/// 2. Platform-specific standard installation paths (macOS / Linux / Windows)
/// 3. Per-user installation paths (`~/Applications`, `~/.local/bin`, Flatpak user exports, `%LOCALAPPDATA%`)
/// 4. `PATH` lookup via [`which::which`]
pub fn discover_firefox() -> Result<PathBuf, BrowserError> {
    let env_override = std::env::var_os(FIREFOX_PATH_ENV).map(PathBuf::from);
    let user_paths = user_candidates(BrowserKind::Firefox);
    find_binary_with_user_paths(
        FIREFOX_PATH_ENV,
        env_override.as_deref(),
        firefox_platform_candidates(),
        &user_paths,
        FIREFOX_PATH_CANDIDATES,
    )
}

/// Locate a WebKit binary using:
/// 1. `VECTOR_WEBKIT_PATH` environment variable (fails immediately if set to a missing path)
/// 2. Platform-specific standard installation paths (macOS / Linux)
/// 3. Per-user installation paths (`~/Applications`, `~/.local/bin`)
/// 4. `PATH` lookup via [`which::which`]
pub fn discover_webkit() -> Result<PathBuf, BrowserError> {
    let env_override = std::env::var_os(WEBKIT_PATH_ENV).map(PathBuf::from);
    let user_paths = user_candidates(BrowserKind::WebKit);
    find_binary_with_user_paths(
        WEBKIT_PATH_ENV,
        env_override.as_deref(),
        webkit_platform_candidates(),
        &user_paths,
        WEBKIT_PATH_CANDIDATES,
    )
}

/// Collect all available browsers across Chromium, Firefox, and WebKit.
pub fn discover_all_browsers() -> Vec<DiscoveredBrowser> {
    let mut discovered = Vec::new();
    if let Ok(path) = find_chrome() {
        discovered.push(DiscoveredBrowser {
            kind: BrowserKind::Chromium,
            path,
        });
    }
    if let Ok(path) = discover_firefox() {
        discovered.push(DiscoveredBrowser {
            kind: BrowserKind::Firefox,
            path,
        });
    }
    if let Ok(path) = discover_webkit() {
        discovered.push(DiscoveredBrowser {
            kind: BrowserKind::WebKit,
            path,
        });
    }
    discovered
}

/// Returns the default Chrome/Chromium candidate paths for the current platform.
pub fn platform_candidates() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        MACOS_CANDIDATES
    } else if cfg!(target_os = "linux") {
        LINUX_CANDIDATES
    } else if cfg!(target_os = "windows") {
        CHROME_WINDOWS_CANDIDATES
    } else {
        &[]
    }
}

/// Returns per-user browser candidate paths for the current platform using
/// `HOME` (macOS/Linux) and `LOCALAPPDATA` (Windows).
pub fn user_candidates(kind: BrowserKind) -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    user_candidates_from_env(kind, home.as_deref(), local_app_data.as_deref())
}

fn user_candidates_from_env(
    kind: BrowserKind,
    home: Option<&Path>,
    local_app_data: Option<&Path>,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();

    if cfg!(target_os = "macos") {
        if let Some(home) = home {
            match kind {
                BrowserKind::Chromium => {
                    for rel in [
                        "Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                        "Applications/Chromium.app/Contents/MacOS/Chromium",
                        "Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
                        "Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
                        "Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
                    ] {
                        paths.push(home.join(rel));
                    }
                }
                BrowserKind::Firefox => {
                    for rel in [
                        "Applications/Firefox.app/Contents/MacOS/firefox",
                        "Applications/Firefox Developer Edition.app/Contents/MacOS/firefox",
                        "Applications/Firefox Nightly.app/Contents/MacOS/firefox",
                    ] {
                        paths.push(home.join(rel));
                    }
                }
                BrowserKind::WebKit => {
                    paths.push(home.join(
                        "Applications/Safari Technology Preview.app/Contents/MacOS/Safari Technology Preview",
                    ));
                }
            }
        }
    } else if cfg!(target_os = "linux") {
        if let Some(home) = home {
            match kind {
                BrowserKind::Chromium => {
                    for rel in [
                        ".local/bin/google-chrome",
                        ".local/bin/chromium",
                        ".local/bin/chromium-browser",
                        ".local/share/flatpak/exports/bin/com.google.Chrome",
                        ".local/share/flatpak/exports/bin/org.chromium.Chromium",
                    ] {
                        paths.push(home.join(rel));
                    }
                }
                BrowserKind::Firefox => {
                    for rel in [
                        ".local/bin/firefox",
                        ".local/share/flatpak/exports/bin/org.mozilla.firefox",
                    ] {
                        paths.push(home.join(rel));
                    }
                }
                BrowserKind::WebKit => {
                    for rel in [".local/bin/MiniBrowser", ".local/bin/webkit"] {
                        paths.push(home.join(rel));
                    }
                }
            }
        }
    } else if cfg!(target_os = "windows") {
        if let Some(local) = local_app_data {
            match kind {
                BrowserKind::Chromium => {
                    for rel in [
                        r"Google\Chrome\Application\chrome.exe",
                        r"Chromium\Application\chrome.exe",
                        r"BraveSoftware\Brave-Browser\Application\brave.exe",
                        r"Microsoft\Edge\Application\msedge.exe",
                    ] {
                        paths.push(local.join(rel));
                    }
                }
                BrowserKind::Firefox => {
                    paths.push(local.join(r"Mozilla Firefox\firefox.exe"));
                }
                BrowserKind::WebKit => {}
            }
        }
    }

    paths
}

/// Returns the default Firefox candidate paths for the current platform.
pub fn firefox_platform_candidates() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        FIREFOX_MACOS_CANDIDATES
    } else if cfg!(target_os = "linux") {
        FIREFOX_LINUX_CANDIDATES
    } else if cfg!(target_os = "windows") {
        FIREFOX_WINDOWS_CANDIDATES
    } else {
        &[]
    }
}

/// Returns the default WebKit candidate paths for the current platform.
pub fn webkit_platform_candidates() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        WEBKIT_MACOS_CANDIDATES
    } else if cfg!(target_os = "linux") {
        WEBKIT_LINUX_CANDIDATES
    } else {
        &[]
    }
}

/// Core Chrome/Chromium discovery logic parameterized for testability.
pub fn find_chrome_with(
    env_override: Option<&Path>,
    known_paths: &[&str],
    path_names: &[&str],
) -> Result<PathBuf, BrowserError> {
    find_binary_with(CHROME_PATH_ENV, env_override, known_paths, path_names)
}

fn find_binary_with(
    env_var: &'static str,
    env_override: Option<&Path>,
    known_paths: &[&str],
    path_names: &[&str],
) -> Result<PathBuf, BrowserError> {
    find_binary_with_user_paths(env_var, env_override, known_paths, &[], path_names)
}

fn find_binary_with_user_paths(
    env_var: &'static str,
    env_override: Option<&Path>,
    known_paths: &[&str],
    user_paths: &[PathBuf],
    path_names: &[&str],
) -> Result<PathBuf, BrowserError> {
    if let Some(override_path) = env_override {
        if !override_path.as_os_str().is_empty() {
            return if override_path.is_file() {
                Ok(override_path.to_path_buf())
            } else {
                Err(BrowserError::InvalidBinaryPath {
                    path: override_path.to_path_buf(),
                })
            };
        }
    }

    for candidate in known_paths {
        let path = Path::new(candidate);
        if path.is_file() {
            return Ok(path.to_path_buf());
        }
    }

    for path in user_paths {
        if path.is_file() {
            return Ok(path.clone());
        }
    }

    for name in path_names {
        if let Ok(found) = which::which(name) {
            if found.is_file() {
                return Ok(found);
            }
        }
    }

    Err(BrowserError::BinaryNotFound { env_var })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_override_missing_path_errors() {
        let missing = Path::new("/nonexistent/vector/test/chrome");
        let err = find_chrome_with(Some(missing), &[], &[]);
        assert!(matches!(err, Err(BrowserError::InvalidBinaryPath { .. })));
    }

    #[test]
    fn env_override_empty_falls_through() {
        let empty = Path::new("");
        let err = find_chrome_with(Some(empty), &[], &[]);
        assert!(matches!(err, Err(BrowserError::BinaryNotFound { .. })));
    }

    #[test]
    fn returns_not_found_when_no_candidates_exist() {
        let err = find_chrome_with(None, &["/definitely/not/a/chrome"], &[]);
        assert!(matches!(
            err,
            Err(BrowserError::BinaryNotFound {
                env_var: CHROME_PATH_ENV
            })
        ));
    }

    #[test]
    fn selects_existing_file_from_override() {
        let current_exe = std::env::current_exe().ok();
        if let Some(exe) = current_exe {
            let found = find_chrome_with(Some(&exe), &[], &[]).ok();
            assert_eq!(found, Some(exe));
        }
    }

    #[test]
    fn selects_existing_file_from_known_paths() {
        if let Some(exe) = std::env::current_exe().ok() {
            if let Some(exe_str) = exe.to_str() {
                let candidates = ["/definitely/not/here", exe_str];
                let found = find_chrome_with(None, &candidates, &[]).ok();
                assert_eq!(found, Some(exe));
            }
        }
    }

    #[test]
    fn browser_kind_serde_round_trip() {
        for (kind, expected_json) in [
            (BrowserKind::Chromium, "\"chromium\""),
            (BrowserKind::Firefox, "\"firefox\""),
            (BrowserKind::WebKit, "\"webkit\""),
        ] {
            let json = serde_json::to_string(&kind).ok();
            assert_eq!(json.as_deref(), Some(expected_json));
            let decoded: Option<BrowserKind> = serde_json::from_str(expected_json).ok();
            assert_eq!(decoded, Some(kind));
        }
    }

    #[test]
    fn discovered_browser_serde_round_trip() {
        let browser = DiscoveredBrowser {
            kind: BrowserKind::Firefox,
            path: PathBuf::from("/usr/bin/firefox"),
        };
        let json = serde_json::to_string(&browser).ok();
        assert!(json.is_some());
        let decoded: Option<DiscoveredBrowser> = json.and_then(|s| serde_json::from_str(&s).ok());
        assert_eq!(decoded, Some(browser));
    }

    #[test]
    fn firefox_candidates_include_expected_paths() {
        assert!(
            FIREFOX_MACOS_CANDIDATES.contains(&"/Applications/Firefox.app/Contents/MacOS/firefox")
        );
        assert!(FIREFOX_LINUX_CANDIDATES.contains(&"/usr/bin/firefox"));
        assert!(
            FIREFOX_WINDOWS_CANDIDATES.contains(&r"C:\Program Files\Mozilla Firefox\firefox.exe")
        );
        assert!(FIREFOX_PATH_CANDIDATES.contains(&"firefox"));
    }

    #[test]
    fn webkit_candidates_include_expected_paths() {
        assert!(WEBKIT_MACOS_CANDIDATES.contains(&"/Applications/Safari.app/Contents/MacOS/Safari"));
        assert!(WEBKIT_PATH_CANDIDATES.contains(&"MiniBrowser"));
        assert!(WEBKIT_PATH_CANDIDATES.contains(&"webkit"));
    }

    #[test]
    fn find_binary_with_uses_supplied_env_var_on_not_found() {
        let err = find_binary_with(FIREFOX_PATH_ENV, None, &["/definitely/not/firefox"], &[]);
        assert!(matches!(
            err,
            Err(BrowserError::BinaryNotFound {
                env_var: FIREFOX_PATH_ENV
            })
        ));
    }

    #[test]
    fn discover_all_browsers_returns_only_existing_files() {
        let browsers = discover_all_browsers();
        for browser in browsers {
            assert!(
                browser.path.is_file(),
                "discovered {:?} path does not exist: {}",
                browser.kind,
                browser.path.display()
            );
        }
    }

    #[test]
    fn user_candidates_from_env_covers_current_platform() {
        let home = Path::new("/home/testuser");
        let local = Path::new(r"C:\Users\testuser\AppData\Local");
        let chromium = user_candidates_from_env(BrowserKind::Chromium, Some(home), Some(local));
        let firefox = user_candidates_from_env(BrowserKind::Firefox, Some(home), Some(local));
        if cfg!(target_os = "macos") {
            assert!(chromium.iter().any(|p| p
                .to_string_lossy()
                .contains("Applications/Google Chrome.app")));
            assert!(firefox
                .iter()
                .any(|p| p.to_string_lossy().contains("Applications/Firefox.app")));
        } else if cfg!(target_os = "linux") {
            assert!(chromium
                .iter()
                .any(|p| p.to_string_lossy().contains(".local/bin/chromium")));
            assert!(firefox
                .iter()
                .any(|p| p.to_string_lossy().contains(".local/bin/firefox")));
        } else if cfg!(target_os = "windows") {
            assert!(chromium.iter().any(|p| p
                .to_string_lossy()
                .contains("Google\\Chrome\\Application\\chrome.exe")));
            assert!(firefox
                .iter()
                .any(|p| p.to_string_lossy().contains("Mozilla Firefox\\firefox.exe")));
        }
    }

    #[test]
    fn find_binary_with_user_paths_selects_existing_user_binary() {
        if let Ok(exe) = std::env::current_exe() {
            let user_paths = vec![PathBuf::from("/definitely/not/here"), exe.clone()];
            let found = find_binary_with_user_paths(
                CHROME_PATH_ENV,
                None,
                &["/definitely/not/system"],
                &user_paths,
                &[],
            )
            .ok();
            assert_eq!(found, Some(exe));
        }
    }
}
