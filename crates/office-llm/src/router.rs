//! Retries, backoff with jitter, fallback models, first-byte timeout and cancellation
//! (security spec §6.1, plan P1.4).

use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use tokio_util::sync::CancellationToken;

use crate::provider::ProviderRegistry;
use crate::types::{ChatRequest, Completion, LlmError, StopReason, StreamEvent, ToolCall, Usage};

/// When and how to retry.
#[derive(Debug, Clone, PartialEq)]
pub struct RetryPolicy {
    /// Delay before each retry: 1 s, 2 s, 4 s by default.
    pub backoff: Vec<Duration>,
    /// Up to this fraction of each delay is added at random.
    pub jitter: f64,
    /// Time allowed until the first stream event (30 s).
    pub first_byte_timeout: Duration,
    /// A stream silent for this long is treated as dropped.
    pub idle_timeout: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            backoff: vec![
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4),
            ],
            jitter: 0.25,
            first_byte_timeout: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(120),
        }
    }
}

impl RetryPolicy {
    /// Millisecond-scale delays for tests and the mock scenario.
    pub fn fast() -> Self {
        Self {
            backoff: vec![
                Duration::from_millis(5),
                Duration::from_millis(10),
                Duration::from_millis(20),
            ],
            jitter: 0.0,
            first_byte_timeout: Duration::from_secs(5),
            idle_timeout: Duration::from_secs(10),
        }
    }
}

/// Something the router did that the Scrum Master reports (Info alert "used the fallback").
#[derive(Debug, Clone, PartialEq)]
pub enum RouterNotice {
    Retrying {
        model: String,
        attempt: u32,
        delay_ms: u64,
        error: String,
    },
    FallingBack {
        from: String,
        to: String,
        error: String,
    },
}

/// Streaming LLM client over the configured providers.
pub struct LlmClient {
    registry: RwLock<ProviderRegistry>,
    policy: RwLock<RetryPolicy>,
}

impl LlmClient {
    pub fn new(registry: ProviderRegistry, policy: RetryPolicy) -> Arc<Self> {
        Arc::new(Self {
            registry: RwLock::new(registry),
            policy: RwLock::new(policy),
        })
    }

    /// Replaces the providers (a key was saved or a provider tested).
    pub fn set_registry(&self, registry: ProviderRegistry) {
        if let Ok(mut r) = self.registry.write() {
            *r = registry;
        }
    }

    pub fn registry(&self) -> ProviderRegistry {
        self.registry
            .read()
            .map(|r| r.clone())
            .unwrap_or_else(|_| ProviderRegistry::new(Vec::new()))
    }

    pub fn set_policy(&self, policy: RetryPolicy) {
        if let Ok(mut p) = self.policy.write() {
            *p = policy;
        }
    }

    pub fn policy(&self) -> RetryPolicy {
        self.policy.read().map(|p| p.clone()).unwrap_or_default()
    }

