//! Deterministic sample values of every frame, event and command.
//!
//! Used by the JSON ↔ MessagePack round-trip tests and to write the parity fixtures that the
//! TypeScript side decodes (`apps/desktop-client/src/protocol/parity.test.ts`, plan P1.1).
//! Values come from the golden scenario (Kai on TSK-111 at 14:11).

#![allow(missing_docs)]

use serde_json::json;

use crate::*;

const T0: i64 = 1_764_511_860_000; // 14:11 in the golden scenario's day
const PRJ: &str = "prj_01jdgolden0000000000000000";
const KAI: &str = "agt_01jdkai00000000000000000000";
const OMAR: &str = "agt_01jdomar0000000000000000000";
const RAVI: &str = "agt_01jdravi0000000000000000000";
const T111: &str = "tsk_01jdtask1110000000000000000";
const T108: &str = "tsk_01jdtask1080000000000000000";

pub fn blueprint() -> AgentBlueprint {
    AgentBlueprint {
        name: "Kai".into(),
        role_key: "FRONTEND_DEV".into(),
        title: "Frontend Developer".into(),
        category_tag: Some("Engineering / Frontend".into()),
        avatar_config: AvatarConfig {
            sprite_id: "char_short_03".into(),
            badge_color: "#D8EEF1".into(),
            desk_slot: Some("B1".into()),
            look: Some(AvatarLook {
                shirt: "#3C98A4".into(),
                skin: "#DFAB84".into(),
                hair: "#17171B".into(),
                style: "short".into(),
            }),
        },
        llm_config: LlmConfig {
            primary_model: "deepseek/deepseek-v4".into(),
            fallback_model: Some("deepseek/deepseek-v4-pro".into()),
            temperature: 0.2,
            max_tokens_per_turn: 8192,
            task_spend_cap_usd: Some(0.5),
            cache_prompts: true,
        },
        user_authored_prompt: UserAuthoredPrompt {
            mission_and_persona: "You build the React front end.".into(),
            step_by_step_duties: "1. Read the contract.\n2. Build the UI.".into(),
            constraints_and_rules: "Prefer Zustand over Redux for client state.".into(),
        },
        collaboration_topology: CollaborationTopology {
            receives_from: vec![ReceivesFrom {
                source_role: "ARCHITECT".into(),
                trigger: "ON_SPEC_READY".into(),
            }],
            collaborates_with: vec![CollaboratesWith {
                target_role: "ARCHITECT".into(),
                interaction_mode: "ASK_AND_ADVISE".into(),
                shared_files: vec!["docs/API_CONTRACTS.md".into()],
            }],
            hands_off_to: vec![HandsOffTo {
                condition: "COMPLETED".into(),
                target_role: "QA_TESTER".into(),
                handoff_type: "CODE_SUBMIT".into(),
                require_human_gate: false,
            }],
        },
        capabilities_and_sandbox: Capabilities {
            allowed_tools: vec!["fs_rw".into(), "terminal_test".into(), "git_diff".into()],
            writable_paths: vec!["src/web/**".into()],
            read_only_paths: vec!["**".into()],
            can_spawn_subtasks: false,
            auto_accept_from_queue: true,
            allow_package_network: false,
        },
    }
}

pub fn project() -> Project {
    Project {
        id: PRJ.into(),
        name: "Task Management SaaS MVP".into(),
        slug: "task-saas-mvp".into(),
        workspace_path: "/Users/ceo/Projects/task-saas".into(),
        brief: "A task and time tracker for small teams.".into(),
        status: ProjectStatus::Active,
        phase: Phase::Build,
        budget_limit_usd: 5.0,
        spent_usd: 1.42,
        created_at: T0 - 1_140_000,
        updated_at: T0,
        started_at: Some(T0 - 1_140_000),
        completed_at: None,
    }
}

pub fn settings() -> ProjectSettings {
    ProjectSettings {
        project_id: PRJ.into(),
        gates: GateSettings::default(),
        budget_daily_usd: None,
        warn_fraction: 0.8,
        max_rework_cycles: 3,
        merge_after_qa: true,
        snapshot_each_turn: true,
    }
}

