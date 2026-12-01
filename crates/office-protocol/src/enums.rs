//! Engine enums shared by the daemon, the database and every client.
//!
//! Wire values are the exact engine names (`IDLE`, `PAUSED_HITL`, …) from `technical_prd.md` §4
//! and schema v1 (`crates/office-db/migrations/0001_schema_v1.sql`). Derived, client-facing
//! values ([`VisibleState`], [`BoardColumn`]) use the lower-case keys of
//! `apps/desktop-client/src/design/status.ts`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Declares a unit enum with its wire strings, `as_str`, `parse` and `ALL`.
macro_rules! wire_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $wire:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
        #[ts(export)]
        pub enum $name {
            $($(#[$vmeta])* #[serde(rename = $wire)] $variant),+
        }

        impl $name {
            /// Every value, in declaration order.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The wire (and database) string.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $wire),+
                }
            }

            /// Parses the wire string.
            pub fn parse(value: &str) -> Option<Self> {
                match value {
                    $($wire => Some($name::$variant),)+
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = crate::error::ParseEnumError;
            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Self::parse(value).ok_or_else(|| crate::error::ParseEnumError {
                    kind: stringify!($name),
                    value: value.to_owned(),
                })
            }
        }
    };
}

wire_enum!(
    /// Lifecycle of a project (schema v1 adds `DRAFT`).
    ProjectStatus {
        Draft = "DRAFT",
        Active = "ACTIVE",
        Paused = "PAUSED",
        Completed = "COMPLETED",
        Archived = "ARCHIVED",
    }
);

wire_enum!(
    /// Pipeline phase of a project and of each task (the Main pipeline strip).
    Phase {
        Discovery = "DISCOVERY",
        Blueprint = "BLUEPRINT",
        Build = "BUILD",
        Verify = "VERIFY",
        Deliver = "DELIVER",
    }
);

impl Phase {
    /// Position on the pipeline strip, 0-based.
    pub fn index(self) -> usize {
        Phase::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
}

wire_enum!(
    /// Precise engine state of an agent (ADR-0004 adds the three waiting states).
    AgentState {
        Idle = "IDLE",
        Moving = "MOVING",
        Thinking = "THINKING",
        Coding = "CODING",
        Testing = "TESTING",
        WaitingForPeer = "WAITING_FOR_PEER",
        WaitingSlot = "WAITING_SLOT",
        PausedHitl = "PAUSED_HITL",
        Blocked = "BLOCKED",
        Frozen = "FROZEN",
    }
);

impl AgentState {
    /// The one of five states people see (plan §1.3, `AGENT_STATE_TO_VISIBLE` in status.ts).
    pub const fn visible(self) -> VisibleState {
        match self {
            AgentState::Idle => VisibleState::Idle,
            AgentState::Moving
            | AgentState::Thinking
            | AgentState::Coding
            | AgentState::Testing => VisibleState::Working,
            AgentState::WaitingForPeer | AgentState::WaitingSlot | AgentState::PausedHitl => {
                VisibleState::Waiting
            }
            AgentState::Blocked => VisibleState::Error,
            AgentState::Frozen => VisibleState::Paused,
        }
    }

    /// True while the agent is spending effort on a task (amber on the floor).
    pub const fn is_working(self) -> bool {
        matches!(self.visible(), VisibleState::Working)
    }
}

wire_enum!(
    /// Why an agent is `FROZEN`.
    FrozenReason {
        Benched = "BENCHED",
        BudgetCap = "BUDGET_CAP",
        DiskLow = "DISK_LOW",
        /// "Pause all" in the top bar.
        Paused = "PAUSED",
    }
);

wire_enum!(
    /// DAG task node state (`technical_prd.md` §4.2; ADR-0003 adds `BLOCKED`).
    TaskStatus {
        Backlog = "BACKLOG",
        Ready = "READY",
        Assigned = "ASSIGNED",
        Executing = "EXECUTING",
        PausedHitl = "PAUSED_HITL",
        InReview = "IN_REVIEW",
        RejectedRework = "REJECTED_REWORK",
        Blocked = "BLOCKED",
        Done = "DONE",
    }
);

impl TaskStatus {
    /// Board column (ADR-0002, `TASK_STATUS_TO_COLUMN` in status.ts).
    pub const fn board_column(self) -> BoardColumn {
        match self {
            TaskStatus::Backlog => BoardColumn::Backlog,
            TaskStatus::Ready => BoardColumn::Ready,
            TaskStatus::Assigned
            | TaskStatus::Executing
            | TaskStatus::PausedHitl
            | TaskStatus::RejectedRework => BoardColumn::InProgress,
            TaskStatus::InReview => BoardColumn::InReview,
            TaskStatus::Blocked => BoardColumn::Blocked,
            TaskStatus::Done => BoardColumn::Done,
        }
    }

