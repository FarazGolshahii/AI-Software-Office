//! Entities as clients see them (plan §4.1 schema v1, P1.1).
//!
//! Timestamps are Unix epoch milliseconds. Ids are prefixed ULIDs (`prj_…`, `agt_…`, `tsk_…`);
//! people see tasks by their per-project key `TSK-<seq>`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::blueprint::AgentBlueprint;
use crate::enums::*;
use crate::handoff::HandoffPacket;

pub type ProjectId = String;
pub type AgentId = String;
pub type TaskId = String;
pub type TurnId = String;
pub type AlertId = String;
pub type ApprovalId = String;
pub type DocId = String;

/// A software project and its money.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    /// Integration branch `ai-office/<slug>`.
    pub slug: String,
    pub workspace_path: String,
    pub brief: String,
    pub status: ProjectStatus,
    pub phase: Phase,
    pub budget_limit_usd: f64,
    pub spent_usd: f64,
    pub created_at: i64,
    pub updated_at: i64,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
}

/// Kickoff gates and limits (`project_settings`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProjectSettings {
    pub project_id: ProjectId,
    pub gates: GateSettings,
    pub budget_daily_usd: Option<f64>,
    pub warn_fraction: f64,
    pub max_rework_cycles: u32,
    pub merge_after_qa: bool,
    pub snapshot_each_turn: bool,
}

/// The three violet gate switches on Kickoff.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GateSettings {
    pub after_requirements: bool,
    pub after_blueprint: bool,
    pub before_delivery: bool,
}

impl Default for GateSettings {
    fn default() -> Self {
        Self {
            after_requirements: false,
            after_blueprint: true,
            before_delivery: false,
        }
    }
}

/// Short row for the projects list on "Your desk".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProjectSummary {
    pub id: ProjectId,
    pub name: String,
    pub status: ProjectStatus,
    pub phase: Phase,
    pub spent_usd: f64,
    pub budget_limit_usd: f64,
    pub tasks_total: u32,
    pub tasks_done: u32,
    pub updated_at: i64,
}

/// An employee on the floor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Agent {
    pub id: AgentId,
    pub project_id: ProjectId,
    pub name: String,
    pub title: String,
    /// Free-form role key (ADR-0006).
    pub role: String,
    pub category_tag: Option<String>,
    pub avatar_sprite: String,
    pub avatar_tint: String,
    pub desk_slot: String,
    pub desk_x: f64,
    pub desk_y: f64,
    pub state: AgentState,
    pub frozen_reason: Option<FrozenReason>,
    /// The Scrum Master cannot be benched or dismissed.
    pub is_fixed: bool,
    pub current_task_id: Option<TaskId>,
    pub current_rev: u32,
    pub primary_model: String,
    pub fallback_model: Option<String>,
    pub allowed_tools: Vec<String>,
    /// Short caption above the head ("Writing tests", "Asking Omar").
    pub status_bubble: Option<String>,
    pub created_at: i64,
    pub dismissed_at: Option<i64>,
}

/// An immutable blueprint snapshot (`agent_prompt_revisions`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentRevision {
    pub agent_id: AgentId,
    pub rev: u32,
    pub blueprint: AgentBlueprint,
    pub note: String,
    pub source: RevisionSource,
    pub created_at: i64,
}

/// A DAG node: work or an approval gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Task {
    pub id: TaskId,
    pub project_id: ProjectId,
    pub seq: u32,
    /// `TSK-<seq>`.
    pub key: String,
    pub kind: TaskKind,
    pub phase: Phase,
    pub title: String,
    pub description: String,
    /// Role that authors the work (`CEO` for gates).
    pub assigned_role: String,
    /// Role responsible right now: the author, or a reviewer while `IN_REVIEW`.
    pub holder_role: String,
    pub assigned_agent_id: Option<AgentId>,
    /// `$PREVIOUS_SENDER`.
    pub previous_sender_id: Option<AgentId>,
    pub status: TaskStatus,
    /// 1 (high) … 3 (low).
    pub priority: u8,
    /// Fractional index inside a board column.
    pub board_rank: String,
    pub rework_count: u32,
    pub git_branch: Option<String>,
    pub acceptance_criteria: Vec<Criterion>,
    pub progress: Option<TaskProgress>,
    pub spend_cap_usd: Option<f64>,
    pub spent_usd: f64,
    pub depends_on: Vec<TaskId>,
    pub created_at: i64,
    pub updated_at: i64,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
}

