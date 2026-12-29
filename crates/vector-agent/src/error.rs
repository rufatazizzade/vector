//! Error types for the Vector agent runtime and locator self-healer.

use thiserror::Error;

/// Errors returned by LLM providers, tool execution, loop guards, and locator healing.
#[derive(Debug, Error)]
pub enum AgentError {
    /// An LLM provider failed to produce a valid response.
    #[error("provider error: {0}")]
    Provider(String),

    /// Executing a browser tool returned an error.
    #[error("tool '{tool}' failed: {message}")]
    ToolExecution {
        /// Name of the tool that failed.
        tool: String,
        /// Human-readable error message.
        message: String,
    },

    /// The agent repeated the exact same tool call too many times consecutively.
    #[error("loop detected: repeated call '{signature}' {repeats} times")]
    LoopDetected {
        /// Canonical call signature (`tool_name(arguments)`).
        signature: String,
        /// Number of consecutive identical invocations.
        repeats: usize,
    },

    /// The configured maximum step budget was exhausted.
    #[error("step budget exhausted after {max_steps} steps")]
    BudgetExhausted {
        /// Configured maximum number of steps.
        max_steps: usize,
    },

    /// Too many consecutive steps failed to make progress.
    #[error("agent stalled after {streak} consecutive non-progressing steps")]
    Stalled {
        /// Consecutive stall count.
        streak: usize,
    },

    /// Invalid agent or guard configuration.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    /// No viable replacement locator candidate was found during self-healing.
    #[error("no healing candidates found: {0}")]
    NoCandidates(String),

    /// JSON serialization or deserialization failed.
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// HTTP transport error while communicating with a provider API.
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
}
