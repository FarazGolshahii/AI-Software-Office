//! OpenAI-compatible chat completions with SSE streaming and tools (OpenRouter, OpenAI,
//! Ollama's `/v1`, any compatible endpoint).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::types::{ChatRequest, LlmError, Message, StopReason, StreamEvent, Usage};

/// Request body for `POST {base}/chat/completions`.
pub fn request_body(req: &ChatRequest, model: &str) -> Value {
    let mut messages = Vec::with_capacity(req.messages.len() + 1);
    let system = req.system_text();
    if !system.is_empty() {
        messages.push(json!({ "role": "system", "content": system }));
    }
    for m in &req.messages {
        messages.push(match m {
            Message::User { text } => json!({ "role": "user", "content": text }),
            Message::Assistant { text, tool_calls } => {
                let mut msg = json!({ "role": "assistant", "content": text });
                if !tool_calls.is_empty() {
                    msg["tool_calls"] = Value::Array(
                        tool_calls
                            .iter()
                            .map(|c| {
                                json!({
                                    "id": c.id,
                                    "type": "function",
                                    "function": { "name": c.name, "arguments": if c.arguments.is_empty() { "{}" } else { c.arguments.as_str() } }
                                })
                            })
                            .collect(),
                    );
                }
                msg
            }
            Message::Tool {
                tool_call_id,
                content,
                ..
            } => json!({ "role": "tool", "tool_call_id": tool_call_id, "content": content }),
        });
    }
    let mut body = json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "stream_options": { "include_usage": true },
        "temperature": req.temperature,
        "max_tokens": req.max_tokens,
    });
    if !req.tools.is_empty() {
        body["tools"] = Value::Array(
            req.tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": { "name": t.name, "description": t.description, "parameters": t.parameters }
                    })
                })
                .collect(),
        );
        body["tool_choice"] = json!("auto");
    }
    body
}

/// Incremental parser for the `data:` payloads of a chat-completions stream.
#[derive(Debug, Default)]
pub struct StreamParser {
    /// Tool-call slots already announced, by provider index.
    started: BTreeMap<usize, String>,
    stopped: bool,
}