/// Formats the display key, e.g. `TSK-111`.
pub fn task_key(seq: u32) -> String {
    format!("TSK-{seq}")
}

/// One acceptance criterion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Criterion {
    pub id: String,
    pub text: String,
    pub status: CriterionStatus,
}

/// `report_progress` output (ADR-0017): "Step 4 of 6 · drag and drop".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TaskProgress {
    pub steps: Vec<String>,
    /// 0-based index of the current step.
    pub current: u32,
    pub label: Option<String>,
    /// Latest thought, for the Reasoning tab.
    pub thought: Option<String>,
    pub updated_at: i64,
}

/// A DAG edge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Dependency {
    pub task_id: TaskId,
    pub depends_on_task_id: TaskId,
}

/// A delivered handoff (audit trail; drives the walk and the burst).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Handoff {
    pub id: String,
    pub project_id: ProjectId,
    pub task_id: TaskId,
    pub from_agent_id: Option<AgentId>,
    pub to_agent_id: Option<AgentId>,
    pub handoff_type: String,
    pub route_condition: String,
    pub summary: String,
    pub artifact_paths: Vec<String>,
    pub packet: HandoffPacket,
    pub created_at: i64,
}

/// A suggested action on an alert (at most two per alert, DS-Product ScrumAlert).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AlertAction {
    /// `TAP`, `HIRE_CLONE`, `HIRE_HELP`, `REASSIGN`, `ASSIGN`, `APPROVE`, `DENY`, `RAISE_CAP`,
    /// `OPEN_GATE`, `OPEN_POLICY`, `DISMISS`, `RESUME`, `UNDO_TURN`.
    pub kind: String,
    pub label: String,
    pub payload: Option<Value>,
}

/// A persisted Scrum Master alert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Alert {
    pub id: AlertId,
    pub project_id: ProjectId,
    pub severity: AlertSeverity,
    /// `FAILURE_LOOP`, `BOTTLENECK`, `IDLE_STARVATION`, `BUDGET_SOFT_CAP`, `BUDGET_CAP`,
    /// `SANDBOX_VIOLATION`, `MODEL_FALLBACK`, `RECOVERY`, `PHASE_DONE`, `PACKAGE_INSTALL`, …
    pub alert_type: String,
    pub title: String,
    pub message: String,
    pub actions: Vec<AlertAction>,
    pub task_id: Option<TaskId>,
    pub agent_id: Option<AgentId>,
    pub approval_id: Option<ApprovalId>,
    pub status: AlertStatus,
    pub dedupe_key: String,
    /// Structured detail for the card (defect block, command, error code, …).
    pub details: Option<Value>,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
}

/// Something the CEO decides: a gate, an install, a question, a spend cap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Approval {
    pub id: ApprovalId,
    pub project_id: ProjectId,
    pub task_id: Option<TaskId>,
    pub agent_id: Option<AgentId>,
    pub kind: ApprovalKind,
    pub payload: Value,
    pub status: ApprovalStatus,
    pub resolution: Option<Value>,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
}

/// "Always allow installs for Frontend on this project".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct StandingPermission {
    pub id: i64,
    pub project_id: ProjectId,
    pub role_key: String,
    pub kind: ApprovalKind,
    pub pattern: String,
    pub created_at: i64,
}

/// One priced model call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LedgerEntry {
    pub id: i64,
    pub project_id: ProjectId,
    pub agent_id: AgentId,
    pub task_id: Option<TaskId>,
    pub turn_id: Option<TurnId>,
    pub purpose: LedgerPurpose,
    pub model_id: String,
    pub is_fallback: bool,
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub completion_tokens: u64,
    pub cost_usd: f64,
    pub timestamp: i64,
}

/// Live money for the top bar and the Costs page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BudgetSnapshot {
    pub project_id: ProjectId,
    pub limit_usd: f64,
    pub spent_usd: f64,
    pub daily_cap_usd: Option<f64>,
    pub spent_today_usd: f64,
    pub warn_fraction: f64,
    pub state: BudgetState,
    /// Spend over the last 10 minutes, scaled to an hour.
    pub burn_per_hour_usd: f64,
    pub agent_breakdown: Vec<AgentSpend>,
    pub model_breakdown: Vec<ModelSpend>,
    pub projection: Option<Projection>,
}

