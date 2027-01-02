//! Self-update command (`vector self-update [--check]`) with optional SHA-256 verification.

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const RELEASES_LATEST_URL: &str =
    "https://api.github.com/repos/rufatazizzade/vector/releases/latest";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Returns `true` when `exe_path` resides under a known Homebrew installation prefix.
pub fn is_homebrew_install(exe_path: &Path) -> bool {
    let path = exe_path.to_string_lossy();
    path.contains("/opt/homebrew/")
        || path.contains("/usr/local/Cellar/")
        || path.contains("/home/linuxbrew/")
}

/// Maps an OS/architecture pair to the corresponding release archive filename.
pub fn asset_name_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Some("vector-macos-arm64.tar.gz"),
        ("linux", "x86_64") => Some("vector-linux-x64.tar.gz"),
        ("windows", "x86_64") => Some("vector-windows-x64.zip"),
        _ => None,
    }
}

/// Returns the release archive filename for the current platform, if supported.
pub fn platform_asset_name() -> Option<&'static str> {
    asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim();
    let without_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core = without_v.split('+').next()?;
    // Ignore prerelease tags (e.g. `0.8.0-rc.1`).
    if core.contains('-') {
        return None;
    }
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Compares `current` and `latest_tag` as `(major, minor, patch)` tuples,
/// stripping a leading `v` and ignoring prereleases.
pub fn is_newer_version(current: &str, latest_tag: &str) -> bool {
    let (Some(cur), Some(lat)) = (parse_semver(current), parse_semver(latest_tag)) else {
        return false;
    };
    lat > cur
}