    /// True when someone (an agent or a reviewer) holds the task right now.
    pub const fn is_active(self) -> bool {
        matches!(
            self,
            TaskStatus::Assigned
                | TaskStatus::Executing
                | TaskStatus::PausedHitl
                | TaskStatus::InReview
                | TaskStatus::RejectedRework
        )
    }
}

wire_enum!(
    /// Work node or approval gate (ADR-0013).
    TaskKind {
        Work = "WORK",
        Gate = "GATE",
    }
);

wire_enum!(
    /// One acceptance criterion's state, driven by `report_progress` (ADR-0017).
    CriterionStatus {
        Todo = "TODO",
        Doing = "DOING",
        Done = "DONE",
    }
);

wire_enum!(
    /// The two live streams per agent (`TokenStreamChunk`).
    StreamType {
        Thought = "THOUGHT",
        Code = "CODE",
    }
);

wire_enum!(
    /// Alert severity (plan §1.3; DS-States).
    AlertSeverity {
        Critical = "CRITICAL",
        NeedsYou = "NEEDS_YOU",
        Warning = "WARNING",
        Security = "SECURITY",
        Info = "INFO",
    }
);

wire_enum!(
    /// Whether an alert still needs attention.
    AlertStatus {
        Open = "OPEN",
        Resolved = "RESOLVED",
        Dismissed = "DISMISSED",
    }
);

wire_enum!(
    /// What an approval asks the CEO to decide.
    ApprovalKind {
        Gate = "GATE",
        RouteGate = "ROUTE_GATE",
        PackageInstall = "PACKAGE_INSTALL",
        DeleteDir = "DELETE_DIR",
        Command = "COMMAND",
        Question = "QUESTION",
        SpendCap = "SPEND_CAP",
        McpTool = "MCP_TOOL",
    }
);

wire_enum!(
    /// Approval lifecycle.
    ApprovalStatus {
        Pending = "PENDING",
        ApprovedOnce = "APPROVED_ONCE",
        ApprovedAlways = "APPROVED_ALWAYS",
        Denied = "DENIED",
        Answered = "ANSWERED",
        SentBack = "SENT_BACK",
        Expired = "EXPIRED",
    }
);

wire_enum!(
    /// The CEO's answer to an approval (`ResolveApproval`).
    ApprovalDecision {
        ApproveOnce = "APPROVE_ONCE",
        ApproveAlways = "APPROVE_ALWAYS",
        Deny = "DENY",
        Answer = "ANSWER",
    }
);

wire_enum!(
    /// Scope of a tap-on-shoulder directive (ADR-0012).
    DirectiveScope {
        /// Layer-5 override for the current task only.
        Task = "TASK",
        /// A new prompt revision that appends to `constraints_and_rules`.
        Rule = "RULE",
    }
);

wire_enum!(
    /// `FireOrFreezeAgent` action (plan §4.2 adds `RESUME`).
    AgentAction {
        Freeze = "FREEZE",
        Fire = "FIRE",
        Resume = "RESUME",
    }
);

wire_enum!(
    /// LLM provider adapters (`technical_prd.md` §4.3).
    ProviderKind {
        OpenRouter = "OPENROUTER",
        Anthropic = "ANTHROPIC",
        OpenAiCompatible = "OPENAI_COMPATIBLE",
        Ollama = "OLLAMA",
    }
);

wire_enum!(
    /// Connection state of a provider (Onboarding step 1, Settings).
    ProviderStatus {
        Connected = "CONNECTED",
        NotConnected = "NOT_CONNECTED",
        Found = "FOUND",
        Error = "ERROR",
    }
);

wire_enum!(
    /// What a ledger row paid for.
    LedgerPurpose {
        Turn = "TURN",
        Consult = "CONSULT",
        Standup = "STANDUP",
        Precheck = "PRECHECK",
        Embedding = "EMBEDDING",
    }
);

wire_enum!(
    /// How a turn ended.
    TurnOutcome {
        Completed = "COMPLETED",
        Handoff = "HANDOFF",
        Interrupted = "INTERRUPTED",
        Failed = "FAILED",
        Undone = "UNDONE",
    }
);

wire_enum!(
    /// Library groups (Library artboard).
    WikiGroup {
        Pinned = "PINNED",
        Design = "DESIGN",
        Decisions = "DECISIONS",
        Other = "OTHER",
    }
);

wire_enum!(
    /// Status pill of a library document.
    DocStatusKind {
        Approved = "APPROVED",
        GateApproved = "GATE_APPROVED",
        Draft = "DRAFT",
        Neutral = "NEUTRAL",
    }
);

wire_enum!(
    /// Command policy tier (security spec §3.1).
    PolicyTier {
        Allow = "ALLOW",
        Ask = "ASK",
        Deny = "DENY",
    }
);

wire_enum!(
    /// Where a rule or row came from.
    RuleSource {
        Seed = "SEED",
        User = "USER",
    }
);

wire_enum!(
    /// Kind of a file lease.
    LeaseKind {
        Read = "READ",
        Write = "WRITE",
    }
);

wire_enum!(
    /// What happened to a lease (`LeaseChanged`).
    LeaseChange {
        Waiting = "WAITING",
        Acquired = "ACQUIRED",
        Released = "RELEASED",
    }
);

wire_enum!(
    /// Origin of an agent prompt revision (`agent_prompt_revisions.source`).
    RevisionSource {
        Template = "TEMPLATE",
        Edit = "EDIT",
        TapRule = "TAP_RULE",
        Rollback = "ROLLBACK",
        Import = "IMPORT",
    }
);

wire_enum!(
    /// The six top-bar budget states (TopBar artboard; plan §1.3).
    BudgetState {
        /// "Draft · not started".
        Draft = "DRAFT",
        /// Running, under the soft cap.
        Live = "LIVE",
        /// Waiting on an approval gate ("On hold", violet).
        Gate = "GATE",
        /// At or above the soft cap (80 % by default, amber).
        Warning = "WARNING",
        /// At the cap; everyone paused (red).
        Frozen = "FROZEN",
        /// Delivered (green note).
        Done = "DONE",
    }
);

wire_enum!(
    /// Action on a changed file.
    FileAction {
        Created = "CREATED",
        Modified = "MODIFIED",
        Deleted = "DELETED",
    }
);

wire_enum!(
    /// Severity in a structured defect report (`agent_prompts_and_sop.md` §5).
    DefectSeverity {
        Low = "LOW",
        Medium = "MEDIUM",
        High = "HIGH",
        Critical = "CRITICAL",
    }
);

wire_enum!(
    /// Execution tier that ran a command (security spec §2).
    SandboxTier {
        Wasi = "WASI",
        Container = "CONTAINER",
        Process = "PROCESS",
    }
);

wire_enum!(
    /// Frame encoding chosen in `Hello`.
    Encoding {
        MsgPack = "MSGPACK",
        Json = "JSON",
    }
);

wire_enum!(
    /// Kinds of zones on the floor layout (plan §4.5).
    ZoneKind {
        CeoOffice = "CEO_OFFICE",
        Board = "BOARD",
        Library = "LIBRARY",
        Sandbox = "SANDBOX",
        Base = "BASE",
        Wing = "WING",
    }
);

wire_enum!(
    /// Kinds of furniture on the floor layout (Office-Iso builders).
    FurnitureKind {
        Desk = "DESK",
        Chair = "CHAIR",
        SprintBoard = "SPRINT_BOARD",
        Rack = "RACK",
        CeoDesk = "CEO_DESK",
        GlassWall = "GLASS_WALL",
        Shelf = "SHELF",
        RoundTable = "ROUND_TABLE",
        Sofa = "SOFA",
        Lamp = "LAMP",
        Plant = "PLANT",
        Window = "WINDOW",
    }
);

wire_enum!(
    /// Clickable floor hotspots (plan §1.4).
    HotspotKind {
        YourDesk = "YOUR_DESK",
        SprintBoard = "SPRINT_BOARD",
        Library = "LIBRARY",
        Sandbox = "SANDBOX",
        Hire = "HIRE",
    }
);

wire_enum!(
    /// Facing of a desk slot on the logical grid.
    Facing {
        North = "NORTH",
        South = "SOUTH",
        East = "EAST",
        West = "WEST",
    }
);

/// Visible agent state (plan §1.3): colour, glyph and word in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum VisibleState {
    Idle,
    Working,
    Waiting,
    Error,
    Paused,
}

