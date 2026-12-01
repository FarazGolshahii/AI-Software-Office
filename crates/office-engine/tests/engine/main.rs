//! Engine integration tests against `MockLlmServer` (plan P1.7: TC-DAG-01 … 04, TC-LOCK-02,
//! TC-ROUTE-01/02, TC-PEER-01, TC-BUDGET-01/02, TC-UI-03, and the CHAOS-01 / CHAOS-03 logic).
//!
//! Everything below the model is real: the WASI file tools (`cargo xtask build-wasm`), git
//! worktrees and task branches, the process runner, SQLite and the event stream.

mod budget;
mod common;
mod control;
mod dag;
mod pipeline;
mod recovery;
