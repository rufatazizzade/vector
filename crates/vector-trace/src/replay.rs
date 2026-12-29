//! Replay verification models and summary reporting.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use vector_dom::PlaywrightLocator;

use crate::error::TraceError;
use crate::schema::TraceDocument;

/// Status of a single step during trace replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayStepStatus {
    /// Step replayed successfully with its primary locator or operation.
    Passed,
    /// Step replayed successfully after falling back to a secondary locator.
    Healed,
    /// Step failed during replay.
    Failed,
    /// Step was skipped (for example after an earlier fatal failure).
    Skipped,
}

/// Result recorded for a single step during replay execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayStepOutcome {
    /// Sequence index matching [`crate::schema::TraceStep::seq`].
    pub seq: u64,
    /// Replay outcome status.
    pub status: ReplayStepStatus,
    /// Replay execution duration for this step in milliseconds.
    pub duration_ms: u64,
    /// Locator that matched the target element during replay, if applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_locator: Option<PlaywrightLocator>,
    /// Index into the step's ranked `locators` list that succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator_index: Option<usize>,
    /// Actual page URL observed after replaying the step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url_actual: Option<String>,
    /// Console errors emitted during replay of this step.
    #[serde(default)]
    pub console_errors: u32,
    /// Failed network requests observed during replay of this step.
    #[serde(default)]
    pub failed_requests: u32,
    /// Error message when `status` is [`ReplayStepStatus::Failed`] or healing context.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ReplayStepOutcome {
    /// Creates a passed replay step outcome.
    pub fn passed(seq: u64, duration_ms: u64) -> Self {
        Self {
            seq,
            status: ReplayStepStatus::Passed,
            duration_ms,
            matched_locator: None,
            locator_index: Some(0),
            url_actual: None,
            console_errors: 0,
            failed_requests: 0,
            error: None,
        }
    }

    /// Creates a healed replay step outcome using a fallback locator.
    pub fn healed(
        seq: u64,
        duration_ms: u64,
        locator: PlaywrightLocator,
        locator_index: usize,
    ) -> Self {
        Self {
            seq,
            status: ReplayStepStatus::Healed,
            duration_ms,
            matched_locator: Some(locator),
            locator_index: Some(locator_index),
            url_actual: None,
            console_errors: 0,
            failed_requests: 0,
            error: None,
        }
    }

    /// Creates a failed replay step outcome.
    pub fn failed(seq: u64, duration_ms: u64, error: impl Into<String>) -> Self {
        Self {
            seq,
            status: ReplayStepStatus::Failed,
            duration_ms,
            matched_locator: None,
            locator_index: None,
            url_actual: None,
            console_errors: 0,
            failed_requests: 0,
            error: Some(error.into()),
        }
    }

    /// Creates a skipped replay step outcome.
    pub fn skipped(seq: u64) -> Self {
        Self {
            seq,
            status: ReplayStepStatus::Skipped,
            duration_ms: 0,
            matched_locator: None,
            locator_index: None,
            url_actual: None,
            console_errors: 0,
            failed_requests: 0,
            error: None,
        }
    }

    /// Sets the actual URL observed after replay.
    pub fn with_url_actual(mut self, url: impl Into<String>) -> Self {
        self.url_actual = Some(url.into());
        self
    }

    /// Sets the console error count observed during replay of this step.
    pub fn with_console_errors(mut self, count: u32) -> Self {
        self.console_errors = count;
        self
    }

    /// Sets the failed network request count observed during replay of this step.
    pub fn with_failed_requests(mut self, count: u32) -> Self {
        self.failed_requests = count;
        self
    }

    /// Sets the matched locator used during replay.
    pub fn with_matched_locator(mut self, locator: PlaywrightLocator, index: usize) -> Self {
        self.matched_locator = Some(locator);
        self.locator_index = Some(index);
        self
    }
}

