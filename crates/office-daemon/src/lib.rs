//! `office-daemon`: the standalone background process that owns the office (plan P1.3).
//!
//! - Specs: `docs/technical_prd.md` §4.1, §7, §8.1; `docs/implementation_plan.md` §4.3 and steps
//!   P1.3 and P1.10; ADR-0011 (loopback WebSocket), ADR-0019 (data locations).
//! - [`paths`]: the data directory (`~/.virtual-office/`) and the single-instance lock ([`lock`]).
//! - [`bus`]: every engine event is persisted in order (it gets its `seq`), kept in a replay
//!   ring of 500 per project and fanned out to connections; [`tails`] keeps what each agent's
//!   live streams hold, for connections that start mid-turn.
//! - [`server`]: `ws://127.0.0.1:<port>/v1`, Origin allowlist, `Hello{token}` first, replay or
//!   snapshot, 16 ms coalescing, commands → `CommandAck`.
//! - [`control`]: the named pipe / Unix socket for health, version, endpoint and shutdown.
//! - [`daemon`]: wiring, graceful shutdown; [`logging`]: `tracing` with secret redaction;
//!   [`doctor`]: environment checks; [`scenario`]: the Phase 1 exit harness (P1.10).

pub mod bus;
pub mod control;
pub mod daemon;
pub mod doctor;
pub mod lock;
pub mod logging;
pub mod paths;
pub mod scenario;
pub mod server;
pub mod tails;

pub use bus::EventBus;
pub use daemon::{Daemon, DaemonConfig, DaemonError, Endpoint};
pub use paths::DataDir;
