//! Browser discovery, launch configuration, process lifecycle, storage state,
//! and telemetry buffering for the Vector browser runtime.

pub mod config;
pub mod discovery;
pub mod error;
pub mod process;
pub mod storage;
pub mod telemetry;

pub use config::{ContextConfig, LaunchConfig, Viewport, DEFAULT_STARTUP_TIMEOUT_SECS};
pub use discovery::{
    discover_all_browsers, discover_firefox, discover_webkit, find_chrome, find_chrome_with,
    firefox_platform_candidates, platform_candidates, webkit_platform_candidates, BrowserKind,
    DiscoveredBrowser, CHROME_PATH_ENV, FIREFOX_LINUX_CANDIDATES, FIREFOX_MACOS_CANDIDATES,
    FIREFOX_PATH_CANDIDATES, FIREFOX_PATH_ENV, FIREFOX_WINDOWS_CANDIDATES, LINUX_CANDIDATES,
    MACOS_CANDIDATES, PATH_CANDIDATES, WEBKIT_LINUX_CANDIDATES, WEBKIT_MACOS_CANDIDATES,
    WEBKIT_PATH_CANDIDATES, WEBKIT_PATH_ENV,
};
pub use error::BrowserError;
pub use process::{parse_devtools_ws_url, BrowserProcess, DEVTOOLS_LISTENING_PREFIX};
pub use storage::{Cookie, LocalStorageEntry, OriginStorage, SameSite, StorageState};
pub use telemetry::{
    ConsoleEntry, ConsoleLevel, NetworkEntry, PageException, TelemetryBuffer, TelemetrySnapshot,
    DEFAULT_TELEMETRY_CAPACITY,
};