pub fn agent() -> Agent {
    Agent {
        id: KAI.into(),
        project_id: PRJ.into(),
        name: "Kai".into(),
        title: "Frontend Developer".into(),
        role: "FRONTEND_DEV".into(),
        category_tag: Some("Engineering / Frontend".into()),
        avatar_sprite: "char_short_03".into(),
        avatar_tint: "#D8EEF1".into(),
        desk_slot: "B1".into(),
        desk_x: 3.0,
        desk_y: 8.6,
        state: AgentState::Coding,
        frozen_reason: None,
        is_fixed: false,
        current_task_id: Some(T111.into()),
        current_rev: 3,
        primary_model: "deepseek/deepseek-v4".into(),
        fallback_model: Some("deepseek/deepseek-v4-pro".into()),
        allowed_tools: vec!["fs_read".into(), "fs_write".into(), "sandbox_exec".into()],
        status_bubble: Some("Writing the drag handler".into()),
        created_at: T0 - 1_200_000,
        dismissed_at: None,
    }
}

pub fn task() -> Task {
    Task {
        id: T111.into(),
        project_id: PRJ.into(),
        seq: 111,
        key: task_key(111),
        kind: TaskKind::Work,
        phase: Phase::Build,
        title: "Task board UI with drag and drop".into(),
        description: "Columns, cards and drag to change status.".into(),
        assigned_role: "FRONTEND_DEV".into(),
        holder_role: "FRONTEND_DEV".into(),
        assigned_agent_id: Some(KAI.into()),
        previous_sender_id: None,
        status: TaskStatus::Executing,
        priority: 1,
        board_rank: "a0".into(),
        rework_count: 0,
        git_branch: Some("ai-office/task-111".into()),
        acceptance_criteria: vec![
            Criterion {
                id: "c1".into(),
                text: "Columns render from GET /api/boards/:id".into(),
                status: CriterionStatus::Done,
            },
            Criterion {
                id: "c4".into(),
                text: "Dragging a card updates its status".into(),
                status: CriterionStatus::Doing,
            },
        ],
        progress: Some(progress()),
        spend_cap_usd: None,
        spent_usd: 0.21,
        depends_on: vec!["tsk_01jdtask1070000000000000000".into()],
        created_at: T0 - 900_000,
        updated_at: T0,
        started_at: Some(T0 - 372_000),
        completed_at: None,
    }
}

pub fn progress() -> TaskProgress {
    TaskProgress {
        steps: vec![
            "Read the contract".into(),
            "Columns".into(),
            "Cards".into(),
            "Drag and drop".into(),
            "Keyboard".into(),
            "Tests".into(),
        ],
        current: 3,
        label: Some("drag and drop".into()),
        thought: Some("The drop handler must roll back on 409.".into()),
        updated_at: T0,
    }
}

pub fn alert() -> Alert {
    Alert {
        id: "alr_01jdloop000000000000000000".into(),
        project_id: PRJ.into(),
        severity: AlertSeverity::Critical,
        alert_type: "FAILURE_LOOP".into(),
        title: "Failure loop on TSK-108 · Auth API".into(),
        message: "Mia rejected TSK-108 three times. Automatic routing stopped.".into(),
        actions: vec![
            AlertAction {
                kind: "TAP".into(),
                label: "Tap Ravi on the shoulder".into(),
                payload: Some(json!({ "agent_id": RAVI })),
            },
            AlertAction {
                kind: "HIRE_HELP".into(),
                label: "Hire a Senior Debugger".into(),
                payload: None,
            },
        ],
        task_id: Some(T108.into()),
        agent_id: Some(RAVI.into()),
        approval_id: None,
        status: AlertStatus::Open,
        dedupe_key: "FAILURE_LOOP:tsk_108".into(),
        details: Some(json!({ "rework": 3, "max": 3, "blocks": ["TSK-113", "TSK-118"] })),
        created_at: T0 - 60_000,
        resolved_at: None,
    }
}

pub fn approval() -> Approval {
    Approval {
        id: "apr_01jdinstall0000000000000000".into(),
        project_id: PRJ.into(),
        task_id: Some(T111.into()),
        agent_id: Some(KAI.into()),
        kind: ApprovalKind::PackageInstall,
        payload: json!({ "command": "npm install @dnd-kit/sortable" }),
        status: ApprovalStatus::Pending,
        resolution: None,
        created_at: T0 - 60_000,
        resolved_at: None,
    }
}

pub fn budget() -> BudgetSnapshot {
    BudgetSnapshot {
        project_id: PRJ.into(),
        limit_usd: 5.0,
        spent_usd: 1.42,
        daily_cap_usd: None,
        spent_today_usd: 1.42,
        warn_fraction: 0.8,
        state: BudgetState::Live,
        burn_per_hour_usd: 4.56,
        agent_breakdown: vec![
            AgentSpend {
                agent_id: OMAR.into(),
                spent_usd: 0.45,
            },
            AgentSpend {
                agent_id: KAI.into(),
                spent_usd: 0.21,
            },
        ],
        model_breakdown: vec![ModelSpend {
            model_id: "deepseek/deepseek-v4".into(),
            spent_usd: 0.73,
        }],
        projection: Some(Projection {
            finish_low_usd: 2.6,
            finish_high_usd: 3.1,
            soft_warning_eta_ms: Some(2_040_000),
            remaining_tasks: 11,
        }),
    }
}

