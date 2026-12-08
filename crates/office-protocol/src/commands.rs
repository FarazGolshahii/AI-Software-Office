//! Client → daemon commands and queries (`technical_prd.md` §7.2 plus plan §4.2, ADR-0018).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::blueprint::AgentBlueprint;
use crate::entities::*;
use crate::enums::*;

/// Every command a client may send. Tagged by `type`. Each one is answered by a
/// `CommandAck` carrying the frame's `request_id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
#[allow(clippy::large_enum_variant)]
pub enum ClientCommand {
    // Projects ---------------------------------------------------------------------------
    /// The PRD's one-shot start: create and start a project in a workspace.
    SubmitProjectPrompt {
        prompt: String,
        budget_limit_usd: f64,
        #[ts(optional = nullable)]
        workspace_path: Option<String>,
        #[ts(optional = nullable)]
        name: Option<String>,
    },
    /// Creates a `DRAFT` project ("Save draft" on Kickoff).
    CreateProject {
        name: String,
        workspace_path: String,
        #[serde(default)]
        brief: String,
        budget_limit_usd: f64,
        #[ts(optional = nullable)]
        budget_daily_usd: Option<f64>,
        #[ts(optional = nullable)]
        gates: Option<GateSettings>,
        /// Team preset to seat (`full-stack`, `core-five`, `scrum-only` or a file path).
        #[ts(optional = nullable)]
        team_preset: Option<String>,
    },
    /// Updates a draft.
    SaveDraft {
        project_id: ProjectId,
        #[ts(optional = nullable)]
        name: Option<String>,
        #[ts(optional = nullable)]
        brief: Option<String>,
        #[ts(optional = nullable)]
        budget_limit_usd: Option<f64>,
        #[ts(optional = nullable)]
        budget_daily_usd: Option<f64>,
        #[ts(optional = nullable)]
        gates: Option<GateSettings>,
    },
    /// Starts a draft: creates the discovery task for the analyst.
    StartProject {
        project_id: ProjectId,
        #[ts(optional = nullable)]
        brief: Option<String>,
        #[ts(optional = nullable)]
        budget_limit_usd: Option<f64>,
        #[ts(optional = nullable)]
        budget_daily_usd: Option<f64>,
        #[ts(optional = nullable)]
        gates: Option<GateSettings>,
        /// Files to import into `docs/references/`.
        #[serde(default)]
        attachments: Vec<String>,
    },
    SwitchProject {
        project_id: ProjectId,
    },
    ArchiveProject {
        project_id: ProjectId,
    },

    // Budget -----------------------------------------------------------------------------
    /// Raise the cap (TC-BUDGET-02).
    UpdateBudgetLimit {
        #[ts(optional = nullable)]
        project_id: Option<ProjectId>,
        new_limit_usd: f64,
        #[serde(default = "yes")]
        resume_all: bool,
        #[serde(default = "yes")]
        warn_again: bool,
    },
    SetDailyCap {
        project_id: ProjectId,
        daily_cap_usd: Option<f64>,
    },

    // Office -----------------------------------------------------------------------------
    PauseAll {
        #[ts(optional = nullable)]
        project_id: Option<ProjectId>,
    },
    ResumeAll {
        #[ts(optional = nullable)]
        project_id: Option<ProjectId>,
    },

    // Agents -----------------------------------------------------------------------------
    HireAgent {
        #[ts(optional = nullable)]
        project_id: Option<ProjectId>,
        blueprint: AgentBlueprint,
        /// Desk slot id; validated against the floor layout.
        #[ts(optional = nullable)]
        desk_slot: Option<String>,
    },
    FireOrFreezeAgent {
        agent_id: AgentId,
        action: AgentAction,
    },
    UpdateAgentBlueprint {
        agent_id: AgentId,
        blueprint: AgentBlueprint,
        #[serde(default)]
        note: String,
    },
    RollbackAgentRevision {
        agent_id: AgentId,
        rev: u32,
    },
    /// Tap on the shoulder: pause at a safe boundary (ADR-0012).
    InterruptAgent {
        agent_id: AgentId,
        #[ts(optional = nullable)]
        directive: Option<String>,
    },
    /// Resume after a tap, with an optional directive and its scope.
    ResumeAgent {
        agent_id: AgentId,
        #[ts(optional = nullable)]
        directive: Option<String>,
        scope: DirectiveScope,
    },
    AssignTaskManually {
        task_id: TaskId,
        agent_id: AgentId,
    },
    ReassignTask {
        task_id: TaskId,
        agent_id: AgentId,
    },
    UndoLastTurn {
        agent_id: AgentId,
    },
    DiscardTurnAndReassign {
        agent_id: AgentId,
        #[ts(optional = nullable)]
        to_agent_id: Option<AgentId>,
    },