/// Aggregated summary report produced after verifying a trace replay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayReport {
    /// Trace ID from the replayed document header.
    pub trace_id: Uuid,
    /// Human-readable trace name.
    pub trace_name: String,
    /// Schema version of the replayed trace.
    pub schema_version: u32,
    /// Total number of steps in the trace plan.
    pub total_steps: usize,
    /// Count of steps that passed directly.
    pub passed_steps: usize,
    /// Count of steps that passed via fallback locator healing.
    pub healed_steps: usize,
    /// Count of steps that failed.
    pub failed_steps: usize,
    /// Count of steps that were skipped.
    pub skipped_steps: usize,
    /// Total duration across all replayed step outcomes in milliseconds.
    pub total_duration_ms: u64,
    /// Total console errors across all replayed step outcomes.
    pub total_console_errors: u32,
    /// Total failed network requests across all replayed step outcomes.
    pub total_failed_requests: u32,
    /// Whether replay succeeded with zero failures, skips, or verification issues.
    pub success: bool,
    /// Verification issues discovered while comparing outcomes against the trace plan.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<String>,
    /// Per-step replay outcomes.
    pub outcomes: Vec<ReplayStepOutcome>,
}

impl ReplayReport {
    /// Returns the fraction of trace steps that completed (`Passed` or `Healed`).
    ///
    /// Returns `1.0` for an empty trace.
    #[allow(clippy::cast_precision_loss)]
    pub fn pass_rate(&self) -> f64 {
        if self.total_steps == 0 {
            return 1.0;
        }
        (self.passed_steps + self.healed_steps) as f64 / self.total_steps as f64
    }
}

/// Validates a [`TraceDocument`] and reconciles it with recorded [`ReplayStepOutcome`]s
/// to produce a [`ReplayReport`].
///
/// Fails with [`TraceError`] if the trace header schema version is unsupported or if
/// the trace document's step sequence numbers are not contiguous starting at `0`.
/// Mismatches between planned steps and replay outcomes (missing, duplicate, or
/// unexpected sequence numbers, as well as post-step URL drift) are recorded in
/// [`ReplayReport::issues`] and mark [`ReplayReport::success`] as `false`.
pub fn verify_replay_plan(
    doc: &TraceDocument,
    outcomes: &[ReplayStepOutcome],
) -> Result<ReplayReport, TraceError> {
    doc.validate()?;

    let mut issues = Vec::new();
    let mut by_seq: BTreeMap<u64, &ReplayStepOutcome> = BTreeMap::new();

    for outcome in outcomes {
        if by_seq.insert(outcome.seq, outcome).is_some() {
            issues.push(format!("duplicate replay outcome for step {}", outcome.seq));
        }
    }

    let mut passed_steps = 0usize;
    let mut healed_steps = 0usize;
    let mut failed_steps = 0usize;
    let mut skipped_steps = 0usize;
    let mut total_duration_ms = 0u64;
    let mut total_console_errors = 0u32;
    let mut total_failed_requests = 0u32;

    for step in &doc.steps {
        match by_seq.remove(&step.seq) {
            Some(outcome) => {
                total_duration_ms += outcome.duration_ms;
                total_console_errors += outcome.console_errors;
                total_failed_requests += outcome.failed_requests;

                match outcome.status {
                    ReplayStepStatus::Passed => passed_steps += 1,
                    ReplayStepStatus::Healed => healed_steps += 1,
                    ReplayStepStatus::Failed => failed_steps += 1,
                    ReplayStepStatus::Skipped => skipped_steps += 1,
                }

                if let Some(actual_url) = outcome.url_actual.as_deref() {
                    if matches!(
                        outcome.status,
                        ReplayStepStatus::Passed | ReplayStepStatus::Healed
                    ) && actual_url != step.url_after
                    {
                        issues.push(format!(
                            "step {} URL mismatch: expected '{}', got '{}'",
                            step.seq, step.url_after, actual_url
                        ));
                    }
                }
            }
            None => {
                issues.push(format!("missing replay outcome for step {}", step.seq));
            }
        }
    }

    for extra_seq in by_seq.keys() {
        issues.push(format!(
            "unexpected replay outcome for unknown step {extra_seq}"
        ));
    }

    let success = failed_steps == 0 && skipped_steps == 0 && issues.is_empty();

    Ok(ReplayReport {
        trace_id: doc.header.trace_id,
        trace_name: doc.header.name.clone(),
        schema_version: doc.header.schema_version,
        total_steps: doc.steps.len(),
        passed_steps,
        healed_steps,
        failed_steps,
        skipped_steps,
        total_duration_ms,
        total_console_errors,
        total_failed_requests,
        success,
        issues,
        outcomes: outcomes.to_vec(),
    })
}
