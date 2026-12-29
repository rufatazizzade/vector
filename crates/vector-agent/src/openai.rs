//! OpenAI-compatible HTTP LLM provider (`/chat/completions` with tool calling).
//!
//! Works with OpenAI, Gemini's OpenAI-compatible endpoint, Ollama, vLLM, and any
//! server implementing the `/chat/completions` JSON protocol.

use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Map, Value};
use tracing::debug;

use crate::error::AgentError;
use crate::provider::{LlmMessage, LlmProvider, LlmResponse, LlmRole, ToolCall, ToolDefinition};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
const GEMINI_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
const OLLAMA_BASE_URL: &str = "http://localhost:11434/v1";

/// Configuration for [`OpenAiCompatibleProvider`].
#[derive(Debug, Clone)]
pub struct OpenAiCompatibleConfig {
    /// Base API URL without the trailing `/chat/completions` path.
    pub base_url: String,
    /// Optional bearer token sent in the `Authorization` header.
    pub api_key: Option<String>,
    /// Model identifier passed in the request payload.
    pub model: String,
    /// Optional sampling temperature.
    pub temperature: Option<f32>,
    /// Optional maximum number of tokens to generate.
    pub max_tokens: Option<u32>,
    /// Request timeout for HTTP calls.
    pub timeout: Duration,
}

impl OpenAiCompatibleConfig {
    /// Creates a config targeting an arbitrary OpenAI-compatible base URL.
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            api_key: None,
            model: model.into(),
            temperature: None,
            max_tokens: None,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Creates a config targeting the official OpenAI API.
    pub fn openai(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: OPENAI_BASE_URL.to_string(),
            api_key: Some(api_key.into()),
            model: model.into(),
            temperature: None,
            max_tokens: None,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Creates a config targeting Gemini's OpenAI-compatible endpoint.
    pub fn gemini(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: GEMINI_BASE_URL.to_string(),
            api_key: Some(api_key.into()),
            model: model.into(),
            temperature: None,
            max_tokens: None,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Creates a config targeting a local Ollama instance (`http://localhost:11434/v1`).
    pub fn ollama(model: impl Into<String>) -> Self {
        Self {
            base_url: OLLAMA_BASE_URL.to_string(),
            api_key: None,
            model: model.into(),
            temperature: None,
            max_tokens: None,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Sets the sampling temperature.
    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = Some(temperature);
        self
    }

    /// Sets the maximum completion tokens.
    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = Some(max_tokens);
        self
    }

    /// Sets the HTTP request timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Returns the resolved `/chat/completions` endpoint URL.
    pub fn chat_completions_url(&self) -> String {
        let base = self.base_url.trim_end_matches('/');
        format!("{base}/chat/completions")
    }
}

/// Concrete [`LlmProvider`] backed by an OpenAI-compatible `/chat/completions` endpoint.
#[derive(Debug, Clone)]
pub struct OpenAiCompatibleProvider {
    client: Client,
    config: OpenAiCompatibleConfig,
}

impl OpenAiCompatibleProvider {
    /// Builds a new provider and validates the configuration.
    pub fn new(config: OpenAiCompatibleConfig) -> Result<Self, AgentError> {
        if config.base_url.trim().is_empty() {
            return Err(AgentError::InvalidConfig(
                "base_url must not be empty".to_string(),
            ));
        }
        if config.model.trim().is_empty() {
            return Err(AgentError::InvalidConfig(
                "model must not be empty".to_string(),
            ));
        }

        let client = Client::builder().timeout(config.timeout).build()?;
        Ok(Self { client, config })
    }

    /// Returns a reference to the provider configuration.
    pub fn config(&self) -> &OpenAiCompatibleConfig {
        &self.config
    }
}

/// Builds an OpenAI-compatible `/chat/completions` JSON request body.
pub fn build_chat_request(
    config: &OpenAiCompatibleConfig,
    messages: &[LlmMessage],
    tools: &[ToolDefinition],
) -> Value {
    let encoded_messages: Vec<Value> = messages.iter().map(encode_message).collect();

    let mut body = Map::new();
    body.insert("model".to_string(), Value::String(config.model.clone()));
    body.insert("messages".to_string(), Value::Array(encoded_messages));

    if !tools.is_empty() {
        let encoded_tools: Vec<Value> = tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.parameters,
                    }
                })
            })
            .collect();
        body.insert("tools".to_string(), Value::Array(encoded_tools));
    }

    if let Some(temperature) = config.temperature {
        body.insert("temperature".to_string(), json!(temperature));
    }

    if let Some(max_tokens) = config.max_tokens {
        body.insert("max_tokens".to_string(), json!(max_tokens));
    }

    Value::Object(body)
}

