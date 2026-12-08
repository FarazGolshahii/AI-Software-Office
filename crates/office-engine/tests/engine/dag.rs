//! TC-DAG-01 … 04: dependency resolution, mid-flight hiring and dismissal, cycle rejection.

use std::collections::HashMap;

use office_protocol::*;
use office_testkit::{MockReply, MockTurn};
use serde_json::json;

use crate::common::*;

/// TC-DAG-01: when the analyst finishes, ARCHITECT and UI_DESIGNER unlock together; once both
/// finish, FRONTEND and BACKEND unlock in parallel; QA waits for both of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_dag_01_diamond_dependency_resolution() {
    let office = Office::new("full-stack").await;
    let m = &office.mock;
    let slow = |r: MockReply| r.with_delay(ms(300), ms(0));
    m.on(
        turn("Nora"),
        plan(vec![
            task("arch", "Architecture", "ARCHITECT", "BLUEPRINT", &[]),
            task("ui", "Design system", "UI_DESIGNER", "BLUEPRINT", &[]),
            task("fe", "Web app", "FRONTEND_DEV", "BUILD", &["arch", "ui"]),
            task("be", "API", "BACKEND_DEV", "BUILD", &["arch", "ui"]),
            task(
                "qa",
                "End-to-end tests",
                "QA_TESTER",
                "VERIFY",
                &["fe", "be"],
            ),
        ]),
    );
    m.on(
        turn("Omar"),
        slow(submit(
            "COMPLETED",
            "Architecture and API contract are ready.",
        )),
    );
    m.on(
        turn("Lena"),
        slow(submit("COMPLETED", "Design tokens and screens are ready.")),
    );
    m.on(
        turn("Kai"),
        slow(submit(
            "COMPLETED",
            "The web app is built against the contract.",
        )),
    );
    m.on(turn("Ravi"), slow(submit("COMPLETED", "The API is built.")));
    m.on(turn("Mia"), submit("APPROVED", "End-to-end tests pass."));
    office.start().await;

    office
        .until("architecture and design at the same time", |s| {
            executing(s, "Architecture") && executing(s, "Design system")
        })
        .await;
    for locked in ["Web app", "API", "End-to-end tests"] {
        assert_eq!(
            office.task(locked).await.status,
            TaskStatus::Backlog,
            "{locked} must wait"
        );
    }
    office
        .until("web app and API at the same time", |s| {
            executing(s, "Web app") && executing(s, "API")
        })
        .await;
    assert_eq!(
        office.task("End-to-end tests").await.status,
        TaskStatus::Backlog,
        "QA waits for both"
    );
    office.completed().await;

    let ids: HashMap<String, String> = office
        .state(|s| {
            s.tasks
                .values()
                .map(|t| (t.title.clone(), t.id.clone()))
                .collect()
        })
        .await;
    let order = office.transitions();
    let pos = |title: &str, status: TaskStatus| {
        let id = &ids[title];
        order
            .iter()
            .position(|(t, to, _)| t == id && *to == status)
            .unwrap_or_else(|| panic!("{title} never became {status}"))
    };
    use TaskStatus::{Done, Ready};
    // Architecture and design unlocked together, before either finished.
    assert!(
        pos("Architecture", Ready) < pos("Design system", Done)
            && pos("Design system", Ready) < pos("Architecture", Done)
    );
    // Web app and API needed both.
    let blueprint_done = pos("Architecture", Done).max(pos("Design system", Done));
    assert!(pos("Web app", Ready) > blueprint_done && pos("API", Ready) > blueprint_done);
    assert!(
        pos("Web app", Ready) < pos("API", Done) && pos("API", Ready) < pos("Web app", Done),
        "unlocked in parallel"
    );
    // QA needed both of those.
    assert!(pos("End-to-end tests", Ready) > pos("Web app", Done).max(pos("API", Done)));
    office.stop().await;
}