/// Extracts a lowercased 64-char hex SHA-256 digest from a release asset `digest`
/// string formatted as `sha256:<hex>`.
pub fn extract_expected_sha256(digest: Option<&str>) -> Option<String> {
    let raw = digest?.trim();
    let hex = raw.strip_prefix("sha256:")?;
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

/// Executes `vector self-update [--check]`.
pub async fn run_self_update(check: bool) -> Result<()> {
    let current_exe =
        std::env::current_exe().context("failed to determine current executable path")?;

    if !check && is_homebrew_install(&current_exe) {
        println!(
            "vector is installed via Homebrew ({}). Run `brew upgrade vector` to update.",
            current_exe.display()
        );
        return Ok(());
    }

    let client = reqwest::Client::builder()
        .user_agent(format!("vector-cli/{CURRENT_VERSION}"))
        .build()
        .context("failed to initialize HTTP client")?;

    let release: Release = client
        .get(RELEASES_LATEST_URL)
        .send()
        .await
        .context("failed to query GitHub Releases API")?
        .error_for_status()
        .context("GitHub Releases API returned an error status")?
        .json()
        .await
        .context("failed to parse GitHub Releases API response")?;

    if !is_newer_version(CURRENT_VERSION, &release.tag_name) {
        println!("vector {CURRENT_VERSION} is already up to date");
        return Ok(());
    }

    let latest_display = release
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&release.tag_name);

    if check {
        println!("Update available: vector {CURRENT_VERSION} -> {latest_display}");
        return Ok(());
    }

    let asset_name = platform_asset_name().ok_or_else(|| {
        anyhow!(
            "self-update is not supported on {}/{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;

    let asset = release
        .assets
        .iter()
        .find(|a| a.name == asset_name)
        .ok_or_else(|| {
            anyhow!(
                "release {} does not contain expected asset {asset_name}",
                release.tag_name
            )
        })?;

    let temp_dir = make_temp_dir()?;
    let archive_path = temp_dir.0.join(&asset.name);

    let bytes = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .with_context(|| format!("failed to download {asset_name}"))?
        .error_for_status()
        .with_context(|| format!("download failed for {asset_name}"))?
        .bytes()
        .await
        .with_context(|| format!("failed to read response body for {asset_name}"))?;

    fs::write(&archive_path, &bytes)
        .with_context(|| format!("failed to write archive to {}", archive_path.display()))?;

    if let Some(expected) = extract_expected_sha256(asset.digest.as_deref()) {
        let actual = compute_sha256(&archive_path)?;
        if actual != expected {
            bail!(
                "SHA-256 verification failed for {asset_name}: expected {expected}, got {actual}"
            );
        }
    }

    let extract_dir = temp_dir.0.join("extract");
    fs::create_dir_all(&extract_dir)
        .with_context(|| format!("failed to create {}", extract_dir.display()))?;

    extract_archive(&archive_path, &extract_dir)?;

    let binary_name = if cfg!(windows) {
        "vector.exe"
    } else {
        "vector"
    };
    let extracted_bin = find_binary(&extract_dir, binary_name).ok_or_else(|| {
        anyhow!(
            "could not find `{binary_name}` inside extracted archive {}",
            archive_path.display()
        )
    })?;

    replace_executable(&extracted_bin, &current_exe)?;

    println!("Updated vector from {CURRENT_VERSION} to {latest_display}");
    Ok(())
}

fn make_temp_dir() -> Result<TempDirGuard> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir =
        std::env::temp_dir().join(format!("vector-self-update-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir)
        .with_context(|| format!("failed to create temp directory {}", dir.display()))?;
    Ok(TempDirGuard(dir))
}

fn compute_sha256(path: &Path) -> Result<String> {
    #[cfg(unix)]
    {
        if let Ok(output) = Command::new("shasum")
            .args(["-a", "256"])
            .arg(path)
            .output()
        {
            if output.status.success() {
                if let Some(hash) = parse_leading_hex_token(&output.stdout) {
                    return Ok(hash);
                }
            }
        }
        let output = Command::new("sha256sum")
            .arg(path)
            .output()
            .context("failed to run `shasum` or `sha256sum` for SHA-256 verification")?;
        if !output.status.success() {
            bail!(
                "sha256sum failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        parse_leading_hex_token(&output.stdout)
            .ok_or_else(|| anyhow!("failed to parse SHA-256 output from sha256sum"))
    }
    #[cfg(windows)]
    {
        let output = Command::new("certutil")
            .args(["-hashfile"])
            .arg(path)
            .arg("SHA256")
            .output()
            .context("failed to run `certutil` for SHA-256 verification")?;
        if !output.status.success() {
            bail!(
                "certutil failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let hash = text
            .lines()
            .nth(1)
            .map(|l| l.chars().filter(|c| !c.is_whitespace()).collect::<String>())
            .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| anyhow!("failed to parse SHA-256 output from certutil"))?;
        Ok(hash.to_ascii_lowercase())
    }
}

#[cfg(unix)]
fn parse_leading_hex_token(stdout: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stdout);
    let token = text.split_whitespace().next()?;
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

fn extract_archive(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        let status = Command::new("tar")
            .args(["-xzf"])
            .arg(archive_path)
            .args(["-C"])
            .arg(dest_dir)
            .status()
            .context("failed to invoke `tar` to extract release archive")?;
        if !status.success() {
            bail!("`tar -xzf` exited with status {status}");
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let cmd = format!(
            "Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
            archive_path.display(),
            dest_dir.display()
        );
        let status = Command::new("powershell")
            .args(["-NoProfile", "-Command", &cmd])
            .status()
            .context("failed to invoke PowerShell Expand-Archive")?;
        if !status.success() {
            bail!("PowerShell Expand-Archive exited with status {status}");
        }
        Ok(())
    }
}

fn find_binary(dir: &Path, binary_name: &str) -> Option<PathBuf> {
    let direct = dir.join(binary_name);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_binary(&path, binary_name) {
                return Some(found);
            }
        }
    }
    None
}

fn replace_executable(new_bin: &Path, target_exe: &Path) -> Result<()> {
    let parent = target_exe
        .parent()
        .ok_or_else(|| anyhow!("current executable has no parent directory"))?;
    let staged = parent.join(format!(".vector-update-{}.tmp", std::process::id()));

    fs::copy(new_bin, &staged)
        .with_context(|| format!("failed to stage updated binary at {}", staged.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o755);
        if let Err(err) = fs::set_permissions(&staged, perms) {
            let _ = fs::remove_file(&staged);
            return Err(err).context("failed to mark updated binary as executable");
        }
    }

    #[cfg(windows)]
    {
        let backup = target_exe.with_extension("old");
        let _ = fs::remove_file(&backup);
        fs::rename(target_exe, &backup)
            .with_context(|| format!("failed to back up {}", target_exe.display()))?;
    }

    if let Err(err) = fs::rename(&staged, target_exe) {
        let _ = fs::remove_file(&staged);
        return Err(err)
            .with_context(|| format!("failed to replace executable at {}", target_exe.display()));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homebrew_paths_are_detected() {
        assert!(is_homebrew_install(Path::new(
            "/opt/homebrew/Cellar/vector/0.7.0/bin/vector"
        )));
        assert!(is_homebrew_install(Path::new("/opt/homebrew/bin/vector")));
        assert!(is_homebrew_install(Path::new(
            "/usr/local/Cellar/vector/0.7.0/bin/vector"
        )));
        assert!(is_homebrew_install(Path::new(
            "/home/linuxbrew/.linuxbrew/bin/vector"
        )));
        assert!(!is_homebrew_install(Path::new("/usr/local/bin/vector")));
        assert!(!is_homebrew_install(Path::new(
            "/Users/alice/.cargo/bin/vector"
        )));
    }

    #[test]
    fn asset_names_match_supported_platforms() {
        assert_eq!(
            asset_name_for("macos", "aarch64"),
            Some("vector-macos-arm64.tar.gz")
        );
        assert_eq!(
            asset_name_for("linux", "x86_64"),
            Some("vector-linux-x64.tar.gz")
        );
        assert_eq!(
            asset_name_for("windows", "x86_64"),
            Some("vector-windows-x64.zip")
        );
        assert_eq!(asset_name_for("macos", "x86_64"), None);
        assert_eq!(asset_name_for("linux", "aarch64"), None);
        assert_eq!(asset_name_for("freebsd", "x86_64"), None);

        // Current host check matches `asset_name_for`.
        assert_eq!(
            platform_asset_name(),
            asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
        );
    }

    #[test]
    fn semver_comparison_handles_v_prefix_and_prereleases() {
        assert!(is_newer_version("0.7.0", "v0.8.0"));
        assert!(is_newer_version("0.7.0", "0.7.1"));
        assert!(is_newer_version("v0.7.0", "v1.0.0"));
        assert!(!is_newer_version("0.7.0", "v0.7.0"));
        assert!(!is_newer_version("0.7.0", "v0.6.9"));
        assert!(!is_newer_version("0.7.0", "v0.8.0-rc.1"));
        assert!(!is_newer_version("0.7.0", "v0.8.0-beta.2"));
        assert!(!is_newer_version("0.7.0", "not-a-version"));
        assert!(!is_newer_version("invalid", "v0.8.0"));
    }

    #[test]
    fn extract_expected_sha256_validates_format() {
        let upper = "A".repeat(64);
        let lower = "a".repeat(64);
        let input = format!("sha256:{upper}");
        assert_eq!(extract_expected_sha256(Some(&input)), Some(lower));

        let with_ws = format!("  sha256:{}  ", "0123456789abcdef".repeat(4));
        assert_eq!(
            extract_expected_sha256(Some(&with_ws)),
            Some("0123456789abcdef".repeat(4))
        );

        assert_eq!(extract_expected_sha256(None), None);
        assert_eq!(extract_expected_sha256(Some("")), None);
        assert_eq!(extract_expected_sha256(Some("sha256:tooshort")), None);
        assert_eq!(
            extract_expected_sha256(Some(&format!("sha512:{}", "a".repeat(64)))),
            None
        );
        assert_eq!(
            extract_expected_sha256(Some(&format!("sha256:{}z", "a".repeat(63)))),
            None
        );
    }
}
