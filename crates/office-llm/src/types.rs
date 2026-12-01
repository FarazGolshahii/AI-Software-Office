//! Provider-neutral request, stream and result types.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A block of the system prompt. `cache` marks a prompt-cache breakpoint after this block
/// (Anthropic `cache_control`; plan P1.4: after layers 1, 2 and 4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemBlock {
    pub text: String,
    pub cache: bool,
}

/// A tool the model may call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments object.
    pub parameters: Value,
}

/// A tool call the model made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// The raw JSON text of the arguments, as streamed.
    pub arguments: String,
}

impl ToolCall {
    /// Parses the arguments; an empty string is an empty object.
    pub fn parse_arguments(&self) -> Result<Value, serde_json::Error> {
        if self.arguments.trim().is_empty() {
            Ok(Value::Object(Default::default()))
        } else {
            serde_json::from_str(&self.arguments)
        }
    }
}

/// One message of the conversation (the system prompt is separate).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Message {
    User {
        text: String,
    },
    Assistant {
        text: String,
        tool_calls: Vec<ToolCall>,
    },
    Tool {
        tool_call_id: String,
        name: String,
        content: String,
        is_error: bool,
    },
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Message::User { text: text.into() }
    }

    /// Rough size in characters, for context budgeting.
    pub fn approx_chars(&self) -> usize {
        match self {
            Message::User { text } => text.len(),
            Message::Assistant { text, tool_calls } => {
                text.len()
                    + tool_calls
                        .iter()
                        .map(|c| c.arguments.len() + c.name.len())
                        .sum::<usize>()
            }
            Message::Tool { content, .. } => content.len(),
        }
    }
}

/// A streaming chat request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRequest {
    /// Model id as configured, e.g. `anthropic/claude-sonnet-5`.
    pub model: String,
    pub system: Vec<SystemBlock>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub temperature: f64,
    pub max_tokens: u32,
}

impl ChatRequest {
    /// The system blocks joined, for providers without block-level caching.
    pub fn system_text(&self) -> String {
        self.system
            .iter()
            .map(|b| b.text.as_str())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// Token usage of one call. `prompt_tokens` includes `cached_tokens`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub completion_tokens: u64,
}

impl Usage {
    pub fn add(&mut self, other: Usage) {
        self.prompt_tokens += other.prompt_tokens;
        self.cached_tokens += other.cached_tokens;
        self.completion_tokens += other.completion_tokens;
    }
}

/// Why the model stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Other,
}

/// One item of a provider stream.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    TextDelta(String),
    /// Reasoning text some models stream separately.
    ReasoningDelta(String),
    ToolCallStart {
        index: usize,
        id: String,
        name: String,
    },
    ToolCallDelta {
        index: usize,
        arguments_delta: String,
    },
    Usage(Usage),
    Stop(StopReason),
}

/// The assembled result of one call.
#[derive(Debug, Clone, PartialEq)]
pub struct Completion {
    pub text: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
    pub stop: StopReason,
    /// The model that produced it (the fallback when `is_fallback`).
    pub model: String,
    pub is_fallback: bool,
    /// Failed attempts before this one.
    pub retries: u32,
    /// Milliseconds until the first stream event.
    pub first_event_ms: u64,
}

/// Errors from providers and the router.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LlmError {
    #[error("HTTP {status}: {body}")]
    Http { status: u16, body: String },
    #[error("no first byte within {0} ms")]
    FirstByteTimeout(u64),
    #[error("network: {0}")]
    Network(String),
    #[error("bad stream: {0}")]
    Decode(String),
    #[error("cancelled")]
    Cancelled,
    #[error("configuration: {0}")]
    Config(String),
    #[error("provider error: {0}")]
    Provider(String),
    #[error("all attempts failed; last error: {0}")]
    Exhausted(String),
}

impl LlmError {
    /// 429, 502 and 503 (and connection failures) are retried with backoff (security spec §6.1).
    pub fn is_retryable(&self) -> bool {
        match self {
            LlmError::Http { status, .. } => {
                matches!(status, 408 | 429 | 500 | 502 | 503 | 504 | 529)
            }
            LlmError::FirstByteTimeout(_) | LlmError::Network(_) => true,
            LlmError::Provider(message) => message.contains("overloaded"),
            _ => false,
        }
    }
}

impl From<LlmError> for office_protocol::ErrorInfo {
    fn from(e: LlmError) -> Self {
        let code = match e {
            LlmError::Cancelled => office_protocol::ErrorCode::ErrInternal,
            LlmError::Config(_) => office_protocol::ErrorCode::ErrInvalidArgument,
            _ => office_protocol::ErrorCode::ErrProviderUnavailable,
        };
        office_protocol::ErrorInfo::new(code, e.to_string())
    }
}
