//! Asynchronous Chrome DevTools Protocol (CDP) WebSocket transport.
//!
//! Incoming CDP events are fanned out through a bounded [`tokio::sync::broadcast`]
//! channel so that a slow subscriber cannot stall the WebSocket reader task or
//! delay command responses.
//!
//! # Event drop semantics under backpressure
//!
//! - **Safe to drop** (high-volume telemetry): events such as
//!   `Network.dataReceived`, `Network.requestWillBeSent`,
//!   `Network.responseReceived`, `Runtime.consoleAPICalled`, and incremental
//!   `DOM.*` mutations can generally be skipped during bursts as long as lag is
//!   counted and logged.
//! - **Critical lifecycle events**: events identified by [`is_critical_event`]
//!   (such as `Inspector.targetCrashed`, `Target.targetDestroyed`,
//!   `Page.frameNavigated`, `Page.loadEventFired`, `Network.loadingFailed`, and
//!   `Runtime.exceptionThrown`) indicate target loss, navigation boundaries, or
//!   runtime failures. Callers observing non-zero [`CdpClient::lag_count`] or
//!   [`CdpClient::dropped_events`] should treat their local state as
//!   potentially stale and re-synchronize as needed.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};
use tracing::{debug, trace, warn};

use crate::error::{CdpError, CdpResult};
use crate::protocol::{CdpEvent, CdpProtocolError, CdpRequest, SessionId, TargetId};

/// Default timeout applied to CDP commands when not overridden.
pub const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

/// Default capacity of the broadcast channel used for CDP events.
pub const DEFAULT_EVENT_CHANNEL_CAPACITY: usize = 512;

/// Default capacity of the outbound WebSocket message queue.
pub const DEFAULT_OUTBOUND_QUEUE_CAPACITY: usize = 256;

/// Configuration options for [`CdpClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CdpClientConfig {
    /// Default per-command response timeout.
    pub command_timeout: Duration,
    /// Broadcast buffer capacity for asynchronous CDP events.
    pub event_channel_capacity: usize,
    /// Bounded queue capacity for outgoing WebSocket frames.
    pub outbound_queue_capacity: usize,
}

impl Default for CdpClientConfig {
    fn default() -> Self {
        Self {
            command_timeout: DEFAULT_COMMAND_TIMEOUT,
            event_channel_capacity: DEFAULT_EVENT_CHANNEL_CAPACITY,
            outbound_queue_capacity: DEFAULT_OUTBOUND_QUEUE_CAPACITY,
        }
    }
}

impl CdpClientConfig {
    /// Sets the default per-command response timeout.
    pub fn with_command_timeout(mut self, timeout: Duration) -> Self {
        self.command_timeout = timeout;
        self
    }

    /// Sets the event broadcast channel capacity.
    pub fn with_event_channel_capacity(mut self, capacity: usize) -> Self {
        self.event_channel_capacity = capacity;
        self
    }

    /// Sets the outbound message queue capacity.
    pub fn with_outbound_queue_capacity(mut self, capacity: usize) -> Self {
        self.outbound_queue_capacity = capacity;
        self
    }
}

#[derive(Debug)]
enum OutboundMessage {
    Frame(Message),
    Close,
}

type PendingMap =
    Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Box<RawValue>, CdpProtocolError>>>>>;

/// Minimal zero-`Value` response envelope so large CDP payloads (e.g. Wikipedia
/// `DOMSnapshot` / `AXTree`) deserialize directly into typed Rust structs.
#[derive(Debug, Deserialize)]
struct RawCdpResponse {
    id: u64,
    #[serde(default)]
    result: Option<Box<RawValue>>,
    #[serde(default)]
    error: Option<CdpProtocolError>,
    #[serde(rename = "sessionId", default)]
    session_id: Option<SessionId>,
}

/// Lightweight envelope for classifying incoming frames without materializing `result`.
#[derive(Debug, Deserialize)]
struct RawFrameKind {
    #[serde(default)]
    id: Option<u64>,
}