    /// Streams `req` (primary model), retrying with backoff on 429/502/503, then the fallback.
    /// Every event is passed to `on_event` as it arrives. Cancelling `cancel` returns
    /// [`LlmError::Cancelled`] at once and drops the HTTP stream.
    pub async fn complete(
        &self,
        req: &ChatRequest,
        fallback: Option<&str>,
        use_cache: bool,
        cancel: &CancellationToken,
        on_event: &mut (dyn FnMut(&StreamEvent) + Send),
        on_notice: &mut (dyn FnMut(RouterNotice) + Send),
    ) -> Result<Completion, LlmError> {
        let registry = self.registry();
        let policy = self.policy();
        let mut models = vec![(req.model.clone(), false)];
        if let Some(f) = fallback.filter(|f| !f.is_empty() && *f != req.model) {
            models.push((f.to_owned(), true));
        }
        let mut retries = 0u32;
        let mut last_error = LlmError::Config("no attempt made".into());
        for (model, is_fallback) in models {
            if is_fallback {
                on_notice(RouterNotice::FallingBack {
                    from: req.model.clone(),
                    to: model.clone(),
                    error: last_error.to_string(),
                });
            }
            let mut attempt_req = req.clone();
            attempt_req.model = model.clone();
            for attempt in 0..=policy.backoff.len() {
                if cancel.is_cancelled() {
                    return Err(LlmError::Cancelled);
                }
                match attempt_once(
                    &registry,
                    &policy,
                    &attempt_req,
                    use_cache,
                    cancel,
                    on_event,
                )
                .await
                {
                    Ok(mut completion) => {
                        completion.model = model.clone();
                        completion.is_fallback = is_fallback;
                        completion.retries = retries;
                        return Ok(completion);
                    }
                    Err(LlmError::Cancelled) => return Err(LlmError::Cancelled),
                    Err(e) if e.is_retryable() => {
                        retries += 1;
                        last_error = e.clone();
                        let Some(base) = policy.backoff.get(attempt) else {
                            break;
                        };
                        let delay = with_jitter(*base, policy.jitter);
                        on_notice(RouterNotice::Retrying {
                            model: model.clone(),
                            attempt: attempt as u32 + 1,
                            delay_ms: delay.as_millis() as u64,
                            error: e.to_string(),
                        });
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return Err(LlmError::Cancelled),
                            _ = tokio::time::sleep(delay) => {}
                        }
                    }
                    Err(e) => {
                        // Auth, bad request or no provider: retrying the same model cannot help.
                        last_error = e;
                        retries += 1;
                        break;
                    }
                }
            }
        }
        Err(LlmError::Exhausted(last_error.to_string()))
    }
}

async fn attempt_once(
    registry: &ProviderRegistry,
    policy: &RetryPolicy,
    req: &ChatRequest,
    use_cache: bool,
    cancel: &CancellationToken,
    on_event: &mut (dyn FnMut(&StreamEvent) + Send),
) -> Result<Completion, LlmError> {
    let started = Instant::now();
    let deadline = started + policy.first_byte_timeout;
    let first_byte_ms = policy.first_byte_timeout.as_millis() as u64;
    let mut stream = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(LlmError::Cancelled),
        opened = tokio::time::timeout_at(deadline.into(), registry.open_stream(req, use_cache)) => {
            opened.map_err(|_| LlmError::FirstByteTimeout(first_byte_ms))??
        }
    };
    let mut asm = Assembler::default();
    let mut first_event_ms = None;
    loop {
        let next = async {
            match first_event_ms {
                None => tokio::time::timeout_at(deadline.into(), stream.next())
                    .await
                    .map_err(|_| LlmError::FirstByteTimeout(first_byte_ms)),
                Some(_) => tokio::time::timeout(policy.idle_timeout, stream.next())
                    .await
                    .map_err(|_| LlmError::Network("stream stalled".into())),
            }
        };
        let item = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LlmError::Cancelled),
            item = next => item?,
        };
        match item {
            None => break,
            Some(Ok(event)) => {
                first_event_ms.get_or_insert_with(|| started.elapsed().as_millis() as u64);
                asm.apply(&event);
                on_event(&event);
            }
            Some(Err(e)) => return Err(e),
        }
    }
    if first_event_ms.is_none() {
        return Err(LlmError::Network("empty stream".into()));
    }
    let mut completion = asm.finish(req);
    completion.first_event_ms = first_event_ms.unwrap_or(0);
    Ok(completion)
}

/// Builds a [`Completion`] from stream events.
#[derive(Debug, Default)]
pub struct Assembler {
    text: String,
    reasoning: String,
    calls: Vec<ToolCall>,
    slots: Vec<usize>,
    usage: Option<Usage>,
    stop: Option<StopReason>,
}