/// Spend of one agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentSpend {
    pub agent_id: AgentId,
    pub spent_usd: f64,
}

/// Spend on one model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelSpend {
    pub model_id: String,
    pub spent_usd: f64,
}

/// Sam's projection (P1.8): finish-cost range and time to the soft warning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Projection {
    pub finish_low_usd: f64,
    pub finish_high_usd: f64,
    /// Milliseconds until the soft cap at the current burn rate.
    pub soft_warning_eta_ms: Option<i64>,
    pub remaining_tasks: u32,
}

/// A library document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WikiDoc {
    pub id: DocId,
    pub project_id: ProjectId,
    /// Workspace-relative path, e.g. `docs/API_CONTRACTS.md`.
    pub path: String,
    pub title: String,
    pub group: WikiGroup,
    pub pinned: bool,
    pub status_kind: DocStatusKind,
    pub status_text: String,
    pub owner_agent_id: Option<AgentId>,
    pub current_rev: String,
    pub updated_at: i64,
}

/// A library revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WikiRevision {
    pub doc_id: DocId,
    pub rev_label: String,
    pub note: String,
    pub author_id: Option<String>,
    pub content_sha: String,
    pub created_at: i64,
}

/// "Read into context" (Library aside): an agent read a document into its context, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DocReader {
    pub doc_id: DocId,
    pub agent_id: AgentId,
    /// "Task start · TSK-111", "Consult: is task.status an enum?".
    pub reason: String,
    pub at: i64,
}

/// One model step of an agent: a stream plus the tool calls it made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Turn {
    pub id: TurnId,
    pub task_id: TaskId,
    pub agent_id: AgentId,
    pub model_id: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    /// Git tree taken before the turn ("Snapshot 4f9c2e1").
    pub snapshot_tree: Option<String>,
    pub files: Vec<TurnFile>,
    pub outcome: Option<TurnOutcome>,
    pub cost_usd: f64,
}

/// "Files in this turn".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TurnFile {
    pub path: String,
    pub action: FileAction,
    pub added: u32,
    pub removed: u32,
    /// The agent held the write lease.
    pub lease: bool,
}

/// A peer question (`consult_colleague`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Consult {
    pub id: String,
    pub project_id: ProjectId,
    pub from_agent_id: AgentId,
    pub to_agent_id: AgentId,
    pub task_id: Option<TaskId>,
    pub question: String,
    pub answer: Option<String>,
    pub asked_at: i64,
    pub answered_at: Option<i64>,
    pub cost_usd: f64,
}

/// A tap-on-shoulder directive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Directive {
    pub id: String,
    pub agent_id: AgentId,
    pub task_id: Option<TaskId>,
    pub text: String,
    pub scope: DirectiveScope,
    pub created_rev: Option<u32>,
    pub created_at: i64,
}

/// A configured LLM provider (the key itself stays in the OS keychain).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Provider {
    pub id: String,
    pub kind: ProviderKind,
    pub display_name: String,
    pub base_url: String,
    pub key_ref: Option<String>,
    pub status: ProviderStatus,
    pub last_tested_at: Option<i64>,
    /// Models the provider reported (Ollama tags, OpenRouter models).
    pub models: Vec<String>,
}

/// One row of the editable pricing table (USD per million tokens).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelPrice {
    pub model_id: String,
    pub provider_kind: ProviderKind,
    pub input_per_mtok: f64,
    pub cached_input_per_mtok: f64,
    pub output_per_mtok: f64,
    pub updated_at: i64,
    pub source: RuleSource,
}

/// One command policy row (Settings, Hire step 5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CommandPolicyRule {
    pub id: i64,
    pub tier: PolicyTier,
    pub pattern: String,
    /// The deny list is locked.
    pub locked: bool,
    pub source: RuleSource,
}

/// A held or awaited file lease.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Lease {
    pub path: String,
    pub agent_id: AgentId,
    pub task_id: Option<TaskId>,
    pub kind: LeaseKind,
    pub since: i64,
}

