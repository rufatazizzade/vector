//! Unix-socket daemon protocol, server, and client for the Vector browser runtime.

pub mod client;
pub mod protocol;
pub mod server;

pub use client::DaemonClient;
pub use protocol::{DaemonCommand, DaemonRequest, DaemonResponse, DEFAULT_SOCKET_PATH};
pub use server::{
    handle_request, run_server, run_server_with_default_state, DaemonError, DaemonState,
};
