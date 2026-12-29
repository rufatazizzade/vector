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
    find_chrome, find_chrome_with, platform_candidates, CHROME_PATH_ENV, LINUX_CANDIDATES,
    MACOS_CANDIDATES, PATH_CANDIDATES,
};
pub use error::BrowserError;
pub use process::{parse_devtools_ws_url, BrowserProcess, DEVTOOLS_LISTENING_PREFIX};
pub use storage::{Cookie, LocalStorageEntry, OriginStorage, SameSite, StorageState};
pub use telemetry::{
    ConsoleEntry, ConsoleLevel, NetworkEntry, PageException, TelemetryBuffer, TelemetrySnapshot,
    DEFAULT_TELEMETRY_CAPACITY,
};