/// TC-DAG-02: a second frontend developer hired mid-flight claims the next READY frontend task
/// at once, and nobody's active work is interrupted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_dag_02_mid_flight_hire_claims_the_next_ready_task() {
    let office = Office::new("full-stack").await;
    let m = &office.mock;
    m.on(
        turn("Nora"),
        plan(vec![
            task("fe1", "Login page", "FRONTEND_DEV", "BUILD", &[]),
            task("fe2", "Settings page", "FRONTEND_DEV", "BUILD", &[]),
            task("be1", "Auth API", "BACKEND_DEV", "BUILD", &[]),
        ]),
    );
    m.on(turn("Kai"), MockReply::hanging());
    m.on(turn("Ravi"), MockReply::hanging());
    m.on(turn("Zoe"), MockReply::hanging());
    office.start().await;
    office
        .until("Kai and Ravi at work", |s| {
            executing(s, "Login page") && executing(s, "Auth API")
        })
        .await;
    let waiting = office.task("Settings page").await;
    assert_eq!(waiting.status, TaskStatus::Ready);
    assert_eq!(waiting.assigned_agent_id, None);
    let kai = office.agent("Kai").await;
    let ravi = office.agent("Ravi").await;

    let zoe_id = office
        .hire(from_template(&office, "FRONTEND_DEV", "Zoe"))
        .await;
    office
        .until("Zoe claims the settings page", |s| {
            s.tasks.values().any(|t| {
                t.title == "Settings page"
                    && t.assigned_agent_id.as_deref() == Some(zoe_id.as_str())
                    && t.status == TaskStatus::Executing
            })
        })
        .await;
    // Zoe sits at the first free desk.
    let zoe = office.agent("Zoe").await;
    assert_eq!(zoe.desk_slot, "A4");
    // Active work was not interrupted.
    let rt = office.rt();
    assert!(rt.has_worker(&kai.id) && rt.has_worker(&ravi.id));
    let login = office.task("Login page").await;
    assert_eq!(login.status, TaskStatus::Executing);
    assert_eq!(login.assigned_agent_id.as_deref(), Some(kai.id.as_str()));
    assert!(
        office
            .transitions()
            .iter()
            .filter(|(t, _, _)| *t == login.id)
            .all(|(_, to, _)| matches!(
                to,
                TaskStatus::Ready | TaskStatus::Assigned | TaskStatus::Executing
            )),
        "the login page only moved forward"
    );
    let layout = office
        .engine
        .snapshot(Some(&office.project_id))
        .await
        .unwrap()
        .layout;
    assert!(
        layout
            .desk_slots
            .iter()
            .any(|d| d.id == "A4" && d.agent_id.as_deref() == Some(zoe.id.as_str()))
    );
    office.stop().await;
}

