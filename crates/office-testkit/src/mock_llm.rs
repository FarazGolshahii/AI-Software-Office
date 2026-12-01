//! `MockLlmServer`: a scripted LLM provider on loopback (QA plan §1: "replaying scripted token
//! streams, tool calls, latency spikes, and HTTP failures in milliseconds").
//!
//! It speaks both wire formats the daemon uses, so tests exercise the real adapters:
//! - OpenAI-compatible `POST /v1/chat/completions` (SSE) and `GET /v1/models`;
//! - Anthropic `POST /v1/messages` (SSE) and `GET /v1/models`;
//! - Ollama `GET /api/tags`.
//!
//! Each request takes the first queued [`MockTurn`] whose [`Matcher`] accepts it (or the
//! default reply) and every request is recorded for assertions (TC-UI-03 checks prompts
//! byte for byte). A reply can be held until a number of requests have arrived
//! ([`MockReply::after_requests`]), which releases concurrent callers together.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use futures_util::StreamExt;
use office_llm::{ProviderConfig, Usage};
use office_protocol::ProviderKind;
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

/// Which requests a scripted turn answers.
#[derive(Debug, Clone, Default)]
pub struct Matcher {
    /// Exact model name as sent to the provider.
    pub model: Option<String>,
    /// Substring of the system prompt (e.g. `role key: QA_TESTER`).
    pub system_contains: Option<String>,
    /// Substring of the last user or tool message.
    pub last_message_contains: Option<String>,
    /// Substring anywhere in the request body.
    pub body_contains: Option<String>,
}

impl Matcher {
    pub fn any() -> Self {
        Self::default()
    }

    pub fn system(text: impl Into<String>) -> Self {
        Self {
            system_contains: Some(text.into()),
            ..Self::default()
        }
    }

    pub fn model(model: impl Into<String>) -> Self {
        Self {
            model: Some(model.into()),
            ..Self::default()
        }
    }

    pub fn and_last(mut self, text: impl Into<String>) -> Self {
        self.last_message_contains = Some(text.into());
        self
    }

    pub fn and_body(mut self, text: impl Into<String>) -> Self {
        self.body_contains = Some(text.into());
        self
    }

    fn accepts(&self, req: &RecordedRequest) -> bool {
        self.model.as_ref().is_none_or(|m| *m == req.model)
            && self
                .system_contains
                .as_ref()
                .is_none_or(|s| req.system.contains(s.as_str()))
            && self
                .last_message_contains
                .as_ref()
                .is_none_or(|s| req.last_message.contains(s.as_str()))
            && self
                .body_contains
                .as_ref()
                .is_none_or(|s| req.body.to_string().contains(s.as_str()))
    }
}

/// A scripted answer.
#[derive(Debug, Clone)]
pub struct MockReply {
    pub reasoning: String,
    pub text: String,
    /// Tool calls: name and arguments object.
    pub tool_calls: Vec<(String, Value)>,
    /// Reported usage; omitted from the stream when `None`.
    pub usage: Option<Usage>,
    /// Characters per streamed chunk.
    pub chunk_chars: usize,
    /// Pause between chunks.
    pub chunk_delay: Duration,
    /// Pause before the response starts (latency spike, first-byte timeout).
    pub first_byte_delay: Duration,
    /// Answer with this HTTP status instead (429, 502, 503, …).
    pub fail_status: Option<u16>,
    /// Send the first chunks, then an in-stream error.
    pub fail_mid_stream: bool,
    /// Start the stream and then never finish (cancellation tests).
    pub hang: bool,
    /// Hold the response until the server has recorded this many requests in all (0: answer
    /// at once). Callers held to the same count are answered together.
    pub after_requests: usize,
}

impl Default for MockReply {
    fn default() -> Self {
        Self {
            reasoning: String::new(),
            text: String::new(),
            tool_calls: Vec::new(),
            usage: Some(Usage {
                prompt_tokens: 1_000,
                cached_tokens: 0,
                completion_tokens: 100,
            }),
            chunk_chars: 24,
            chunk_delay: Duration::ZERO,
            first_byte_delay: Duration::ZERO,
            fail_status: None,
            fail_mid_stream: false,
            hang: false,
            after_requests: 0,
        }
    }
}

