//! Daemon → client events (`technical_prd.md` §7.1 plus plan §4.2).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::blueprint::RoleTemplate;
use crate::entities::*;
use crate::enums::*;
use crate::error::ErrorInfo;
use crate::floor::{FloorLayout, FloorPoint};

/// Full office state, sent on connect or after a large replay gap (TC-WIRE-02).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OfficeSnapshot {
    /// Highest sequence number included; replay resumes after it.
    pub last_seq: u64,
    pub projects: Vec<ProjectSummary>,
    pub project: Option<Project>,
    pub settings: Option<ProjectSettings>,
    pub agents: Vec<Agent>,
    pub tasks: Vec<Task>,
    pub dependencies: Vec<Dependency>,
    pub budget: Option<BudgetSnapshot>,
    pub alerts: Vec<Alert>,
    pub approvals: Vec<Approval>,
    pub leases: Vec<Lease>,
    pub docs: Vec<WikiDoc>,
    /// "Read into context": per document, the latest read of each agent, newest first.
    #[serde(default)]
    pub doc_readers: Vec<DocReader>,
    pub activity: Vec<Activity>,
    pub layout: FloorLayout,
    pub sandbox: SandboxInfo,
    pub providers: Vec<Provider>,
    /// Office running or paused by "Pause all".
    pub running: bool,
    /// What the project's agents have streamed lately, so a page that connects mid-turn shows
    /// their reasoning and code at once. The daemon sends it with the snapshot after `Hello`,
    /// `Follow` and a lag; `None` in snapshots that say nothing about streams (a `SwitchProject`
    /// answer), which leave the client's buffers as they are.
    #[serde(default)]
    pub streams: Option<Vec<AgentStreams>>,
}

/// What one of an agent's live streams holds right now: its latest `TokenStreamChunk` text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct StreamTail {
    pub task_id: Option<TaskId>,
    /// File the `CODE` stream writes; `None` for `THOUGHT`.
    pub path: Option<String>,
    /// Complete lines streamed before `text` that no longer fit, so line numbers carry on.
    pub first_line: u32,
    /// The latest text, from the start of a line to the line still being written.
    pub text: String,
}

/// An agent's live streams as the inspector shows them: the reasoning trace of its current task
/// and the files of its current turn. The client clears them the same way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentStreams {
    pub agent_id: AgentId,
    pub thought: Option<StreamTail>,
    /// `CODE`, one per file, in the order the files were first written.
    pub code: Vec<StreamTail>,
    /// The file written most recently.
    pub active_path: Option<String>,
}

