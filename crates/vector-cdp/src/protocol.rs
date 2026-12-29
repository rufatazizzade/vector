use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Identifier for a flattened CDP target session.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionId(pub String);

impl SessionId {
    /// Creates a new `SessionId`.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the inner string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for SessionId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SessionId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl AsRef<str> for SessionId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Identifier for a browser target (tab, page, worker, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TargetId(pub String);

impl TargetId {
    /// Creates a new `TargetId`.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the inner string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TargetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for TargetId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for TargetId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl AsRef<str> for TargetId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Identifier for a page frame.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FrameId(pub String);

impl FrameId {
    /// Creates a new `FrameId`.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the inner string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FrameId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for FrameId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for FrameId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl AsRef<str> for FrameId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Stable backend DOM node identifier returned by CDP DOM and Accessibility domains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BackendNodeId(pub i64);

impl BackendNodeId {
    /// Creates a new `BackendNodeId`.
    pub const fn new(id: i64) -> Self {
        Self(id)
    }

    /// Returns the inner integer value.
    pub const fn as_i64(self) -> i64 {
        self.0
    }
}

impl fmt::Display for BackendNodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<i64> for BackendNodeId {
    fn from(value: i64) -> Self {
        Self(value)
    }
}

/// Outgoing CDP JSON-RPC request envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CdpRequest {
    /// Monotonically increasing command identifier.
    pub id: u64,
    /// Domain-qualified CDP method name (e.g. `"Page.navigate"`).
    pub method: String,
    /// Optional command parameters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
    /// Optional flattened target session identifier.
    #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
}

impl CdpRequest {
    /// Constructs a new `CdpRequest`.
    pub fn new(
        id: u64,
        method: impl Into<String>,
        params: Option<Value>,
        session_id: Option<SessionId>,
    ) -> Self {
        Self {
            id,
            method: method.into(),
            params,
            session_id,
        }
    }
}

/// JSON-RPC error object returned inside a `CdpResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CdpProtocolError {
    /// Numeric error code defined by JSON-RPC / CDP.
    pub code: i64,
    /// Human-readable error message.
    pub message: String,
    /// Optional supplementary diagnostic string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

impl fmt::Display for CdpProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.data {
            Some(data) => write!(f, "{} (code={}, data={})", self.message, self.code, data),
            None => write!(f, "{} (code={})", self.message, self.code),
        }
    }
}

impl std::error::Error for CdpProtocolError {}

/// Incoming CDP JSON-RPC command response envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CdpResponse {
    /// Matching command identifier from the originating `CdpRequest`.
    pub id: u64,
    /// Result payload when the command succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// Error payload when the command failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<CdpProtocolError>,
    /// Optional flattened target session identifier.
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
}

impl CdpResponse {
    /// Unwraps the response into its JSON result or returns the protocol error.
    ///
    /// When neither `error` nor `result` is present, returns an empty JSON object `{}`.
    pub fn into_result(self) -> Result<Value, CdpProtocolError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        Ok(self
            .result
            .unwrap_or_else(|| Value::Object(serde_json::Map::new())))
    }

    /// Returns `true` if the response carries a protocol error.
    pub fn is_error(&self) -> bool {
        self.error.is_some()
    }
}

/// Incoming asynchronous CDP event notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CdpEvent {
    /// Domain-qualified event name (e.g. `"Page.loadEventFired"`).
    pub method: String,
    /// Event parameters (defaults to JSON `null` when omitted on the wire).
    #[serde(default)]
    pub params: Value,
    /// Optional flattened target session identifier.
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
}

impl CdpEvent {
    /// Deserializes the event's `params` payload into a typed struct.
    pub fn parse_params<T: DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_value(self.params.clone())
    }
}

/// Discriminated incoming CDP wire message.
#[derive(Debug, Clone, PartialEq)]
pub enum CdpMessage {
    /// A response to a previously issued command.
    Response(CdpResponse),
    /// An asynchronous event broadcast by the browser.
    Event(CdpEvent),
}