/// Parses an OpenAI-compatible `/chat/completions` JSON response into an [`LlmResponse`].
pub fn parse_chat_response(body: &Value) -> Result<LlmResponse, AgentError> {
    if let Some(error) = body.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .map_or_else(|| error.to_string(), ToString::to_string);
        return Err(AgentError::Provider(message));
    }

    let choice = body
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .ok_or_else(|| {
            AgentError::Provider("missing choices[0] in chat completion response".to_string())
        })?;

    let message = choice.get("message").ok_or_else(|| {
        AgentError::Provider("missing message in chat completion choice".to_string())
    })?;

    let content = message
        .get("content")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let stop_reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let mut tool_calls = Vec::new();
    if let Some(raw_calls) = message.get("tool_calls").and_then(Value::as_array) {
        for (idx, raw_call) in raw_calls.iter().enumerate() {
            let id = raw_call
                .get("id")
                .and_then(Value::as_str)
                .map_or_else(|| format!("call_{idx}"), ToString::to_string);

            let function = raw_call.get("function").ok_or_else(|| {
                AgentError::Provider(format!("missing function object in tool_calls[{idx}]"))
            })?;

            let name = function
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AgentError::Provider(format!("missing function.name in tool_calls[{idx}]"))
                })?
                .to_string();

            let arguments = parse_tool_arguments(function.get("arguments"))?;
            tool_calls.push(ToolCall::new(id, name, arguments));
        }
    }

    let usage = body.get("usage");
    let input_tokens = usage
        .and_then(|u| u.get("prompt_tokens"))
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok());
    let output_tokens = usage
        .and_then(|u| u.get("completion_tokens"))
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok());

    Ok(LlmResponse {
        content,
        tool_calls,
        stop_reason,
        input_tokens,
        output_tokens,
    })
}

#[async_trait]
impl LlmProvider for OpenAiCompatibleProvider {
    fn name(&self) -> &'static str {
        "openai_compatible"
    }

    async fn complete(
        &self,
        messages: &[LlmMessage],
        tools: &[ToolDefinition],
    ) -> Result<LlmResponse, AgentError> {
        let url = self.config.chat_completions_url();
        let payload = build_chat_request(&self.config, messages, tools);

        debug!(
            provider = self.name(),
            model = %self.config.model,
            url = %url,
            messages = messages.len(),
            tools = tools.len(),
            "sending chat completion request"
        );

        let mut request = self.client.post(&url).json(&payload);
        if let Some(api_key) = self.config.api_key.as_deref().filter(|k| !k.is_empty()) {
            request = request.bearer_auth(api_key);
        }

        let response = request.send().await?;
        let status = response.status();
        let raw_body = response.text().await?;

        if !status.is_success() {
            return Err(AgentError::Provider(format!("HTTP {status}: {raw_body}")));
        }

        let body: Value = serde_json::from_str(&raw_body)?;
        parse_chat_response(&body)
    }
}

