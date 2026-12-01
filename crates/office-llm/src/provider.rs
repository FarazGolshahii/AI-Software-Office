//! Provider adapters over HTTP and the registry that maps model ids to providers.

use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use eventsource_stream::Eventsource;
use futures_util::{Stream, StreamExt};
use office_protocol::ProviderKind;
use serde_json::Value;

use crate::types::{ChatRequest, LlmError, StreamEvent};
use crate::{anthropic, openai};

/// A boxed stream of provider events.
pub type EventStream = Pin<Box<dyn Stream<Item = Result<StreamEvent, LlmError>> + Send>>;

/// A configured provider with its secret resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderConfig {
    pub id: String,
    pub kind: ProviderKind,
    /// `https://openrouter.ai/api/v1`, `https://api.anthropic.com`, `http://localhost:11434`, …
    pub base_url: String,
    pub api_key: Option<String>,
    /// Models this provider serves; `*` serves any model id.
    pub models: Vec<String>,
}

impl ProviderConfig {
    /// Default endpoint per provider kind.
    pub fn default_base_url(kind: ProviderKind) -> &'static str {
        match kind {
            ProviderKind::OpenRouter => "https://openrouter.ai/api/v1",
            ProviderKind::Anthropic => "https://api.anthropic.com",
            ProviderKind::OpenAiCompatible => "https://api.openai.com/v1",
            ProviderKind::Ollama => "http://localhost:11434",
        }
    }

    /// The model name this provider expects for a configured model id.
    pub fn provider_model(&self, model: &str) -> String {
        let model = model
            .strip_prefix(&format!("{}:", self.id))
            .unwrap_or(model);
        match self.kind {
            ProviderKind::OpenRouter => model.to_owned(),
            ProviderKind::Anthropic => model.strip_prefix("anthropic/").unwrap_or(model).to_owned(),
            ProviderKind::Ollama => model.strip_prefix("ollama/").unwrap_or(model).to_owned(),
            ProviderKind::OpenAiCompatible => {
                model.strip_prefix("openai/").unwrap_or(model).to_owned()
            }
        }
    }

    fn serves(&self, model: &str) -> bool {
        if model.starts_with(&format!("{}:", self.id)) {
            return true;
        }
        if self.models.iter().any(|m| m == "*" || m == model) {
            return true;
        }
        match self.kind {
            ProviderKind::Ollama => model.starts_with("ollama/"),
            ProviderKind::Anthropic => {
                model.starts_with("claude") || model.starts_with("anthropic/")
            }
            ProviderKind::OpenRouter => model.contains('/'),
            ProviderKind::OpenAiCompatible => false,
        }
    }

    /// Calls to this provider cost nothing (local inference).
    pub fn is_free(&self) -> bool {
        self.kind == ProviderKind::Ollama
    }
}

/// Opens streams against configured providers.
#[derive(Clone)]
pub struct ProviderRegistry {
    http: reqwest::Client,
    providers: Arc<Vec<ProviderConfig>>,
}

impl ProviderRegistry {
    pub fn new(providers: Vec<ProviderConfig>) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .pool_idle_timeout(Duration::from_secs(90))
            .user_agent(concat!("virtual-ai-office/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            providers: Arc::new(providers),
        }
    }

