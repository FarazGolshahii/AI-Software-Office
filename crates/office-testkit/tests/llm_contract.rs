//! P1.4 adapter contract tests against `MockLlmServer` over real HTTP: the OpenAI-compatible,
//! Anthropic and Ollama adapters, retries with backoff, failover to the fallback model
//! (the unit half of CHAOS-02), the first-byte timeout and cancellation within 25 ms.

use std::time::{Duration, Instant};

use office_llm::*;
use office_testkit::{Matcher, MockLlmServer, MockReply, MockTurn};
use serde_json::json;
use tokio_util::sync::CancellationToken;

fn request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.into(),
        system: vec![
            SystemBlock {
                text: "LAYER 1 protocol envelope".into(),
                cache: true,
            },
            SystemBlock {
                text: "LAYER 2 You are Kai. role key: FRONTEND_DEV".into(),
                cache: true,
            },
            SystemBlock {
                text: "LAYER 3 roster".into(),
                cache: false,
            },
            SystemBlock {
                text: "LAYER 4 pinned docs".into(),
                cache: true,
            },
        ],
        messages: vec![Message::user("Build the task board.")],
        tools: vec![ToolSpec {
            name: "fs_write".into(),
            description: "Write a file".into(),
            parameters: json!({ "type": "object", "properties": { "path": { "type": "string" } } }),
        }],
        temperature: 0.2,
        max_tokens: 512,
    }
}

async fn run(
    client: &LlmClient,
    req: &ChatRequest,
    fallback: Option<&str>,
) -> (
    Result<Completion, LlmError>,
    Vec<StreamEvent>,
    Vec<RouterNotice>,
) {
    let cancel = CancellationToken::new();
    let mut events = Vec::new();
    let mut notices = Vec::new();
    let result = client
        .complete(
            req,
            fallback,
            true,
            &cancel,
            &mut |e| events.push(e.clone()),
            &mut |n| notices.push(n),
        )
        .await;
    (result, events, notices)
}

#[tokio::test]
async fn openai_compatible_streams_text_tools_and_usage() {
    let mock = MockLlmServer::start().await;
    mock.on(
        Matcher::system("role key: FRONTEND_DEV"),
        MockReply::tool(
            "fs_write",
            json!({ "path": "src/board.tsx", "content": "export const Board = () => null;\n" }),
        )
        .with_text("Writing the board component.")
        .with_reasoning("Columns first.")
        .with_usage(24_180, 16_500, 1_240)
        .with_chunks(5),
    );
    let client = LlmClient::new(
        ProviderRegistry::new(vec![mock.provider()]),
        RetryPolicy::fast(),
    );
    let (result, events, notices) = run(&client, &request("deepseek/deepseek-v4"), None).await;
    let c = result.unwrap();
    assert_eq!(c.text, "Writing the board component.");
    assert_eq!(c.reasoning, "Columns first.");
    assert_eq!(c.tool_calls.len(), 1);
    assert_eq!(c.tool_calls[0].name, "fs_write");
    let args = c.tool_calls[0].parse_arguments().unwrap();
    assert_eq!(args["path"], "src/board.tsx");
    assert_eq!(c.stop, StopReason::ToolUse);
    assert_eq!(c.usage.cached_tokens, 16_500);
    assert!(!c.is_fallback);
    assert!(notices.is_empty());
    // Small chunks arrive as many deltas.
    let deltas = events
        .iter()
        .filter(|e| matches!(e, StreamEvent::TextDelta(_)))
        .count();
    assert!(deltas >= 5, "{deltas}");

    let recorded = mock.requests();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].api, "openai");
    assert_eq!(
        recorded[0].authorization.as_deref(),
        Some("Bearer mock-key")
    );
    assert!(
        recorded[0]
            .system
            .starts_with("LAYER 1 protocol envelope\n\nLAYER 2")
    );
    assert_eq!(recorded[0].tool_names, vec!["fs_write".to_owned()]);
    assert_eq!(recorded[0].body["stream"], true);

    // Pricing over the reported usage (golden ledger: $0.012).
    let table = PricingTable::new([office_protocol::ModelPrice {
        model_id: "deepseek/deepseek-v4".into(),
        provider_kind: office_protocol::ProviderKind::OpenRouter,
        input_per_mtok: 0.5,
        cached_input_per_mtok: 0.05,
        output_per_mtok: 5.8,
        updated_at: 0,
        source: office_protocol::RuleSource::Seed,
    }]);
    assert_eq!(
        format!("{:.3}", table.cost(&c.model, c.usage, false).usd),
        "0.012"
    );
}

