//! Test support for deterministic runs: `MockLlmServer`, the scenario fixtures and helpers.
//!
//! - Specs: `docs/comprehensive_qa_stress_testing_benchmark_plan.md` §1;
//!   `docs/implementation_plan.md` steps P0.6, P1.4 and P1.10.
//! - The golden scenario from the design canvas lives in `fixtures/saas_mvp/`; the Phase 1 exit
//!   pipeline (Analyst → Coder → QA) in `fixtures/three_agent/`.

pub mod mock_llm;

use std::path::PathBuf;

pub use mock_llm::{Matcher, MockLlmServer, MockReply, MockTurn, RecordedRequest};

/// Directory of a named fixture shipped with this crate.
pub fn fixture_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}