    pub fn providers(&self) -> &[ProviderConfig] {
        &self.providers
    }

    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }

    /// The provider for a model id: an explicit `provider_id:` prefix, an exact or `*` listing,
    /// then the kind's naming rules, in configuration order (Anthropic models prefer a direct
    /// Anthropic provider over OpenRouter so `cache_control` applies).
    pub fn resolve(&self, model: &str) -> Option<&ProviderConfig> {
        if let Some((prefix, _)) = model.split_once(':')
            && let Some(p) = self.providers.iter().find(|p| p.id == prefix)
        {
            return Some(p);
        }
        if let Some(p) = self
            .providers
            .iter()
            .find(|p| p.models.iter().any(|m| m == model))
        {
            return Some(p);
        }
        let preferred = if model.starts_with("ollama/") {
            Some(ProviderKind::Ollama)
        } else if model.starts_with("anthropic/") || model.starts_with("claude") {
            Some(ProviderKind::Anthropic)
        } else {
            None
        };
        if let Some(kind) = preferred
            && let Some(p) = self.providers.iter().find(|p| p.kind == kind)
        {
            return Some(p);
        }
        self.providers.iter().find(|p| p.serves(model))
    }

    /// Opens a stream for `req` against the provider that serves `req.model`.
    pub async fn open_stream(
        &self,
        req: &ChatRequest,
        use_cache: bool,
    ) -> Result<EventStream, LlmError> {
        let provider = self
            .resolve(&req.model)
            .ok_or_else(|| LlmError::Config(format!("no provider serves model `{}`", req.model)))?
            .clone();
        let model = provider.provider_model(&req.model);
        match provider.kind {
            ProviderKind::Anthropic => {
                let body = anthropic::request_body(req, &model, use_cache);
                let url = format!("{}/v1/messages", provider.base_url.trim_end_matches('/'));
                let mut request = self
                    .http
                    .post(url)
                    .header("anthropic-version", anthropic::API_VERSION)
                    .json(&body);
                if let Some(key) = &provider.api_key {
                    request = request.header("x-api-key", key);
                }
                let response = send(request).await?;
                Ok(anthropic_events(response.bytes_stream()))
            }
            ProviderKind::OpenRouter | ProviderKind::OpenAiCompatible | ProviderKind::Ollama => {
                let body = openai::request_body(req, &model);
                let base = provider.base_url.trim_end_matches('/');
                let url = if provider.kind == ProviderKind::Ollama && !base.ends_with("/v1") {
                    format!("{base}/v1/chat/completions")
                } else {
                    format!("{base}/chat/completions")
                };
                let mut request = self.http.post(url).json(&body);
                if let Some(key) = &provider.api_key {
                    request = request.bearer_auth(key);
                }
                if provider.kind == ProviderKind::OpenRouter {
                    request = request.header("X-Title", "Virtual AI Software Office");
                }
                let response = send(request).await?;
                Ok(openai_events(response.bytes_stream()))
            }
        }
    }

    /// Checks a provider and lists its models (Onboarding step 1, `TestProvider`).
    pub async fn test(&self, provider: &ProviderConfig) -> Result<(f64, Vec<String>), LlmError> {
        let started = Instant::now();
        let base = provider.base_url.trim_end_matches('/');
        let request = match provider.kind {
            ProviderKind::Ollama => self.http.get(format!("{base}/api/tags")),
            ProviderKind::Anthropic => {
                let mut r = self
                    .http
                    .get(format!("{base}/v1/models"))
                    .header("anthropic-version", anthropic::API_VERSION);
                if let Some(key) = &provider.api_key {
                    r = r.header("x-api-key", key);
                }
                r
            }
            _ => {
                let mut r = self.http.get(format!("{base}/models"));
                if let Some(key) = &provider.api_key {
                    r = r.bearer_auth(key);
                }
                r
            }
        };
        let response = send(request.timeout(Duration::from_secs(15))).await?;
        let body: Value = response
            .json()
            .await
            .map_err(|e| LlmError::Decode(e.to_string()))?;
        let models = match provider.kind {
            ProviderKind::Ollama => body["models"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|m| m["name"].as_str().map(|n| format!("ollama/{n}")))
                        .collect()
                })
                .unwrap_or_default(),
            _ => body["data"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|m| m["id"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
        };
        Ok((started.elapsed().as_secs_f64() * 1e3, models))
    }
}

async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response, LlmError> {
    let response = request.send().await.map_err(|e| {
        if e.is_timeout() {
            LlmError::Network(format!("timeout: {e}"))
        } else {
            LlmError::Network(e.to_string())
        }
    })?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let body: String = body.chars().take(2_000).collect();
    Err(LlmError::Http {
        status: status.as_u16(),
        body,
    })
}