impl MockReply {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    pub fn tool(name: impl Into<String>, args: Value) -> Self {
        Self {
            tool_calls: vec![(name.into(), args)],
            ..Self::default()
        }
    }

    pub fn tools(calls: Vec<(String, Value)>) -> Self {
        Self {
            tool_calls: calls,
            ..Self::default()
        }
    }

    pub fn status(status: u16) -> Self {
        Self {
            fail_status: Some(status),
            ..Self::default()
        }
    }

    pub fn hanging() -> Self {
        Self {
            text: "thinking ".repeat(4),
            hang: true,
            ..Self::default()
        }
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    pub fn with_reasoning(mut self, text: impl Into<String>) -> Self {
        self.reasoning = text.into();
        self
    }

    pub fn with_usage(mut self, prompt: u64, cached: u64, completion: u64) -> Self {
        self.usage = Some(Usage {
            prompt_tokens: prompt,
            cached_tokens: cached,
            completion_tokens: completion,
        });
        self
    }

    pub fn without_usage(mut self) -> Self {
        self.usage = None;
        self
    }

    pub fn with_delay(mut self, first_byte: Duration, per_chunk: Duration) -> Self {
        self.first_byte_delay = first_byte;
        self.chunk_delay = per_chunk;
        self
    }

    pub fn with_chunks(mut self, chars: usize) -> Self {
        self.chunk_chars = chars.max(1);
        self
    }

    /// Holds the response until the server has seen `n` requests in all, so callers that race
    /// each other are answered together (lockstep tests).
    pub fn after_requests(mut self, n: usize) -> Self {
        self.after_requests = n;
        self
    }
}

/// A queued script entry.
#[derive(Debug, Clone)]
pub struct MockTurn {
    pub matcher: Matcher,
    pub reply: MockReply,
    /// How many requests this entry answers (0 = forever).
    pub times: u32,
}

impl MockTurn {
    pub fn new(matcher: Matcher, reply: MockReply) -> Self {
        Self {
            matcher,
            reply,
            times: 1,
        }
    }