/// A line in the Activity feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Activity {
    pub id: String,
    pub project_id: Option<ProjectId>,
    pub ts: i64,
    /// Agent id, `user`, `budget` or `system`.
    pub actor: String,
    /// Sentence without the actor's name: "sent TSK-108 back to Ravi."
    pub text: String,
    pub task_id: Option<TaskId>,
    pub agent_id: Option<AgentId>,
}

/// Build runners and container engine (`SandboxStatus`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SandboxInfo {
    pub runners_busy: u32,
    pub runners_max: u32,
    /// Tier used for shell commands now.
    pub command_tier: SandboxTier,
    pub docker_available: bool,
    pub wasm_tools_loaded: bool,
}

/// Daemon health (`DaemonStatus`, Settings → Background office).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DaemonInfo {
    pub version: String,
    pub protocol: u16,
    pub pid: u32,
    pub uptime_ms: i64,
    pub rss_bytes: u64,
    pub clients: u32,
    pub active_streams: u32,
}

/// Sam's status briefing (Standup dialog).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Briefing {
    pub project_id: ProjectId,
    pub created_at: i64,
    pub spent_usd: f64,
    pub limit_usd: f64,
    pub burn_per_hour_usd: f64,
    pub top_spender_agent_id: Option<AgentId>,
    pub projection: Option<Projection>,
    pub completed: Vec<String>,
    pub in_progress: Vec<String>,
    pub blockers: Vec<String>,
    pub recommendations: Vec<BriefingRecommendation>,
    pub summary: String,
    /// Model used, or `rules` when no model was called.
    pub model_id: String,
    pub cost_usd: f64,
}

/// A recommended next step with an action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BriefingRecommendation {
    pub text: String,
    pub action: Option<AlertAction>,
}

/// One entry in a task's history (Inspector History tab).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HistoryItem {
    pub seq: u64,
    pub ts: i64,
    pub kind: String,
    pub actor: String,
    pub summary: String,
    pub cost_usd: Option<f64>,
}

/// The five prompt layers as compiled for a turn (`GetCompiledPrompt`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CompiledPrompt {
    pub agent_id: AgentId,
    pub rev: u32,
    pub layers: Vec<PromptLayer>,
    pub tools: Vec<String>,
    pub approx_tokens: u32,
}

/// One layer of the compiled prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PromptLayer {
    /// 1 … 5.
    pub layer: u8,
    pub name: String,
    /// Cached by the provider (layers 1, 2 and 4) or live.
    pub cached: bool,
    pub text: String,
}

/// `EstimateCost` result (Hire step 4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CostEstimate {
    pub model_id: String,
    pub per_turn_usd: f64,
    pub per_task_low_usd: f64,
    pub per_task_high_usd: f64,
    pub assumptions: String,
}

/// `ValidateTopology` result (Hire step 3, TC-DAG-04).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TopologyReport {
    pub valid: bool,
    pub error: Option<crate::error::ErrorInfo>,
    /// Roles in the offending cycle, if any.
    pub cycle: Vec<String>,
    /// Targets that no agent fills yet.
    pub unfilled_targets: Vec<String>,
    /// Layer-3 preview for the affected colleague(s).
    pub roster_previews: Vec<RosterPreview>,
}

/// What a colleague would see in layer 3.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RosterPreview {
    pub agent_id: AgentId,
    pub text: String,
}

/// A raw tool log line (redacted).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ToolLog {
    pub id: i64,
    pub turn_id: TurnId,
    pub tool: String,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub created_at: i64,
}

/// A starter team (Onboarding step 3, Kickoff crew).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TeamTemplate {
    /// `full-stack`, `core-five`, `scrum-only`, … (`CreateProject.team_preset`).
    pub key: String,
    pub name: String,
    pub description: String,
    /// Role keys in seating order.
    pub roles: Vec<String>,
}

/// App-wide settings as stored (`app_settings`; Settings page).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AppSettings {
    /// 1 … 8 concurrent LLM streams.
    pub max_active_streams: u32,
    /// 1 … 4 concurrent build runners.
    pub max_build_runners: u32,
    pub subprocess_timeout_s: u32,
    pub redact_secrets: bool,
    pub tool_log_retention_days: u32,
    pub keep_working_on_close: bool,
    /// `system`, `day` or `night`.
    pub theme: String,
    /// Where the database, logs and templates live (`~/.virtual-office`).
    pub data_dir: String,
}

