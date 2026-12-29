//! Persistent browser storage state compatible with Playwright's `storageState` format.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::BrowserError;

/// SameSite attribute for an HTTP cookie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SameSite {
    /// Strict same-site policy.
    Strict,
    /// Lax same-site policy (default browser behavior).
    #[default]
    Lax,
    /// Cross-site cookie (requires `secure: true`).
    None,
}

/// An HTTP cookie entry compatible with Playwright's `storageState` schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    /// Cookie name.
    pub name: String,
    /// Cookie value.
    pub value: String,
    /// Cookie domain (e.g., `".example.com"`).
    pub domain: String,
    /// Cookie URL path (e.g., `"/"`).
    pub path: String,
    /// Expiration timestamp in Unix seconds, or `-1.0` for session cookies.
    #[serde(default = "default_session_expiry")]
    pub expires: f64,
    /// Whether the cookie is inaccessible to JavaScript.
    #[serde(default)]
    pub http_only: bool,
    /// Whether the cookie is restricted to HTTPS.
    #[serde(default)]
    pub secure: bool,
    /// SameSite restriction.
    #[serde(default)]
    pub same_site: SameSite,
}

fn default_session_expiry() -> f64 {
    -1.0
}

/// A single `localStorage` key/value entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalStorageEntry {
    /// Storage key name.
    pub name: String,
    /// Storage value string.
    pub value: String,
}

/// Per-origin client-side storage entries.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginStorage {
    /// Serialized origin URL (e.g., `"https://example.com"`).
    pub origin: String,
    /// `localStorage` key/value pairs for this origin.
    #[serde(default)]
    pub local_storage: Vec<LocalStorageEntry>,
}

/// Full browser storage snapshot compatible with Playwright's `storageState` format.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StorageState {
    /// Cookies across all domains.
    #[serde(default)]
    pub cookies: Vec<Cookie>,
    /// Per-origin `localStorage` entries.
    #[serde(default)]
    pub origins: Vec<OriginStorage>,
}

impl StorageState {
    /// Create an empty storage state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Serialize this storage state to a pretty-printed JSON string.
    pub fn to_json_pretty(&self) -> Result<String, BrowserError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Deserialize a storage state from a JSON string.
    pub fn from_json_str(json: &str) -> Result<Self, BrowserError> {
        Ok(serde_json::from_str(json)?)
    }

    /// Load a storage state from a JSON file on disk.
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, BrowserError> {
        let path = path.as_ref();
        let contents = std::fs::read_to_string(path).map_err(|source| BrowserError::StorageIo {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_json_str(&contents)
    }

    /// Save this storage state as pretty-printed JSON, creating parent directories if needed.
    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), BrowserError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|source| BrowserError::StorageIo {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
        }
        let json = self.to_json_pretty()?;
        std::fs::write(path, json).map_err(|source| BrowserError::StorageIo {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Asynchronously load a storage state from a JSON file on disk.
    pub async fn load_from_file_async(path: impl AsRef<Path>) -> Result<Self, BrowserError> {
        let path = path.as_ref();
        let contents =
            tokio::fs::read_to_string(path)
                .await
                .map_err(|source| BrowserError::StorageIo {
                    path: path.to_path_buf(),
                    source,
                })?;
        Self::from_json_str(&contents)
    }

    /// Asynchronously save this storage state as pretty-printed JSON.
    pub async fn save_to_file_async(&self, path: impl AsRef<Path>) -> Result<(), BrowserError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|source| BrowserError::StorageIo {
                        path: parent.to_path_buf(),
                        source,
                    })?;
            }
        }
        let json = self.to_json_pretty()?;
        tokio::fs::write(path, json)
            .await
            .map_err(|source| BrowserError::StorageIo {
                path: path.to_path_buf(),
                source,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_state_round_trip_json() {
        let state = StorageState {
            cookies: vec![Cookie {
                name: "session_id".to_string(),
                value: "abc123".to_string(),
                domain: ".example.com".to_string(),
                path: "/".to_string(),
                expires: 1_893_456_000.0,
                http_only: true,
                secure: true,
                same_site: SameSite::Strict,
            }],
            origins: vec![OriginStorage {
                origin: "https://example.com".to_string(),
                local_storage: vec![
                    LocalStorageEntry {
                        name: "theme".to_string(),
                        value: "dark".to_string(),
                    },
                    LocalStorageEntry {
                        name: "token".to_string(),
                        value: "xyz".to_string(),
                    },
                ],
            }],
        };

        let json = match state.to_json_pretty() {
            Ok(s) => s,
            Err(e) => panic!("serialization failed: {e}"),
        };

        assert!(json.contains("\"httpOnly\": true"));
        assert!(json.contains("\"sameSite\": \"Strict\""));
        assert!(json.contains("\"localStorage\""));

        let decoded = match StorageState::from_json_str(&json) {
            Ok(s) => s,
            Err(e) => panic!("deserialization failed: {e}"),
        };

        assert_eq!(state, decoded);
    }

    #[test]
    fn playwright_minimal_cookie_defaults() {
        let raw = r#"{
            "cookies": [
                {
                    "name": "a",
                    "value": "b",
                    "domain": "localhost",
                    "path": "/"
                }
            ],
            "origins": []
        }"#;

        let state = match StorageState::from_json_str(raw) {
            Ok(s) => s,
            Err(e) => panic!("deserialization failed: {e}"),
        };

        assert_eq!(state.cookies.len(), 1);
        let c = &state.cookies[0];
        assert!((c.expires - (-1.0)).abs() < f64::EPSILON);
        assert!(!c.http_only);
        assert!(!c.secure);
        assert_eq!(c.same_site, SameSite::Lax);
    }
}
