use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const UPDATE_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
pub const NO_UPDATE_CHECK_ENV: &str = "VECTOR_NO_UPDATE_CHECK";
pub const NO_TELEMETRY_ENV: &str = "VECTOR_NO_TELEMETRY";
pub const DO_NOT_TRACK_ENV: &str = "DO_NOT_TRACK";

const WORKER_LATEST_RELEASE_URL: &str = "https://vector-updates.rufatazizzade.workers.dev/latest";
const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/rufatazizzade/vector/releases/latest";
const REQUEST_TIMEOUT: Duration = Duration::from_millis(1500);
const CACHE_SUBDIR: &str = "vector";
const CACHE_FILE_NAME: &str = "update-check.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct UpdateCheckCache {
    last_checked_unix: u64,
    #[serde(default)]
    latest_version: Option<String>,
    #[serde(default)]
    install_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LatestRelease {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SemverCore {
    major: u64,
    minor: u64,
    patch: u64,
}

/// Returns the cache file path for update check metadata:
/// `$XDG_CACHE_HOME/vector/update-check.json`, `$HOME/.cache/vector/update-check.json`,
/// or `%LOCALAPPDATA%\vector\update-check.json`.
pub fn cache_file_path() -> Option<PathBuf> {
    let xdg_cache = std::env::var("XDG_CACHE_HOME").ok();
    let home = std::env::var("HOME").ok();
    let local_app_data = std::env::var("LOCALAPPDATA").ok();
    cache_file_path_from(
        xdg_cache.as_deref(),
        home.as_deref(),
        local_app_data.as_deref(),
    )
}

fn cache_file_path_from(
    xdg_cache: Option<&str>,
    home: Option<&str>,
    local_app_data: Option<&str>,
) -> Option<PathBuf> {
    if let Some(dir) = non_empty(xdg_cache) {
        return Some(PathBuf::from(dir).join(CACHE_SUBDIR).join(CACHE_FILE_NAME));
    }
    if let Some(dir) = non_empty(home) {
        return Some(
            PathBuf::from(dir)
                .join(".cache")
                .join(CACHE_SUBDIR)
                .join(CACHE_FILE_NAME),
        );
    }
    if let Some(dir) = non_empty(local_app_data) {
        return Some(PathBuf::from(dir).join(CACHE_SUBDIR).join(CACHE_FILE_NAME));
    }
    None
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn strip_v_prefix(version: &str) -> &str {
    let trimmed = version.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

fn parse_version(raw: &str) -> Option<(SemverCore, bool)> {
    let stripped = strip_v_prefix(raw);
    let without_build = stripped.split('+').next()?;
    let (core_str, is_prerelease) = match without_build.split_once('-') {
        Some((core, pre)) if !pre.is_empty() => (core, true),
        Some(_) => return None,
        None => (without_build, false),
    };

    let mut parts = core_str.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }

    Some((
        SemverCore {
            major,
            minor,
            patch,
        },
        is_prerelease,
    ))
}

/// Returns `true` if `latest_tag` represents a newer stable release than `current`.
pub fn is_newer_version(current: &str, latest_tag: &str) -> bool {
    let Some((current_core, current_is_pre)) = parse_version(current) else {
        return false;
    };
    let Some((latest_core, latest_is_pre)) = parse_version(latest_tag) else {
        return false;
    };

    if latest_is_pre {
        return false;
    }

    if latest_core > current_core {
        return true;
    }

    latest_core == current_core && current_is_pre
}

/// Returns `true` when an update check is allowed to run for the current invocation.
#[allow(clippy::fn_params_excessive_bools)]
pub fn should_run_update_check(
    env_disabled: bool,
    is_tty: bool,
    is_mcp: bool,
    is_json_format: bool,
) -> bool {
    !env_disabled && is_tty && !is_mcp && !is_json_format
}

/// Returns `true` when the cached check timestamp is older than `UPDATE_CHECK_INTERVAL_SECS`.
pub fn cache_is_stale(last_checked_unix: u64, now_unix: u64) -> bool {
    now_unix.saturating_sub(last_checked_unix) >= UPDATE_CHECK_INTERVAL_SECS
}

/// Formats the single-line stderr update notification.
pub fn format_update_notice(current: &str, latest: &str, is_homebrew: bool) -> String {
    let current = strip_v_prefix(current);
    let latest = strip_v_prefix(latest);
    let command = if is_homebrew {
        "brew upgrade vector"
    } else {
        "vector self-update"
    };
    format!("Update available: vector {current} → {latest} (run {command})")
}

fn is_env_disabled(value: Option<&str>) -> bool {
    matches!(
        value.map(str::trim),
        Some("1" | "true" | "TRUE" | "yes" | "YES")
    )
}

fn detect_homebrew_install() -> bool {
    std::env::current_exe().is_ok_and(|path| {
        let s = path.to_string_lossy();
        s.contains("/Cellar/") || s.contains("/opt/homebrew/") || s.contains("/linuxbrew/")
    })
}

fn read_cache(path: &Path) -> Option<UpdateCheckCache> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn write_cache(path: &Path, cache: &UpdateCheckCache) {
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let Ok(serialized) = serde_json::to_string(cache) else {
        return;
    };
    let _ = std::fs::write(path, serialized);
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn is_telemetry_disabled(no_telemetry: Option<&str>, do_not_track: Option<&str>) -> bool {
    is_env_disabled(no_telemetry) || is_env_disabled(do_not_track)
}

fn install_channel(is_homebrew: bool) -> &'static str {
    if is_homebrew {
        "homebrew"
    } else {
        "binary"
    }
}

fn build_worker_url(
    current_version: &str,
    os: &str,
    arch: &str,
    channel: &str,
    install_id: &str,
) -> String {
    format!(
        "{WORKER_LATEST_RELEASE_URL}?v={}&os={os}&arch={arch}&channel={channel}&id={install_id}",
        strip_v_prefix(current_version),
    )
}

async fn fetch_release_from_url(client: &reqwest::Client, url: &str) -> Option<String> {
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;

    let release: LatestRelease = response.json().await.ok()?;
    if release.draft || release.prerelease {
        return None;
    }

    let normalized = strip_v_prefix(&release.tag_name);
    if normalized.is_empty() {
        return None;
    }
    Some(normalized.to_string())
}

async fn fetch_latest_stable_version(
    current_version: &str,
    install_id: Option<&str>,
    is_homebrew: bool,
) -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(format!("vector/{}", strip_v_prefix(current_version)))
        .build()
        .ok()?;

    if let Some(id) = install_id {
        let worker_url = build_worker_url(
            current_version,
            std::env::consts::OS,
            std::env::consts::ARCH,
            install_channel(is_homebrew),
            id,
        );
        if let Some(ver) = fetch_release_from_url(&client, &worker_url).await {
            return Some(ver);
        }
    }

    fetch_release_from_url(&client, GITHUB_LATEST_RELEASE_URL).await
}

/// Checks at most once every 24 hours for a newer stable release and prints one
/// quiet notice line to stderr when available. Never returns an error or panics.
pub async fn maybe_notify_update(current_version: &str, is_mcp: bool, is_json_format: bool) {
    let env_disabled = is_env_disabled(std::env::var(NO_UPDATE_CHECK_ENV).ok().as_deref());
    let is_tty = std::io::stdout().is_terminal();

    if !should_run_update_check(env_disabled, is_tty, is_mcp, is_json_format) {
        return;
    }

    let telemetry_disabled = is_telemetry_disabled(
        std::env::var(NO_TELEMETRY_ENV).ok().as_deref(),
        std::env::var(DO_NOT_TRACK_ENV).ok().as_deref(),
    );
    let is_homebrew = detect_homebrew_install();
    let now = now_unix_secs();
    let cache_path = cache_file_path();
    let existing = cache_path.as_deref().and_then(read_cache);
    let install_id = existing
        .as_ref()
        .and_then(|c| c.install_id.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let ping_id = (!telemetry_disabled).then_some(install_id.as_str());

    let latest_version = if let Some(ref cached) = existing {
        if cache_is_stale(cached.last_checked_unix, now) {
            let fetched = fetch_latest_stable_version(current_version, ping_id, is_homebrew).await;
            let updated = UpdateCheckCache {
                last_checked_unix: now,
                latest_version: fetched.clone().or_else(|| cached.latest_version.clone()),
                install_id: Some(install_id),
            };
            if let Some(ref path) = cache_path {
                write_cache(path, &updated);
            }
            fetched
        } else {
            cached.latest_version.clone()
        }
    } else {
        let fetched = fetch_latest_stable_version(current_version, ping_id, is_homebrew).await;
        if let Some(ref path) = cache_path {
            let updated = UpdateCheckCache {
                last_checked_unix: now,
                latest_version: fetched.clone(),
                install_id: Some(install_id),
            };
            write_cache(path, &updated);
        }
        fetched
    };

    if let Some(latest) = latest_version {
        if is_newer_version(current_version, &latest) {
            eprintln!(
                "{}",
                format_update_notice(current_version, &latest, is_homebrew)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_file_path_prefers_xdg_cache_home() {
        let path = cache_file_path_from(
            Some("/custom/cache"),
            Some("/home/alice"),
            Some(r"C:\Users\Alice\AppData\Local"),
        );
        assert_eq!(
            path,
            Some(PathBuf::from("/custom/cache/vector/update-check.json"))
        );
    }

    #[test]
    fn cache_file_path_falls_back_to_home_cache() {
        let path = cache_file_path_from(
            Some("   "),
            Some("/home/alice"),
            Some(r"C:\Users\Alice\AppData\Local"),
        );
        assert_eq!(
            path,
            Some(PathBuf::from("/home/alice/.cache/vector/update-check.json"))
        );
    }

    #[test]
    fn cache_file_path_falls_back_to_local_app_data() {
        let path = cache_file_path_from(None, Some(""), Some(r"C:\Users\Alice\AppData\Local"));
        assert_eq!(
            path,
            Some(
                PathBuf::from(r"C:\Users\Alice\AppData\Local")
                    .join("vector")
                    .join("update-check.json")
            )
        );
    }

    #[test]
    fn cache_file_path_none_when_unset() {
        assert_eq!(cache_file_path_from(None, None, None), None);
    }

    #[test]
    fn is_newer_version_compares_semver_cores() {
        assert!(is_newer_version("0.7.0", "v0.8.0"));
        assert!(is_newer_version("v0.7.0", "0.7.1"));
        assert!(is_newer_version("0.7.9", "0.10.0"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
        assert!(!is_newer_version("0.8.0", "v0.8.0"));
        assert!(!is_newer_version("0.8.1", "v0.8.0"));
        assert!(!is_newer_version("1.0.0", "v0.99.99"));
    }

    #[test]
    fn is_newer_version_handles_prereleases_and_invalid_inputs() {
        assert!(!is_newer_version("0.7.0", "v0.8.0-rc.1"));
        assert!(is_newer_version("0.8.0-rc.1", "v0.8.0"));
        assert!(!is_newer_version("0.8.0-rc.1", "v0.8.0-rc.2"));
        assert!(is_newer_version("0.7.0+build.1", "v0.7.1+build.2"));
        assert!(!is_newer_version("dev", "v0.8.0"));
        assert!(!is_newer_version("0.7.0", "latest"));
        assert!(!is_newer_version("0.7.0", "v0.8"));
        assert!(!is_newer_version("0.7.0", "v0.8.0.1"));
        assert!(!is_newer_version("0.7.0", "v0.8.0-"));
    }

    #[test]
    fn should_run_update_check_respects_all_guards() {
        assert!(should_run_update_check(false, true, false, false));
        assert!(!should_run_update_check(true, true, false, false));
        assert!(!should_run_update_check(false, false, false, false));
        assert!(!should_run_update_check(false, true, true, false));
        assert!(!should_run_update_check(false, true, false, true));
    }

    #[test]
    fn cache_is_stale_checks_24h_window() {
        let base = 1_700_000_000;
        assert!(!cache_is_stale(base, base));
        assert!(!cache_is_stale(base, base + UPDATE_CHECK_INTERVAL_SECS - 1));
        assert!(cache_is_stale(base, base + UPDATE_CHECK_INTERVAL_SECS));
        assert!(cache_is_stale(base, base + UPDATE_CHECK_INTERVAL_SECS + 10));
        assert!(!cache_is_stale(base + 100, base));
    }

    #[test]
    fn format_update_notice_matches_install_channel() {
        assert_eq!(
            format_update_notice("0.7.0", "v0.8.0", false),
            "Update available: vector 0.7.0 → 0.8.0 (run vector self-update)"
        );
        assert_eq!(
            format_update_notice("v0.7.0", "0.8.0", true),
            "Update available: vector 0.7.0 → 0.8.0 (run brew upgrade vector)"
        );
    }

    #[test]
    fn is_env_disabled_parses_truthy_values() {
        assert!(is_env_disabled(Some("1")));
        assert!(is_env_disabled(Some(" true ")));
        assert!(is_env_disabled(Some("TRUE")));
        assert!(is_env_disabled(Some("yes")));
        assert!(is_env_disabled(Some("YES")));
        assert!(!is_env_disabled(Some("0")));
        assert!(!is_env_disabled(Some("false")));
        assert!(!is_env_disabled(Some("")));
        assert!(!is_env_disabled(None));
    }

    #[test]
    fn is_telemetry_disabled_honors_both_env_vars() {
        assert!(!is_telemetry_disabled(None, None));
        assert!(is_telemetry_disabled(Some("1"), None));
        assert!(is_telemetry_disabled(None, Some("1")));
        assert!(is_telemetry_disabled(Some("true"), Some("0")));
        assert!(!is_telemetry_disabled(Some("0"), Some("false")));
    }

    #[test]
    fn build_worker_url_formats_anonymous_query_params() {
        let url = build_worker_url("v0.7.1", "macos", "aarch64", "homebrew", "abc-123");
        assert_eq!(
            url,
            "https://vector-updates.rufatazizzade.workers.dev/latest?v=0.7.1&os=macos&arch=aarch64&channel=homebrew&id=abc-123"
        );
    }

    #[test]
    fn cache_deserializes_legacy_json_without_install_id() {
        let legacy = r#"{"last_checked_unix":1700000000,"latest_version":"0.7.1"}"#;
        let parsed = serde_json::from_str::<UpdateCheckCache>(legacy);
        assert_eq!(
            parsed.ok(),
            Some(UpdateCheckCache {
                last_checked_unix: 1_700_000_000,
                latest_version: Some("0.7.1".to_string()),
                install_id: None,
            })
        );
    }
}
