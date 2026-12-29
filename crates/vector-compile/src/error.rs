//! Error types for compiling Vector traces into Playwright TypeScript specs.

use thiserror::Error;

/// Errors that can occur when compiling a trace document.
#[derive(Debug, Error)]
pub enum CompileError {
    /// The trace document contains no steps to compile.
    #[error("trace document contains no steps")]
    EmptyTrace,

    /// A step requires a target locator, but none were recorded.
    #[error("step {step_index} ({action}) is missing a target locator")]
    MissingLocator {
        /// Zero-based index of the step within the trace.
        step_index: usize,
        /// Human-readable action name.
        action: &'static str,
    },

    /// A step has an invalid or unsupported parameter value.
    #[error("invalid step {step_index}: {reason}")]
    InvalidStep {
        /// Zero-based index of the step within the trace.
        step_index: usize,
        /// Description of the validation failure.
        reason: String,
    },
}