#[tokio::test]
async fn anthropic_adapter_sends_cache_control_and_parses_tool_use() {
    let mock = MockLlmServer::start().await;
    mock.on(
        Matcher::model("claude-sonnet-5"),
        MockReply::tool(
            "fs_write",
            json!({ "path": "docs/ARCHITECTURE.md", "content": "# Architecture" }),
        )
        .with_text("Drafting.")
        .with_usage(31_900, 27_300, 2_050),
    );
    let client = LlmClient::new(
        ProviderRegistry::new(vec![mock.anthropic_provider()]),
        RetryPolicy::fast(),
    );
    let (result, _, _) = run(&client, &request("anthropic/claude-sonnet-5"), None).await;
    let c = result.unwrap();
    assert_eq!(c.tool_calls[0].name, "fs_write");
    assert_eq!(
        c.tool_calls[0].parse_arguments().unwrap()["path"],
        "docs/ARCHITECTURE.md"
    );
    assert_eq!(c.usage.prompt_tokens, 31_900);
    assert_eq!(c.usage.cached_tokens, 27_300);
    assert_eq!(c.usage.completion_tokens, 2_050);

    let req = &mock.requests()[0];
    assert_eq!(req.api, "anthropic");
    assert_eq!(req.authorization.as_deref(), Some("mock-key"));
    let system = req.body["system"].as_array().unwrap();
    let breakpoints: Vec<bool> = system
        .iter()
        .map(|b| b.get("cache_control").is_some())
        .collect();
    // Breakpoints after layers 1, 2 and 4 (plan P1.4).
    assert_eq!(breakpoints, vec![true, true, false, true]);
    assert_eq!(req.body["tools"][0]["input_schema"]["type"], "object");
}

#[tokio::test]
async fn ollama_lists_models_and_is_free() {
    let mock = MockLlmServer::start().await;
    mock.set_ollama_models(&["qwen3:8b", "llama4:scout"]);
    mock.on(
        Matcher::model("qwen3:8b"),
        MockReply::text("local answer").without_usage(),
    );
    let provider = mock.ollama_provider();
    let registry = ProviderRegistry::new(vec![provider.clone()]);
    let (_, models) = registry.test(&provider).await.unwrap();
    assert_eq!(
        models,
        vec![
            "ollama/qwen3:8b".to_owned(),
            "ollama/llama4:scout".to_owned()
        ]
    );
    let client = LlmClient::new(registry, RetryPolicy::fast());
    let (result, _, _) = run(&client, &request("ollama/qwen3:8b"), None).await;
    let c = result.unwrap();
    assert_eq!(c.text, "local answer");
    // No usage reported: estimated from characters, and local inference costs nothing.
    assert!(c.usage.prompt_tokens > 0);
    assert_eq!(
        PricingTable::default()
            .cost(&c.model, c.usage, provider.is_free())
            .usd,
        0.0
    );
}

#[tokio::test]
async fn retries_429_then_succeeds_on_the_primary() {
    let mock = MockLlmServer::start().await;
    mock.on(Matcher::any(), MockReply::status(429));
    mock.on(Matcher::any(), MockReply::text("ok"));
    let client = LlmClient::new(
        ProviderRegistry::new(vec![mock.provider()]),
        RetryPolicy::fast(),
    );
    let (result, _, notices) = run(
        &client,
        &request("deepseek/deepseek-v4"),
        Some("deepseek/deepseek-v4-pro"),
    )
    .await;
    let c = result.unwrap();
    assert_eq!(c.text, "ok");
    assert!(!c.is_fallback);
    assert_eq!(c.retries, 1);
    assert!(matches!(
        &notices[..],
        [RouterNotice::Retrying { attempt: 1, .. }]
    ));
}

#[tokio::test]
async fn fails_over_to_the_fallback_after_three_backoffs() {
    let mock = MockLlmServer::start().await;
    // Primary: 503 on the first try and all three retries.
    mock.push(
        MockTurn::new(
            Matcher::model("deepseek/deepseek-v4"),
            MockReply::status(503),
        )
        .times(4),
    );
    mock.on(
        Matcher::model("deepseek/deepseek-v4-pro"),
        MockReply::text("fallback answer"),
    );
    let client = LlmClient::new(
        ProviderRegistry::new(vec![mock.provider()]),
        RetryPolicy::fast(),
    );
    let (result, _, notices) = run(
        &client,
        &request("deepseek/deepseek-v4"),
        Some("deepseek/deepseek-v4-pro"),
    )
    .await;
    let c = result.unwrap();
    assert_eq!(c.text, "fallback answer");
    assert!(c.is_fallback);
    assert_eq!(c.model, "deepseek/deepseek-v4-pro");
    assert_eq!(c.retries, 4);
    let retrying = notices
        .iter()
        .filter(|n| matches!(n, RouterNotice::Retrying { .. }))
        .count();
    assert_eq!(retrying, 3, "backoff at 1, 2, 4 (scaled): {notices:?}");
    assert!(matches!(
        notices.last(),
        Some(RouterNotice::FallingBack { .. })
    ));
    assert_eq!(mock.request_count(), 5);
}