    // Tasks ------------------------------------------------------------------------------
    ReorderTask {
        task_id: TaskId,
        #[ts(optional = nullable)]
        before: Option<TaskId>,
        #[ts(optional = nullable)]
        after: Option<TaskId>,
    },
    SetTaskPriority {
        task_id: TaskId,
        priority: u8,
    },

    // Decisions --------------------------------------------------------------------------
    /// Resolve a gate (`approved: false` sends the work back with the note).
    ApproveGate {
        task_id: TaskId,
        approved: bool,
        #[ts(optional = nullable)]
        feedback: Option<String>,
        /// Append the note to this document, e.g. `docs/ARCHITECTURE.md`.
        #[ts(optional = nullable)]
        append_to_doc: Option<String>,
    },
    ResolveApproval {
        approval_id: ApprovalId,
        decision: ApprovalDecision,
        #[ts(optional = nullable)]
        text: Option<String>,
    },
    DismissAlert {
        alert_id: AlertId,
    },

    // Scrum ------------------------------------------------------------------------------
    RequestStandup {
        #[ts(optional = nullable)]
        project_id: Option<ProjectId>,
    },

    // Library ----------------------------------------------------------------------------
    PinDoc {
        doc_id: DocId,
        pinned: bool,
    },
    AddDoc {
        project_id: ProjectId,
        /// Workspace-relative destination, e.g. `docs/references/brief.pdf.md`.
        path: String,
        #[ts(optional = nullable)]
        title: Option<String>,
        group: WikiGroup,
        /// Inline content, or `source_path` to import a file.
        #[ts(optional = nullable)]
        content: Option<String>,
        #[ts(optional = nullable)]
        source_path: Option<String>,
    },

    // Team -------------------------------------------------------------------------------
    ExportTeamPreset {
        project_id: ProjectId,
        name: String,
    },
    ImportTeamPreset {
        project_id: ProjectId,
        preset_json: String,
    },

    // Settings ---------------------------------------------------------------------------
    UpdateSettings {
        #[ts(optional = nullable)]
        app: Option<AppSettingsPatch>,
        #[ts(optional = nullable)]
        project: Option<ProjectSettingsPatch>,
    },
    /// Sent once; the daemon stores the key in the OS keychain.
    SaveProviderKey {
        kind: ProviderKind,
        #[ts(optional = nullable)]
        provider_id: Option<String>,
        #[ts(optional = nullable)]
        base_url: Option<String>,
        #[ts(optional = nullable)]
        api_key: Option<String>,
    },
    TestProvider {
        provider_id: String,
    },
    UpdatePricing {
        prices: Vec<ModelPrice>,
    },

    // Queries ----------------------------------------------------------------------------
    GetSnapshot {
        #[ts(optional = nullable)]
        project_id: Option<ProjectId>,
    },
    GetTaskHistory {
        task_id: TaskId,
    },
    GetTurnFiles {
        turn_id: TurnId,
    },
    GetDoc {
        doc_id: DocId,
        #[ts(optional = nullable)]
        rev: Option<String>,
    },
    GetLedgerPage {
        project_id: ProjectId,
        #[ts(optional = nullable)]
        before_id: Option<i64>,
        #[serde(default = "page")]
        limit: u32,
    },
    GetCompiledPrompt {
        agent_id: AgentId,
        #[ts(optional = nullable)]
        task_id: Option<TaskId>,
    },
    GetRevisions {
        agent_id: AgentId,
    },
    EstimateCost {
        model_id: String,
        #[serde(default = "est_in")]
        prompt_tokens: u64,
        #[serde(default = "est_out")]
        completion_tokens: u64,
        #[serde(default)]
        cache_prompts: bool,
    },
    ValidateTopology {
        project_id: ProjectId,
        blueprint: AgentBlueprint,
        /// The agent being edited, if any (excluded from the current team).
        #[ts(optional = nullable)]
        agent_id: Option<AgentId>,
    },
    /// Role templates (hire wizard chips) and starter teams (Onboarding, Kickoff).
    GetTemplates {},
    /// What the Settings page shows: app settings, pricing, command policy and, for a
    /// project, its standing permissions.
    GetSettings {
        #[ts(optional = nullable)]
        project_id: Option<ProjectId>,
    },
    /// Onboarding step 2 and Kickoff: is this folder usable as a workspace?
    CheckWorkspace {
        path: String,
    },
    /// "Initialize Git here": a repository whose first commit holds the folder's files.
    InitGitRepo {
        path: String,
    },
    /// The approval gate page: deliverables, Sam's pre-check and what the gate unlocks.
    GetGateReview {
        task_id: TaskId,
    },
    /// The project delivered page.
    GetDeliveryReport {
        project_id: ProjectId,
    },
    /// "Review the diff": the integration branch against the commit the project started from.
    GetIntegrationDiff {
        project_id: ProjectId,
    },
}

