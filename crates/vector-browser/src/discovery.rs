//! Chrome/Chromium binary discovery across macOS, Linux, `PATH`, and env override.

use std::path::{Path, PathBuf};

use crate::error::BrowserError;

/// Environment variable that overrides automatic Chrome/Chromium discovery.
pub const CHROME_PATH_ENV: &str = "VECTOR_CHROME_PATH";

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

/// Executable names searched on `PATH` via `which`.
pub const PATH_CANDIDATES: &[&str] = &[
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
];

/// Locate a Chrome/Chromium binary using:
/// 1. `VECTOR_CHROME_PATH` environment variable (fails immediately if set to a missing path)
/// 2. Platform-specific standard installation paths (macOS / Linux)
/// 3. `PATH` lookup via [`which::which`]
pub fn find_chrome() -> Result<PathBuf, BrowserError> {
    let env_override = std::env::var_os(CHROME_PATH_ENV).map(PathBuf::from);
    let platform_candidates = platform_candidates();
    find_chrome_with(
        env_override.as_deref(),
        platform_candidates,
        PATH_CANDIDATES,
    )
}

/// Returns the default candidate paths for the current platform.
pub fn platform_candidates() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        MACOS_CANDIDATES
    } else if cfg!(target_os = "linux") {
        LINUX_CANDIDATES
    } else {
        &[]
    }
}

/// Core discovery logic parameterized for testability.
pub fn find_chrome_with(
    env_override: Option<&Path>,
    known_paths: &[&str],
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

    for name in path_names {
        if let Ok(found) = which::which(name) {
            if found.is_file() {
                return Ok(found);
            }
        }
    }

    Err(BrowserError::BinaryNotFound {
        env_var: CHROME_PATH_ENV,
    })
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
}