#[derive(Debug)]
struct CdpClientInner {
    next_id: AtomicU64,
    pending: PendingMap,
    outbound_tx: mpsc::Sender<OutboundMessage>,
    event_tx: broadcast::Sender<CdpEvent>,
    dropped_events: Arc<AtomicU64>,
    lag_count: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
    command_timeout: Duration,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

/// Broadcast event stream wrapper that automatically records
/// [`broadcast::error::RecvError::Lagged`] skips on the originating
/// [`CdpClient`].
#[derive(Debug)]
pub struct CdpEventStream {
    rx: broadcast::Receiver<CdpEvent>,
    dropped_events: Arc<AtomicU64>,
    lag_count: Arc<AtomicU64>,
}

impl CdpEventStream {
    /// Creates a new stream wrapper around a broadcast receiver and shared lag counters.
    pub fn new(
        rx: broadcast::Receiver<CdpEvent>,
        dropped_events: Arc<AtomicU64>,
        lag_count: Arc<AtomicU64>,
    ) -> Self {
        Self {
            rx,
            dropped_events,
            lag_count,
        }
    }

    /// Receives the next [`CdpEvent`], recording any lagged/dropped events and
    /// logging a `tracing::warn!` instead of propagating
    /// [`broadcast::error::RecvError::Lagged`].
    ///
    /// Returns `None` once the broadcast sender has been closed.
    pub async fn recv(&mut self) -> Option<CdpEvent> {
        recv_event_with_lag(&mut self.rx, &self.dropped_events, &self.lag_count).await
    }

    /// Returns the cumulative number of events dropped due to broadcast lag.
    pub fn dropped_events(&self) -> u64 {
        self.dropped_events.load(Ordering::Acquire)
    }

    /// Returns the number of times a consumer encountered broadcast lag.
    pub fn lag_count(&self) -> u64 {
        self.lag_count.load(Ordering::Acquire)
    }
}

/// Returns `true` for critical CDP lifecycle, crash, frame, network-failure, or
/// exception events that callers should treat as high priority when diagnosing
/// event loss.
///
/// Critical events include:
/// - `Inspector.targetCrashed`
/// - `Inspector.detached`
/// - `Target.targetDestroyed`
/// - `Target.detachedFromTarget`
/// - `Page.frameNavigated`
/// - `Page.loadEventFired`
/// - `Network.loadingFailed`
/// - `Runtime.exceptionThrown`
///
/// High-volume telemetry events such as `Network.dataReceived`,
/// `Network.requestWillBeSent`, `Network.responseReceived`, and
/// `Runtime.consoleAPICalled` are generally safe to drop under temporary
/// backpressure once lag is recorded and surfaced.
pub fn is_critical_event(method: &str) -> bool {
    matches!(
        method,
        "Inspector.targetCrashed"
            | "Inspector.detached"
            | "Target.targetDestroyed"
            | "Target.detachedFromTarget"
            | "Page.frameNavigated"
            | "Page.loadEventFired"
            | "Network.loadingFailed"
            | "Runtime.exceptionThrown"
    )
}

/// Receives the next [`CdpEvent`] from `rx`, recording any
/// [`broadcast::error::RecvError::Lagged`] skips into `dropped_events` and
/// `lag_count` with a `tracing::warn!` log.
///
/// Loops across lag errors until either an event is delivered or the broadcast
/// channel closes (returning `None`).
pub async fn recv_event_with_lag(
    rx: &mut broadcast::Receiver<CdpEvent>,
    dropped_events: &AtomicU64,
    lag_count: &AtomicU64,
) -> Option<CdpEvent> {
    loop {
        match rx.recv().await {
            Ok(event) => return Some(event),
            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                record_lag_counters(dropped_events, lag_count, skipped);
            }
            Err(broadcast::error::RecvError::Closed) => return None,
        }
    }
}

fn record_lag_counters(dropped_events: &AtomicU64, lag_count: &AtomicU64, skipped: u64) {
    if skipped == 0 {
        return;
    }
    let total_dropped = dropped_events.fetch_add(skipped, Ordering::Release) + skipped;
    let total_lags = lag_count.fetch_add(1, Ordering::Release) + 1;
    warn!(
        skipped,
        total_dropped,
        lag_count = total_lags,
        "CDP event broadcast subscriber lagged and dropped events"
    );
}

