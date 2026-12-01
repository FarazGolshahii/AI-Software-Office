//! Anthropic Messages API with content-block SSE, `tool_use` and prompt caching
//! (`cache_control` breakpoints after prompt layers 1, 2 and 4).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::types::{ChatRequest, LlmError, Message, StopReason, StreamEvent, Usage};

/// API version header value.
pub const API_VERSION: &str = "2023-06-01";

/// Request body for `POST {base}/v1/messages`.
pub fn request_body(req: &ChatRequest, model: &str, use_cache: bool) -> Value {
    let system: Vec<Value> = req
        .system
        .iter()
        .filter(|b| !b.text.is_empty())
        .map(|b| {
            let mut block = json!({ "type": "text", "text": b.text });
            if use_cache && b.cache {
                block["cache_control"] = json!({ "type": "ephemeral" });
            }
            block
        })
        .collect();

    // Consecutive tool results travel together in one user turn after the assistant's tool_use.
    let mut messages: Vec<Value> = Vec::new();
    for m in &req.messages {
        match m {
            Message::User { text } => {
                push_user_block(&mut messages, json!({ "type": "text", "text": text }));
            }
            Message::Assistant { text, tool_calls } => {
                let mut content = Vec::new();
                if !text.is_empty() {
                    content.push(json!({ "type": "text", "text": text }));
                }
                for c in tool_calls {
                    let input = c
                        .parse_arguments()
                        .unwrap_or_else(|_| json!({ "_raw": c.arguments }));
                    content.push(
                        json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": input }),
                    );
                }
                if content.is_empty() {
                    content.push(json!({ "type": "text", "text": "…" }));
                }
                messages.push(json!({ "role": "assistant", "content": content }));
            }
            Message::Tool {
                tool_call_id,
                content,
                is_error,
                ..
            } => {
                push_user_block(
                    &mut messages,
                    json!({ "type": "tool_result", "tool_use_id": tool_call_id, "content": content, "is_error": is_error }),
                );
            }
        }
    }

    let mut body = json!({
        "model": model,
        "max_tokens": req.max_tokens,
        "temperature": req.temperature,
        "system": system,
        "messages": messages,
        "stream": true,
    });
    if !req.tools.is_empty() {
        body["tools"] = Value::Array(
            req.tools
                .iter()
                .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.parameters }))
                .collect(),
        );
    }
    body
}

fn push_user_block(messages: &mut Vec<Value>, block: Value) {
    if let Some(last) = messages.last_mut()
        && last["role"] == "user"
        && let Some(content) = last["content"].as_array_mut()
    {
        content.push(block);
        return;
    }
    messages.push(json!({ "role": "user", "content": [block] }));
}

/// Incremental parser for Anthropic stream events.
#[derive(Debug, Default)]
pub struct StreamParser {
    /// Content-block index → tool-call slot.
    tool_blocks: BTreeMap<usize, usize>,
    usage: Usage,
}

