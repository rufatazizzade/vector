//! Error types for `vector-dom`.

use thiserror::Error;

/// Errors returned by semantic DOM operations.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DomError {
    /// An element reference did not match the expected `@e<n>` format.
    #[error("invalid element reference: {0}")]
    InvalidNodeRef(String),

    /// A snapshot mode string did not match `visible`, `interactive`, or `full`.
    #[error("invalid snapshot mode: {0} (expected visible, interactive, or full)")]
    InvalidSnapshotMode(String),

    /// An element reference could not be found in the snapshot.
    #[error("element reference not found in snapshot: {0}")]
    UnknownRef(String),

    /// A snapshot contained no nodes when at least one was expected.
    #[error("snapshot contains no nodes")]
    EmptySnapshot,

    /// A required field was missing from input data.
    #[error("missing required field: {field}")]
    MissingField {
        /// Name of the missing field.
        field: String,
    },

    /// JSON serialization or deserialization failed.
    #[error("serialization error: {0}")]
    Serialization(String),
}

impl From<serde_json::Error> for DomError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serialization(err.to_string())
    }
}