/// Asynchronous Chrome DevTools Protocol client backed by a WebSocket connection.
///
/// `CdpClient` is cheaply cloneable and safe to share across tasks. Commands are
/// correlated via monotonically increasing JSON-RPC IDs and routed with optional
/// flattened `sessionId` fields.
#[derive(Debug, Clone)]
pub struct CdpClient {
    inner: Arc<CdpClientInner>,
}

impl CdpClient {
    /// Connects to a CDP WebSocket endpoint using default configuration.
    pub async fn connect(ws_url: &str) -> CdpResult<Self> {
        Self::connect_with_config(ws_url, CdpClientConfig::default()).await
    }

    /// Connects to a CDP WebSocket endpoint using the provided configuration.
    pub async fn connect_with_config(ws_url: &str, config: CdpClientConfig) -> CdpResult<Self> {
        debug!(url = %ws_url, "connecting to CDP WebSocket endpoint");
        let (ws_stream, _response) = connect_async(ws_url)
            .await
            .map_err(|err| CdpError::connect(ws_url, err))?;
        Ok(Self::from_ws_stream(ws_stream, config))
    }

    fn from_ws_stream(
        ws_stream: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
        config: CdpClientConfig,
    ) -> Self {
        let (mut ws_sink, mut ws_source) = ws_stream.split();
        let (outbound_tx, mut outbound_rx) =
            mpsc::channel::<OutboundMessage>(config.outbound_queue_capacity.max(1));
        let (event_tx, _) = broadcast::channel::<CdpEvent>(config.event_channel_capacity.max(1));
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let closed = Arc::new(AtomicBool::new(false));

        let writer_closed = Arc::clone(&closed);
        let writer_pending = Arc::clone(&pending);
        let writer_handle = tokio::spawn(async move {
            while let Some(msg) = outbound_rx.recv().await {
                match msg {
                    OutboundMessage::Frame(frame) => {
                        if let Err(err) = ws_sink.send(frame).await {
                            warn!(error = %err, "CDP WebSocket write failed");
                            break;
                        }
                    }
                    OutboundMessage::Close => {
                        let _ = ws_sink.send(Message::Close(None)).await;
                        let _ = ws_sink.close().await;
                        break;
                    }
                }
            }
            writer_closed.store(true, Ordering::Release);
            drain_pending(&writer_pending).await;
            debug!("CDP WebSocket writer task exited");
        });

        let reader_closed = Arc::clone(&closed);
        let reader_pending = Arc::clone(&pending);
        let reader_events = event_tx.clone();
        let reader_outbound = outbound_tx.clone();
        let reader_handle = tokio::spawn(async move {
            while let Some(item) = ws_source.next().await {
                match item {
                    Ok(Message::Text(text)) => {
                        handle_text_frame(text.as_str(), &reader_pending, &reader_events).await;
                    }
                    Ok(Message::Ping(payload)) => {
                        let _ = reader_outbound
                            .try_send(OutboundMessage::Frame(Message::Pong(payload)));
                    }
                    Ok(Message::Pong(_)) => {
                        trace!("received CDP WebSocket pong");
                    }
                    Ok(Message::Binary(bytes)) => {
                        trace!(len = bytes.len(), "ignoring binary CDP WebSocket frame");
                    }
                    Ok(Message::Close(frame)) => {
                        debug!(?frame, "received CDP WebSocket close frame");
                        break;
                    }
                    Ok(Message::Frame(_)) => {}
                    Err(err) => {
                        warn!(error = %err, "CDP WebSocket read failed");
                        break;
                    }
                }
            }
            reader_closed.store(true, Ordering::Release);
            drain_pending(&reader_pending).await;
            debug!("CDP WebSocket reader task exited");
        });

        let inner = Arc::new(CdpClientInner {
            next_id: AtomicU64::new(1),
            pending,
            outbound_tx,
            event_tx,
            dropped_events: Arc::new(AtomicU64::new(0)),
            lag_count: Arc::new(AtomicU64::new(0)),
            closed,
            command_timeout: config.command_timeout,
            tasks: Mutex::new(vec![writer_handle, reader_handle]),
        });

        Self { inner }
    }