pub fn ledger_entry() -> LedgerEntry {
    LedgerEntry {
        id: 42,
        project_id: PRJ.into(),
        agent_id: KAI.into(),
        task_id: Some(T111.into()),
        turn_id: Some("trn_01jdturn000000000000000000".into()),
        purpose: LedgerPurpose::Turn,
        model_id: "deepseek/deepseek-v4".into(),
        is_fallback: false,
        prompt_tokens: 24_180,
        cached_tokens: 16_500,
        completion_tokens: 1_240,
        cost_usd: 0.012,
        timestamp: T0 - 18_000,
    }
}

pub fn handoff() -> Handoff {
    Handoff {
        id: "hof_01jdhandoff00000000000000".into(),
        project_id: PRJ.into(),
        task_id: T108.into(),
        from_agent_id: Some("agt_01jdmia00000000000000000000".into()),
        to_agent_id: Some(RAVI.into()),
        handoff_type: "QA_REJECT".into(),
        route_condition: "REJECTED".into(),
        summary: "Refresh rotation races under concurrency.".into(),
        artifact_paths: vec!["src/api/auth/refresh.ts".into()],
        packet: HandoffPacket {
            handoff_id: "hof_01jdhandoff00000000000000".into(),
            task_id: T108.into(),
            from_agent_id: "agt_01jdmia00000000000000000000".into(),
            route_condition: "REJECTED".into(),
            target_role: PREVIOUS_SENDER.into(),
            handoff_type: "QA_REJECT".into(),
            executive_summary: "Refresh rotation races under concurrency.".into(),
            artifacts_modified: vec![ArtifactModified {
                path: "tests/auth.refresh.race.test.ts".into(),
                action: FileAction::Created,
                description: "Race reproduction.".into(),
            }],
            verification_evidence: Some(VerificationEvidence {
                commands_executed: vec!["npm test -- auth.refresh.race".into()],
                exit_code: Some(1),
                summary: "1 of 14 failed.".into(),
            }),
            defect_report: Some(DefectReport {
                severity: DefectSeverity::High,
                blocking_issues: vec![BlockingIssue {
                    file: "src/api/auth/refresh.ts".into(),
                    line_range: Some("41-58".into()),
                    issue: "Lookup and invalidation are not atomic.".into(),
                    expected_fix: Some("Wrap both in one SQLite transaction.".into()),
                }],
                reproduction_command: Some("npm test -- auth.refresh.race".into()),
            }),
            open_questions_for_next_agent: vec![],
            plan: None,
        },
        created_at: T0 - 60_000,
    }
}

pub fn plan() -> ProjectPlan {
    ProjectPlan {
        tasks: vec![
            PlannedTask {
                key: "arch".into(),
                title: "System architecture and data model".into(),
                description: "ARCHITECTURE.md".into(),
                role: "ARCHITECT".into(),
                phase: Phase::Blueprint,
                priority: 1,
                depends_on: vec![],
                acceptance_criteria: vec!["Covers every story".into()],
            },
            PlannedTask {
                key: "board".into(),
                title: "Task board UI".into(),
                description: String::new(),
                role: "FRONTEND_DEV".into(),
                phase: Phase::Build,
                priority: 1,
                depends_on: vec!["arch".into()],
                acceptance_criteria: vec![],
            },
        ],
        stories: Some(4),
    }
}

pub fn turn() -> Turn {
    Turn {
        id: "trn_01jdturn000000000000000000".into(),
        task_id: T111.into(),
        agent_id: KAI.into(),
        model_id: "deepseek/deepseek-v4".into(),
        started_at: T0 - 30_000,
        ended_at: Some(T0),
        snapshot_tree: Some("4f9c2e1d00000000000000000000000000000000".into()),
        files: vec![TurnFile {
            path: "src/web/board/TaskBoard.tsx".into(),
            action: FileAction::Modified,
            added: 42,
            removed: 7,
            lease: true,
        }],
        outcome: Some(TurnOutcome::Completed),
        cost_usd: 0.012,
    }
}

