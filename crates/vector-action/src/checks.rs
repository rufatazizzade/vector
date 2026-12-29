//! Pre-action actionability probing and reporting.

use serde::{Deserialize, Serialize};
use vector_dom::{BoundingBox, ElementRef};

use crate::error::ActionError;

/// Point-in-time DOM and layout probe for an element returned by an action backend.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementProbe {
    /// Whether the element is currently attached to the DOM.
    pub attached: bool,
    /// Whether the element is visually rendered (non-zero size, visible CSS, opacity > 0).
    pub visible: bool,
    /// Whether the element is enabled (not disabled or aria-disabled).
    pub enabled: bool,
    /// Current bounding box in CSS pixels, if available.
    pub bbox: Option<BoundingBox>,
    /// Whether a hit-test at the element's center resolves to the element itself (or a descendant).
    pub hit_target_ok: bool,
    /// Description of the intercepting overlay element if `hit_target_ok` is `false`.
    pub obscured_by: Option<String>,
    /// Optional human-readable reason when `visible` is `false`.
    pub visibility_reason: Option<String>,
}

impl Default for ElementProbe {
    fn default() -> Self {
        Self {
            attached: true,
            visible: true,
            enabled: true,
            bbox: Some(BoundingBox::new(0.0, 0.0, 100.0, 32.0)),
            hit_target_ok: true,
            obscured_by: None,
            visibility_reason: None,
        }
    }
}

/// Parameters controlling a single [`check_actionability`] evaluation.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CheckPolicy {
    /// Bypass visibility, enabled, stability, and obscuration checks (attachment is still checked).
    pub force: bool,
    /// Whether the element must be enabled.
    pub require_enabled: bool,
    /// Whether the element must pass hit-target obscuration checking.
    pub require_hit_target: bool,
    /// Required consecutive stable bounding-box frames.
    pub stability_frames: u32,
    /// Allowed per-coordinate drift in CSS pixels between consecutive samples.
    pub stability_tolerance_px: f64,
}

/// Outcome of the pre-action actionability checks for a target element.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionabilityReport {
    /// Target element reference.
    pub ref_id: ElementRef,
    /// Element was attached to the DOM.
    pub attached: bool,
    /// Element was visible.
    pub visible: bool,
    /// Element was enabled (or check not required).
    pub enabled: bool,
    /// Bounding box remained stable across the required number of frames.
    pub bbox_stable: bool,
    /// Hit-target check succeeded (element was not obscured by an overlay).
    pub unobscured: bool,
    /// Whether checks were bypassed via `force: true`.
    pub forced: bool,
    /// Total probe attempts performed.
    pub attempts: u32,
    /// Number of consecutive stable bounding-box samples observed.
    pub stability_samples: u32,
    /// Most recently observed bounding box.
    pub last_bbox: Option<BoundingBox>,
    /// Intercepting overlay description if obscured.
    pub obscured_by: Option<String>,
    /// Failure description if actionability did not pass.
    pub failure_reason: Option<String>,
}

impl ActionabilityReport {
    /// Returns `true` if the element passed all required checks (or was forced while attached).
    pub fn is_actionable(&self) -> bool {
        if self.forced {
            return self.attached;
        }
        self.attached && self.visible && self.enabled && self.bbox_stable && self.unobscured
    }

    /// Returns a compact human-readable summary of the actionability report.
    pub fn summary(&self) -> String {
        if self.is_actionable() {
            let mode = if self.forced { "forced" } else { "ok" };
            format!(
                "{} actionable ({mode}, attempts={}, stable_frames={})",
                self.ref_id, self.attempts, self.stability_samples
            )
        } else {
            let reason = self
                .failure_reason
                .as_deref()
                .unwrap_or("unknown actionability failure");
            format!(
                "{} not actionable (attempts={}): {reason}",
                self.ref_id, self.attempts
            )
        }
    }
}

/// Returns `true` if two bounding boxes agree within `tolerance_px` on every field.
pub fn bbox_is_stable(prev: BoundingBox, curr: BoundingBox, tolerance_px: f64) -> bool {
    let tol = tolerance_px.max(0.0);
    (prev.x - curr.x).abs() <= tol
        && (prev.y - curr.y).abs() <= tol
        && (prev.width - curr.width).abs() <= tol
        && (prev.height - curr.height).abs() <= tol
}

/// Evaluates attached, visible, enabled, bounding-box stability, and hit-target checks.
///
/// `stability_samples` is the number of consecutive frames (including the current one)
/// that the element's bounding box has matched within `policy.stability_tolerance_px`.
pub fn check_actionability(
    ref_id: &ElementRef,
    probe: &ElementProbe,
    stability_samples: u32,
    attempts: u32,
    policy: CheckPolicy,
) -> (ActionabilityReport, Option<ActionError>) {
    let required_frames = policy.stability_frames.max(1);
    let bbox_has_area = probe.bbox.is_some_and(|b| !b.is_zero_size());
    let visible = probe.visible && bbox_has_area;
    let enabled = !policy.require_enabled || probe.enabled;
    let bbox_stable = visible && stability_samples >= required_frames;
    let unobscured = !policy.require_hit_target || probe.hit_target_ok;

    let mut report = ActionabilityReport {
        ref_id: ref_id.clone(),
        attached: probe.attached,
        visible,
        enabled,
        bbox_stable,
        unobscured,
        forced: policy.force,
        attempts,
        stability_samples,
        last_bbox: probe.bbox,
        obscured_by: probe.obscured_by.clone(),
        failure_reason: None,
    };

    if !probe.attached {
        let err = ActionError::NotAttached {
            ref_id: ref_id.clone(),
        };
        report.failure_reason = Some(err.to_string());
        return (report, Some(err));
    }

    if policy.force {
        return (report, None);
    }

    if !visible {
        let reason = probe
            .visibility_reason
            .clone()
            .unwrap_or_else(|| match probe.bbox {
                None => "element has no layout bounding box".to_string(),
                Some(b) if b.is_zero_size() => {
                    format!("element has zero size ({}x{})", b.width, b.height)
                }
                Some(_) => "element is hidden".to_string(),
            });
        let err = ActionError::NotVisible {
            ref_id: ref_id.clone(),
            reason,
        };
        report.failure_reason = Some(err.to_string());
        return (report, Some(err));
    }

    if !enabled {
        let err = ActionError::Disabled {
            ref_id: ref_id.clone(),
        };
        report.failure_reason = Some(err.to_string());
        return (report, Some(err));
    }

    if !bbox_stable {
        let err = ActionError::UnstableBbox {
            ref_id: ref_id.clone(),
            stability_frames: required_frames,
        };
        report.failure_reason = Some(err.to_string());
        return (report, Some(err));
    }

    if !unobscured {
        let interceptor = probe
            .obscured_by
            .clone()
            .unwrap_or_else(|| "unknown overlay".to_string());
        let err = ActionError::Obscured {
            ref_id: ref_id.clone(),
            interceptor,
        };
        report.failure_reason = Some(err.to_string());
        return (report, Some(err));
    }

    (report, None)
}