/// Every event the daemon publishes. Tagged by `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
#[allow(clippy::large_enum_variant)]
pub enum ServerEvent {
    /// Initial state or a fresh hydration.
    OfficeSnapshot {
        snapshot: Box<OfficeSnapshot>,
    },
    /// Drives avatar animation and status badges.
    AgentStateChanged {
        agent_id: AgentId,
        prev_state: AgentState,
        new_state: AgentState,
        task_id: Option<TaskId>,
        frozen_reason: Option<FrozenReason>,
        status_bubble: Option<String>,
    },
    /// Walk an avatar to deliver an artifact (A* runs in the client, ADR-0009).
    AgentWalkTriggered {
        agent_id: AgentId,
        from_desk: FloorPoint,
        to_desk: FloorPoint,
        /// Optional daemon hint for clients without pathfinding.
        path_nodes: Option<Vec<FloorPoint>>,
        handoff_id: Option<String>,
        handoff_type: Option<String>,
        /// "Bug report · TSK-108 → Ravi".
        label: String,
        to_agent_id: Option<AgentId>,
        /// Escalation walks go to the CEO desk.
        escalation: bool,
    },
    /// Live reasoning (`THOUGHT`) or file edits (`CODE`), coalesced every 16 ms.
    TokenStreamChunk {
        agent_id: AgentId,
        task_id: Option<TaskId>,
        stream_type: StreamType,
        delta_text: String,
        /// File the `CODE` stream is writing.
        path: Option<String>,
    },
    /// Moves a card between columns.
    TaskTransitioned {
        task_id: TaskId,
        from_status: TaskStatus,
        to_status: TaskStatus,
        assigned_agent_id: Option<AgentId>,
        rework_count: u32,
        reason: Option<String>,
    },
    /// A Scrum Master alert opened (or was updated).
    ScrumAlert {
        alert: Alert,
    },
    AlertResolved {
        alert_id: AlertId,
        status: AlertStatus,
    },
    BudgetUpdated {
        budget: BudgetSnapshot,
    },
    ProjectUpdated {
        project: Project,
    },
    ProjectPhaseChanged {
        project_id: ProjectId,
        from_phase: Phase,
        to_phase: Phase,
    },
    ProjectSettingsUpdated {
        settings: ProjectSettings,
    },
    /// Task created or changed (progress, criteria, rank, priority).
    TaskUpdated {
        task: Task,
    },
    /// Hire, edit, bench, dismiss, desk.
    AgentUpdated {
        agent: Agent,
    },
    DeskLayoutChanged {
        layout: FloorLayout,
    },
    /// Triggers the burst effect at the receiving desk.
    HandoffDelivered {
        handoff: Handoff,
    },
    ConsultStarted {
        consult: Consult,
    },
    ConsultAnswered {
        consult: Consult,
    },
    ApprovalRequested {
        approval: Approval,
    },
    ApprovalResolved {
        approval: Approval,
    },
    LeaseChanged {
        path: String,
        agent_id: AgentId,
        task_id: Option<TaskId>,
        kind: LeaseKind,
        change: LeaseChange,
    },
    TurnStarted {
        turn: Turn,
    },
    TurnFinished {
        turn: Turn,
    },
    ProgressUpdated {
        task_id: TaskId,
        progress: Option<TaskProgress>,
        acceptance_criteria: Vec<Criterion>,
    },
    WikiDocUpdated {
        doc: WikiDoc,
        revision: Option<WikiRevision>,
    },
    DocRead {
        doc_id: DocId,
        agent_id: AgentId,
        reason: String,
        at: i64,
    },
    LedgerEntry {
        entry: LedgerEntry,
    },
    DirectiveRecorded {
        directive: Directive,
    },
    ActivityLogged {
        activity: Activity,
    },
    SandboxStatus {
        status: SandboxInfo,
    },
    ProviderStatus {
        provider: Provider,
    },
    DaemonStatus {
        status: DaemonInfo,
    },
    StandupReady {
        briefing: Briefing,
    },
    /// Office-wide pause state ("Pause all").
    OfficeRunState {
        running: bool,
    },
    /// Reply to one client command; never broadcast.
    CommandAck {
        request_id: String,
        ok: bool,
        error: Option<ErrorInfo>,
        result: Option<CommandResult>,
    },
}