    pub fn times(mut self, n: u32) -> Self {
        self.times = n;
        self
    }
}

/// A request as the server saw it.
#[derive(Debug, Clone)]
pub struct RecordedRequest {
    /// `openai` or `anthropic`.
    pub api: &'static str,
    pub model: String,
    pub system: String,
    pub last_message: String,
    pub tool_names: Vec<String>,
    pub body: Value,
    pub authorization: Option<String>,
}

#[derive(Default)]
struct MockState {
    script: Vec<MockTurn>,
    default_reply: Option<MockReply>,
    requests: Vec<RecordedRequest>,
    ollama_models: Vec<String>,
    /// How many requests have arrived, for replies held by `after_requests`.
    arrivals: watch::Sender<usize>,
}

/// The server. Dropping it stops serving.
pub struct MockLlmServer {
    addr: SocketAddr,
    state: Arc<Mutex<MockState>>,
    stop: CancellationToken,
}

impl MockLlmServer {
    /// Starts on `127.0.0.1` with a random port.
    pub async fn start() -> Self {
        let state = Arc::new(Mutex::new(MockState::default()));
        let app = Router::new()
            .route("/v1/chat/completions", post(openai_chat))
            .route("/v1/messages", post(anthropic_messages))
            .route("/v1/models", get(models))
            .route("/api/tags", get(ollama_tags))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind mock LLM server");
        let addr = listener.local_addr().expect("local addr");
        let stop = CancellationToken::new();
        let shutdown = stop.clone();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move { shutdown.cancelled().await })
                .await;
        });
        Self { addr, state, stop }
    }

    /// `http://127.0.0.1:<port>` (Anthropic and Ollama base).
    pub fn root_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// `http://127.0.0.1:<port>/v1` (OpenAI-compatible base).
    pub fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    /// An OpenAI-compatible provider serving every model id.
    pub fn provider(&self) -> ProviderConfig {
        ProviderConfig {
            id: "mock".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: self.base_url(),
            api_key: Some("mock-key".into()),
            models: vec!["*".into()],
        }
    }

    /// The same server as an Anthropic provider.
    pub fn anthropic_provider(&self) -> ProviderConfig {
        ProviderConfig {
            id: "mock-anthropic".into(),
            kind: ProviderKind::Anthropic,
            base_url: self.root_url(),
            api_key: Some("mock-key".into()),
            models: vec!["*".into()],
        }
    }

    /// The same server as Ollama.
    pub fn ollama_provider(&self) -> ProviderConfig {
        ProviderConfig {
            id: "mock-ollama".into(),
            kind: ProviderKind::Ollama,
            base_url: self.root_url(),
            api_key: None,
            models: vec!["*".into()],
        }
    }

    pub fn push(&self, turn: MockTurn) {
        self.state.lock().unwrap().script.push(turn);
    }

    /// Answer `matcher` with `reply` once.
    pub fn on(&self, matcher: Matcher, reply: MockReply) {
        self.push(MockTurn::new(matcher, reply));
    }

    /// Reply used when no scripted turn matches.
    pub fn set_default(&self, reply: Option<MockReply>) {
        self.state.lock().unwrap().default_reply = reply;
    }

    pub fn set_ollama_models(&self, models: &[&str]) {
        self.state.lock().unwrap().ollama_models = models.iter().map(|m| (*m).to_owned()).collect();
    }

    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.state.lock().unwrap().requests.clone()
    }

    pub fn request_count(&self) -> usize {
        self.state.lock().unwrap().requests.len()
    }

    /// Script entries not yet used.
    pub fn pending(&self) -> usize {
        self.state.lock().unwrap().script.len()
    }

    pub fn clear(&self) {
        let mut s = self.state.lock().unwrap();
        s.script.clear();
        s.requests.clear();
    }
}

impl Drop for MockLlmServer {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

fn take_reply(state: &Mutex<MockState>, recorded: RecordedRequest) -> Option<MockReply> {
    let mut s = state.lock().unwrap();
    let position = s.script.iter().position(|t| t.matcher.accepts(&recorded));
    let reply = match position {
        Some(i) => {
            let turn = &mut s.script[i];
            let reply = turn.reply.clone();
            if turn.times == 1 {
                s.script.remove(i);
            } else if turn.times > 1 {
                turn.times -= 1;
            }
            Some(reply)
        }
        None => s.default_reply.clone(),
    };
    s.requests.push(recorded);
    s.arrivals.send_replace(s.requests.len());
    reply
}

/// Waits until the server has recorded `n` requests ([`MockReply::after_requests`]).
async fn hold(state: &Mutex<MockState>, n: usize) {
    if n == 0 {
        return;
    }
    let mut arrivals = state.lock().unwrap().arrivals.subscribe();
    // The sender lives as long as the server, so this ends early only when it stops.
    let _ = arrivals.wait_for(|&count| count >= n).await;
}

fn no_script(api: &str) -> Response {
    let body = if api == "anthropic" {
        json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "MockLlmServer: no scripted reply matches" } })
    } else {
        json!({ "error": { "message": "MockLlmServer: no scripted reply matches", "code": 400 } })
    };
    (StatusCode::BAD_REQUEST, Json(body)).into_response()
}

fn failure(status: u16) -> Response {
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (
        code,
        Json(json!({ "error": { "message": format!("mock failure {status}"), "code": status } })),
    )
        .into_response()
}

fn chunks(text: &str, size: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(size.max(1))
        .map(|c| c.iter().collect())
        .collect()
}

