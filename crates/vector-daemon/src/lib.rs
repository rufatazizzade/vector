//! Unix-socket daemon protocol, server, and client for the Vector browser runtime.

pub mod client;
pub mod protocol;
pub mod runtime;
pub mod screencast;
pub mod server;
pub mod storage_state;
pub mod ui;

pub use client::DaemonClient;
pub use protocol::{
    default_socket_path, resolve_default_socket_path, resolve_tcp_addr, DaemonCommand,
    DaemonRequest, DaemonResponse, DEFAULT_SOCKET_PATH, DEFAULT_TCP_ADDR,
};
pub use runtime::{CdpActionBackend, LiveBrowser, RuntimeError};
pub use screencast::{
    flush_screencast_frames, ScreencastBuffer, ScreencastFrame, ScreencastManifestEntry,
    DEFAULT_SCREENCAST_CAPACITY,
};
pub use server::{
    handle_request, handle_request_async, run_live_server, run_server,
    run_server_with_default_state, DaemonError, DaemonState,
};
pub use storage_state::{LocalStorageEntry, OriginStorage, StorageCookie, StorageState};
pub use vector_cdp::domains::page::StartScreencastParams;
