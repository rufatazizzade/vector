//! Trace schema definitions, versioning, and document validation.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use vector_dom::PlaywrightLocator;

use crate::error::TraceError;

/// Current trace JSONL schema version.
pub const SCHEMA_VERSION: u32 = 1;

/// Metadata record emitted as the first line of every trace JSONL stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceHeader {
    /// Schema version identifier; must match [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Globally unique identifier for this trace run.
    pub trace_id: Uuid,
    /// Human-readable trace name.
    pub name: String,
    /// Optional natural-language goal executed by the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// Optional starting URL for the trace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_url: Option<String>,
    /// UTC timestamp when the trace was created.
    pub created_at: DateTime<Utc>,
    /// Arbitrary key-value metadata (browser version, viewport, environment, etc.).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
}

impl TraceHeader {
    /// Creates a new header with the current [`SCHEMA_VERSION`], a fresh UUIDv4,
    /// and the current UTC timestamp.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            trace_id: Uuid::new_v4(),
            name: name.into(),
            goal: None,
            start_url: None,
            created_at: Utc::now(),
            metadata: BTreeMap::new(),
        }
    }

    /// Sets the goal description.
    pub fn with_goal(mut self, goal: impl Into<String>) -> Self {
        self.goal = Some(goal.into());
        self
    }

    /// Sets the starting URL.
    pub fn with_start_url(mut self, start_url: impl Into<String>) -> Self {
        self.start_url = Some(start_url.into());
        self
    }

    /// Inserts a metadata entry.
    pub fn with_metadata(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }

    /// Validates that `schema_version` equals [`SCHEMA_VERSION`].
    pub fn validate_schema_version(&self) -> Result<(), TraceError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(TraceError::UnsupportedSchemaVersion {
                expected: SCHEMA_VERSION,
                found: self.schema_version,
            });
        }
        Ok(())
    }
}

/// High-level browser operation recorded in a [`TraceStep`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TraceOperation {
    /// Navigate the active tab to a URL.
    Navigate {
        /// Destination URL.
        url: String,
    },
    /// Click a target element.
    Click {
        /// Mouse button name (e.g. `"left"`, `"right"`, `"middle"`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button: Option<String>,
    },
    /// Type text into a target element keystroke-by-keystroke.
    Type {
        /// Text to type.
        text: String,
        /// Whether existing content should be cleared before typing.
        #[serde(default)]
        clear_first: bool,
    },
    /// Replace an input element's value directly.
    Fill {
        /// Value to fill.
        value: String,
    },
    /// Press a single keyboard key or chord (e.g. `"Enter"`, `"Control+A"`).
    Press {
        /// Key identifier.
        key: String,
    },
    /// Select one or more options in a `<select>` element.
    Select {
        /// Option values or labels to select.
        values: Vec<String>,
    },
    /// Check a checkbox or radio button.
    Check,
    /// Uncheck a checkbox.
    Uncheck,
    /// Hover over a target element.
    Hover,
    /// Scroll the page or target container.
    Scroll {
        /// Horizontal scroll delta in CSS pixels.
        delta_x: i32,
        /// Vertical scroll delta in CSS pixels.
        delta_y: i32,
    },
    /// Wait for a condition to become true.
    WaitFor {
        /// Condition expression or label.
        condition: String,
        /// Optional timeout override in milliseconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// Verify an assertion against the current page state.
    Assert {
        /// Assertion specification.
        assertion: TraceAssertion,
    },
    /// Capture a screenshot to disk.
    Screenshot {
        /// Output path for the captured screenshot.
        path: String,
    },
    /// Extension point for custom operations.
    Custom {
        /// Custom action name.
        action: String,
        /// Arbitrary JSON payload.
        #[serde(default)]
        payload: serde_json::Value,
    },
}

/// Assertion recorded within a trace step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TraceAssertion {
    /// Page URL contains the given substring.
    UrlContains {
        /// Expected URL substring.
        substring: String,
    },
    /// Page URL matches exactly.
    UrlEquals {
        /// Expected URL.
        url: String,
    },
    /// Visible page text contains the given string.
    TextVisible {
        /// Expected visible text.
        text: String,
    },
    /// Target element is visible.
    ElementVisible {
        /// Locator identifying the element.
        locator: PlaywrightLocator,
    },
    /// Target element is hidden or detached.
    ElementHidden {
        /// Locator identifying the element.
        locator: PlaywrightLocator,
    },
    /// Target element's value equals the expected string.
    ElementValueEquals {
        /// Locator identifying the element.
        locator: PlaywrightLocator,
        /// Expected element value.
        expected: String,
    },
    /// Target element's checked state matches `expected`.
    ElementChecked {
        /// Locator identifying the element.
        locator: PlaywrightLocator,
        /// Expected checked state.
        expected: bool,
    },
    /// No console errors were emitted.
    NoConsoleErrors,
    /// No failed network requests occurred.
    NoFailedRequests,
    /// Custom human-readable assertion.
    Custom {
        /// Description of the custom assertion.
        description: String,
    },
}

