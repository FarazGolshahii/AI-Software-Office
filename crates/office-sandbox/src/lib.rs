//! Capability-based execution for agent actions.
//!
//! - Specs: `docs/technical_prd.md` §5; `docs/security_sandboxing_resilience_specification.md` §2–§5;
//!   `docs/implementation_plan.md` steps P1.5, P1.6 and P4.3.
//! - Tier 1 ([`wasi`]): Wasmtime (WASI Preview 2) host for the `wasm-tools` modules, behind the
//!   host path policy ([`paths`]).
//! - Tier 2: Docker / Podman containers (P4.3).
//! - Tier 3 ([`runner`]): restricted host subprocesses — Job Objects on Windows, process groups
//!   and a watchdog on macOS / Linux — with a scrubbed environment ([`env`]).
//! - [`policy`] classifies every shell command through the parser in [`shell`];
//!   [`redact`] masks secrets in streams, tool output and logs; [`git`] keeps agents on the
//!   integration worktree and makes every turn undoable (P1.6); [`tools`] puts it together.

pub mod env;
pub mod error;
pub mod git;
pub mod paths;
pub mod policy;
pub mod redact;
pub mod runner;
pub mod shell;
pub mod tools;
pub mod wasi;

pub use error::{SandboxError, SandboxResult};
pub use paths::{Access, PathPolicy, ResolvedPath};
pub use policy::{Classification, CommandPolicy, PolicyContext, Standing, Verdict};
pub use redact::{REDACTED, Redactor, StreamRedactor};
pub use runner::{ProcessRunner, RunOutput, RunSpec, RunnerConfig};
pub use wasi::{ToolHost, ToolKind, sandbox_config};
