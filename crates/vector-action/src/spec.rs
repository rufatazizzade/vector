//! Action specifications, options, and request wrappers.

use serde::{Deserialize, Serialize};
use vector_dom::ElementRef;

/// Default per-action timeout in milliseconds.
pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;
/// Default number of consecutive stable frames required before acting.
pub const DEFAULT_STABILITY_FRAMES: u32 = 2;
/// Default bounding-box stability tolerance in CSS pixels.
pub const DEFAULT_STABILITY_TOLERANCE_PX: f64 = 0.5;
/// Default interval between actionability poll attempts in milliseconds.
pub const DEFAULT_POLL_INTERVAL_MS: u64 = 50;
/// Default post-action settlement wait in milliseconds.
pub const DEFAULT_SETTLE_MS: u64 = 100;

/// High-level browser action supported by Vector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActionKind {
    /// Navigate the active page to a URL.
    Navigate {
        /// Destination URL.
        url: String,
    },
    /// Click the center of the target element.
    Click {
        /// Target element reference.
        ref_id: ElementRef,
    },
    /// Replace the value of a form control or editable element.
    Fill {
        /// Target element reference.
        ref_id: ElementRef,
        /// Replacement text value.
        value: String,
    },
    /// Type text sequentially into a target element.
    Type {
        /// Target element reference.
        ref_id: ElementRef,
        /// Text to type.
        text: String,
        /// Optional per-keystroke delay in milliseconds.
        delay_ms: Option<u64>,
    },
    /// Select an option in a `<select>` or combobox element.
    Select {
        /// Target element reference.
        ref_id: ElementRef,
        /// Option value or visible label to select.
        value: String,
    },
    /// Set the checked state of a checkbox, radio button, or switch.
    Check {
        /// Target element reference.
        ref_id: ElementRef,
        /// Desired checked state.
        checked: bool,
    },
    /// Move the pointer over the target element without clicking.
    Hover {
        /// Target element reference.
        ref_id: ElementRef,
    },
    /// Press a keyboard key, optionally focusing a target element first.
    Press {
        /// Optional element to focus before dispatching the key press.
        ref_id: Option<ElementRef>,
        /// Key identifier (e.g. `"Enter"`, `"Escape"`, `"Tab"`).
        key: String,
    },
    /// Scroll the viewport or a target element container by `(delta_x, delta_y)` pixels.
    Scroll {
        /// Optional element whose scroll container should be scrolled.
        ref_id: Option<ElementRef>,
        /// Horizontal scroll delta in CSS pixels.
        delta_x: i32,
        /// Vertical scroll delta in CSS pixels.
        delta_y: i32,
    },
    /// Wait until a referenced element, text snippet, or URL substring appears.
    WaitFor {
        /// Optional element reference that must be present in the snapshot.
        ref_id: Option<ElementRef>,
        /// Optional text substring that must appear in the page snapshot.
        text: Option<String>,
        /// Optional substring that must appear in the current URL.
        url_contains: Option<String>,
    },
}

impl ActionKind {
    /// Returns the short lowercase name of this action kind.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Navigate { .. } => "navigate",
            Self::Click { .. } => "click",
            Self::Fill { .. } => "fill",
            Self::Type { .. } => "type",
            Self::Select { .. } => "select",
            Self::Check { .. } => "check",
            Self::Hover { .. } => "hover",
            Self::Press { .. } => "press",
            Self::Scroll { .. } => "scroll",
            Self::WaitFor { .. } => "wait_for",
        }
    }

    /// Returns the primary target [`ElementRef`], if this action targets one.
    pub fn target_ref(&self) -> Option<&ElementRef> {
        match self {
            Self::Click { ref_id }
            | Self::Fill { ref_id, .. }
            | Self::Type { ref_id, .. }
            | Self::Select { ref_id, .. }
            | Self::Check { ref_id, .. }
            | Self::Hover { ref_id } => Some(ref_id),
            Self::Press { ref_id, .. }
            | Self::Scroll { ref_id, .. }
            | Self::WaitFor { ref_id, .. } => ref_id.as_ref(),
            Self::Navigate { .. } => None,
        }
    }

    /// Returns `true` if pre-action actionability checks should run for this action.
    pub fn requires_actionability(&self) -> bool {
        matches!(
            self,
            Self::Click { .. }
                | Self::Fill { .. }
                | Self::Type { .. }
                | Self::Select { .. }
                | Self::Check { .. }
                | Self::Hover { .. }
        )
    }

    /// Returns `true` if the target element must be enabled before executing.
    pub fn requires_enabled(&self) -> bool {
        matches!(
            self,
            Self::Click { .. }
                | Self::Fill { .. }
                | Self::Type { .. }
                | Self::Select { .. }
                | Self::Check { .. }
        )
    }

    /// Returns `true` if the target element must pass a hit-target obscuration check.
    pub fn requires_hit_target(&self) -> bool {
        matches!(
            self,
            Self::Click { .. } | Self::Check { .. } | Self::Hover { .. }
        )
    }
}