fn sse_response(frames: Vec<String>, reply: &MockReply) -> Response {
    let first = reply.first_byte_delay;
    let per = reply.chunk_delay;
    let hang = reply.hang;
    let stream = futures_util::stream::iter(frames.into_iter().enumerate()).then(
        move |(i, frame)| async move {
            if i == 0 && !first.is_zero() {
                tokio::time::sleep(first).await;
            } else if i > 0 && !per.is_zero() {
                tokio::time::sleep(per).await;
            }
            Ok::<Bytes, std::io::Error>(Bytes::from(frame))
        },
    );
    let body = if hang {
        let tail = futures_util::stream::once(async {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            Ok::<Bytes, std::io::Error>(Bytes::new())
        });
        Body::from_stream(stream.chain(tail))
    } else {
        Body::from_stream(stream)
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(body)
        .unwrap()
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(|p| {
                p.get("text")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| p.get("content").map(text_of))
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

async fn openai_chat(
    State(state): State<Arc<Mutex<MockState>>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let system = messages
        .iter()
        .filter(|m| m["role"] == "system")
        .map(|m| text_of(&m["content"]))
        .collect::<Vec<_>>()
        .join("\n\n");
    let last_message = messages
        .iter()
        .rev()
        .find(|m| m["role"] == "user" || m["role"] == "tool")
        .map(|m| text_of(&m["content"]))
        .unwrap_or_default();
    let recorded = RecordedRequest {
        api: "openai",
        model: body["model"].as_str().unwrap_or_default().to_owned(),
        system,
        last_message,
        tool_names: body["tools"]
            .as_array()
            .map(|t| {
                t.iter()
                    .filter_map(|t| t["function"]["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        body: body.clone(),
        authorization: headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
    };
    let Some(reply) = take_reply(&state, recorded) else {
        return no_script("openai");
    };
    hold(&state, reply.after_requests).await;
    if let Some(status) = reply.fail_status {
        if !reply.first_byte_delay.is_zero() {
            tokio::time::sleep(reply.first_byte_delay).await;
        }
        return failure(status);
    }
    let mut frames = Vec::new();
    let data = |v: Value| format!("data: {v}\n\n");
    for part in chunks(&reply.reasoning, reply.chunk_chars) {
        frames.push(data(
            json!({ "choices": [{ "index": 0, "delta": { "reasoning": part } }] }),
        ));
    }
    for part in chunks(&reply.text, reply.chunk_chars) {
        frames.push(data(
            json!({ "choices": [{ "index": 0, "delta": { "content": part } }] }),
        ));
    }
    if reply.fail_mid_stream {
        frames.push(data(
            json!({ "error": { "message": "upstream dropped", "code": 502 } }),
        ));
        return sse_response(frames, &reply);
    }
    for (i, (name, args)) in reply.tool_calls.iter().enumerate() {
        let arguments = args.to_string();
        let mut parts = chunks(&arguments, reply.chunk_chars).into_iter();
        let first = parts.next().unwrap_or_default();
        frames.push(data(
            json!({ "choices": [{ "index": 0, "delta": { "tool_calls": [{
            "index": i, "id": format!("call_{i}_{}", name), "type": "function",
            "function": { "name": name, "arguments": first } }] } }] }),
        ));
        for part in parts {
            frames.push(data(
                json!({ "choices": [{ "index": 0, "delta": { "tool_calls": [{
                "index": i, "function": { "arguments": part } }] } }] }),
            ));
        }
    }
    let finish = if reply.tool_calls.is_empty() {
        "stop"
    } else {
        "tool_calls"
    };
    if !reply.hang {
        frames.push(data(
            json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": finish }] }),
        ));
        if let Some(u) = reply.usage {
            frames.push(data(json!({ "choices": [], "usage": {
                "prompt_tokens": u.prompt_tokens, "completion_tokens": u.completion_tokens,
                "prompt_tokens_details": { "cached_tokens": u.cached_tokens } } })));
        }
        frames.push("data: [DONE]\n\n".to_owned());
    }
    sse_response(frames, &reply)
}

async fn anthropic_messages(
    State(state): State<Arc<Mutex<MockState>>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let system = text_of(&body["system"]);
    let last_message = body["messages"]
        .as_array()
        .and_then(|m| m.iter().rev().find(|m| m["role"] == "user"))
        .map(|m| text_of(&m["content"]))
        .unwrap_or_default();
    let recorded = RecordedRequest {
        api: "anthropic",
        model: body["model"].as_str().unwrap_or_default().to_owned(),
        system,
        last_message,
        tool_names: body["tools"]
            .as_array()
            .map(|t| {
                t.iter()
                    .filter_map(|t| t["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        body: body.clone(),
        authorization: headers
            .get("x-api-key")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
    };
    let Some(reply) = take_reply(&state, recorded) else {
        return no_script("anthropic");
    };
    hold(&state, reply.after_requests).await;
    if let Some(status) = reply.fail_status {
        return failure(status);
    }
    let usage = reply.usage.unwrap_or_default();
    let ev = |name: &str, v: Value| format!("event: {name}\ndata: {v}\n\n");
    let mut frames = vec![ev(
        "message_start",
        json!({ "type": "message_start", "message": { "id": "msg_mock", "type": "message", "role": "assistant",
            "usage": { "input_tokens": usage.prompt_tokens - usage.cached_tokens,
                       "cache_read_input_tokens": usage.cached_tokens, "cache_creation_input_tokens": 0, "output_tokens": 1 } } }),
    )];
    let mut index = 0;
    if !reply.reasoning.is_empty() {
        frames.push(ev("content_block_start", json!({ "type": "content_block_start", "index": index, "content_block": { "type": "thinking", "thinking": "" } })));
        for part in chunks(&reply.reasoning, reply.chunk_chars) {
            frames.push(ev("content_block_delta", json!({ "type": "content_block_delta", "index": index, "delta": { "type": "thinking_delta", "thinking": part } })));
        }
        frames.push(ev(
            "content_block_stop",
            json!({ "type": "content_block_stop", "index": index }),
        ));
        index += 1;
    }
    if !reply.text.is_empty() {
        frames.push(ev("content_block_start", json!({ "type": "content_block_start", "index": index, "content_block": { "type": "text", "text": "" } })));
        for part in chunks(&reply.text, reply.chunk_chars) {
            frames.push(ev("content_block_delta", json!({ "type": "content_block_delta", "index": index, "delta": { "type": "text_delta", "text": part } })));
        }
        frames.push(ev(
            "content_block_stop",
            json!({ "type": "content_block_stop", "index": index }),
        ));
        index += 1;
    }
    if reply.fail_mid_stream {
        frames.push(ev("error", json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } })));
        return sse_response(frames, &reply);
    }
    for (i, (name, args)) in reply.tool_calls.iter().enumerate() {
        frames.push(ev("content_block_start", json!({ "type": "content_block_start", "index": index,
            "content_block": { "type": "tool_use", "id": format!("toolu_{i}"), "name": name, "input": {} } })));
        for part in chunks(&args.to_string(), reply.chunk_chars) {
            frames.push(ev("content_block_delta", json!({ "type": "content_block_delta", "index": index, "delta": { "type": "input_json_delta", "partial_json": part } })));
        }
        frames.push(ev(
            "content_block_stop",
            json!({ "type": "content_block_stop", "index": index }),
        ));
        index += 1;
    }
    if !reply.hang {
        let stop = if reply.tool_calls.is_empty() {
            "end_turn"
        } else {
            "tool_use"
        };
        frames.push(ev("message_delta", json!({ "type": "message_delta", "delta": { "stop_reason": stop }, "usage": { "output_tokens": usage.completion_tokens } })));
        frames.push(ev("message_stop", json!({ "type": "message_stop" })));
    }
    sse_response(frames, &reply)
}

async fn models() -> Json<Value> {
    Json(json!({ "object": "list", "data": [
        { "id": "mock/fast", "object": "model" },
        { "id": "mock/smart", "object": "model" }
    ] }))
}

async fn ollama_tags(State(state): State<Arc<Mutex<MockState>>>) -> Json<Value> {
    let models = state.lock().unwrap().ollama_models.clone();
    Json(json!({ "models": models.iter().map(|m| json!({ "name": m })).collect::<Vec<_>>() }))
}