    /// Returns the default per-command timeout configured for this client.
    pub fn command_timeout(&self) -> Duration {
        self.inner.command_timeout
    }

    /// Returns `true` if the underlying WebSocket transport has been closed.
    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::Acquire)
    }

    /// Subscribes to the broadcast stream of incoming CDP events.
    ///
    /// Consumers that receive [`broadcast::error::RecvError::Lagged`] should
    /// call [`CdpClient::record_lagged_events`] or use
    /// [`CdpClient::subscribe_event_stream`] / [`recv_event_with_lag`] to keep
    /// lag telemetry accurate.
    pub fn subscribe_events(&self) -> broadcast::Receiver<CdpEvent> {
        self.inner.event_tx.subscribe()
    }

    /// Subscribes to incoming CDP events via a [`CdpEventStream`] that
    /// automatically updates [`CdpClient::dropped_events`] and
    /// [`CdpClient::lag_count`] when a consumer falls behind.
    pub fn subscribe_event_stream(&self) -> CdpEventStream {
        CdpEventStream::new(
            self.inner.event_tx.subscribe(),
            Arc::clone(&self.inner.dropped_events),
            Arc::clone(&self.inner.lag_count),
        )
    }

    /// Returns the total number of CDP events dropped due to broadcast lag.
    pub fn dropped_events(&self) -> u64 {
        self.inner.dropped_events.load(Ordering::Acquire)
    }

    /// Returns the number of times a broadcast subscriber reported lag.
    pub fn lag_count(&self) -> u64 {
        self.inner.lag_count.load(Ordering::Acquire)
    }

    /// Records `skipped` dropped events from a broadcast lag incident, emitting
    /// a `tracing::warn!` log and incrementing both [`CdpClient::dropped_events`]
    /// and [`CdpClient::lag_count`].
    pub fn record_lagged_events(&self, skipped: u64) {
        record_lag_counters(&self.inner.dropped_events, &self.inner.lag_count, skipped);
    }

    /// Sends a typed CDP command and deserializes its JSON result directly into `R`
    /// without building an intermediate `serde_json::Value` tree.
    pub async fn send<P, R>(
        &self,
        method: &str,
        params: &P,
        session_id: Option<&SessionId>,
    ) -> CdpResult<R>
    where
        P: Serialize + Sync,
        R: DeserializeOwned,
    {
        let value = serde_json::to_value(params)?;
        let raw = self
            .send_raw_json_with_timeout(method, Some(value), session_id, self.inner.command_timeout)
            .await?;
        Ok(serde_json::from_str(raw.get())?)
    }

    /// Sends a CDP command without parameters and deserializes its result directly into `R`.
    pub async fn send_no_params<R>(
        &self,
        method: &str,
        session_id: Option<&SessionId>,
    ) -> CdpResult<R>
    where
        R: DeserializeOwned,
    {
        let raw = self
            .send_raw_json_with_timeout(method, None, session_id, self.inner.command_timeout)
            .await?;
        Ok(serde_json::from_str(raw.get())?)
    }

    /// Sends a raw CDP command with optional JSON parameters and optional flattened `sessionId`.
    pub async fn send_raw(
        &self,
        method: &str,
        params: Option<Value>,
        session_id: Option<&SessionId>,
    ) -> CdpResult<Value> {
        self.send_raw_with_timeout(method, params, session_id, self.inner.command_timeout)
            .await
    }

    /// Sends a raw CDP command with an explicit per-call timeout.
    pub async fn send_raw_with_timeout(
        &self,
        method: &str,
        params: Option<Value>,
        session_id: Option<&SessionId>,
        timeout: Duration,
    ) -> CdpResult<Value> {
        let raw = self
            .send_raw_json_with_timeout(method, params, session_id, timeout)
            .await?;
        Ok(serde_json::from_str(raw.get())?)
    }

    async fn send_raw_json_with_timeout(
        &self,
        method: &str,
        params: Option<Value>,
        session_id: Option<&SessionId>,
        timeout: Duration,
    ) -> CdpResult<Box<RawValue>> {
        if self.is_closed() {
            return Err(CdpError::Closed);
        }

        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let request = CdpRequest::new(id, method, params, session_id.cloned());
        let payload = serde_json::to_string(&request)?;
        trace!(id, method, session_id = ?request.session_id, "sending CDP request");

        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.inner.pending.lock().await;
            pending.insert(id, tx);
        }

        if self
            .inner
            .outbound_tx
            .send(OutboundMessage::Frame(Message::Text(payload.into())))
            .await
            .is_err()
        {
            let mut pending = self.inner.pending.lock().await;
            pending.remove(&id);
            self.inner.closed.store(true, Ordering::Release);
            return Err(CdpError::Closed);
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res.map_err(CdpError::Protocol),
            Ok(Err(_)) => Err(CdpError::Closed),
            Err(_) => {
                let mut pending = self.inner.pending.lock().await;
                pending.remove(&id);
                Err(CdpError::Timeout {
                    method: method.to_owned(),
                    id,
                    timeout,
                })
            }
        }
    }

    /// Attaches to the given target and returns the resulting [`SessionId`].
    ///
    /// When `flatten` is `true`, commands and events for this target are multiplexed
    /// directly over the main WebSocket connection via top-level `sessionId` fields.
    pub async fn attach_to_target(
        &self,
        target_id: &TargetId,
        flatten: bool,
    ) -> CdpResult<SessionId> {
        let result = self
            .send_raw(
                "Target.attachToTarget",
                Some(json!({
                    "targetId": target_id,
                    "flatten": flatten,
                })),
                None,
            )
            .await?;

        let session_id = result
            .get("sessionId")
            .and_then(Value::as_str)
            .map(SessionId::new)
            .ok_or_else(|| {
                CdpError::session(
                    "",
                    format!(
                        "Target.attachToTarget response missing sessionId for target {target_id}"
                    ),
                )
            })?;

        Ok(session_id)
    }

    /// Detaches from a previously attached target session or target identifier.
    pub async fn detach_from_target(
        &self,
        session_id: Option<&SessionId>,
        target_id: Option<&TargetId>,
    ) -> CdpResult<()> {
        if session_id.is_none() && target_id.is_none() {
            return Err(CdpError::session(
                "",
                "either session_id or target_id must be provided to detach",
            ));
        }

        let mut params = serde_json::Map::new();
        if let Some(sid) = session_id {
            params.insert("sessionId".to_owned(), json!(sid));
        }
        if let Some(tid) = target_id {
            params.insert("targetId".to_owned(), json!(tid));
        }

        let _ = self
            .send_raw("Target.detachFromTarget", Some(Value::Object(params)), None)
            .await?;
        Ok(())
    }

    /// Gracefully closes the WebSocket connection and shuts down background tasks.
    pub async fn close(&self) -> CdpResult<()> {
        let was_closed = self.inner.closed.swap(true, Ordering::AcqRel);
        if !was_closed {
            let _ = self.inner.outbound_tx.send(OutboundMessage::Close).await;
        }

        drain_pending(&self.inner.pending).await;

        let handles: Vec<JoinHandle<()>> = {
            let mut tasks = self.inner.tasks.lock().await;
            std::mem::take(&mut *tasks)
        };

        for handle in handles {
            if tokio::time::timeout(Duration::from_secs(2), handle)
                .await
                .is_err()
            {
                debug!("timed out waiting for CDP transport task to exit");
            }
        }

        Ok(())
    }
}