/// Turns a chat-completions SSE byte stream into events.
pub fn openai_events<S, E>(bytes: S) -> EventStream
where
    S: Stream<Item = Result<Bytes, E>> + Send + 'static,
    E: std::error::Error + Send + Sync + 'static,
{
    let mut parser = openai::StreamParser::new();
    Box::pin(bytes.eventsource().flat_map(move |item| {
        let out: Vec<Result<StreamEvent, LlmError>> = match item {
            Ok(event) => match parser.on_data(&event.data) {
                Ok(events) => events.into_iter().map(Ok).collect(),
                Err(e) => vec![Err(e)],
            },
            Err(e) => vec![Err(LlmError::Network(e.to_string()))],
        };
        futures_util::stream::iter(out)
    }))
}

/// Turns an Anthropic SSE byte stream into events.
pub fn anthropic_events<S, E>(bytes: S) -> EventStream
where
    S: Stream<Item = Result<Bytes, E>> + Send + 'static,
    E: std::error::Error + Send + Sync + 'static,
{
    let mut parser = anthropic::StreamParser::new();
    Box::pin(bytes.eventsource().flat_map(move |item| {
        let out: Vec<Result<StreamEvent, LlmError>> = match item {
            Ok(event) => match parser.on_event(&event.event, &event.data) {
                Ok(events) => events.into_iter().map(Ok).collect(),
                Err(e) => vec![Err(e)],
            },
            Err(e) => vec![Err(LlmError::Network(e.to_string()))],
        };
        futures_util::stream::iter(out)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(id: &str, kind: ProviderKind, models: &[&str]) -> ProviderConfig {
        ProviderConfig {
            id: id.into(),
            kind,
            base_url: ProviderConfig::default_base_url(kind).into(),
            api_key: None,
            models: models.iter().map(|m| (*m).to_owned()).collect(),
        }
    }

    #[test]
    fn resolves_models_to_providers() {
        let reg = ProviderRegistry::new(vec![
            cfg("openrouter", ProviderKind::OpenRouter, &[]),
            cfg("anthropic", ProviderKind::Anthropic, &[]),
            cfg("ollama", ProviderKind::Ollama, &[]),
        ]);
        assert_eq!(
            reg.resolve("deepseek/deepseek-v4").unwrap().id,
            "openrouter"
        );
        assert_eq!(
            reg.resolve("anthropic/claude-sonnet-5").unwrap().id,
            "anthropic"
        );
        assert_eq!(reg.resolve("ollama/qwen3:8b").unwrap().id, "ollama");
        assert_eq!(
            reg.resolve("openrouter:anthropic/claude-sonnet-5")
                .unwrap()
                .id,
            "openrouter"
        );
        let anthropic = reg.resolve("anthropic/claude-sonnet-5").unwrap();
        assert_eq!(
            anthropic.provider_model("anthropic/claude-sonnet-5"),
            "claude-sonnet-5"
        );
        let only_mock =
            ProviderRegistry::new(vec![cfg("mock", ProviderKind::OpenAiCompatible, &["*"])]);
        assert_eq!(only_mock.resolve("anything/at-all").unwrap().id, "mock");
        assert!(ProviderRegistry::new(vec![]).resolve("x").is_none());
    }

    #[tokio::test]
    async fn sse_bytes_split_anywhere_still_parse() {
        // A recorded OpenRouter stream, delivered in awkward 7-byte pieces.
        let recorded = concat!(
            ": OPENROUTER PROCESSING\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"world\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":2}}\n\n",
            "data: [DONE]\n\n"
        );
        let chunks: Vec<Result<Bytes, std::io::Error>> = recorded
            .as_bytes()
            .chunks(7)
            .map(|c| Ok(Bytes::copy_from_slice(c)))
            .collect();
        let events: Vec<_> = openai_events(futures_util::stream::iter(chunks))
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .map(Result::unwrap)
            .collect();
        let text: String = events
            .iter()
            .filter_map(|e| match e {
                StreamEvent::TextDelta(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Hello world");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, StreamEvent::Usage(u) if u.prompt_tokens == 12))
        );
    }
}