pub fn wiki_doc() -> WikiDoc {
    WikiDoc {
        id: "doc_01jdapi000000000000000000".into(),
        project_id: PRJ.into(),
        path: "docs/API_CONTRACTS.md".into(),
        title: "API contracts".into(),
        group: WikiGroup::Pinned,
        pinned: true,
        status_kind: DocStatusKind::Draft,
        status_text: "v3 draft".into(),
        owner_agent_id: Some(OMAR.into()),
        current_rev: "v3 draft".into(),
        updated_at: T0 - 180_000,
    }
}

pub fn wiki_revision() -> WikiRevision {
    WikiRevision {
        doc_id: "doc_01jdapi000000000000000000".into(),
        rev_label: "v3 draft".into(),
        note: "Pagination and errors".into(),
        author_id: Some(OMAR.into()),
        content_sha: "9a3f".into(),
        created_at: T0 - 180_000,
    }
}

pub fn consult() -> Consult {
    Consult {
        id: "cns_01jdconsult000000000000000".into(),
        project_id: PRJ.into(),
        from_agent_id: KAI.into(),
        to_agent_id: OMAR.into(),
        task_id: Some(T111.into()),
        question: "Is task.status an enum?".into(),
        answer: Some("Yes: todo | doing | review | done.".into()),
        asked_at: T0 - 120_000,
        answered_at: Some(T0 - 111_000),
        cost_usd: 0.002,
    }
}

pub fn layout() -> FloorLayout {
    FloorLayout {
        tiles_w: 4,
        tiles_h: 3,
        wing_capacity: 8,
        wings: 0,
        zones: vec![Zone {
            id: "base".into(),
            kind: ZoneKind::Base,
            label: "Office".into(),
            x: 0.0,
            y: 0.0,
            w: 4.0,
            h: 3.0,
        }],
        furniture: vec![Furniture {
            id: "desk-A1".into(),
            kind: FurnitureKind::Desk,
            x: 1.0,
            y: 1.0,
            w: 2.0,
            h: 1.0,
            blocks: true,
        }],
        walkable: vec![1, 1, 1, 1, 1, 0, 0, 1, 1, 1, 1, 1],
        desk_slots: vec![DeskSlot {
            id: "A1".into(),
            x: 1.0,
            y: 1.0,
            wing: 0,
            facing: Facing::South,
            seat: FloorPoint { x: 2.0, y: 2.55 },
            access: FloorPoint { x: 2.0, y: 2.0 },
            agent_id: Some(KAI.into()),
        }],
        hotspots: vec![Hotspot {
            id: "board".into(),
            kind: HotspotKind::SprintBoard,
            label: "Sprint board".into(),
            x: 0.5,
            y: 0.5,
            route: "/board".into(),
        }],
        board_station: FloorPoint { x: 1.35, y: 3.85 },
        ceo_desk: FloorPoint { x: 15.5, y: 1.5 },
    }
}

pub fn sandbox_info() -> SandboxInfo {
    SandboxInfo {
        runners_busy: 1,
        runners_max: 2,
        command_tier: SandboxTier::Process,
        docker_available: false,
        wasm_tools_loaded: true,
    }
}

pub fn provider() -> Provider {
    Provider {
        id: "openrouter".into(),
        kind: ProviderKind::OpenRouter,
        display_name: "OpenRouter".into(),
        base_url: "https://openrouter.ai/api/v1".into(),
        key_ref: Some("openrouter_default".into()),
        status: ProviderStatus::Connected,
        last_tested_at: Some(T0),
        models: vec!["deepseek/deepseek-v4".into()],
    }
}

pub fn activity() -> Activity {
    Activity {
        id: "act_01jdact0000000000000000000".into(),
        project_id: Some(PRJ.into()),
        ts: T0 - 60_000,
        actor: "agt_01jdmia00000000000000000000".into(),
        text: "sent TSK-108 back to Ravi. Third rework round.".into(),
        task_id: Some(T108.into()),
        agent_id: Some(RAVI.into()),
    }
}