/// Execution options controlling actionability polling, forcing, and diff capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionOptions {
    /// Maximum duration in milliseconds to wait for actionability or `WaitFor` conditions.
    pub timeout_ms: u64,
    /// Bypass visibility, enabled, stability, and obscuration checks (still requires attached).
    pub force: bool,
    /// Number of consecutive frames the bounding box must remain stable.
    pub stability_frames: u32,
    /// Allowed per-coordinate drift in CSS pixels between stability samples.
    pub stability_tolerance_px: f64,
    /// Delay in milliseconds between retry polling attempts.
    pub poll_interval_ms: u64,
    /// Delay in milliseconds to wait for the DOM/network to settle after dispatching the action.
    pub settle_ms: u64,
    /// Whether to capture before/after snapshots and compute a [`vector_dom::SnapshotDiff`].
    pub capture_diff: bool,
}

impl Default for ActionOptions {
    fn default() -> Self {
        Self {
            timeout_ms: DEFAULT_TIMEOUT_MS,
            force: false,
            stability_frames: DEFAULT_STABILITY_FRAMES,
            stability_tolerance_px: DEFAULT_STABILITY_TOLERANCE_PX,
            poll_interval_ms: DEFAULT_POLL_INTERVAL_MS,
            settle_ms: DEFAULT_SETTLE_MS,
            capture_diff: true,
        }
    }
}

impl ActionOptions {
    /// Sets the timeout in milliseconds.
    #[must_use]
    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    /// Enables or disables forced execution.
    #[must_use]
    pub fn with_force(mut self, force: bool) -> Self {
        self.force = force;
        self
    }

    /// Sets the required number of consecutive stable frames.
    #[must_use]
    pub fn with_stability_frames(mut self, frames: u32) -> Self {
        self.stability_frames = frames;
        self
    }

    /// Sets the bounding-box drift tolerance in CSS pixels.
    #[must_use]
    pub fn with_stability_tolerance_px(mut self, tolerance_px: f64) -> Self {
        self.stability_tolerance_px = tolerance_px;
        self
    }

    /// Sets the polling interval in milliseconds.
    #[must_use]
    pub fn with_poll_interval_ms(mut self, poll_interval_ms: u64) -> Self {
        self.poll_interval_ms = poll_interval_ms;
        self
    }

    /// Sets the post-action settlement wait in milliseconds.
    #[must_use]
    pub fn with_settle_ms(mut self, settle_ms: u64) -> Self {
        self.settle_ms = settle_ms;
        self
    }

    /// Enables or disables before/after snapshot diff capture.
    #[must_use]
    pub fn with_capture_diff(mut self, capture_diff: bool) -> Self {
        self.capture_diff = capture_diff;
        self
    }
}

/// Complete action request pairing an [`ActionKind`] with execution [`ActionOptions`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionRequest {
    /// Action to perform.
    pub action: ActionKind,
    /// Execution options.
    #[serde(default)]
    pub options: ActionOptions,
}

impl ActionRequest {
    /// Creates a new request with default options.
    pub fn new(action: ActionKind) -> Self {
        Self {
            action,
            options: ActionOptions::default(),
        }
    }

    /// Creates a new request with explicit options.
    pub fn with_options(action: ActionKind, options: ActionOptions) -> Self {
        Self { action, options }
    }

    /// Overrides the timeout on this request.
    #[must_use]
    pub fn timeout(mut self, timeout_ms: u64) -> Self {
        self.options.timeout_ms = timeout_ms;
        self
    }

    /// Overrides the `force` flag on this request.
    #[must_use]
    pub fn force(mut self, force: bool) -> Self {
        self.options.force = force;
        self
    }
}