/// TC-DAG-03: dismissing an agent mid-task returns its task to READY, releases its file leases
/// and leaves no orphan rows in SQLite.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_dag_03_dismissal_returns_the_task_and_releases_leases() {
    let office = Office::new("full-stack").await;
    let m = &office.mock;
    m.on(
        turn("Nora"),
        plan(vec![task(
            "fe1",
            "Login page",
            "FRONTEND_DEV",
            "BUILD",
            &[],
        )]),
    );
    // Kai writes a file, then waits on a colleague while still holding its lease.
    m.on(
        turn("Kai"),
        MockReply::tools(vec![
            call("fs_write", json!({ "path": "src/web/login.js", "content": "export const login = () => fetch('/api/login');\n" })),
            call("consult_colleague", json!({ "target_role": "BACKEND_DEV", "question": "Which auth header do you expect?" })),
        ]),
    );
    m.on(consult_to("Ravi"), MockReply::hanging());
    office.start().await;
    office.lease_on("src/web/login.js").await;
    office.waiting_for_peer("Kai").await;
    let kai = office.agent("Kai").await;
    let rt = office.rt();

    office
        .cmd(ClientCommand::FireOrFreezeAgent {
            agent_id: kai.id.clone(),
            action: AgentAction::Fire,
        })
        .await;

    assert!(rt.leases.held().is_empty(), "the lease was released");
    assert!(!rt.has_worker(&kai.id));
    let login = office.task("Login page").await;
    assert_eq!(login.status, TaskStatus::Ready);
    assert_eq!(login.assigned_agent_id, None);
    assert!(
        office.state(|s| s.agent_by_name("Kai").is_none()).await,
        "Kai left the floor"
    );
    assert!(
        office.sink.count(|e| matches!(e, ServerEvent::LeaseChanged { path, change: LeaseChange::Released, .. } if path == "src/web/login.js")) > 0
    );
    // SQLite agrees: no orphans.
    let (pid, kid, tid) = (office.project_id.clone(), kai.id.clone(), login.id.clone());
    let (row, held, active, gone) = office
        .db
        .read(move |c| {
            Ok((
                office_db::tasks::get(c, &tid)?,
                office_db::tasks::held_by(c, &kid)?,
                office_db::agents::list_active(c, &pid)?,
                office_db::agents::get(c, &kid)?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(row.status, TaskStatus::Ready);
    assert_eq!(row.assigned_agent_id, None);
    assert!(held.is_empty());
    assert!(active.iter().all(|a| a.id != kai.id));
    assert!(gone.dismissed_at.is_some());
    // The desk is free again.
    let layout = office
        .engine
        .snapshot(Some(&office.project_id))
        .await
        .unwrap()
        .layout;
    assert!(
        layout
            .desk_slots
            .iter()
            .any(|d| d.id == kai.desk_slot && d.agent_id.is_none())
    );
    office.stop().await;
}

/// Benching hands the work in progress back to the queue but keeps the work queued for the
/// agent, who picks it up when back (Team artboard: "Back from the bench · picks up TSK-117").
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn benching_keeps_the_queued_work_for_the_agent() {
    let office = Office::new("full-stack").await;
    let m = &office.mock;
    m.on(
        turn("Nora"),
        plan(vec![
            task("fe1", "Login page", "FRONTEND_DEV", "BUILD", &[]),
            task("fe2", "Settings page", "FRONTEND_DEV", "BUILD", &[]),
        ]),
    );
    // Every turn of Kai's hangs, the one after the bench too: an unscripted turn fails at once
    // and pauses the task, too fast to see it executing.
    m.push(MockTurn::new(turn("Kai"), MockReply::hanging()).times(0));
    office.start().await;
    office
        .until("Kai on the login page", |s| executing(s, "Login page"))
        .await;
    let kai = office.agent("Kai").await;
    let settings = office.task("Settings page").await;
    office
        .cmd(ClientCommand::AssignTaskManually {
            task_id: settings.id.clone(),
            agent_id: kai.id.clone(),
        })
        .await;
    assert!(
        office.state(|s| executing(s, "Login page")).await,
        "Kai keeps working while the other page waits for him"
    );

    office
        .cmd(ClientCommand::FireOrFreezeAgent {
            agent_id: kai.id.clone(),
            action: AgentAction::Freeze,
        })
        .await;

    assert!(!office.rt().has_worker(&kai.id));
    let login = office.task("Login page").await;
    assert_eq!(
        login.status,
        TaskStatus::Ready,
        "work in progress goes back"
    );
    assert_eq!(login.assigned_agent_id, None);
    let queued = office.task("Settings page").await;
    assert_eq!(queued.status, TaskStatus::Ready);
    assert_eq!(
        queued.assigned_agent_id.as_deref(),
        Some(kai.id.as_str()),
        "the queued page waits for Kai"
    );
    let benched = office.agent("Kai").await;
    assert_eq!(benched.state, AgentState::Frozen);
    assert_eq!(benched.frozen_reason, Some(FrozenReason::Benched));

    office
        .cmd(ClientCommand::FireOrFreezeAgent {
            agent_id: kai.id.clone(),
            action: AgentAction::Resume,
        })
        .await;
    office
        .until("Kai back on his queued page", |s| {
            executing(s, "Settings page")
        })
        .await;
    let login = office.task("Login page").await;
    assert_eq!(
        login.status,
        TaskStatus::Ready,
        "the other page still waits"
    );
    assert_eq!(login.assigned_agent_id, None);
    office.stop().await;
}

/// TC-DAG-04: a topology edit that creates a loop with no way out is refused with
/// `ERR_CYCLIC_DEPENDENCY`; the guarded loop (QA can finish) is fine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_dag_04_unguarded_cycle_is_rejected() {
    let office = Office::new("three-agent").await;
    let mia = office.agent("Mia").await;
    let current = office.state(|s| s.blueprints[&mia.id].clone()).await;
    let mut looped = current.clone();
    looped.collaboration_topology.hands_off_to = vec![
        route("APPROVED", "FULLSTACK_DEV", "QA_PASS"),
        route("REJECTED", PREVIOUS_SENDER, "QA_REJECT"),
    ];

    let err = office
        .try_cmd(ClientCommand::UpdateAgentBlueprint {
            agent_id: mia.id.clone(),
            blueprint: looped.clone(),
            note: "Loop".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ErrCyclicDependency);
    assert!(
        err.message.contains("FULLSTACK_DEV") && err.message.contains("QA_TESTER"),
        "{}",
        err.message
    );
    let Some(CommandResult::Revisions { revisions }) = office
        .cmd(ClientCommand::GetRevisions {
            agent_id: mia.id.clone(),
        })
        .await
    else {
        panic!("no revisions")
    };
    assert_eq!(revisions.len(), 1, "nothing was saved");

    // The validator explains it before saving.
    let Some(CommandResult::Topology { report }) = office
        .cmd(ClientCommand::ValidateTopology {
            project_id: office.project_id.clone(),
            blueprint: looped,
            agent_id: Some(mia.id.clone()),
        })
        .await
    else {
        panic!("no report")
    };
    assert!(!report.valid);
    assert!(
        report.cycle.contains(&"QA_TESTER".to_owned())
            && report.cycle.contains(&"FULLSTACK_DEV".to_owned())
    );

    // The shipped topology (APPROVED → DONE) is a guarded loop.
    let Some(CommandResult::Topology { report }) = office
        .cmd(ClientCommand::ValidateTopology {
            project_id: office.project_id.clone(),
            blueprint: current,
            agent_id: Some(mia.id.clone()),
        })
        .await
    else {
        panic!("no report")
    };
    assert!(report.valid, "{:?}", report.error);

    // Hiring a role that closes an unguarded loop is refused too.
    let mut critic = from_template(&office, "QA_TESTER", "Cleo");
    critic.role_key = "CODE_CRITIC".into();
    critic.collaboration_topology.hands_off_to =
        vec![route("COMPLETED", "FULLSTACK_DEV", "REVIEW")];
    let kai = office.agent("Kai").await;
    let mut kai_bp = office.state(|s| s.blueprints[&kai.id].clone()).await;
    kai_bp.collaboration_topology.hands_off_to =
        vec![route("COMPLETED", "CODE_CRITIC", "CODE_SUBMIT")];
    office.hire(critic).await;
    let err = office
        .try_cmd(ClientCommand::UpdateAgentBlueprint {
            agent_id: kai.id.clone(),
            blueprint: kai_bp,
            note: "Send to the critic".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ErrCyclicDependency);
    office.stop().await;
}