fn encode_message(msg: &LlmMessage) -> Value {
    let mut obj = Map::new();
    let role_str = match msg.role {
        LlmRole::System => "system",
        LlmRole::User => "user",
        LlmRole::Assistant => "assistant",
        LlmRole::Tool => "tool",
    };
    obj.insert("role".to_string(), Value::String(role_str.to_string()));

    match (&msg.content, msg.role, msg.tool_calls.is_empty()) {
        (Some(content), _, _) => {
            obj.insert("content".to_string(), Value::String(content.clone()));
        }
        (None, LlmRole::Assistant, false) => {
            obj.insert("content".to_string(), Value::Null);
        }
        (None, _, _) => {}
    }

    if !msg.tool_calls.is_empty() {
        let calls: Vec<Value> = msg
            .tool_calls
            .iter()
            .map(|call| {
                let arguments =
                    serde_json::to_string(&call.arguments).unwrap_or_else(|_| "{}".to_string());
                json!({
                    "id": call.id,
                    "type": "function",
                    "function": {
                        "name": call.name,
                        "arguments": arguments,
                    }
                })
            })
            .collect();
        obj.insert("tool_calls".to_string(), Value::Array(calls));
    }

    if let Some(tool_call_id) = &msg.tool_call_id {
        obj.insert(
            "tool_call_id".to_string(),
            Value::String(tool_call_id.clone()),
        );
    }

    if let Some(name) = &msg.name {
        obj.insert("name".to_string(), Value::String(name.clone()));
    }

    Value::Object(obj)
}

