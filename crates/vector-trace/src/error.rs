//! Error types for trace schema validation, JSONL I/O, and replay verification.

use thiserror::Error;

/// Errors produced by `vector-trace` operations.
#[derive(Debug, Error)]
pub enum TraceError {
    /// Underlying filesystem or stream I/O failure.
    #[error("trace I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization failure.
    #[error("trace serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// A JSONL line could not be parsed as a valid trace event.
    #[error("malformed trace JSONL on line {line}: {source}")]
    MalformedLine {
        /// 1-based line number where parsing failed.
        line: usize,
        /// Underlying serde JSON error.
        #[source]
        source: serde_json::Error,
    },

    /// The trace header specifies a schema version this build does not support.
    #[error("unsupported trace schema version: expected {expected}, found {found}")]
    UnsupportedSchemaVersion {
        /// Supported schema version.
        expected: u32,
        /// Schema version found in the trace header.
        found: u32,
    },

    /// The trace input was empty or did not begin with a header record.
    #[error("trace file is empty or missing a header record")]
    MissingHeader,

    /// A second header record appeared after the first record.
    #[error("unexpected duplicate header record on line {line}")]
    UnexpectedHeader {
        /// 1-based line number of the duplicate header.
        line: usize,
    },

    /// Step sequence numbers were not contiguous starting from 0.
    #[error("invalid trace step sequence: expected {expected}, found {found}")]
    InvalidSequence {
        /// Expected sequence index.
        expected: u64,
        /// Actual sequence index found on the step.
        found: u64,
    },

    /// A trace record violated a structural invariant.
    #[error("invalid trace record on line {line}: {message}")]
    InvalidRecord {
        /// 1-based line number of the invalid record.
        line: usize,
        /// Description of the validation failure.
        message: String,
    },
}