/// What a folder offers as a workspace (`CheckWorkspace`, Onboarding step 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WorkspaceCheck {
    pub path: String,
    pub exists: bool,
    pub is_dir: bool,
    /// The daemon could create and remove a file there.
    pub writable: bool,
    pub is_repo: bool,
    pub has_commits: bool,
    /// Checked-out branch.
    pub branch: Option<String>,
    /// Free space on the volume, in MiB.
    pub free_mb: Option<u64>,
    /// Top-level entries (capped at 10 000).
    pub entries: u32,
    /// Name of a live project that already uses this folder.
    pub used_by: Option<String>,
}

/// One document under review at a gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GateDocument {
    /// Workspace-relative path.
    pub path: String,
    pub title: String,
    pub doc_id: Option<DocId>,
    pub author_agent_id: Option<AgentId>,
    /// Library revision (`v2`), or `v1` for files outside the library.
    pub rev_label: String,
    pub updated_at: i64,
    /// `MARKDOWN`, `CSS`, `SVG`, `IMAGE` or `TEXT`.
    pub kind: String,
    /// Text content; images as a `data:` URL. Capped at 256 KiB.
    pub content: String,
    pub truncated: bool,
}

/// One line of Sam's gate pre-check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GateCheck {
    /// `false` reads "needs your call".
    pub passed: bool,
    pub text: String,
}

/// The approval gate page (`GetGateReview`, plan P2.7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GateReview {
    pub task: Task,
    /// The open gate approval, if the gate is waiting.
    pub approval: Option<Approval>,
    /// The tasks whose output is under review.
    pub deliverables: Vec<Task>,
    pub documents: Vec<GateDocument>,
    pub checks: Vec<GateCheck>,
    /// Work that starts once the gate is approved (up to the next gate).
    pub unlocks: Vec<Task>,
    /// Project spend so far.
    pub spent_usd: f64,
}

/// One verified piece of work (Delivered "Verification").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VerificationItem {
    pub task_id: TaskId,
    pub key: String,
    pub title: String,
    pub passed: bool,
    /// What was run, from the handoff's verification evidence.
    pub commands: Vec<String>,
    pub summary: String,
}

/// A file the project delivered on its integration branch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DeliveredFile {
    pub path: String,
    pub action: FileAction,
    pub added: u32,
    pub removed: u32,
}

/// A moment in "How it went".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TimelineEntry {
    pub at: i64,
    pub label: String,
    /// `START`, `PHASE`, `GATE`, `REWORK` or `DELIVERED`.
    pub kind: String,
    /// Who did the work and where you stepped in (`Omar and Lena, 4 tasks.`); empty when
    /// there is nothing to add.
    #[serde(default)]
    pub detail: String,
}

/// The delivery report (`GetDeliveryReport`, plan P2.20).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DeliveryReport {
    pub project: Project,
    /// Integration branch, `ai-office/<slug>`.
    pub branch: String,
    pub total_cost_usd: f64,
    /// From the start to the first QA approval whose test run passed (the business PRD's
    /// first working build); the first build task done when no handoff carried evidence.
    pub first_build_ms: Option<i64>,
    pub tasks_done: u32,
    pub tasks_total: u32,
    /// Done work you never had to step into (no directive, question or manual move).
    pub tasks_without_you: u32,
    /// The done tasks you stepped into, by key (`TSK-108`), in task order.
    pub stepped_in: Vec<String>,
    /// User stories from the plan (build tasks when the plan names none).
    pub user_stories: u32,
    pub verification: Vec<VerificationItem>,
    pub outputs: Vec<DeliveredFile>,
    pub by_agent: Vec<AgentSpend>,
    pub timeline: Vec<TimelineEntry>,
    /// Open questions left in the final handoffs.
    pub open_questions: Vec<String>,
}

/// One changed file of the integration branch, both sides (merge view).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DiffFile {
    pub path: String,
    pub action: FileAction,
    /// Content at the start of the project (`None` when added or binary).
    pub old: Option<String>,
    /// Content on the integration branch (`None` when deleted or binary).
    pub new: Option<String>,
    pub binary: bool,
}

/// "Review the diff" (`GetIntegrationDiff`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IntegrationDiff {
    /// Commit the integration branch started from.
    pub base: String,
    pub branch: String,
    pub files: Vec<DiffFile>,
    /// More files changed than were sent.
    pub truncated: bool,
}
