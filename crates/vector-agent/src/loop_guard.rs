//! Loop, budget, and stall detection guard for autonomous agent execution.

use crate::error::AgentError;
use crate::provider::ToolCall;

/// Guards an agent loop against runaway execution.
///
/// Tracks:
/// - Total steps executed against `max_steps`.
/// - Consecutive identical tool calls against `max_identical_calls` (fails once the
///   consecutive repeat count reaches `max_identical_calls`).
/// - Consecutive non-progressing outcomes against `max_stall_streak` (fails once the
///   stall streak reaches `max_stall_streak`).
#[derive(Debug, Clone)]
pub struct LoopGuard {
    max_steps: usize,
    max_identical_calls: usize,
    max_stall_streak: usize,
    steps: usize,
    last_signature: Option<String>,
    consecutive_repeats: usize,
    stall_streak: usize,
}

impl Default for LoopGuard {
    fn default() -> Self {
        Self::new(25, 3, 4)
    }
}

impl LoopGuard {
    /// Creates a new [`LoopGuard`] with explicit thresholds.
    pub fn new(max_steps: usize, max_identical_calls: usize, max_stall_streak: usize) -> Self {
        Self {
            max_steps,
            max_identical_calls,
            max_stall_streak,
            steps: 0,
            last_signature: None,
            consecutive_repeats: 0,
            stall_streak: 0,
        }
    }

    /// Consumes one step from the budget without checking tool-call duplication.
    pub fn record_step_budget(&mut self) -> Result<(), AgentError> {
        if self.steps >= self.max_steps {
            return Err(AgentError::BudgetExhausted {
                max_steps: self.max_steps,
            });
        }
        self.steps += 1;
        Ok(())
    }

    /// Records a tool call, enforcing both step budget and consecutive duplicate detection.
    pub fn record_step(&mut self, call: &ToolCall) -> Result<(), AgentError> {
        self.record_step_budget()?;

        let signature = call.canonical_signature();
        if self.last_signature.as_deref() == Some(signature.as_str()) {
            self.consecutive_repeats += 1;
        } else {
            self.last_signature = Some(signature.clone());
            self.consecutive_repeats = 1;
        }

        if self.max_identical_calls > 0 && self.consecutive_repeats >= self.max_identical_calls {
            return Err(AgentError::LoopDetected {
                signature,
                repeats: self.consecutive_repeats,
            });
        }

        Ok(())
    }

    /// Records whether the most recent step made progress.
    ///
    /// Resets the stall streak on progress; increments and checks against
    /// `max_stall_streak` otherwise.
    pub fn record_outcome(&mut self, progressed: bool) -> Result<(), AgentError> {
        if progressed {
            self.stall_streak = 0;
            return Ok(());
        }

        self.stall_streak += 1;
        if self.max_stall_streak > 0 && self.stall_streak >= self.max_stall_streak {
            return Err(AgentError::Stalled {
                streak: self.stall_streak,
            });
        }

        Ok(())
    }

    /// Returns the number of steps recorded so far.
    pub fn steps(&self) -> usize {
        self.steps
    }

    /// Returns how many steps remain before the budget is exhausted.
    pub fn remaining_steps(&self) -> usize {
        self.max_steps.saturating_sub(self.steps)
    }

    /// Returns the current consecutive identical tool-call count.
    pub fn consecutive_repeats(&self) -> usize {
        self.consecutive_repeats
    }

    /// Returns the current consecutive stall streak.
    pub fn stall_streak(&self) -> usize {
        self.stall_streak
    }

    /// Resets all counters while preserving configured limits.
    pub fn reset(&mut self) {
        self.steps = 0;
        self.last_signature = None;
        self.consecutive_repeats = 0;
        self.stall_streak = 0;
    }
}