async fn handle_text_frame(
    raw: &str,
    pending: &PendingMap,
    event_tx: &broadcast::Sender<CdpEvent>,
) {
    let is_response = serde_json::from_str::<RawFrameKind>(raw).is_ok_and(|k| k.id.is_some());

    if is_response {
        match serde_json::from_str::<RawCdpResponse>(raw) {
            Ok(response) => {
                trace!(id = response.id, session_id = ?response.session_id, "received CDP response");
                let sender = {
                    let mut map = pending.lock().await;
                    map.remove(&response.id)
                };
                if let Some(tx) = sender {
                    let outcome = if let Some(err) = response.error {
                        Err(err)
                    } else if let Some(result) = response.result {
                        Ok(result)
                    } else {
                        RawValue::from_string("{}".to_owned()).map_err(|e| CdpProtocolError {
                            code: -32603,
                            message: e.to_string(),
                            data: None,
                        })
                    };
                    let _ = tx.send(outcome);
                } else {
                    trace!(
                        id = response.id,
                        "dropping response for unknown or timed-out request"
                    );
                }
            }
            Err(err) => {
                warn!(error = %err, "failed to parse incoming CDP response frame");
            }
        }
        return;
    }

    match serde_json::from_str::<CdpEvent>(raw) {
        Ok(event) => {
            trace!(method = %event.method, session_id = ?event.session_id, "received CDP event");
            let _ = event_tx.send(event);
        }
        Err(err) => {
            warn!(error = %err, "failed to parse incoming CDP JSON frame");
        }
    }
}

