//! Agent tool-calling loop runner with budget enforcement, loop guards, and error recovery.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::{debug, warn};

use crate::error::AgentError;
use crate::loop_guard::LoopGuard;
use crate::provider::{default_browser_tools, LlmMessage, LlmProvider, ToolCall, ToolDefinition};

const DEFAULT_SYSTEM_PROMPT: &str = "You are Vector, a precise browser automation agent. \
Use the provided tools to inspect the page via semantic snapshots, perform actions using \
element refs, verify results, and call `finish` when the goal is complete or impossible.";

/// Configuration controlling [`AgentRunner`] execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    /// System prompt prepended to every run.
    pub system_prompt: String,
    /// Maximum total steps allowed per run.
    pub max_steps: usize,
    /// Maximum consecutive identical tool calls allowed before aborting.
    pub max_identical_calls: usize,
    /// Maximum consecutive non-progressing outcomes allowed before aborting.
    pub max_stall_streak: usize,
    /// When `true`, tool errors are returned to the LLM so it can recover.
    pub continue_on_tool_error: bool,
    /// Tool definitions advertised to the LLM provider.
    pub tools: Vec<ToolDefinition>,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            system_prompt: DEFAULT_SYSTEM_PROMPT.to_string(),
            max_steps: 25,
            max_identical_calls: 3,
            max_stall_streak: 4,
            continue_on_tool_error: true,
            tools: default_browser_tools(),
        }
    }
}

/// Log entry captured for a single step during an agent run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStepLog {
    /// 1-based step index.
    pub step: usize,
    /// Tool name invoked during this step, if any.
    pub tool_name: Option<String>,
    /// Arguments passed to the tool, if any.
    pub arguments: Option<Value>,
    /// Tool output or error message returned to the LLM.
    pub output: Option<String>,
    /// Whether this step resulted in a tool error.
    pub is_error: bool,
    /// Optional assistant text emitted alongside this step.
    pub assistant_message: Option<String>,
}

/// Summary and full trace produced by [`AgentRunner::run`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRunResult {
    /// Original goal passed to the runner.
    pub goal: String,
    /// `true` if the agent exited cleanly via `finish` or final assistant message.
    pub finished: bool,
    /// `true` if the run achieved its goal.
    pub success: bool,
    /// Final human-readable summary.
    pub summary: String,
    /// Total number of steps consumed.
    pub steps_taken: usize,
    /// Ordered log of executed steps.
    pub step_logs: Vec<AgentStepLog>,
    /// Full conversation history exchanged with the provider.
    pub messages: Vec<LlmMessage>,
    /// Sum of reported input tokens across turns.
    pub total_input_tokens: u64,
    /// Sum of reported output tokens across turns.
    pub total_output_tokens: u64,
    /// Reason for early termination when `finished == false`.
    pub terminated_reason: Option<String>,
}

/// Executes tool calls requested by the LLM against a browser or mock backend.
#[async_trait]
pub trait ToolExecutor: Send + Sync {
    /// Runs a single [`ToolCall`] and returns a textual observation for the LLM.
    async fn execute(&self, call: &ToolCall) -> Result<String, AgentError>;
}

/// Runs an autonomous tool-calling loop using an [`LlmProvider`] and [`ToolExecutor`].
#[derive(Debug, Clone)]
pub struct AgentRunner {
    config: AgentConfig,
}

impl Default for AgentRunner {
    fn default() -> Self {
        Self::new(AgentConfig::default())
    }
}

impl AgentRunner {
    /// Creates a new [`AgentRunner`] with the given configuration.
    pub fn new(config: AgentConfig) -> Self {
        Self { config }
    }

    /// Returns a reference to the runner's configuration.
    pub fn config(&self) -> &AgentConfig {
        &self.config
    }