/// Sprint board column (ADR-0002).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum BoardColumn {
    Backlog,
    Ready,
    InProgress,
    InReview,
    Blocked,
    Done,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_strings_round_trip() {
        for state in AgentState::ALL {
            assert_eq!(AgentState::parse(state.as_str()), Some(*state));
            let json = serde_json::to_string(state).unwrap();
            assert_eq!(json, format!("\"{}\"", state.as_str()));
        }
        for status in TaskStatus::ALL {
            assert_eq!(status.as_str().parse::<TaskStatus>().unwrap(), *status);
        }
        assert!("NOPE".parse::<TaskStatus>().is_err());
    }

    #[test]
    fn status_model_matches_plan() {
        // Plan §1.3: Waiting covers three engine states; Paused is FROZEN only.
        let waiting: Vec<_> = AgentState::ALL
            .iter()
            .filter(|s| s.visible() == VisibleState::Waiting)
            .collect();
        assert_eq!(waiting.len(), 3);
        assert_eq!(AgentState::Frozen.visible(), VisibleState::Paused);
        assert_eq!(AgentState::Blocked.visible(), VisibleState::Error);
        // ADR-0002: In progress holds four statuses.
        let in_progress = TaskStatus::ALL
            .iter()
            .filter(|s| s.board_column() == BoardColumn::InProgress)
            .count();
        assert_eq!(in_progress, 4);
        assert_eq!(
            serde_json::to_string(&BoardColumn::InReview).unwrap(),
            "\"in_review\""
        );
    }
}