impl StreamParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses one SSE `data` field.
    pub fn on_data(&mut self, data: &str) -> Result<Vec<StreamEvent>, LlmError> {
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            return Ok(Vec::new());
        }
        let chunk: Value =
            serde_json::from_str(data).map_err(|e| LlmError::Decode(format!("{e}: {data}")))?;
        if let Some(err) = chunk.get("error") {
            let message = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("provider error")
                .to_owned();
            let status = err
                .get("code")
                .and_then(|c| {
                    c.as_u64()
                        .or_else(|| c.as_str().and_then(|s| s.parse().ok()))
                })
                .unwrap_or(0) as u16;
            return Err(if status >= 400 {
                LlmError::Http {
                    status,
                    body: message,
                }
            } else {
                LlmError::Provider(message)
            });
        }
        let mut out = Vec::new();
        if let Some(choices) = chunk.get("choices").and_then(Value::as_array) {
            for choice in choices {
                if let Some(delta) = choice.get("delta") {
                    if let Some(text) = delta.get("content").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        out.push(StreamEvent::TextDelta(text.to_owned()));
                    }
                    for key in ["reasoning", "reasoning_content"] {
                        if let Some(text) = delta.get(key).and_then(Value::as_str)
                            && !text.is_empty()
                        {
                            out.push(StreamEvent::ReasoningDelta(text.to_owned()));
                        }
                    }
                    if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                        for (position, call) in calls.iter().enumerate() {
                            let index = call
                                .get("index")
                                .and_then(Value::as_u64)
                                .map_or(self.started.len().max(position), |i| i as usize);
                            let function = call.get("function");
                            if let std::collections::btree_map::Entry::Vacant(slot) =
                                self.started.entry(index)
                            {
                                let id = call
                                    .get("id")
                                    .and_then(Value::as_str)
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| format!("call_{index}"));
                                let name = function
                                    .and_then(|f| f.get("name"))
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_owned();
                                slot.insert(id.clone());
                                out.push(StreamEvent::ToolCallStart { index, id, name });
                            }
                            if let Some(args) = function
                                .and_then(|f| f.get("arguments"))
                                .and_then(Value::as_str)
                                && !args.is_empty()
                            {
                                out.push(StreamEvent::ToolCallDelta {
                                    index,
                                    arguments_delta: args.to_owned(),
                                });
                            }
                        }
                    }
                }
                if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str)
                    && !self.stopped
                {
                    self.stopped = true;
                    out.push(StreamEvent::Stop(match reason {
                        "stop" | "end_turn" => StopReason::EndTurn,
                        "tool_calls" | "function_call" | "tool_use" => StopReason::ToolUse,
                        "length" | "max_tokens" => StopReason::MaxTokens,
                        _ => StopReason::Other,
                    }));
                }
            }
        }
        if let Some(usage) = chunk.get("usage").filter(|u| !u.is_null()) {
            let get = |v: Option<&Value>| v.and_then(Value::as_u64).unwrap_or(0);
            out.push(StreamEvent::Usage(Usage {
                prompt_tokens: get(usage.get("prompt_tokens")),
                cached_tokens: get(usage
                    .get("prompt_tokens_details")
                    .and_then(|d| d.get("cached_tokens")))
                .max(get(usage.get("cached_tokens"))),
                completion_tokens: get(usage.get("completion_tokens")),
            }));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{SystemBlock, ToolCall, ToolSpec};

    #[test]
    fn body_has_tools_system_and_history() {
        let req = ChatRequest {
            model: "x".into(),
            system: vec![
                SystemBlock {
                    text: "L1".into(),
                    cache: true,
                },
                SystemBlock {
                    text: "L2".into(),
                    cache: true,
                },
            ],
            messages: vec![
                Message::user("go"),
                Message::Assistant {
                    text: String::new(),
                    tool_calls: vec![ToolCall {
                        id: "c1".into(),
                        name: "fs_read".into(),
                        arguments: "{\"path\":\"a\"}".into(),
                    }],
                },
                Message::Tool {
                    tool_call_id: "c1".into(),
                    name: "fs_read".into(),
                    content: "hello".into(),
                    is_error: false,
                },
            ],
            tools: vec![ToolSpec {
                name: "fs_read".into(),
                description: "read".into(),
                parameters: json!({"type":"object"}),
            }],
            temperature: 0.2,
            max_tokens: 100,
        };
        let body = request_body(&req, "deepseek/deepseek-v4");
        assert_eq!(body["messages"][0]["content"], "L1\n\nL2");
        assert_eq!(
            body["messages"][2]["tool_calls"][0]["function"]["name"],
            "fs_read"
        );
        assert_eq!(body["messages"][3]["role"], "tool");
        assert_eq!(body["tools"][0]["function"]["name"], "fs_read");
        assert_eq!(body["stream_options"]["include_usage"], true);
    }

    #[test]
    fn parses_text_tool_calls_usage_and_errors() {
        let mut p = StreamParser::new();
        let ev = p
            .on_data(r#"{"choices":[{"delta":{"content":"Hi"}}]}"#)
            .unwrap();
        assert_eq!(ev, vec![StreamEvent::TextDelta("Hi".into())]);
        let ev = p
            .on_data(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"fs_read","arguments":"{\"pa"}}]}}]}"#)
            .unwrap();
        assert_eq!(ev.len(), 2);
        let ev = p
            .on_data(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":1}"}}]},"finish_reason":"tool_calls"}]}"#)
            .unwrap();
        assert_eq!(
            ev,
            vec![
                StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments_delta: "th\":1}".into()
                },
                StreamEvent::Stop(StopReason::ToolUse)
            ]
        );
        let ev = p
            .on_data(r#"{"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":80}}}"#)
            .unwrap();
        assert_eq!(
            ev,
            vec![StreamEvent::Usage(Usage {
                prompt_tokens: 100,
                cached_tokens: 80,
                completion_tokens: 5
            })]
        );
        assert!(p.on_data("[DONE]").unwrap().is_empty());
        let err = StreamParser::new()
            .on_data(r#"{"error":{"message":"rate limited","code":429}}"#)
            .unwrap_err();
        assert!(err.is_retryable());
    }
}
