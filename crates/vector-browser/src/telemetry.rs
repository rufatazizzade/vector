//! Bounded ring buffer for browser console, exception, and network telemetry.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Default maximum entries retained per telemetry stream.
pub const DEFAULT_TELEMETRY_CAPACITY: usize = 500;

/// Severity level for a browser console message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsoleLevel {
    /// `console.log`
    Log,
    /// `console.info`
    Info,
    /// `console.warn`
    Warn,
    /// `console.error`
    Error,
    /// `console.debug`
    Debug,
}

/// Captured browser console entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleEntry {
    /// Monotonic sequence number assigned by [`TelemetryBuffer`].
    pub seq: u64,
    /// Event timestamp in Unix epoch milliseconds.
    pub timestamp_ms: u64,
    /// Message severity level.
    pub level: ConsoleLevel,
    /// Rendered console message text.
    pub text: String,
    /// Source script URL if available.
    #[serde(default)]
    pub url: Option<String>,
    /// Source line number if available.
    #[serde(default)]
    pub line: Option<u32>,
}

/// Uncaught JavaScript page exception.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageException {
    /// Monotonic sequence number assigned by [`TelemetryBuffer`].
    pub seq: u64,
    /// Event timestamp in Unix epoch milliseconds.
    pub timestamp_ms: u64,
    /// Exception message.
    pub message: String,
    /// Formatted stack trace if available.
    #[serde(default)]
    pub stack: Option<String>,
    /// Source URL if available.
    #[serde(default)]
    pub url: Option<String>,
    /// Source line number if available.
    #[serde(default)]
    pub line: Option<u32>,
    /// Source column number if available.
    #[serde(default)]
    pub column: Option<u32>,
}

/// Captured network request/response summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetworkEntry {
    /// Monotonic sequence number assigned by [`TelemetryBuffer`].
    pub seq: u64,
    /// Event timestamp in Unix epoch milliseconds.
    pub timestamp_ms: u64,
    /// CDP request identifier.
    pub request_id: String,
    /// HTTP method (e.g., `"GET"`, `"POST"`).
    pub method: String,
    /// Request URL.
    pub url: String,
    /// HTTP status code if a response was received.
    #[serde(default)]
    pub status: Option<u16>,
    /// CDP resource type (e.g., `"Document"`, `"XHR"`, `"Fetch"`).
    #[serde(default)]
    pub resource_type: Option<String>,
    /// Request duration in milliseconds if completed.
    #[serde(default)]
    pub duration_ms: Option<f64>,
    /// Whether the request failed at the network layer.
    #[serde(default)]
    pub failed: bool,
    /// Failure description when `failed` is `true`.
    #[serde(default)]
    pub error_text: Option<String>,
}

/// Snapshot of telemetry entries returned by [`TelemetryBuffer::drain_since`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    /// Console entries with `seq >= since_seq`.
    pub console: Vec<ConsoleEntry>,
    /// Page exceptions with `seq >= since_seq`.
    pub exceptions: Vec<PageException>,
    /// Network entries with `seq >= since_seq`.
    pub network: Vec<NetworkEntry>,
    /// Next sequence number to pass to a subsequent `drain_since` call.
    pub next_seq: u64,
}

impl TelemetrySnapshot {
    /// Returns `true` if no entries were captured in this snapshot.
    pub fn is_empty(&self) -> bool {
        self.console.is_empty() && self.exceptions.is_empty() && self.network.is_empty()
    }
}

/// Bounded ring buffer retaining recent console, exception, and network telemetry.
///
/// Each stream keeps at most `capacity` entries; pushing when full evicts the oldest
/// entry in that stream. All entries share a single monotonic sequence counter so
/// callers can drain incrementally with [`Self::drain_since`].
#[derive(Debug, Clone)]
pub struct TelemetryBuffer {
    capacity: usize,
    next_seq: u64,
    console: VecDeque<ConsoleEntry>,
    exceptions: VecDeque<PageException>,
    network: VecDeque<NetworkEntry>,
}

impl Default for TelemetryBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_TELEMETRY_CAPACITY)
    }
}