    /// Runs the agent loop until it calls `finish`, returns a final message,
    /// or triggers a [`LoopGuard`] limit.
    pub async fn run(
        &self,
        goal: &str,
        provider: &dyn LlmProvider,
        executor: &dyn ToolExecutor,
    ) -> Result<AgentRunResult, AgentError> {
        if self.config.max_steps == 0 {
            return Err(AgentError::InvalidConfig(
                "max_steps must be greater than 0".to_string(),
            ));
        }

        let mut messages = vec![
            LlmMessage::system(&self.config.system_prompt),
            LlmMessage::user(goal),
        ];
        let mut guard = LoopGuard::new(
            self.config.max_steps,
            self.config.max_identical_calls,
            self.config.max_stall_streak,
        );
        let mut step_logs = Vec::new();
        let mut total_input_tokens: u64 = 0;
        let mut total_output_tokens: u64 = 0;

        loop {
            debug!(
                provider = provider.name(),
                steps = guard.steps(),
                remaining = guard.remaining_steps(),
                "requesting LLM completion"
            );

            let response = provider.complete(&messages, &self.config.tools).await?;

            if let Some(tokens) = response.input_tokens {
                total_input_tokens += u64::from(tokens);
            }
            if let Some(tokens) = response.output_tokens {
                total_output_tokens += u64::from(tokens);
            }

            if response.tool_calls.is_empty() {
                if let Err(err) = guard.record_step_budget() {
                    return Ok(terminated_result(
                        goal,
                        err,
                        guard.steps(),
                        step_logs,
                        messages,
                        total_input_tokens,
                        total_output_tokens,
                    ));
                }

                let text = response.content.unwrap_or_default();
                messages.push(LlmMessage::assistant(&text));
                step_logs.push(AgentStepLog {
                    step: guard.steps(),
                    tool_name: None,
                    arguments: None,
                    output: None,
                    is_error: false,
                    assistant_message: Some(text.clone()),
                });

                return Ok(AgentRunResult {
                    goal: goal.to_string(),
                    finished: true,
                    success: true,
                    summary: text,
                    steps_taken: guard.steps(),
                    step_logs,
                    messages,
                    total_input_tokens,
                    total_output_tokens,
                    terminated_reason: None,
                });
            }

            let assistant_text = response.content.clone();
            messages.push(LlmMessage::assistant_with_tools(
                assistant_text.clone(),
                response.tool_calls.clone(),
            ));

            for call in response.tool_calls {
                if let Err(err) = guard.record_step(&call) {
                    warn!(tool = %call.name, error = %err, "loop guard stopped agent run");
                    return Ok(terminated_result(
                        goal,
                        err,
                        guard.steps(),
                        step_logs,
                        messages,
                        total_input_tokens,
                        total_output_tokens,
                    ));
                }

                let current_step = guard.steps();

                if call.name == "finish" {
                    let status = call
                        .arguments
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("completed");
                    let summary = call
                        .arguments
                        .get("summary")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let success = status.eq_ignore_ascii_case("completed");

                    let finish_output = format!("finished with status '{status}'");
                    messages.push(LlmMessage::tool_result(
                        &call.id,
                        &call.name,
                        &finish_output,
                    ));
                    step_logs.push(AgentStepLog {
                        step: current_step,
                        tool_name: Some(call.name),
                        arguments: Some(call.arguments),
                        output: Some(finish_output),
                        is_error: !success,
                        assistant_message: assistant_text.clone(),
                    });

                    return Ok(AgentRunResult {
                        goal: goal.to_string(),
                        finished: true,
                        success,
                        summary,
                        steps_taken: current_step,
                        step_logs,
                        messages,
                        total_input_tokens,
                        total_output_tokens,
                        terminated_reason: None,
                    });
                }

                match executor.execute(&call).await {
                    Ok(output) => {
                        messages.push(LlmMessage::tool_result(&call.id, &call.name, &output));
                        step_logs.push(AgentStepLog {
                            step: current_step,
                            tool_name: Some(call.name),
                            arguments: Some(call.arguments),
                            output: Some(output),
                            is_error: false,
                            assistant_message: assistant_text.clone(),
                        });
                        if let Err(err) = guard.record_outcome(true) {
                            return Ok(terminated_result(
                                goal,
                                err,
                                guard.steps(),
                                step_logs,
                                messages,
                                total_input_tokens,
                                total_output_tokens,
                            ));
                        }
                    }
                    Err(err) => {
                        let err_text = format!("Error: {err}");
                        step_logs.push(AgentStepLog {
                            step: current_step,
                            tool_name: Some(call.name.clone()),
                            arguments: Some(call.arguments.clone()),
                            output: Some(err_text.clone()),
                            is_error: true,
                            assistant_message: assistant_text.clone(),
                        });

                        if !self.config.continue_on_tool_error {
                            return Err(err);
                        }

                        warn!(tool = %call.name, error = %err, "feeding tool error back to LLM");
                        messages.push(LlmMessage::tool_result(&call.id, &call.name, err_text));

                        if let Err(stall_err) = guard.record_outcome(false) {
                            return Ok(terminated_result(
                                goal,
                                stall_err,
                                guard.steps(),
                                step_logs,
                                messages,
                                total_input_tokens,
                                total_output_tokens,
                            ));
                        }
                    }
                }
            }
        }
    }
}

fn terminated_result(
    goal: &str,
    err: AgentError,
    steps_taken: usize,
    step_logs: Vec<AgentStepLog>,
    messages: Vec<LlmMessage>,
    total_input_tokens: u64,
    total_output_tokens: u64,
) -> AgentRunResult {
    let reason = err.to_string();
    AgentRunResult {
        goal: goal.to_string(),
        finished: false,
        success: false,
        summary: reason.clone(),
        steps_taken,
        step_logs,
        messages,
        total_input_tokens,
        total_output_tokens,
        terminated_reason: Some(reason),
    }
}