pub fn snapshot() -> OfficeSnapshot {
    OfficeSnapshot {
        last_seq: 120,
        projects: vec![ProjectSummary {
            id: PRJ.into(),
            name: "Task Management SaaS MVP".into(),
            status: ProjectStatus::Active,
            phase: Phase::Build,
            spent_usd: 1.42,
            budget_limit_usd: 5.0,
            tasks_total: 17,
            tasks_done: 6,
            updated_at: T0,
        }],
        project: Some(project()),
        settings: Some(settings()),
        agents: vec![agent()],
        tasks: vec![task()],
        dependencies: vec![Dependency {
            task_id: T111.into(),
            depends_on_task_id: "tsk_01jdtask1070000000000000000".into(),
        }],
        budget: Some(budget()),
        alerts: vec![alert()],
        approvals: vec![approval()],
        leases: vec![Lease {
            path: "src/web/board/TaskBoard.tsx".into(),
            agent_id: KAI.into(),
            task_id: Some(T111.into()),
            kind: LeaseKind::Write,
            since: T0 - 20_000,
        }],
        docs: vec![wiki_doc()],
        doc_readers: vec![
            DocReader {
                doc_id: "doc_01jdapi000000000000000000".into(),
                agent_id: KAI.into(),
                reason: "Consult: is task.status an enum?".into(),
                at: T0 - 110_000,
            },
            DocReader {
                doc_id: "doc_01jdapi000000000000000000".into(),
                agent_id: RAVI.into(),
                reason: "Task start · TSK-109".into(),
                at: T0 - 255_000,
            },
        ],
        activity: vec![activity()],
        layout: layout(),
        sandbox: sandbox_info(),
        providers: vec![provider()],
        running: true,
        streams: Some(vec![AgentStreams {
            agent_id: KAI.into(),
            thought: Some(StreamTail {
                task_id: Some(T111.into()),
                path: None,
                first_line: 3,
                text: "Now: optimistic moveTask on drag end.\nDispatch first, then PATCH; keep the previous column for rollback.\nover can be null when the card is dropped outside a".into(),
            }),
            code: vec![
                StreamTail {
                    task_id: Some(T111.into()),
                    path: Some("src/web/board/boardSlice.ts".into()),
                    first_line: 0,
                    text: "export const boardSlice = createSlice({\n  name: 'board',\n".into(),
                },
                StreamTail {
                    task_id: Some(T111.into()),
                    path: Some("src/web/board/TaskBoard.tsx".into()),
                    first_line: 8,
                    text: "  function handleDragEnd({ active, over }: DragEndEvent) {\n    if (!over || active.id === over.id) return;\n    dispatch(moveTask({ taskId: String(active.id), to: String(over.id) }));\n  }\n\n  return (\n    <DndContext collisionDetection={closestCorners} onDragEnd={handleDragEnd}>".into(),
                },
            ],
            active_path: Some("src/web/board/TaskBoard.tsx".into()),
        }]),
    }
}

pub fn briefing() -> Briefing {
    Briefing {
        project_id: PRJ.into(),
        created_at: T0,
        spent_usd: 1.42,
        limit_usd: 5.0,
        burn_per_hour_usd: 4.56,
        top_spender_agent_id: Some(OMAR.into()),
        projection: budget().projection,
        completed: vec!["TSK-101 PRD and user stories".into()],
        in_progress: vec!["TSK-111 Task board UI".into()],
        blockers: vec!["TSK-108 is blocked after three rework rounds.".into()],
        recommendations: vec![BriefingRecommendation {
            text: "Tap Ravi with the transaction fix.".into(),
            action: Some(AlertAction {
                kind: "TAP".into(),
                label: "Tap Ravi".into(),
                payload: None,
            }),
        }],
        summary: "Build is on track inside the cap.".into(),
        model_id: "rules".into(),
        cost_usd: 0.0,
    }
}