async fn drain_pending(pending: &PendingMap) {
    let mut map = pending.lock().await;
    map.clear();
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_and_builders() {
        let cfg = CdpClientConfig::default()
            .with_command_timeout(Duration::from_secs(12))
            .with_event_channel_capacity(128)
            .with_outbound_queue_capacity(64);

        assert_eq!(cfg.command_timeout, Duration::from_secs(12));
        assert_eq!(cfg.event_channel_capacity, 128);
        assert_eq!(cfg.outbound_queue_capacity, 64);
    }

    #[tokio::test]
    async fn handle_text_frame_routes_response_to_pending_waiter() {
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let (event_tx, _event_rx) = broadcast::channel(8);
        let (tx, rx) = oneshot::channel();
        pending.lock().await.insert(42, tx);

        handle_text_frame(
            r#"{"id":42,"sessionId":"s-1","result":{"ok":true}}"#,
            &pending,
            &event_tx,
        )
        .await;

        let raw_result = rx.await.unwrap().unwrap();
        let value: Value = serde_json::from_str(raw_result.get()).unwrap();
        assert_eq!(value, json!({ "ok": true }));
        assert!(pending.lock().await.is_empty());
    }

    #[tokio::test]
    async fn handle_text_frame_broadcasts_events_with_session_id() {
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let (event_tx, mut event_rx) = broadcast::channel(8);

        handle_text_frame(
            r#"{"method":"Network.loadingFinished","sessionId":"s-9","params":{"requestId":"r1","encodedDataLength":120}}"#,
            &pending,
            &event_tx,
        )
        .await;

        let event = event_rx.recv().await.unwrap();
        assert_eq!(event.method, "Network.loadingFinished");
        assert_eq!(event.session_id, Some(SessionId::from("s-9")));
        assert_eq!(event.params["requestId"], "r1");
    }

    #[tokio::test]
    async fn drain_pending_drops_waiters_so_receivers_fail_closed() {
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let (tx, rx) = oneshot::channel();
        pending.lock().await.insert(1, tx);

        drain_pending(&pending).await;

        assert!(rx.await.is_err());
        assert!(pending.lock().await.is_empty());
    }

    fn test_client_with_event_capacity(
        capacity: usize,
    ) -> (CdpClient, broadcast::Sender<CdpEvent>) {
        let (outbound_tx, _outbound_rx) = mpsc::channel(4);
        let (event_tx, _) = broadcast::channel(capacity);
        let inner = Arc::new(CdpClientInner {
            next_id: AtomicU64::new(1),
            pending: Arc::new(Mutex::new(HashMap::new())),
            outbound_tx,
            event_tx: event_tx.clone(),
            dropped_events: Arc::new(AtomicU64::new(0)),
            lag_count: Arc::new(AtomicU64::new(0)),
            closed: Arc::new(AtomicBool::new(false)),
            command_timeout: DEFAULT_COMMAND_TIMEOUT,
            tasks: Mutex::new(Vec::new()),
        });
        (CdpClient { inner }, event_tx)
    }

    fn make_event(method: &str, seq: u64) -> CdpEvent {
        CdpEvent {
            method: method.to_owned(),
            params: json!({ "seq": seq }),
            session_id: None,
        }
    }

    #[tokio::test]
    async fn slow_event_stream_tracks_lagged_and_dropped_events() {
        let (client, event_tx) = test_client_with_event_capacity(2);
        let mut stream = client.subscribe_event_stream();

        assert_eq!(client.dropped_events(), 0);
        assert_eq!(client.lag_count(), 0);

        for seq in 0..5 {
            let _ = event_tx.send(make_event("Network.dataReceived", seq));
        }

        let first = stream.recv().await;
        assert_eq!(
            first.as_ref().map(|e| e.params["seq"].as_u64()),
            Some(Some(3))
        );
        assert_eq!(client.dropped_events(), 3);
        assert_eq!(client.lag_count(), 1);
        assert_eq!(stream.dropped_events(), 3);
        assert_eq!(stream.lag_count(), 1);

        // Trigger a second lag burst to verify counters accumulate.
        for seq in 5..9 {
            let _ = event_tx.send(make_event("Network.dataReceived", seq));
        }

        let second = stream.recv().await;
        assert_eq!(
            second.as_ref().map(|e| e.params["seq"].as_u64()),
            Some(Some(7))
        );
        // Buffer held seq 4 (1 unread) + sent 5,6,7,8 -> seq 4,5,6 dropped (3 more).
        assert_eq!(client.dropped_events(), 6);
        assert_eq!(client.lag_count(), 2);

        drop(event_tx);
        drop(client);
        let third = stream.recv().await;
        assert_eq!(
            third.as_ref().map(|e| e.params["seq"].as_u64()),
            Some(Some(8))
        );
        assert!(stream.recv().await.is_none());
        assert_eq!(stream.dropped_events(), 6);
        assert_eq!(stream.lag_count(), 2);
    }

    #[tokio::test]
    async fn recv_event_with_lag_handles_lag_and_close() {
        let (tx, mut rx) = broadcast::channel(2);
        let dropped = AtomicU64::new(0);
        let lags = AtomicU64::new(0);

        for seq in 0..4 {
            let _ = tx.send(make_event("Runtime.consoleAPICalled", seq));
        }
        drop(tx);

        let event = recv_event_with_lag(&mut rx, &dropped, &lags).await;
        assert_eq!(
            event.as_ref().map(|e| e.params["seq"].as_u64()),
            Some(Some(2))
        );
        assert_eq!(dropped.load(Ordering::Acquire), 2);
        assert_eq!(lags.load(Ordering::Acquire), 1);

        let event = recv_event_with_lag(&mut rx, &dropped, &lags).await;
        assert_eq!(
            event.as_ref().map(|e| e.params["seq"].as_u64()),
            Some(Some(3))
        );
        assert!(recv_event_with_lag(&mut rx, &dropped, &lags)
            .await
            .is_none());
    }

    #[test]
    fn record_lagged_events_updates_counters_and_ignores_zero() {
        let (client, _event_tx) = test_client_with_event_capacity(2);
        client.record_lagged_events(0);
        assert_eq!(client.dropped_events(), 0);
        assert_eq!(client.lag_count(), 0);

        client.record_lagged_events(4);
        client.record_lagged_events(2);
        assert_eq!(client.dropped_events(), 6);
        assert_eq!(client.lag_count(), 2);
    }

    #[test]
    fn is_critical_event_classifies_lifecycle_vs_telemetry_events() {
        for critical in [
            "Inspector.targetCrashed",
            "Inspector.detached",
            "Target.targetDestroyed",
            "Target.detachedFromTarget",
            "Page.frameNavigated",
            "Page.loadEventFired",
            "Network.loadingFailed",
            "Runtime.exceptionThrown",
        ] {
            assert!(is_critical_event(critical), "expected critical: {critical}");
        }

        for non_critical in [
            "Network.dataReceived",
            "Network.requestWillBeSent",
            "Network.responseReceived",
            "Network.loadingFinished",
            "Runtime.consoleAPICalled",
            "DOM.childNodeInserted",
            "Page.frameRequestedNavigation",
        ] {
            assert!(
                !is_critical_event(non_critical),
                "expected non-critical: {non_critical}"
            );
        }
    }
}
