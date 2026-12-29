use std::time::Duration;

use thiserror::Error;

use crate::protocol::CdpProtocolError;

/// Result alias for CDP client operations.
pub type CdpResult<T> = Result<T, CdpError>;

/// Errors returned by the Vector CDP client and transport layer.
#[derive(Debug, Error)]
pub enum CdpError {
    /// Failed to establish a WebSocket connection to the browser endpoint.
    #[error("failed to connect to CDP endpoint {url}: {source}")]
    Connect {
        url: String,
        #[source]
        source: tokio_tungstenite::tungstenite::Error,
    },

    /// A WebSocket transport error occurred after connecting.
    #[error("CDP WebSocket error: {0}")]
    WebSocket(#[from] tokio_tungstenite::tungstenite::Error),

    /// The browser returned a JSON-RPC protocol error for a command.
    #[error("CDP protocol error: {0}")]
    Protocol(#[from] CdpProtocolError),

    /// A command did not receive a response before its timeout elapsed.
    #[error("CDP command `{method}` (id={id}) timed out after {timeout:?}")]
    Timeout {
        method: String,
        id: u64,
        timeout: Duration,
    },

    /// The CDP connection has been closed.
    #[error("CDP connection is closed")]
    Closed,

    /// A target session error occurred.
    #[error("CDP session error (session_id={session_id}): {message}")]
    Session {
        session_id: String,
        message: String,
    },

    /// Failed to serialize a request or deserialize a response or event payload.
    #[error("CDP serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

impl CdpError {
    /// Creates a `CdpError::Connect` error for the given endpoint URL.
    pub fn connect(url: impl Into<String>, source: tokio_tungstenite::tungstenite::Error) -> Self {
        Self::Connect {
            url: url.into(),
            source,
        }
    }

    /// Creates a `CdpError::Session` error.
    pub fn session(session_id: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Session {
            session_id: session_id.into(),
            message: message.into(),
        }
    }

    /// Returns `true` if this error indicates the underlying transport closed.
    pub fn is_closed(&self) -> bool {
        matches!(self, Self::Closed)
    }

    /// Returns `true` if this error is a command timeout.
    pub fn is_timeout(&self) -> bool {
        matches!(self, Self::Timeout { .. })
    }

    /// Returns `true` if this error originated from a JSON-RPC protocol error response.
    pub fn is_protocol(&self) -> bool {
        matches!(self, Self::Protocol(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_error_converts_via_from() {
        let proto = CdpProtocolError {
            code: -32601,
            message: "Method not found".to_owned(),
            data: Some("Page.unknown".to_owned()),
        };
        let err: CdpError = proto.into();
        assert!(err.is_protocol());
        assert!(!err.is_closed());
        assert!(!err.is_timeout());
        let msg = err.to_string();
        assert!(msg.contains("-32601"));
        assert!(msg.contains("Method not found"));
        assert!(msg.contains("Page.unknown"));
    }

    #[test]
    fn serialization_error_converts_via_from() {
        let res: Result<serde_json::Value, serde_json::Error> = serde_json::from_str("{invalid");
        assert!(res.is_err());
        if let Err(serde_err) = res {
            let err: CdpError = serde_err.into();
            assert!(matches!(err, CdpError::Serialization(_)));
            assert!(err.to_string().contains("serialization"));
        }
    }

    #[test]
    fn timeout_and_session_display_cleanly() {
        let timeout = CdpError::Timeout {
            method: "Page.navigate".to_owned(),
            id: 42,
            timeout: Duration::from_secs(5),
        };
        assert!(timeout.is_timeout());
        let rendered = timeout.to_string();
        assert!(rendered.contains("Page.navigate"));
        assert!(rendered.contains("42"));

        let session = CdpError::session("sess-1", "target detached");
        let rendered_session = session.to_string();
        assert!(rendered_session.contains("sess-1"));
        assert!(rendered_session.contains("target detached"));
    }

    #[test]
    fn closed_flag_matches_variant() {
        let err = CdpError::Closed;
        assert!(err.is_closed());
        assert!(!err.is_timeout());
        assert!(!err.is_protocol());
        assert_eq!(err.to_string(), "CDP connection is closed");
    }
}
