//! Playwright-compatible `storageState.json` import/export for authenticated sessions.

use std::path::Path;

use serde::{Deserialize, Serialize};
use vector_cdp::domains::network::{Cookie, CookieParam};

use crate::runtime::RuntimeError;

/// A single cookie entry in Playwright's `storageState.json` format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    #[serde(default = "default_expires")]
    pub expires: f64,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
    #[serde(default = "default_same_site")]
    pub same_site: String,
}

fn default_expires() -> f64 {
    -1.0
}

fn default_same_site() -> String {
    "Lax".to_string()
}

impl From<Cookie> for StorageCookie {
    fn from(c: Cookie) -> Self {
        Self {
            name: c.name,
            value: c.value,
            domain: c.domain,
            path: c.path,
            expires: c.expires,
            http_only: c.http_only,
            secure: c.secure,
            same_site: c.same_site.unwrap_or_else(default_same_site),
        }
    }
}

impl StorageCookie {
    /// Converts this cookie to a CDP `Network.setCookies` parameter.
    pub fn to_cookie_param(&self) -> CookieParam {
        let expires = (self.expires > 0.0).then_some(self.expires);
        let same_site = match self.same_site.as_str() {
            "Strict" | "Lax" | "None" => Some(self.same_site.clone()),
            _ => None,
        };
        CookieParam {
            name: self.name.clone(),
            value: self.value.clone(),
            domain: Some(self.domain.clone()),
            path: Some(self.path.clone()),
            expires,
            http_only: Some(self.http_only),
            secure: Some(self.secure),
            same_site,
        }
    }
}

/// A single `localStorage` key/value pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalStorageEntry {
    pub name: String,
    pub value: String,
}

/// Origin-scoped `localStorage` entries in Playwright's `storageState.json` format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginStorage {
    pub origin: String,
    #[serde(default)]
    pub local_storage: Vec<LocalStorageEntry>,
}

/// Playwright-compatible browser storage state (`cookies` + `origins`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StorageState {
    #[serde(default)]
    pub cookies: Vec<StorageCookie>,
    #[serde(default)]
    pub origins: Vec<OriginStorage>,
}

impl StorageState {
    /// Parses a Playwright `storageState.json` string.
    pub fn from_json(json: &str) -> Result<Self, RuntimeError> {
        serde_json::from_str(json)
            .map_err(|err| RuntimeError::StorageState(format!("invalid storageState JSON: {err}")))
    }

    /// Serializes this state to pretty-printed Playwright-compatible JSON.
    pub fn to_json_pretty(&self) -> Result<String, RuntimeError> {
        serde_json::to_string_pretty(self).map_err(|err| {
            RuntimeError::StorageState(format!("failed to serialize storageState JSON: {err}"))
        })
    }

    /// Loads a Playwright `storageState.json` file from disk.
    pub async fn load_from_file(path: impl AsRef<Path>) -> Result<Self, RuntimeError> {
        let content = tokio::fs::read_to_string(path.as_ref())
            .await
            .map_err(|err| {
                RuntimeError::StorageState(format!(
                    "failed to read storageState '{}': {err}",
                    path.as_ref().display()
                ))
            })?;
        Self::from_json(&content)
    }

    /// Saves this state to disk as pretty-printed Playwright-compatible JSON.
    pub async fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), RuntimeError> {
        let json = self.to_json_pretty()?;
        tokio::fs::write(path.as_ref(), json).await.map_err(|err| {
            RuntimeError::StorageState(format!(
                "failed to write storageState '{}': {err}",
                path.as_ref().display()
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_playwright_storage_state_json() {
        let raw = r#"{
          "cookies": [
            {
              "name": "session_id",
              "value": "abc123",
              "domain": "example.com",
              "path": "/",
              "expires": -1,
              "httpOnly": true,
              "secure": true,
              "sameSite": "Lax"
            }
          ],
          "origins": [
            {
              "origin": "https://example.com",
              "localStorage": [
                { "name": "theme", "value": "light" }
              ]
            }
          ]
        }"#;

        let state = StorageState::from_json(raw).unwrap_or_default();
        assert_eq!(state.cookies.len(), 1);
        assert_eq!(state.cookies[0].name, "session_id");
        assert!(state.cookies[0].http_only);
        assert_eq!(state.origins.len(), 1);
        assert_eq!(state.origins[0].origin, "https://example.com");
        assert_eq!(state.origins[0].local_storage[0].name, "theme");

        let param = state.cookies[0].to_cookie_param();
        assert_eq!(param.name, "session_id");
        assert_eq!(param.expires, None);
        assert_eq!(param.same_site.as_deref(), Some("Lax"));

        let encoded = state.to_json_pretty().unwrap_or_default();
        assert!(encoded.contains("\"httpOnly\": true"));
        assert!(encoded.contains("\"localStorage\""));
    }

    #[test]
    fn rejects_invalid_storage_state_json() {
        assert!(StorageState::from_json("{ bad json").is_err());
    }
}