impl TelemetryBuffer {
    /// Create a new telemetry buffer retaining up to `capacity` entries per stream.
    ///
    /// A `capacity` of `0` stores no entries.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            next_seq: 1,
            console: VecDeque::with_capacity(capacity.min(64)),
            exceptions: VecDeque::with_capacity(capacity.min(32)),
            network: VecDeque::with_capacity(capacity.min(64)),
        }
    }

    /// Returns the per-stream capacity.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Returns the sequence number that will be assigned to the next pushed entry.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Number of console entries currently buffered.
    pub fn console_len(&self) -> usize {
        self.console.len()
    }

    /// Number of exception entries currently buffered.
    pub fn exception_len(&self) -> usize {
        self.exceptions.len()
    }

    /// Number of network entries currently buffered.
    pub fn network_len(&self) -> usize {
        self.network.len()
    }

    fn alloc_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        seq
    }

    /// Push a console entry, overwriting `entry.seq` with the buffer's monotonic sequence.
    ///
    /// Returns the assigned sequence number.
    pub fn push_console(&mut self, mut entry: ConsoleEntry) -> u64 {
        let seq = self.alloc_seq();
        if self.capacity == 0 {
            return seq;
        }
        entry.seq = seq;
        if self.console.len() == self.capacity {
            self.console.pop_front();
        }
        self.console.push_back(entry);
        seq
    }

    /// Push a page exception, overwriting `entry.seq` with the buffer's monotonic sequence.
    ///
    /// Returns the assigned sequence number.
    pub fn push_exception(&mut self, mut entry: PageException) -> u64 {
        let seq = self.alloc_seq();
        if self.capacity == 0 {
            return seq;
        }
        entry.seq = seq;
        if self.exceptions.len() == self.capacity {
            self.exceptions.pop_front();
        }
        self.exceptions.push_back(entry);
        seq
    }

    /// Push a network entry, overwriting `entry.seq` with the buffer's monotonic sequence.
    ///
    /// Returns the assigned sequence number.
    pub fn push_network(&mut self, mut entry: NetworkEntry) -> u64 {
        let seq = self.alloc_seq();
        if self.capacity == 0 {
            return seq;
        }
        entry.seq = seq;
        if self.network.len() == self.capacity {
            self.network.pop_front();
        }
        self.network.push_back(entry);
        seq
    }

    /// Drain all buffered entries with `seq >= since_seq` and remove them from the buffer.
    ///
    /// Entries older than `since_seq` are also discarded. The returned
    /// [`TelemetrySnapshot::next_seq`] can be passed to the next call.
    pub fn drain_since(&mut self, since_seq: u64) -> TelemetrySnapshot {
        let console = self
            .console
            .drain(..)
            .filter(|e| e.seq >= since_seq)
            .collect();
        let exceptions = self
            .exceptions
            .drain(..)
            .filter(|e| e.seq >= since_seq)
            .collect();
        let network = self
            .network
            .drain(..)
            .filter(|e| e.seq >= since_seq)
            .collect();

        TelemetrySnapshot {
            console,
            exceptions,
            network,
            next_seq: self.next_seq,
        }
    }

    /// Clear all buffered entries while preserving the monotonic sequence counter.
    pub fn clear(&mut self) {
        self.console.clear();
        self.exceptions.clear();
        self.network.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_console(text: &str) -> ConsoleEntry {
        ConsoleEntry {
            seq: 0,
            timestamp_ms: 1_700_000_000_000,
            level: ConsoleLevel::Log,
            text: text.to_string(),
            url: None,
            line: None,
        }
    }

    fn make_exception(msg: &str) -> PageException {
        PageException {
            seq: 0,
            timestamp_ms: 1_700_000_000_001,
            message: msg.to_string(),
            stack: None,
            url: None,
            line: None,
            column: None,
        }
    }

    fn make_network(id: &str, status: u16) -> NetworkEntry {
        NetworkEntry {
            seq: 0,
            timestamp_ms: 1_700_000_000_002,
            request_id: id.to_string(),
            method: "GET".to_string(),
            url: format!("https://example.com/{id}"),
            status: Some(status),
            resource_type: Some("Fetch".to_string()),
            duration_ms: Some(12.5),
            failed: false,
            error_text: None,
        }
    }

    #[test]
    fn bounded_eviction_keeps_newest_entries() {
        let mut buf = TelemetryBuffer::new(2);
        let s1 = buf.push_console(make_console("first"));
        let s2 = buf.push_console(make_console("second"));
        let s3 = buf.push_console(make_console("third"));

        assert_eq!((s1, s2, s3), (1, 2, 3));
        assert_eq!(buf.console_len(), 2);

        let snap = buf.drain_since(0);
        let texts: Vec<&str> = snap.console.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, vec!["second", "third"]);
        assert_eq!(snap.next_seq, 4);
        assert_eq!(buf.console_len(), 0);
    }

    #[test]
    fn drain_since_filters_by_sequence_across_streams() {
        let mut buf = TelemetryBuffer::new(10);
        let _s1 = buf.push_console(make_console("old console"));
        let s2 = buf.push_exception(make_exception("boom"));
        let _s3 = buf.push_network(make_network("req-1", 200));

        let snap = buf.drain_since(s2);
        assert!(snap.console.is_empty());
        assert_eq!(snap.exceptions.len(), 1);
        assert_eq!(snap.exceptions[0].message, "boom");
        assert_eq!(snap.network.len(), 1);
        assert_eq!(snap.network[0].request_id, "req-1");
        assert_eq!(snap.next_seq, 4);

        let empty = buf.drain_since(snap.next_seq);
        assert!(empty.is_empty());
    }

    #[test]
    fn clear_empties_buffers_without_resetting_sequence() {
        let mut buf = TelemetryBuffer::new(5);
        buf.push_console(make_console("a"));
        buf.push_exception(make_exception("b"));
        buf.push_network(make_network("c", 404));

        buf.clear();
        assert_eq!(buf.console_len(), 0);
        assert_eq!(buf.exception_len(), 0);
        assert_eq!(buf.network_len(), 0);
        assert_eq!(buf.next_seq(), 4);
    }

    #[test]
    fn zero_capacity_buffer_stores_nothing() {
        let mut buf = TelemetryBuffer::new(0);
        let seq = buf.push_console(make_console("dropped"));
        assert_eq!(seq, 1);
        assert_eq!(buf.console_len(), 0);
        assert!(buf.drain_since(0).is_empty());
    }
}
