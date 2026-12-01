//! Multi-provider streaming LLM client with token and cost accounting.
//!
//! - Specs: `docs/technical_prd.md` §4.3; security spec §6.1; `docs/implementation_plan.md` step P1.4.
//! - Providers: OpenRouter / OpenAI-compatible (chat-completions SSE with tools), Anthropic
//!   Messages (content-block SSE, `tool_use`, `cache_control`), Ollama (OpenAI-compatible `/v1`,
//!   cost 0, models from `/api/tags`).
//! - [`LlmClient`] retries 429/502/503 at 1 / 2 / 4 s with jitter, then fails over to the
//!   fallback model; a 30 s first-byte timeout; a `CancellationToken` aborts the stream at once.
//! - [`PricingTable`] prices every call from the editable table, cached tokens included.
//! - Keys live in the OS keychain ([`KeyringStore`]); the database holds only `key_ref`.
//!
//! The scripted `MockLlmServer` used by every deterministic test lives in `office-testkit`.

pub mod anthropic;
pub mod openai;
pub mod pricing;
pub mod provider;
pub mod router;
pub mod secrets;
pub mod types;

pub use pricing::{Cost, PricingTable};
pub use provider::{EventStream, ProviderConfig, ProviderRegistry};
pub use router::{Assembler, LlmClient, RetryPolicy, RouterNotice};
pub use secrets::{KeyringStore, MemoryStore, SecretStore};
pub use types::*;