impl ServerEvent {
    /// Event name, as stored in `events.kind`.
    pub fn kind(&self) -> &'static str {
        match self {
            ServerEvent::OfficeSnapshot { .. } => "OfficeSnapshot",
            ServerEvent::AgentStateChanged { .. } => "AgentStateChanged",
            ServerEvent::AgentWalkTriggered { .. } => "AgentWalkTriggered",
            ServerEvent::TokenStreamChunk { .. } => "TokenStreamChunk",
            ServerEvent::TaskTransitioned { .. } => "TaskTransitioned",
            ServerEvent::ScrumAlert { .. } => "ScrumAlert",
            ServerEvent::AlertResolved { .. } => "AlertResolved",
            ServerEvent::BudgetUpdated { .. } => "BudgetUpdated",
            ServerEvent::ProjectUpdated { .. } => "ProjectUpdated",
            ServerEvent::ProjectPhaseChanged { .. } => "ProjectPhaseChanged",
            ServerEvent::ProjectSettingsUpdated { .. } => "ProjectSettingsUpdated",
            ServerEvent::TaskUpdated { .. } => "TaskUpdated",
            ServerEvent::AgentUpdated { .. } => "AgentUpdated",
            ServerEvent::DeskLayoutChanged { .. } => "DeskLayoutChanged",
            ServerEvent::HandoffDelivered { .. } => "HandoffDelivered",
            ServerEvent::ConsultStarted { .. } => "ConsultStarted",
            ServerEvent::ConsultAnswered { .. } => "ConsultAnswered",
            ServerEvent::ApprovalRequested { .. } => "ApprovalRequested",
            ServerEvent::ApprovalResolved { .. } => "ApprovalResolved",
            ServerEvent::LeaseChanged { .. } => "LeaseChanged",
            ServerEvent::TurnStarted { .. } => "TurnStarted",
            ServerEvent::TurnFinished { .. } => "TurnFinished",
            ServerEvent::ProgressUpdated { .. } => "ProgressUpdated",
            ServerEvent::WikiDocUpdated { .. } => "WikiDocUpdated",
            ServerEvent::DocRead { .. } => "DocRead",
            ServerEvent::LedgerEntry { .. } => "LedgerEntry",
            ServerEvent::DirectiveRecorded { .. } => "DirectiveRecorded",
            ServerEvent::ActivityLogged { .. } => "ActivityLogged",
            ServerEvent::SandboxStatus { .. } => "SandboxStatus",
            ServerEvent::ProviderStatus { .. } => "ProviderStatus",
            ServerEvent::DaemonStatus { .. } => "DaemonStatus",
            ServerEvent::StandupReady { .. } => "StandupReady",
            ServerEvent::OfficeRunState { .. } => "OfficeRunState",
            ServerEvent::CommandAck { .. } => "CommandAck",
        }
    }

    /// Ephemeral events are neither persisted nor replayed; they carry `seq = 0`.
    pub fn is_ephemeral(&self) -> bool {
        matches!(
            self,
            ServerEvent::TokenStreamChunk { .. }
                | ServerEvent::OfficeSnapshot { .. }
                | ServerEvent::CommandAck { .. }
                | ServerEvent::DaemonStatus { .. }
                | ServerEvent::SandboxStatus { .. }
        )
    }
}

/// Typed payload of a successful command or query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind")]
#[ts(export)]
#[allow(clippy::large_enum_variant)]
pub enum CommandResult {
    /// The id of what the command created (project, agent, doc, …).
    Created {
        id: String,
    },
    /// `InterruptAgent`: measured time to close the stream ("closed in 18 ms").
    Interrupted {
        latency_ms: f64,
        lease_paths: Vec<String>,
    },
    Snapshot {
        snapshot: Box<OfficeSnapshot>,
    },
    TaskHistory {
        task_id: TaskId,
        items: Vec<HistoryItem>,
        turns: Vec<Turn>,
    },
    TurnFiles {
        turn: Turn,
        diff: String,
    },
    Doc {
        doc: WikiDoc,
        rev_label: String,
        content: String,
        revisions: Vec<WikiRevision>,
    },
    LedgerPage {
        entries: Vec<LedgerEntry>,
        next_before_id: Option<i64>,
    },
    CompiledPrompt {
        prompt: CompiledPrompt,
    },
    CostEstimate {
        estimate: CostEstimate,
    },
    Topology {
        report: TopologyReport,
    },
    ProviderTest {
        provider: Provider,
        latency_ms: f64,
        message: String,
    },
    TeamPreset {
        json: String,
        file_name: String,
    },
    Briefing {
        briefing: Briefing,
    },
    Revisions {
        revisions: Vec<AgentRevision>,
    },
    Templates {
        roles: Vec<RoleTemplate>,
        teams: Vec<TeamTemplate>,
    },
    Settings {
        settings: AppSettings,
        pricing: Vec<ModelPrice>,
        policy: Vec<CommandPolicyRule>,
        standing: Vec<StandingPermission>,
    },
    Workspace {
        check: WorkspaceCheck,
    },
    GateReview {
        review: Box<GateReview>,
    },
    DeliveryReport {
        report: Box<DeliveryReport>,
    },
    IntegrationDiff {
        diff: IntegrationDiff,
    },
    /// Free-form result for diagnostics.
    Value {
        value: Value,
    },
}