fn parse_tool_arguments(raw: Option<&Value>) -> Result<Value, AgentError> {
    match raw {
        None | Some(Value::Null) => Ok(json!({})),
        Some(Value::String(text)) => {
            if text.trim().is_empty() {
                Ok(json!({}))
            } else {
                Ok(serde_json::from_str(text)?)
            }
        }
        Some(value @ (Value::Object(_) | Value::Array(_))) => Ok(value.clone()),
        Some(other) => Err(AgentError::Provider(format!(
            "unexpected tool_calls arguments type: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::default_browser_tools;

    #[test]
    fn config_constructors_and_url_normalization() {
        let openai = OpenAiCompatibleConfig::openai("sk-test", "gpt-4o-mini");
        assert_eq!(openai.base_url, "https://api.openai.com/v1");
        assert_eq!(openai.api_key.as_deref(), Some("sk-test"));
        assert_eq!(openai.model, "gpt-4o-mini");
        assert_eq!(
            openai.chat_completions_url(),
            "https://api.openai.com/v1/chat/completions"
        );

        let gemini = OpenAiCompatibleConfig::gemini("gem-key", "gemini-2.5-flash");
        assert_eq!(
            gemini.chat_completions_url(),
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );

        let ollama = OpenAiCompatibleConfig::ollama("qwen2.5:7b");
        assert_eq!(ollama.base_url, "http://localhost:11434/v1");
        assert!(ollama.api_key.is_none());
        assert_eq!(
            ollama.chat_completions_url(),
            "http://localhost:11434/v1/chat/completions"
        );

        let custom = OpenAiCompatibleConfig::new("http://127.0.0.1:8000/v1///", "llama")
            .with_temperature(0.2)
            .with_max_tokens(512)
            .with_timeout(Duration::from_secs(15));
        assert_eq!(
            custom.chat_completions_url(),
            "http://127.0.0.1:8000/v1/chat/completions"
        );
        assert_eq!(custom.temperature, Some(0.2));
        assert_eq!(custom.max_tokens, Some(512));
        assert_eq!(custom.timeout, Duration::from_secs(15));
    }

    #[test]
    fn provider_new_validates_config() {
        let empty_url = OpenAiCompatibleConfig::new("   ", "gpt-4o");
        assert!(matches!(
            OpenAiCompatibleProvider::new(empty_url),
            Err(AgentError::InvalidConfig(_))
        ));

        let empty_model = OpenAiCompatibleConfig::openai("sk-test", "");
        assert!(matches!(
            OpenAiCompatibleProvider::new(empty_model),
            Err(AgentError::InvalidConfig(_))
        ));

        let valid = OpenAiCompatibleConfig::ollama("llama3.2");
        let provider = OpenAiCompatibleProvider::new(valid);
        assert!(provider.is_ok());
        if let Ok(provider) = provider {
            assert_eq!(provider.name(), "openai_compatible");
            assert_eq!(provider.config().model, "llama3.2");
        }
    }

    #[test]
    fn build_chat_request_encodes_messages_tools_and_options() {
        let config = OpenAiCompatibleConfig::openai("sk-test", "gpt-4o")
            .with_temperature(0.5)
            .with_max_tokens(1024);

        let messages = vec![
            LlmMessage::system("You are a browser agent."),
            LlmMessage::user("Click sign in"),
            LlmMessage::assistant_with_tools(
                None,
                vec![ToolCall::new("call_1", "click", json!({ "ref_id": "@e1" }))],
            ),
            LlmMessage::tool_result("call_1", "click", "Clicked @e1"),
        ];
        let tools = default_browser_tools();

        let req = build_chat_request(&config, &messages, &tools);

        assert_eq!(req.get("model").and_then(Value::as_str), Some("gpt-4o"));
        assert_eq!(
            req.get("temperature")
                .and_then(Value::as_f64)
                .map(|v| (v - 0.5).abs() < 1e-6),
            Some(true)
        );
        assert_eq!(req.get("max_tokens").and_then(Value::as_u64), Some(1024));

        let encoded_msgs = req.get("messages").and_then(Value::as_array);
        assert_eq!(encoded_msgs.map(Vec::len), Some(4));

        if let Some(msgs) = encoded_msgs {
            assert_eq!(msgs[0].get("role").and_then(Value::as_str), Some("system"));
            assert_eq!(msgs[1].get("role").and_then(Value::as_str), Some("user"));
            assert_eq!(
                msgs[2].get("role").and_then(Value::as_str),
                Some("assistant")
            );
            assert_eq!(msgs[2].get("content"), Some(&Value::Null));
            assert_eq!(
                msgs[2]
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .and_then(|c| c.first())
                    .and_then(|c| c.get("function"))
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str),
                Some("click")
            );
            assert_eq!(
                msgs[2]
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .and_then(|c| c.first())
                    .and_then(|c| c.get("function"))
                    .and_then(|f| f.get("arguments"))
                    .and_then(Value::as_str),
                Some(r#"{"ref_id":"@e1"}"#)
            );

            assert_eq!(msgs[3].get("role").and_then(Value::as_str), Some("tool"));
            assert_eq!(
                msgs[3].get("tool_call_id").and_then(Value::as_str),
                Some("call_1")
            );
            assert_eq!(msgs[3].get("name").and_then(Value::as_str), Some("click"));
            assert_eq!(
                msgs[3].get("content").and_then(Value::as_str),
                Some("Clicked @e1")
            );
        }

        let encoded_tools = req.get("tools").and_then(Value::as_array);
        assert_eq!(encoded_tools.map(Vec::len), Some(tools.len()));
        if let Some(first_tool) = encoded_tools.and_then(|t| t.first()) {
            assert_eq!(
                first_tool.get("type").and_then(Value::as_str),
                Some("function")
            );
            assert_eq!(
                first_tool
                    .get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str),
                Some("navigate")
            );
        }
    }

    #[test]
    fn build_chat_request_omits_optional_fields_when_unset() {
        let config = OpenAiCompatibleConfig::ollama("llama3.2");
        let messages = vec![LlmMessage::user("Hello")];

        let req = build_chat_request(&config, &messages, &[]);
        assert!(req.get("tools").is_none());
        assert!(req.get("temperature").is_none());
        assert!(req.get("max_tokens").is_none());
    }

    #[test]
    fn parse_chat_response_handles_text_and_usage() {
        let body = json!({
            "choices": [{
                "finish_reason": "stop",
                "message": {
                    "role": "assistant",
                    "content": "All done."
                }
            }],
            "usage": {
                "prompt_tokens": 120,
                "completion_tokens": 35
            }
        });

        let parsed = parse_chat_response(&body);
        assert!(parsed.is_ok());
        if let Ok(resp) = parsed {
            assert_eq!(resp.content.as_deref(), Some("All done."));
            assert!(resp.tool_calls.is_empty());
            assert_eq!(resp.stop_reason.as_deref(), Some("stop"));
            assert_eq!(resp.input_tokens, Some(120));
            assert_eq!(resp.output_tokens, Some(35));
        }
    }

    #[test]
    fn parse_chat_response_handles_string_and_object_tool_arguments() {
        let body = json!({
            "choices": [{
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [
                        {
                            "id": "call_abc",
                            "type": "function",
                            "function": {
                                "name": "click",
                                "arguments": "{\"ref_id\":\"@e2\"}"
                            }
                        },
                        {
                            "type": "function",
                            "function": {
                                "name": "snapshot",
                                "arguments": {}
                            }
                        },
                        {
                            "id": "call_empty",
                            "type": "function",
                            "function": {
                                "name": "snapshot",
                                "arguments": "   "
                            }
                        }
                    ]
                }
            }],
            "usage": {
                "prompt_tokens": 40,
                "completion_tokens": 18
            }
        });

        let parsed = parse_chat_response(&body);
        assert!(parsed.is_ok());
        if let Ok(resp) = parsed {
            assert_eq!(resp.content, None);
            assert_eq!(resp.stop_reason.as_deref(), Some("tool_calls"));
            assert_eq!(resp.tool_calls.len(), 3);
            assert_eq!(resp.tool_calls[0].id, "call_abc");
            assert_eq!(resp.tool_calls[0].name, "click");
            assert_eq!(resp.tool_calls[0].arguments, json!({ "ref_id": "@e2" }));

            assert_eq!(resp.tool_calls[1].id, "call_1");
            assert_eq!(resp.tool_calls[1].name, "snapshot");
            assert_eq!(resp.tool_calls[1].arguments, json!({}));

            assert_eq!(resp.tool_calls[2].id, "call_empty");
            assert_eq!(resp.tool_calls[2].arguments, json!({}));
        }
    }

    #[test]
    fn parse_chat_response_rejects_errors_and_malformed_payloads() {
        let api_error = json!({
            "error": { "message": "Invalid API key" }
        });
        assert!(matches!(
            parse_chat_response(&api_error),
            Err(AgentError::Provider(msg)) if msg == "Invalid API key"
        ));

        let no_choices = json!({ "choices": [] });
        assert!(matches!(
            parse_chat_response(&no_choices),
            Err(AgentError::Provider(_))
        ));

        let no_message = json!({ "choices": [{ "finish_reason": "stop" }] });
        assert!(matches!(
            parse_chat_response(&no_message),
            Err(AgentError::Provider(_))
        ));

        let missing_name = json!({
            "choices": [{
                "message": {
                    "tool_calls": [{ "id": "1", "function": { "arguments": "{}" } }]
                }
            }]
        });
        assert!(matches!(
            parse_chat_response(&missing_name),
            Err(AgentError::Provider(_))
        ));

        let bad_args = json!({
            "choices": [{
                "message": {
                    "tool_calls": [{ "id": "1", "function": { "name": "click", "arguments": "{not-json" } }]
                }
            }]
        });
        assert!(matches!(
            parse_chat_response(&bad_args),
            Err(AgentError::Serialization(_))
        ));

        let unexpected_arg_type = json!({
            "choices": [{
                "message": {
                    "tool_calls": [{ "id": "1", "function": { "name": "click", "arguments": 42 } }]
                }
            }]
        });
        assert!(matches!(
            parse_chat_response(&unexpected_arg_type),
            Err(AgentError::Provider(_))
        ));
    }
}
