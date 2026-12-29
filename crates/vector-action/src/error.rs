//! Error types for action validation, actionability checks, and execution.

use thiserror::Error;
use vector_dom::ElementRef;

/// Errors returned while validating, waiting for, or executing a browser action.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ActionError {
    /// Action timed out before the target became actionable or settled.
    #[error(
        "action '{action}' timed out after {timeout_ms}ms ({attempts} attempts){}: {last_reason}",
        format_optional_ref(.ref_id)
    )]
    Timeout {
        /// Action kind name (e.g. `"click"`, `"fill"`).
        action: String,
        /// Target element reference, if the action targeted an element.
        ref_id: Option<ElementRef>,
        /// Configured timeout in milliseconds.
        timeout_ms: u64,
        /// Number of polling attempts executed before timing out.
        attempts: u32,
        /// Last failure reason observed before the deadline elapsed.
        last_reason: String,
    },

    /// Element exists in the DOM but is not visible.
    #[error("element {ref_id} is not visible: {reason}")]
    NotVisible {
        /// Target element reference.
        ref_id: ElementRef,
        /// Explanation of why the element is considered hidden.
        reason: String,
    },

    /// Element is currently disabled and cannot accept user input.
    #[error("element {ref_id} is disabled")]
    Disabled {
        /// Target element reference.
        ref_id: ElementRef,
    },

    /// Another element or overlay intercepts pointer events at the target hit point.
    #[error("element {ref_id} is obscured by overlay: {interceptor}")]
    Obscured {
        /// Target element reference.
        ref_id: ElementRef,
        /// Human-readable description of the intercepting element.
        interceptor: String,
    },

    /// Element bounding box moved between consecutive layout frames.
    #[error("element {ref_id} bounding box was unstable across {stability_frames} frames")]
    UnstableBbox {
        /// Target element reference.
        ref_id: ElementRef,
        /// Required number of consecutive stable frames.
        stability_frames: u32,
    },

    /// Element reference could not be resolved in the current snapshot or DOM.
    #[error("unknown element ref: {ref_id}")]
    UnknownRef {
        /// Missing element reference.
        ref_id: ElementRef,
    },

    /// Element is no longer attached to the live document.
    #[error("element {ref_id} is detached from the DOM")]
    NotAttached {
        /// Target element reference.
        ref_id: ElementRef,
    },

    /// Navigation to the requested URL failed.
    #[error("navigation to '{url}' failed: {reason}")]
    NavigationFailed {
        /// Target URL.
        url: String,
        /// Failure details.
        reason: String,
    },

    /// Action was aborted before completion (e.g. via cancellation signal).
    #[error("action aborted: {reason}")]
    Aborted {
        /// Reason the action was aborted.
        reason: String,
    },

    /// Request parameters failed pre-execution validation.
    #[error("invalid action request: {reason}")]
    InvalidRequest {
        /// Validation failure description.
        reason: String,
    },

    /// Underlying backend or CDP transport error.
    #[error("backend error: {message}")]
    Backend {
        /// Underlying error description.
        message: String,
    },
}

impl ActionError {
    /// Returns `true` if the error represents a transient actionability failure
    /// that can be retried within the action timeout window.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::NotVisible { .. }
                | Self::Disabled { .. }
                | Self::Obscured { .. }
                | Self::UnstableBbox { .. }
                | Self::NotAttached { .. }
        )
    }

    /// Returns a concise diagnostic message suitable for timeout reports.
    pub fn reason(&self) -> String {
        self.to_string()
    }
}

#[allow(clippy::ref_option)]
fn format_optional_ref(ref_id: &Option<ElementRef>) -> String {
    match ref_id {
        Some(r) => format!(" on {r}"),
        None => String::new(),
    }
}