#[tokio::test]
async fn exhausted_when_primary_and_fallback_fail() {
    let mock = MockLlmServer::start().await;
    mock.set_default(Some(MockReply::status(502)));
    let client = LlmClient::new(
        ProviderRegistry::new(vec![mock.provider()]),
        RetryPolicy::fast(),
    );
    let (result, _, _) = run(&client, &request("a/x"), Some("a/y")).await;
    let err = result.unwrap_err();
    assert!(matches!(err, LlmError::Exhausted(_)), "{err}");
    assert_eq!(mock.request_count(), 8);
    let info: office_protocol::ErrorInfo = err.into();
    assert_eq!(
        info.code,
        office_protocol::ErrorCode::ErrProviderUnavailable
    );
}

#[tokio::test]
async fn auth_errors_skip_retries_and_go_to_the_fallback() {
    let mock = MockLlmServer::start().await;
    mock.on(Matcher::model("a/x"), MockReply::status(401));
    mock.on(Matcher::model("a/y"), MockReply::text("served by fallback"));
    let client = LlmClient::new(
        ProviderRegistry::new(vec![mock.provider()]),
        RetryPolicy::fast(),
    );
    let (result, _, _) = run(&client, &request("a/x"), Some("a/y")).await;
    let c = result.unwrap();
    assert!(c.is_fallback);
    assert_eq!(mock.request_count(), 2);
}

#[tokio::test]
async fn first_byte_timeout_is_retried() {
    let mock = MockLlmServer::start().await;
    mock.on(
        Matcher::any(),
        MockReply::text("too slow").with_delay(Duration::from_millis(600), Duration::ZERO),
    );
    mock.on(Matcher::any(), MockReply::text("fast"));
    let mut policy = RetryPolicy::fast();
    policy.first_byte_timeout = Duration::from_millis(150);
    let client = LlmClient::new(ProviderRegistry::new(vec![mock.provider()]), policy);
    let (result, _, notices) = run(&client, &request("a/x"), None).await;
    assert_eq!(result.unwrap().text, "fast");
    assert!(
        matches!(&notices[0], RouterNotice::Retrying { error, .. } if error.contains("first byte"))
    );
}

#[tokio::test]
async fn mid_stream_failures_are_retried() {
    let mock = MockLlmServer::start().await;
    let mut broken = MockReply::text("partial ");
    broken.fail_mid_stream = true;
    mock.on(Matcher::any(), broken);
    mock.on(Matcher::any(), MockReply::text("complete"));
    let client = LlmClient::new(
        ProviderRegistry::new(vec![mock.provider()]),
        RetryPolicy::fast(),
    );
    let (result, _, _) = run(&client, &request("a/x"), None).await;
    assert_eq!(result.unwrap().text, "complete");
}

/// Tap-on-shoulder SLA: the stream closes within 25 ms of the cancel (QA SLA table).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_aborts_the_stream_within_25ms() {
    let mock = MockLlmServer::start().await;
    mock.on(Matcher::any(), MockReply::hanging().with_chunks(4));
    let client = LlmClient::new(
        ProviderRegistry::new(vec![mock.provider()]),
        RetryPolicy::fast(),
    );
    let cancel = CancellationToken::new();
    let (first_tx, first_rx) = tokio::sync::oneshot::channel::<()>();
    let mut first_tx = Some(first_tx);
    let req = request("a/x");
    let task = {
        let cancel = cancel.clone();
        let client = client.clone();
        tokio::spawn(async move {
            let result = client
                .complete(
                    &req,
                    None,
                    false,
                    &cancel,
                    &mut |_| {
                        if let Some(tx) = first_tx.take() {
                            let _ = tx.send(());
                        }
                    },
                    &mut |_| {},
                )
                .await;
            (result, Instant::now())
        })
    };
    first_rx.await.expect("stream started");
    let cancelled_at = Instant::now();
    cancel.cancel();
    let (result, returned_at) = task.await.unwrap();
    let latency = returned_at.duration_since(cancelled_at);
    assert_eq!(result.unwrap_err(), LlmError::Cancelled);
    assert!(
        latency < Duration::from_millis(25),
        "interrupt took {latency:?}"
    );
}