fn yes() -> bool {
    true
}

fn page() -> u32 {
    50
}

fn est_in() -> u64 {
    24_000
}

fn est_out() -> u64 {
    1_200
}

impl ClientCommand {
    /// Command name, for logs and the decision log.
    pub fn name(&self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(str::to_owned))
            .unwrap_or_else(|| "Unknown".to_owned())
    }

    /// Read-only commands never change state.
    pub fn is_query(&self) -> bool {
        matches!(
            self,
            ClientCommand::GetSnapshot { .. }
                | ClientCommand::GetTaskHistory { .. }
                | ClientCommand::GetTurnFiles { .. }
                | ClientCommand::GetDoc { .. }
                | ClientCommand::GetLedgerPage { .. }
                | ClientCommand::GetCompiledPrompt { .. }
                | ClientCommand::GetRevisions { .. }
                | ClientCommand::EstimateCost { .. }
                | ClientCommand::ValidateTopology { .. }
                | ClientCommand::GetTemplates {}
                | ClientCommand::GetSettings { .. }
                | ClientCommand::CheckWorkspace { .. }
                | ClientCommand::GetGateReview { .. }
                | ClientCommand::GetDeliveryReport { .. }
                | ClientCommand::GetIntegrationDiff { .. }
        )
    }
}

/// App-wide settings (`app_settings`), all optional in a patch.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AppSettingsPatch {
    /// 1 … 8 concurrent LLM streams.
    #[ts(optional = nullable)]
    pub max_active_streams: Option<u32>,
    /// 1 … 4 concurrent build runners.
    #[ts(optional = nullable)]
    pub max_build_runners: Option<u32>,
    #[ts(optional = nullable)]
    pub subprocess_timeout_s: Option<u32>,
    #[ts(optional = nullable)]
    pub redact_secrets: Option<bool>,
    #[ts(optional = nullable)]
    pub tool_log_retention_days: Option<u32>,
    #[ts(optional = nullable)]
    pub keep_working_on_close: Option<bool>,
    /// `system`, `day` or `night`.
    #[ts(optional = nullable)]
    pub theme: Option<String>,
    /// Add or remove allow / ask rules (the deny list is locked).
    #[ts(optional = nullable)]
    pub policy_add: Option<Vec<PolicyRuleInput>>,
    #[ts(optional = nullable)]
    pub policy_remove: Option<Vec<i64>>,
}

/// A command policy rule to add.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PolicyRuleInput {
    pub tier: PolicyTier,
    pub pattern: String,
}

/// Project settings patch (Kickoff, Settings → loops and recovery, git safety).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProjectSettingsPatch {
    pub project_id: ProjectId,
    #[ts(optional = nullable)]
    pub gates: Option<GateSettings>,
    #[ts(optional = nullable)]
    pub warn_fraction: Option<f64>,
    #[ts(optional = nullable)]
    pub max_rework_cycles: Option<u32>,
    #[ts(optional = nullable)]
    pub merge_after_qa: Option<bool>,
    #[ts(optional = nullable)]
    pub snapshot_each_turn: Option<bool>,
}

/// Every frame a client sends. Tagged by `type`.
///
/// Frames live for one message, so the size gap between variants costs nothing; boxing the
/// command would add an allocation per frame.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
pub enum ClientFrame {
    /// Must be the first frame (ADR-0011): the per-launch token from `endpoint.json`.
    Hello {
        token: String,
        /// Client name and version, e.g. `desktop-client/0.1.0`.
        client: String,
        protocol: u16,
        #[ts(optional = nullable)]
        last_seen_seq: Option<u64>,
        /// Project to follow; the daemon's active project when absent.
        #[ts(optional = nullable)]
        project_id: Option<ProjectId>,
        /// `JSON` is honoured only when the daemon runs with `--json`.
        #[ts(optional = nullable)]
        encoding: Option<Encoding>,
    },
    Command {
        request_id: String,
        command: ClientCommand,
    },
    /// Switch the followed project without reconnecting.
    Follow {
        project_id: ProjectId,
    },
    Ping {
        nonce: u64,
    },
}
