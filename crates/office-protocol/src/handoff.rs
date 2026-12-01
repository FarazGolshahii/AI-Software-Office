//! The structured envelopes agents exchange (`agent_prompts_and_sop.md` §5).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::enums::{DefectSeverity, FileAction, Phase};

/// Every inter-agent delivery is a `HandoffPacket`, validated against a JSON schema
/// (`submit_handoff`, up to 3 self-corrections).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HandoffPacket {
    #[serde(default)]
    pub handoff_id: String,
    #[serde(default)]
    pub task_id: String,
    #[serde(default)]
    pub from_agent_id: String,
    /// Must match one of the sender's `hands_off_to` conditions.
    pub route_condition: String,
    /// Filled by the engine from the matched route.
    #[serde(default)]
    pub target_role: String,
    /// Filled by the engine from the matched route.
    #[serde(default)]
    pub handoff_type: String,
    pub executive_summary: String,
    #[serde(default)]
    pub artifacts_modified: Vec<ArtifactModified>,
    #[serde(default)]
    pub verification_evidence: Option<VerificationEvidence>,
    #[serde(default)]
    pub defect_report: Option<DefectReport>,
    #[serde(default)]
    pub open_questions_for_next_agent: Vec<String>,
    /// Discovery output: the task plan the analyst proposes (plan P1.7 "Project start").
    #[serde(default)]
    pub plan: Option<ProjectPlan>,
}

/// One file the sender changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ArtifactModified {
    pub path: String,
    pub action: FileAction,
    #[serde(default)]
    pub description: String,
}

/// What the sender ran to prove the work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VerificationEvidence {
    #[serde(default)]
    pub commands_executed: Vec<String>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub summary: String,
}

/// Filled when a reviewer rejects work (`REJECTED`, `VULNERABILITY_FOUND`, …).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DefectReport {
    pub severity: DefectSeverity,
    #[serde(default)]
    pub blocking_issues: Vec<BlockingIssue>,
    #[serde(default)]
    pub reproduction_command: Option<String>,
}

/// One blocking issue in a defect report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BlockingIssue {
    pub file: String,
    #[serde(default)]
    pub line_range: Option<String>,
    pub issue: String,
    #[serde(default)]
    pub expected_fix: Option<String>,
}

/// The analyst's decomposition of the brief into a task DAG.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProjectPlan {
    pub tasks: Vec<PlannedTask>,
    /// User stories covered (for the "cost per user story" KPI).
    #[serde(default)]
    pub stories: Option<u32>,
}

/// One task in a plan. `key` and `depends_on` refer to keys inside the same plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PlannedTask {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub role: String,
    pub phase: Phase,
    #[serde(default = "default_priority")]
    pub priority: u8,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub acceptance_criteria: Vec<String>,
}

fn default_priority() -> u8 {
    2
}