impl Assembler {
    pub fn apply(&mut self, event: &StreamEvent) {
        match event {
            StreamEvent::TextDelta(t) => self.text.push_str(t),
            StreamEvent::ReasoningDelta(t) => self.reasoning.push_str(t),
            StreamEvent::ToolCallStart { index, id, name } => {
                self.slots.push(*index);
                self.calls.push(ToolCall {
                    id: id.clone(),
                    name: name.clone(),
                    arguments: String::new(),
                });
            }
            StreamEvent::ToolCallDelta {
                index,
                arguments_delta,
            } => {
                if let Some(pos) = self.slots.iter().position(|s| s == index) {
                    self.calls[pos].arguments.push_str(arguments_delta);
                }
            }
            StreamEvent::Usage(u) => {
                let merged = self.usage.get_or_insert_with(Usage::default);
                merged.prompt_tokens = merged.prompt_tokens.max(u.prompt_tokens);
                merged.cached_tokens = merged.cached_tokens.max(u.cached_tokens);
                merged.completion_tokens = merged.completion_tokens.max(u.completion_tokens);
            }
            StreamEvent::Stop(s) => self.stop = Some(*s),
        }
    }

    /// Finishes the call. Providers that report no usage get an estimate (4 characters per token).
    pub fn finish(self, req: &ChatRequest) -> Completion {
        let usage = self.usage.unwrap_or_else(|| {
            let prompt_chars: usize = req.system.iter().map(|b| b.text.len()).sum::<usize>()
                + req.messages.iter().map(|m| m.approx_chars()).sum::<usize>();
            let out_chars = self.text.len()
                + self.reasoning.len()
                + self
                    .calls
                    .iter()
                    .map(|c| c.arguments.len() + c.name.len())
                    .sum::<usize>();
            Usage {
                prompt_tokens: (prompt_chars / 4) as u64,
                cached_tokens: 0,
                completion_tokens: (out_chars / 4).max(1) as u64,
            }
        });
        let stop = self.stop.unwrap_or(if self.calls.is_empty() {
            StopReason::EndTurn
        } else {
            StopReason::ToolUse
        });
        Completion {
            text: self.text,
            reasoning: self.reasoning,
            tool_calls: self.calls,
            usage,
            stop,
            model: req.model.clone(),
            is_fallback: false,
            retries: 0,
            first_event_ms: 0,
        }
    }
}

fn with_jitter(base: Duration, jitter: f64) -> Duration {
    if jitter <= 0.0 {
        return base;
    }
    let mut bytes = [0u8; 8];
    let r = if getrandom::fill(&mut bytes).is_ok() {
        (u64::from_le_bytes(bytes) >> 11) as f64 / (1u64 << 53) as f64
    } else {
        0.5
    };
    base.mul_f64(1.0 + jitter * r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembler_joins_deltas_and_estimates_usage() {
        let mut a = Assembler::default();
        a.apply(&StreamEvent::TextDelta("Hel".into()));
        a.apply(&StreamEvent::TextDelta("lo".into()));
        a.apply(&StreamEvent::ToolCallStart {
            index: 3,
            id: "c".into(),
            name: "fs_write".into(),
        });
        a.apply(&StreamEvent::ToolCallDelta {
            index: 3,
            arguments_delta: "{\"path\":".into(),
        });
        a.apply(&StreamEvent::ToolCallDelta {
            index: 3,
            arguments_delta: "\"a\"}".into(),
        });
        let req = ChatRequest {
            model: "m".into(),
            system: vec![],
            messages: vec![crate::types::Message::user("x".repeat(400))],
            tools: vec![],
            temperature: 0.0,
            max_tokens: 10,
        };
        let c = a.finish(&req);
        assert_eq!(c.text, "Hello");
        assert_eq!(c.tool_calls[0].arguments, "{\"path\":\"a\"}");
        assert_eq!(c.stop, StopReason::ToolUse);
        assert_eq!(c.usage.prompt_tokens, 100);
    }

    #[test]
    fn jitter_stays_in_range() {
        let base = Duration::from_millis(1000);
        for _ in 0..50 {
            let d = with_jitter(base, 0.25);
            assert!(d >= base && d <= base.mul_f64(1.25));
        }
        assert_eq!(with_jitter(base, 0.0), base);
    }
}