/// Outcome of executing a single [`TraceStep`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum StepOutcome {
    /// Step succeeded as originally planned.
    Passed,
    /// Step failed to execute or satisfy postconditions.
    Failed {
        /// Failure diagnostic message.
        reason: String,
    },
    /// Step initially failed but succeeded via a recovery/healing strategy.
    Healed {
        /// Healing strategy used (e.g. fallback locator index).
        strategy: String,
        /// Original error message before healing.
        original_error: String,
    },
}

/// A single recorded browser step within a trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceStep {
    /// 0-based sequential index of this step within the trace.
    pub seq: u64,
    /// UTC timestamp when the step finished recording.
    pub timestamp: DateTime<Utc>,
    /// Operation performed in this step.
    pub operation: TraceOperation,
    /// Optional semantic DOM target ref (e.g. `"@e3"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_ref: Option<String>,
    /// Ranked Playwright locators synthesized for the target element.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locators: Vec<PlaywrightLocator>,
    /// Page URL before executing the operation.
    pub url_before: String,
    /// Page URL after executing the operation.
    pub url_after: String,
    /// Compact semantic DOM diff produced by the step.
    #[serde(default)]
    pub diff_text: String,
    /// Wall-clock duration of the step in milliseconds.
    pub duration_ms: u64,
    /// Number of console error messages emitted during the step.
    #[serde(default)]
    pub console_errors: u32,
    /// Number of failed network requests observed during the step.
    #[serde(default)]
    pub failed_requests: u32,
    /// Optional path to a screenshot captured for this step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot_path: Option<String>,
    /// Execution outcome of the step.
    pub outcome: StepOutcome,
}

impl TraceStep {
    /// Creates a new [`TraceStep`] with the current UTC timestamp and default empty metadata.
    pub fn new(
        seq: u64,
        operation: TraceOperation,
        url_before: impl Into<String>,
        url_after: impl Into<String>,
        outcome: StepOutcome,
    ) -> Self {
        Self {
            seq,
            timestamp: Utc::now(),
            operation,
            target_ref: None,
            locators: Vec::new(),
            url_before: url_before.into(),
            url_after: url_after.into(),
            diff_text: String::new(),
            duration_ms: 0,
            console_errors: 0,
            failed_requests: 0,
            screenshot_path: None,
            outcome,
        }
    }

    /// Sets the semantic DOM target reference (e.g. `"@e1"`).
    pub fn with_target_ref(mut self, target_ref: impl Into<String>) -> Self {
        self.target_ref = Some(target_ref.into());
        self
    }

    /// Sets the ranked list of Playwright locators.
    pub fn with_locators(mut self, locators: Vec<PlaywrightLocator>) -> Self {
        self.locators = locators;
        self
    }

    /// Sets the compact DOM diff text.
    pub fn with_diff_text(mut self, diff_text: impl Into<String>) -> Self {
        self.diff_text = diff_text.into();
        self
    }

    /// Sets the step execution duration in milliseconds.
    pub fn with_duration_ms(mut self, duration_ms: u64) -> Self {
        self.duration_ms = duration_ms;
        self
    }

    /// Sets the console error count observed during the step.
    pub fn with_console_errors(mut self, console_errors: u32) -> Self {
        self.console_errors = console_errors;
        self
    }

    /// Sets the failed network request count observed during the step.
    pub fn with_failed_requests(mut self, failed_requests: u32) -> Self {
        self.failed_requests = failed_requests;
        self
    }

    /// Sets the optional screenshot file path.
    pub fn with_screenshot_path(mut self, path: impl Into<String>) -> Self {
        self.screenshot_path = Some(path.into());
        self
    }
}

/// Top-level JSONL event envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TraceEvent {
    /// Trace header event (must be the first record in a trace stream).
    Header(TraceHeader),
    /// Trace step event.
    Step(TraceStep),
}

/// In-memory representation of a complete trace document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceDocument {
    /// Trace metadata header.
    pub header: TraceHeader,
    /// Ordered sequence of recorded steps.
    pub steps: Vec<TraceStep>,
}

impl TraceDocument {
    /// Creates an empty trace document with the given header.
    pub fn new(header: TraceHeader) -> Self {
        Self {
            header,
            steps: Vec::new(),
        }
    }

    /// Appends a step to the document.
    pub fn push_step(&mut self, step: TraceStep) {
        self.steps.push(step);
    }

    /// Returns the total execution duration across all steps in milliseconds.
    pub fn total_duration_ms(&self) -> u64 {
        self.steps.iter().map(|s| s.duration_ms).sum()
    }

    /// Returns the total console error count across all steps.
    pub fn total_console_errors(&self) -> u32 {
        self.steps.iter().map(|s| s.console_errors).sum()
    }

    /// Returns the total failed network request count across all steps.
    pub fn total_failed_requests(&self) -> u32 {
        self.steps.iter().map(|s| s.failed_requests).sum()
    }

    /// Validates the header schema version and contiguous 0-based step sequence.
    pub fn validate(&self) -> Result<(), TraceError> {
        self.header.validate_schema_version()?;
        for (idx, step) in self.steps.iter().enumerate() {
            let expected = idx as u64;
            if step.seq != expected {
                return Err(TraceError::InvalidSequence {
                    expected,
                    found: step.seq,
                });
            }
        }
        Ok(())
    }
}
