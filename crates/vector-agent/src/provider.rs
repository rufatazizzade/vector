//! LLM provider abstractions, message types, tool calls, and default browser tool schemas.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::AgentError;

/// Role of a message in an LLM conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmRole {
    /// System instruction message.
    System,
    /// End-user prompt or goal message.
    User,
    /// Assistant response message (possibly containing tool calls).
    Assistant,
    /// Output returned from executing a tool call.
    Tool,
}

/// A single message exchanged with an [`LlmProvider`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmMessage {
    /// Speaker role.
    pub role: LlmRole,
    /// Optional textual content.
    pub content: Option<String>,
    /// Tool calls requested by the assistant (empty for non-assistant messages).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// Identifier of the tool call this message responds to (for [`LlmRole::Tool`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// Optional tool name associated with a tool result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl LlmMessage {
    /// Creates a system instruction message.
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::System,
            content: Some(content.into()),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    /// Creates a user message.
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::User,
            content: Some(content.into()),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    /// Creates a plain assistant text message.
    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::Assistant,
            content: Some(content.into()),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    /// Creates an assistant message that includes tool calls.
    pub fn assistant_with_tools(content: Option<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: LlmRole::Assistant,
            content,
            tool_calls,
            tool_call_id: None,
            name: None,
        }
    }

    /// Creates a tool result message responding to `tool_call_id`.
    pub fn tool_result(
        tool_call_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: LlmRole::Tool,
            content: Some(content.into()),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
            name: Some(name.into()),
        }
    }
}

/// JSON-schema definition of a callable tool exposed to an LLM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDefinition {
    /// Tool name (e.g. `"click"`, `"fill"`).
    pub name: String,
    /// Concise description of what the tool does.
    pub description: String,
    /// JSON Schema object describing accepted arguments.
    pub parameters: Value,
}

/// A tool invocation requested by an LLM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    /// Provider-assigned call identifier.
    pub id: String,
    /// Name of the tool to execute.
    pub name: String,
    /// Parsed JSON arguments object.
    pub arguments: Value,
}

impl ToolCall {
    /// Creates a new [`ToolCall`].
    pub fn new(id: impl Into<String>, name: impl Into<String>, arguments: Value) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            arguments,
        }
    }

    /// Returns a deterministic string signature suitable for duplicate-call detection.
    pub fn canonical_signature(&self) -> String {
        let serialized = serde_json::to_string(&self.arguments).unwrap_or_default();
        format!("{}({serialized})", self.name)
    }
}

/// Response returned by an [`LlmProvider`] for a single completion turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmResponse {
    /// Optional assistant text content.
    pub content: Option<String>,
    /// Tool calls requested during this turn.
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
    /// Optional provider stop reason (e.g. `"stop"`, `"tool_use"`).
    pub stop_reason: Option<String>,
    /// Optional input token usage for this turn.
    pub input_tokens: Option<u32>,
    /// Optional output token usage for this turn.
    pub output_tokens: Option<u32>,
}

impl LlmResponse {
    /// Creates a plain text response with no tool calls.
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            content: Some(content.into()),
            tool_calls: Vec::new(),
            stop_reason: Some("stop".to_string()),
            input_tokens: None,
            output_tokens: None,
        }
    }

    /// Creates a response containing one or more tool calls.
    pub fn with_tool_calls(tool_calls: Vec<ToolCall>) -> Self {
        Self {
            content: None,
            tool_calls,
            stop_reason: Some("tool_use".to_string()),
            input_tokens: None,
            output_tokens: None,
        }
    }
}

/// Abstraction over an LLM backend that supports tool/function calling.
#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// Returns a human-readable provider identifier for logging.
    fn name(&self) -> &'static str {
        "custom"
    }

    /// Executes a single completion turn given conversation history and available tools.
    async fn complete(
        &self,
        messages: &[LlmMessage],
        tools: &[ToolDefinition],
    ) -> Result<LlmResponse, AgentError>;
}

/// Returns the default set of browser automation tool definitions exposed to agents.
pub fn default_browser_tools() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "navigate".to_string(),
            description: "Navigate the active browser tab to the specified URL.".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "Absolute HTTP or HTTPS URL to navigate to."
                    }
                },
                "required": ["url"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "snapshot".to_string(),
            description: "Capture a fresh semantic DOM snapshot of the current page.".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "include_diff": {
                        "type": "boolean",
                        "description": "When true, include a compact diff against the previous snapshot."
                    }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "click".to_string(),
            description:
                "Click an interactive element identified by its semantic ref (e.g. '@e1')."
                    .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "ref_id": {
                        "type": "string",
                        "description": "Semantic element ref from the latest snapshot (e.g. '@e3')."
                    }
                },
                "required": ["ref_id"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "fill".to_string(),
            description: "Fill a text input or textarea identified by its semantic ref."
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "ref_id": {
                        "type": "string",
                        "description": "Semantic element ref from the latest snapshot."
                    },
                    "value": {
                        "type": "string",
                        "description": "Text value to enter into the element."
                    },
                    "clear": {
                        "type": "boolean",
                        "description": "Whether to clear existing content before typing."
                    }
                },
                "required": ["ref_id", "value"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "select".to_string(),
            description: "Select an option in a combobox or select element.".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "ref_id": {
                        "type": "string",
                        "description": "Semantic element ref of the select/combobox element."
                    },
                    "value": {
                        "type": "string",
                        "description": "Option value or visible label to select."
                    }
                },
                "required": ["ref_id", "value"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "press".to_string(),
            description: "Press a keyboard key (optionally focusing an element ref first)."
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "key": {
                        "type": "string",
                        "description": "Key name such as 'Enter', 'Tab', 'Escape', or 'ArrowDown'."
                    },
                    "ref_id": {
                        "type": "string",
                        "description": "Optional element ref to focus before pressing the key."
                    }
                },
                "required": ["key"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "assert_url".to_string(),
            description: "Assert that the current page URL matches an expected pattern."
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "expected": {
                        "type": "string",
                        "description": "Expected URL or substring."
                    },
                    "match_mode": {
                        "type": "string",
                        "enum": ["exact", "contains", "prefix"],
                        "description": "Comparison mode to apply to the current URL."
                    }
                },
                "required": ["expected"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "finish".to_string(),
            description: "Complete the agent run and report the final status and summary."
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "status": {
                        "type": "string",
                        "enum": ["completed", "failed"],
                        "description": "Whether the goal succeeded or failed."
                    },
                    "summary": {
                        "type": "string",
                        "description": "Concise summary of the outcome."
                    }
                },
                "required": ["status", "summary"],
                "additionalProperties": false
            }),
        },
    ]
}