/// One sample per `ServerEvent` variant.
pub fn server_events() -> Vec<ServerEvent> {
    vec![
        ServerEvent::OfficeSnapshot {
            snapshot: Box::new(snapshot()),
        },
        ServerEvent::AgentStateChanged {
            agent_id: KAI.into(),
            prev_state: AgentState::Thinking,
            new_state: AgentState::Coding,
            task_id: Some(T111.into()),
            frozen_reason: None,
            status_bubble: Some("Writing the drag handler".into()),
        },
        ServerEvent::AgentWalkTriggered {
            agent_id: "agt_01jdmia00000000000000000000".into(),
            from_desk: FloorPoint { x: 9.0, y: 8.6 },
            to_desk: FloorPoint { x: 6.0, y: 8.6 },
            path_nodes: None,
            handoff_id: Some("hof_01jdhandoff00000000000000".into()),
            handoff_type: Some("QA_REJECT".into()),
            label: "Bug report · TSK-108 → Ravi".into(),
            to_agent_id: Some(RAVI.into()),
            escalation: false,
        },
        ServerEvent::TokenStreamChunk {
            agent_id: KAI.into(),
            task_id: Some(T111.into()),
            stream_type: StreamType::Code,
            delta_text: "const onDrop = (e: DragEvent) => {\n".into(),
            path: Some("src/web/board/TaskBoard.tsx".into()),
        },
        ServerEvent::TaskTransitioned {
            task_id: T108.into(),
            from_status: TaskStatus::RejectedRework,
            to_status: TaskStatus::Blocked,
            assigned_agent_id: Some(RAVI.into()),
            rework_count: 3,
            reason: Some("Rework 3/3".into()),
        },
        ServerEvent::ScrumAlert { alert: alert() },
        ServerEvent::AlertResolved {
            alert_id: "alr_01jdloop000000000000000000".into(),
            status: AlertStatus::Resolved,
        },
        ServerEvent::BudgetUpdated { budget: budget() },
        ServerEvent::ProjectUpdated { project: project() },
        ServerEvent::ProjectPhaseChanged {
            project_id: PRJ.into(),
            from_phase: Phase::Blueprint,
            to_phase: Phase::Build,
        },
        ServerEvent::ProjectSettingsUpdated {
            settings: settings(),
        },
        ServerEvent::TaskUpdated { task: task() },
        ServerEvent::AgentUpdated { agent: agent() },
        ServerEvent::DeskLayoutChanged { layout: layout() },
        ServerEvent::HandoffDelivered { handoff: handoff() },
        ServerEvent::ConsultStarted {
            consult: Consult {
                answer: None,
                answered_at: None,
                ..consult()
            },
        },
        ServerEvent::ConsultAnswered { consult: consult() },
        ServerEvent::ApprovalRequested {
            approval: approval(),
        },
        ServerEvent::ApprovalResolved {
            approval: Approval {
                status: ApprovalStatus::ApprovedOnce,
                resolution: Some(json!({ "decision": "APPROVE_ONCE" })),
                resolved_at: Some(T0),
                ..approval()
            },
        },
        ServerEvent::LeaseChanged {
            path: "src/web/styles/tokens.css".into(),
            agent_id: KAI.into(),
            task_id: Some(T111.into()),
            kind: LeaseKind::Write,
            change: LeaseChange::Acquired,
        },
        ServerEvent::TurnStarted {
            turn: Turn {
                ended_at: None,
                outcome: None,
                files: vec![],
                cost_usd: 0.0,
                ..turn()
            },
        },
        ServerEvent::TurnFinished { turn: turn() },
        ServerEvent::ProgressUpdated {
            task_id: T111.into(),
            progress: Some(progress()),
            acceptance_criteria: task().acceptance_criteria,
        },
        ServerEvent::WikiDocUpdated {
            doc: wiki_doc(),
            revision: Some(wiki_revision()),
        },
        ServerEvent::DocRead {
            doc_id: "doc_01jdapi000000000000000000".into(),
            agent_id: KAI.into(),
            reason: "Task start · TSK-111".into(),
            at: T0,
        },
        ServerEvent::LedgerEntry {
            entry: ledger_entry(),
        },
        ServerEvent::DirectiveRecorded {
            directive: Directive {
                id: "dir_01jddirective0000000000000".into(),
                agent_id: KAI.into(),
                task_id: Some(T111.into()),
                text: "Use Zustand for board state instead of Redux.".into(),
                scope: DirectiveScope::Rule,
                created_rev: Some(4),
                created_at: T0,
            },
        },
        ServerEvent::ActivityLogged {
            activity: activity(),
        },
        ServerEvent::SandboxStatus {
            status: sandbox_info(),
        },
        ServerEvent::ProviderStatus {
            provider: provider(),
        },
        ServerEvent::DaemonStatus {
            status: DaemonInfo {
                version: "0.1.0".into(),
                protocol: PROTOCOL_VERSION,
                pid: 4242,
                uptime_ms: 3_600_000,
                rss_bytes: 19_000_000,
                clients: 1,
                active_streams: 3,
            },
        },
        ServerEvent::StandupReady {
            briefing: briefing(),
        },
        ServerEvent::OfficeRunState { running: false },
        ServerEvent::CommandAck {
            request_id: "req-7".into(),
            ok: true,
            error: None,
            result: Some(CommandResult::Interrupted {
                latency_ms: 18.0,
                lease_paths: vec!["src/web/board/TaskBoard.tsx".into()],
            }),
        },
        ServerEvent::CommandAck {
            request_id: "req-8".into(),
            ok: false,
            error: Some(ErrorInfo::new(
                ErrorCode::ErrCyclicDependency,
                "QA_TESTER -> SECURITY_AUDITOR -> QA_TESTER has no exit",
            )),
            result: None,
        },
    ]
}

