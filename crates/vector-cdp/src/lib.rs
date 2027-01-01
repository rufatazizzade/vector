//! Chrome DevTools Protocol (CDP) transport, JSON-RPC envelopes, and typed domain bindings.

pub mod domains;
pub mod error;
pub mod protocol;
pub mod transport;

pub use error::{CdpError, CdpResult};
pub use protocol::{
    parse_message, BackendNodeId, CdpEvent, CdpMessage, CdpProtocolError, CdpRequest, CdpResponse,
    FrameId, SessionId, TargetId,
};
pub use transport::{
    is_critical_event, recv_event_with_lag, CdpClient, CdpClientConfig, CdpEventStream,
    DEFAULT_COMMAND_TIMEOUT, DEFAULT_EVENT_CHANNEL_CAPACITY, DEFAULT_OUTBOUND_QUEUE_CAPACITY,
};