/// Parses a raw JSON text frame from CDP into a `CdpMessage`.
///
/// Messages containing an `"id"` field are decoded as `CdpResponse`; messages
/// without `"id"` are decoded as `CdpEvent`.
pub fn parse_message(raw: &str) -> Result<CdpMessage, serde_json::Error> {
    let value: Value = serde_json::from_str(raw)?;
    if value.get("id").is_some() {
        let response: CdpResponse = serde_json::from_value(value)?;
        Ok(CdpMessage::Response(response))
    } else {
        let event: CdpEvent = serde_json::from_value(value)?;
        Ok(CdpMessage::Event(event))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn request_omits_absent_params_and_session_id() {
        let req = CdpRequest::new(1, "Browser.getVersion", None, None);
        let serialized = serde_json::to_value(&req).unwrap();
        assert_eq!(
            serialized,
            json!({ "id": 1, "method": "Browser.getVersion" })
        );
        assert!(serialized.get("params").is_none());
        assert!(serialized.get("sessionId").is_none());
    }

    #[test]
    fn request_includes_flattened_session_id_and_params() {
        let req = CdpRequest::new(
            7,
            "Page.navigate",
            Some(json!({ "url": "https://example.com" })),
            Some(SessionId::new("SESSION-ABC")),
        );
        let wire = serde_json::to_string(&req).unwrap();
        let value: Value = serde_json::from_str(&wire).unwrap();
        assert_eq!(value["id"], 7);
        assert_eq!(value["method"], "Page.navigate");
        assert_eq!(value["sessionId"], "SESSION-ABC");
        assert_eq!(value["params"]["url"], "https://example.com");

        let roundtrip: CdpRequest = serde_json::from_str(&wire).unwrap();
        assert_eq!(roundtrip, req);
    }

    #[test]
    fn parse_message_decodes_response_with_result() {
        let raw = r#"{"id":10,"sessionId":"s-1","result":{"frameId":"F1"}}"#;
        let msg = parse_message(raw).unwrap();
        match msg {
            CdpMessage::Response(resp) => {
                assert_eq!(resp.id, 10);
                assert_eq!(resp.session_id, Some(SessionId::from("s-1")));
                assert!(!resp.is_error());
                let result = resp.into_result().unwrap();
                assert_eq!(result["frameId"], "F1");
            }
            CdpMessage::Event(_) => panic!("expected response"),
        }
    }

    #[test]
    fn parse_message_decodes_response_without_result_as_empty_object() {
        let raw = r#"{"id":99}"#;
        let msg = parse_message(raw).unwrap();
        match msg {
            CdpMessage::Response(resp) => {
                assert_eq!(resp.id, 99);
                assert_eq!(resp.session_id, None);
                assert_eq!(resp.into_result().unwrap(), json!({}));
            }
            CdpMessage::Event(_) => panic!("expected response"),
        }
    }

    #[test]
    fn parse_message_decodes_protocol_error_response() {
        let raw = r#"{"id":5,"error":{"code":-32000,"message":"No node found","data":"backendNodeId=12"}}"#;
        let msg = parse_message(raw).unwrap();
        match msg {
            CdpMessage::Response(resp) => {
                assert!(resp.is_error());
                let err = resp.into_result().unwrap_err();
                assert_eq!(err.code, -32000);
                assert_eq!(err.message, "No node found");
                assert_eq!(err.data.as_deref(), Some("backendNodeId=12"));
                assert!(err.to_string().contains("No node found"));
                assert!(err.to_string().contains("backendNodeId=12"));
            }
            CdpMessage::Event(_) => panic!("expected response"),
        }
    }

    #[test]
    fn parse_message_decodes_event_with_and_without_params() {
        let with_params = r#"{"method":"Page.lifecycleEvent","sessionId":"s-2","params":{"name":"load","timestamp":1.5}}"#;
        let msg = parse_message(with_params).unwrap();
        match msg {
            CdpMessage::Event(evt) => {
                assert_eq!(evt.method, "Page.lifecycleEvent");
                assert_eq!(evt.session_id, Some(SessionId::from("s-2")));
                let parsed: Value = evt.parse_params().unwrap();
                assert_eq!(parsed["name"], "load");
            }
            CdpMessage::Response(_) => panic!("expected event"),
        }

        let no_params = r#"{"method":"DOM.documentUpdated"}"#;
        let msg2 = parse_message(no_params).unwrap();
        match msg2 {
            CdpMessage::Event(evt) => {
                assert_eq!(evt.method, "DOM.documentUpdated");
                assert_eq!(evt.session_id, None);
                assert_eq!(evt.params, Value::Null);
            }
            CdpMessage::Response(_) => panic!("expected event"),
        }
    }

    #[test]
    fn parse_message_rejects_invalid_json_or_missing_method() {
        assert!(parse_message("not-json").is_err());
        assert!(parse_message(r#"{"params":{}}"#).is_err());
    }

    #[test]
    fn typed_ids_roundtrip_and_display() {
        let sid = SessionId::from("sess-42");
        let tid = TargetId::from("tgt-7");
        let fid = FrameId::from("frm-1");
        let bid = BackendNodeId::from(1234);

        assert_eq!(sid.as_str(), "sess-42");
        assert_eq!(sid.to_string(), "sess-42");
        assert_eq!(tid.as_str(), "tgt-7");
        assert_eq!(fid.as_str(), "frm-1");
        assert_eq!(bid.as_i64(), 1234);
        assert_eq!(bid.to_string(), "1234");

        assert_eq!(serde_json::to_string(&sid).unwrap(), "\"sess-42\"");
        assert_eq!(serde_json::to_string(&bid).unwrap(), "1234");
        assert_eq!(
            serde_json::from_str::<BackendNodeId>("1234").unwrap(),
            BackendNodeId::new(1234)
        );
    }
}