/// One sample per `ClientCommand` variant.
pub fn client_commands() -> Vec<ClientCommand> {
    vec![
        ClientCommand::SubmitProjectPrompt {
            prompt: "Build a CLI that monitors disk usage.".into(),
            budget_limit_usd: 2.0,
            workspace_path: Some("/tmp/disk".into()),
            name: None,
        },
        ClientCommand::CreateProject {
            name: "Task Management SaaS MVP".into(),
            workspace_path: "/Users/ceo/Projects/task-saas".into(),
            brief: "A task and time tracker.".into(),
            budget_limit_usd: 5.0,
            budget_daily_usd: None,
            gates: Some(GateSettings::default()),
            team_preset: Some("full-stack".into()),
        },
        ClientCommand::SaveDraft {
            project_id: PRJ.into(),
            name: None,
            brief: Some("Updated brief".into()),
            budget_limit_usd: Some(10.0),
            budget_daily_usd: None,
            gates: None,
        },
        ClientCommand::StartProject {
            project_id: PRJ.into(),
            brief: None,
            budget_limit_usd: None,
            budget_daily_usd: Some(3.0),
            gates: None,
            attachments: vec!["/Users/ceo/brief.md".into()],
        },
        ClientCommand::SwitchProject {
            project_id: PRJ.into(),
        },
        ClientCommand::ArchiveProject {
            project_id: PRJ.into(),
        },
        ClientCommand::UpdateBudgetLimit {
            project_id: Some(PRJ.into()),
            new_limit_usd: 7.0,
            resume_all: true,
            warn_again: true,
        },
        ClientCommand::SetDailyCap {
            project_id: PRJ.into(),
            daily_cap_usd: Some(4.0),
        },
        ClientCommand::PauseAll { project_id: None },
        ClientCommand::ResumeAll { project_id: None },
        ClientCommand::HireAgent {
            project_id: Some(PRJ.into()),
            blueprint: blueprint(),
            desk_slot: Some("B4".into()),
        },
        ClientCommand::FireOrFreezeAgent {
            agent_id: KAI.into(),
            action: AgentAction::Freeze,
        },
        ClientCommand::UpdateAgentBlueprint {
            agent_id: KAI.into(),
            blueprint: blueprint(),
            note: "Tighter rules".into(),
        },
        ClientCommand::RollbackAgentRevision {
            agent_id: KAI.into(),
            rev: 2,
        },
        ClientCommand::InterruptAgent {
            agent_id: KAI.into(),
            directive: None,
        },
        ClientCommand::ResumeAgent {
            agent_id: KAI.into(),
            directive: Some("Use Zustand for board state instead of Redux.".into()),
            scope: DirectiveScope::Rule,
        },
        ClientCommand::AssignTaskManually {
            task_id: T111.into(),
            agent_id: KAI.into(),
        },
        ClientCommand::ReassignTask {
            task_id: T108.into(),
            agent_id: RAVI.into(),
        },
        ClientCommand::UndoLastTurn {
            agent_id: KAI.into(),
        },
        ClientCommand::DiscardTurnAndReassign {
            agent_id: KAI.into(),
            to_agent_id: None,
        },
        ClientCommand::ReorderTask {
            task_id: T111.into(),
            before: None,
            after: Some(T108.into()),
        },
        ClientCommand::SetTaskPriority {
            task_id: T111.into(),
            priority: 1,
        },
        ClientCommand::ApproveGate {
            task_id: "tsk_01jdtask1070000000000000000".into(),
            approved: true,
            feedback: Some("Keep task status a strict enum.".into()),
            append_to_doc: Some("docs/ARCHITECTURE.md".into()),
        },
        ClientCommand::ResolveApproval {
            approval_id: "apr_01jdinstall0000000000000000".into(),
            decision: ApprovalDecision::ApproveAlways,
            text: None,
        },
        ClientCommand::DismissAlert {
            alert_id: "alr_01jdloop000000000000000000".into(),
        },
        ClientCommand::RequestStandup { project_id: None },
        ClientCommand::PinDoc {
            doc_id: "doc_01jdapi000000000000000000".into(),
            pinned: true,
        },
        ClientCommand::AddDoc {
            project_id: PRJ.into(),
            path: "docs/references/brief.md".into(),
            title: Some("Brief".into()),
            group: WikiGroup::Other,
            content: Some("# Brief".into()),
            source_path: None,
        },
        ClientCommand::ExportTeamPreset {
            project_id: PRJ.into(),
            name: "My SaaS Full-Stack Team".into(),
        },
        ClientCommand::ImportTeamPreset {
            project_id: PRJ.into(),
            preset_json: "{\"format\":\"office-team\"}".into(),
        },
        ClientCommand::UpdateSettings {
            app: Some(AppSettingsPatch {
                max_active_streams: Some(6),
                policy_add: Some(vec![PolicyRuleInput {
                    tier: PolicyTier::Allow,
                    pattern: "pnpm test".into(),
                }]),
                ..AppSettingsPatch::default()
            }),
            project: Some(ProjectSettingsPatch {
                project_id: PRJ.into(),
                max_rework_cycles: Some(4),
                ..ProjectSettingsPatch::default()
            }),
        },
        ClientCommand::SaveProviderKey {
            kind: ProviderKind::OpenRouter,
            provider_id: None,
            base_url: None,
            api_key: Some("sk-or-test".into()),
        },
        ClientCommand::TestProvider {
            provider_id: "openrouter".into(),
        },
        ClientCommand::UpdatePricing {
            prices: vec![ModelPrice {
                model_id: "deepseek/deepseek-v4".into(),
                provider_kind: ProviderKind::OpenRouter,
                input_per_mtok: 0.5,
                cached_input_per_mtok: 0.1,
                output_per_mtok: 5.25,
                updated_at: T0,
                source: RuleSource::User,
            }],
        },
        ClientCommand::GetSnapshot { project_id: None },
        ClientCommand::GetTaskHistory {
            task_id: T111.into(),
        },
        ClientCommand::GetTurnFiles {
            turn_id: "trn_01jdturn000000000000000000".into(),
        },
        ClientCommand::GetDoc {
            doc_id: "doc_01jdapi000000000000000000".into(),
            rev: Some("v2".into()),
        },
        ClientCommand::GetLedgerPage {
            project_id: PRJ.into(),
            before_id: Some(100),
            limit: 50,
        },
        ClientCommand::GetCompiledPrompt {
            agent_id: KAI.into(),
            task_id: Some(T111.into()),
        },
        ClientCommand::GetRevisions {
            agent_id: KAI.into(),
        },
        ClientCommand::EstimateCost {
            model_id: "deepseek/deepseek-v4".into(),
            prompt_tokens: 24_000,
            completion_tokens: 1_200,
            cache_prompts: true,
        },
        ClientCommand::ValidateTopology {
            project_id: PRJ.into(),
            blueprint: blueprint(),
            agent_id: None,
        },
        ClientCommand::GetTemplates {},
        ClientCommand::GetSettings {
            project_id: Some(PRJ.into()),
        },
        ClientCommand::CheckWorkspace {
            path: "C:/Users/you/projects/taskflow".into(),
        },
        ClientCommand::InitGitRepo {
            path: "C:/Users/you/projects/taskflow".into(),
        },
        ClientCommand::GetGateReview {
            task_id: T111.into(),
        },
        ClientCommand::GetDeliveryReport {
            project_id: PRJ.into(),
        },
        ClientCommand::GetIntegrationDiff {
            project_id: PRJ.into(),
        },
    ]
}