impl StreamParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses one SSE event (`event:` name and `data:` payload).
    pub fn on_event(&mut self, name: &str, data: &str) -> Result<Vec<StreamEvent>, LlmError> {
        let data = data.trim();
        if data.is_empty() {
            return Ok(Vec::new());
        }
        let v: Value =
            serde_json::from_str(data).map_err(|e| LlmError::Decode(format!("{e}: {data}")))?;
        let kind = v.get("type").and_then(Value::as_str).unwrap_or(name);
        let mut out = Vec::new();
        match kind {
            "message_start" => {
                let u = &v["message"]["usage"];
                let input = u["input_tokens"].as_u64().unwrap_or(0);
                let read = u["cache_read_input_tokens"].as_u64().unwrap_or(0);
                let created = u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                self.usage.prompt_tokens = input + read + created;
                self.usage.cached_tokens = read;
                self.usage.completion_tokens = u["output_tokens"].as_u64().unwrap_or(0);
            }
            "content_block_start" => {
                let index = v["index"].as_u64().unwrap_or(0) as usize;
                let block = &v["content_block"];
                match block["type"].as_str() {
                    Some("tool_use") => {
                        let slot = self.tool_blocks.len();
                        self.tool_blocks.insert(index, slot);
                        out.push(StreamEvent::ToolCallStart {
                            index: slot,
                            id: block["id"].as_str().unwrap_or_default().to_owned(),
                            name: block["name"].as_str().unwrap_or_default().to_owned(),
                        });
                    }
                    Some("text") => {
                        if let Some(text) = block["text"].as_str()
                            && !text.is_empty()
                        {
                            out.push(StreamEvent::TextDelta(text.to_owned()));
                        }
                    }
                    _ => {}
                }
            }
            "content_block_delta" => {
                let index = v["index"].as_u64().unwrap_or(0) as usize;
                let delta = &v["delta"];
                match delta["type"].as_str() {
                    Some("text_delta") => {
                        if let Some(text) = delta["text"].as_str() {
                            out.push(StreamEvent::TextDelta(text.to_owned()));
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(text) = delta["thinking"].as_str() {
                            out.push(StreamEvent::ReasoningDelta(text.to_owned()));
                        }
                    }
                    Some("input_json_delta") => {
                        if let (Some(slot), Some(part)) =
                            (self.tool_blocks.get(&index), delta["partial_json"].as_str())
                            && !part.is_empty()
                        {
                            out.push(StreamEvent::ToolCallDelta {
                                index: *slot,
                                arguments_delta: part.to_owned(),
                            });
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(output) = v["usage"]["output_tokens"].as_u64() {
                    self.usage.completion_tokens = output;
                }
                if let Some(reason) = v["delta"]["stop_reason"].as_str() {
                    out.push(StreamEvent::Usage(self.usage));
                    out.push(StreamEvent::Stop(match reason {
                        "end_turn" | "stop_sequence" => StopReason::EndTurn,
                        "tool_use" => StopReason::ToolUse,
                        "max_tokens" => StopReason::MaxTokens,
                        _ => StopReason::Other,
                    }));
                }
            }
            "error" => {
                let err = &v["error"];
                let kind = err["type"].as_str().unwrap_or("error");
                let message = err["message"]
                    .as_str()
                    .unwrap_or("provider error")
                    .to_owned();
                return Err(match kind {
                    "overloaded_error" => LlmError::Http {
                        status: 529,
                        body: message,
                    },
                    "rate_limit_error" => LlmError::Http {
                        status: 429,
                        body: message,
                    },
                    "api_error" => LlmError::Http {
                        status: 500,
                        body: message,
                    },
                    _ => LlmError::Provider(format!("{kind}: {message}")),
                });
            }
            _ => {} // ping, content_block_stop, message_stop
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{SystemBlock, ToolCall};

    #[test]
    fn cache_control_on_marked_blocks_and_grouped_tool_results() {
        let req = ChatRequest {
            model: "m".into(),
            system: vec![
                SystemBlock {
                    text: "L1".into(),
                    cache: true,
                },
                SystemBlock {
                    text: "L2".into(),
                    cache: true,
                },
                SystemBlock {
                    text: "L3".into(),
                    cache: false,
                },
                SystemBlock {
                    text: "L4".into(),
                    cache: true,
                },
            ],
            messages: vec![
                Message::user("task"),
                Message::Assistant {
                    text: "reading".into(),
                    tool_calls: vec![
                        ToolCall {
                            id: "t1".into(),
                            name: "fs_read".into(),
                            arguments: "{\"path\":\"a\"}".into(),
                        },
                        ToolCall {
                            id: "t2".into(),
                            name: "fs_read".into(),
                            arguments: "{\"path\":\"b\"}".into(),
                        },
                    ],
                },
                Message::Tool {
                    tool_call_id: "t1".into(),
                    name: "fs_read".into(),
                    content: "A".into(),
                    is_error: false,
                },
                Message::Tool {
                    tool_call_id: "t2".into(),
                    name: "fs_read".into(),
                    content: "B".into(),
                    is_error: true,
                },
            ],
            tools: vec![],
            temperature: 0.1,
            max_tokens: 64,
        };
        let body = request_body(&req, "claude-sonnet-5", true);
        let system = body["system"].as_array().unwrap();
        let cached: Vec<bool> = system
            .iter()
            .map(|b| b.get("cache_control").is_some())
            .collect();
        assert_eq!(cached, vec![true, true, false, true]);
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[1]["content"][1]["type"], "tool_use");
        assert_eq!(msgs[1]["content"][1]["input"]["path"], "a");
        assert_eq!(msgs[2]["content"].as_array().unwrap().len(), 2);
        assert_eq!(msgs[2]["content"][1]["is_error"], true);
        let plain = request_body(&req, "claude-sonnet-5", false);
        assert!(plain["system"][0].get("cache_control").is_none());
    }

    #[test]
    fn parses_blocks_usage_and_stop() {
        let mut p = StreamParser::new();
        p.on_event("message_start", r#"{"type":"message_start","message":{"usage":{"input_tokens":200,"cache_read_input_tokens":3000,"cache_creation_input_tokens":0,"output_tokens":1}}}"#).unwrap();
        let ev = p.on_event("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}"#).unwrap();
        assert_eq!(ev, vec![StreamEvent::TextDelta("Hi".into())]);
        let ev = p.on_event("content_block_start", r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"fs_write","input":{}}}"#).unwrap();
        assert_eq!(
            ev,
            vec![StreamEvent::ToolCallStart {
                index: 0,
                id: "toolu_1".into(),
                name: "fs_write".into()
            }]
        );
        let ev = p.on_event("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}"#).unwrap();
        assert_eq!(ev.len(), 1);
        let ev = p.on_event("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":42}}"#).unwrap();
        assert_eq!(
            ev,
            vec![
                StreamEvent::Usage(Usage {
                    prompt_tokens: 3200,
                    cached_tokens: 3000,
                    completion_tokens: 42
                }),
                StreamEvent::Stop(StopReason::ToolUse)
            ]
        );
        let err = StreamParser::new()
            .on_event(
                "error",
                r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
            )
            .unwrap_err();
        assert!(err.is_retryable());
    }
}