/// One sample per `ClientFrame` variant.
pub fn client_frames() -> Vec<ClientFrame> {
    vec![
        ClientFrame::Hello {
            token: "launch-token".into(),
            client: "desktop-client/0.1.0".into(),
            protocol: PROTOCOL_VERSION,
            last_seen_seq: Some(120),
            project_id: None,
            encoding: Some(Encoding::MsgPack),
        },
        ClientFrame::Command {
            request_id: "req-1".into(),
            command: ClientCommand::PauseAll { project_id: None },
        },
        ClientFrame::Follow {
            project_id: PRJ.into(),
        },
        ClientFrame::Ping { nonce: 7 },
    ]
}

/// One sample per `ServerFrame` variant.
pub fn server_frames() -> Vec<ServerFrame> {
    let envelope = Envelope::new(
        121,
        Some(PRJ.into()),
        T0,
        ServerEvent::OfficeRunState { running: true },
    );
    vec![
        ServerFrame::Welcome {
            daemon_version: "0.1.0".into(),
            protocol: PROTOCOL_VERSION,
            session_id: "ses_1".into(),
            project_id: Some(PRJ.into()),
            replay: true,
        },
        ServerFrame::Envelope {
            envelope: envelope.clone(),
        },
        ServerFrame::Batch {
            events: vec![
                envelope,
                Envelope::new(
                    0,
                    Some(PRJ.into()),
                    T0 + 16,
                    ServerEvent::TokenStreamChunk {
                        agent_id: KAI.into(),
                        task_id: Some(T111.into()),
                        stream_type: StreamType::Thought,
                        delta_text: "Checking the 409 path".into(),
                        path: None,
                    },
                ),
            ],
        },
        ServerFrame::Pong { nonce: 7 },
        ServerFrame::Error {
            error: ErrorInfo::new(ErrorCode::ErrUnauthorized, "bad token"),
        },
    ]
}
