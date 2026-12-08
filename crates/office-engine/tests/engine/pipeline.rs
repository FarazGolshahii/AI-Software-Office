//! The three-agent pipeline (technical PRD §10) and rework routing (TC-ROUTE-01/02).

use office_protocol::*;
use office_testkit::MockReply;
use serde_json::json;

use crate::common::*;

const SUM_JS: &str = "function sum(a, b) {\n  return a + b;\n}\n\nmodule.exports = { sum };\n";
const SUM_TEST: &str = "const test = require('node:test');\nconst assert = require('node:assert');\nconst { sum } = require('../src/sum.js');\n\ntest('sum adds two numbers', () => {\n  assert.strictEqual(sum(2, 3), 5);\n});\n";

/// Analyst → Coder → QA with the real tools: a PRD in the library, code and a test written
/// through WASI, `node --test` run by the process runner, the task branch committed and landed
/// after QA, and the user's own checkout untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_agent_pipeline_builds_tests_and_lands() {
    let office = Office::new("three-agent").await;
    let m = &office.mock;
    m.on(
        turn("Nora"),
        MockReply::tools(vec![
            call(
                "wiki_write",
                json!({ "path": "docs/PRD.md", "content": "# Task SaaS PRD\n\n## Story 1\nAs a user I can add two numbers.\n- sum(2, 3) returns 5\n", "note": "First draft" }),
            ),
            call(
                "submit_handoff",
                json!({
                    "route_condition": "COMPLETED",
                    "executive_summary": "Wrote docs/PRD.md and planned one build task.",
                    "plan": { "tasks": [task("sum", "Sum function", "FULLSTACK_DEV", "BUILD", &[])], "stories": 1 }
                }),
            ),
        ]),
    );
    m.on(
        turn("Kai"),
        MockReply::tools(vec![
            call(
                "report_progress",
                json!({ "steps": ["Write sum", "Write the test", "Run the tests"], "current": 0 }),
            ),
            call(
                "fs_write",
                json!({ "path": "src/sum.js", "content": SUM_JS }),
            ),
            call(
                "fs_write",
                json!({ "path": "test/sum.test.js", "content": SUM_TEST }),
            ),
            call("sandbox_exec", json!({ "command": "node --test" })),
        ]),
    );
    m.on(
        turn("Kai"),
        MockReply::tool(
            "submit_handoff",
            json!({
                "route_condition": "COMPLETED",
                "executive_summary": "Added sum() and a passing test.",
                "artifacts_modified": [{ "path": "src/sum.js", "action": "CREATED" }, { "path": "test/sum.test.js", "action": "CREATED" }],
                "verification_evidence": { "commands_executed": ["node --test"], "exit_code": 0, "summary": "1 test passed" }
            }),
        ),
    );
    m.on(
        turn("Mia"),
        MockReply::tool("sandbox_exec", json!({ "command": "node --test" })),
    );
    m.on(
        turn("Mia"),
        MockReply::tool(
            "submit_handoff",
            json!({
                "route_condition": "APPROVED",
                "executive_summary": "All tests pass; sum(2, 3) is 5.",
                "verification_evidence": { "commands_executed": ["node --test"], "exit_code": 0, "summary": "pass" }
            }),
        ),
    );
    office.start().await;
    office.completed().await;

    let sum = office.task("Sum function").await;
    assert_eq!(sum.status, TaskStatus::Done);
    assert_eq!(sum.rework_count, 0);
    let branch = format!("ai-office/task-{}", sum.seq);
    assert_eq!(sum.git_branch.as_deref(), Some(branch.as_str()));

    // Kai's code ran green in the sandbox, and Mia saw it pass too.
    let kai = office.turns_of("Kai");
    assert!(
        kai[0].last_message.contains("Nora (PM_ANALYST)"),
        "the task message names the sender: {}",
        kai[0].last_message
    );
    assert!(
        kai[0].last_message.contains("Wrote docs/PRD.md"),
        "Kai starts from Nora's handoff"
    );
    assert!(
        kai[1].last_message.contains("exit code: 0"),
        "Kai's test run: {}",
        kai[1].last_message
    );
    let mia = office.turns_of("Mia");
    assert!(mia[0].last_message.contains("You are reviewing this task"));
    assert!(
        mia[1].last_message.contains("exit code: 0"),
        "Mia's test run: {}",
        mia[1].last_message
    );

    // Git: the task branch landed on the integration branch; the user's checkout never moved.
    let rt = office.rt();
    let repo = rt
        .repo
        .clone()
        .expect("the workspace became a git repository");
    assert!(rt.workdir.join("src/sum.js").exists());
    assert!(
        !office.workspace.join("src/sum.js").exists(),
        "agents never write the user's checkout"
    );
    // Nora's PRD and, after QA, the task branch landed; the decision log went on top at
    // delivery, so it travels with the code.
    let (_, delivered) = repo.integration_changes().unwrap();
    let paths: Vec<&str> = delivered.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "docs/DECISION_LOG.md",
            "docs/PRD.md",
            "src/sum.js",
            "test/sum.test.js"
        ],
        "the PRD and the task landed"
    );
    assert_ne!(
        repo.branch_tip(&repo.integration_branch()).unwrap(),
        repo.branch_tip(&branch).unwrap(),
        "the decision log is a commit of its own"
    );

    // Money: five model calls on the ledger.
    let Some(CommandResult::LedgerPage { entries, .. }) = office
        .cmd(ClientCommand::GetLedgerPage {
            project_id: office.project_id.clone(),
            before_id: None,
            limit: 50,
        })
        .await
    else {
        panic!("no ledger page")
    };
    assert_eq!(entries.len(), 5);
    assert!(entries.iter().all(|e| e.purpose == LedgerPurpose::Turn));

    // Library and decision log.
    let snapshot = office
        .engine
        .snapshot(Some(&office.project_id))
        .await
        .unwrap();
    let prd = snapshot
        .docs
        .iter()
        .find(|d| d.path == "docs/PRD.md")
        .expect("PRD in the library");
    assert!(prd.pinned);
    let log = std::fs::read_to_string(rt.workdir.join("docs/DECISION_LOG.md")).unwrap();
    assert!(log.contains("Delivered Task SaaS"), "{log}");
    assert!(log.contains("Started Task SaaS"), "{log}");

    // The floor saw three handoffs, each with a walk.
    assert_eq!(
        office
            .sink
            .count(|e| matches!(e, ServerEvent::HandoffDelivered { .. })),
        3
    );
    assert!(
        office
            .sink
            .count(|e| matches!(e, ServerEvent::AgentWalkTriggered { .. }))
            >= 2
    );
    assert!(
        office.sink.count(|e| matches!(
            e,
            ServerEvent::TokenStreamChunk {
                stream_type: StreamType::Code,
                ..
            }
        )) > 0,
        "code streamed live"
    );
    office.stop().await;
}

/// The requirements gate holds the team until the CEO approves, and the CEO's note lands in
/// the PRD.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requirements_gate_waits_for_the_ceo() {
    let gates = GateSettings {
        after_requirements: true,
        after_blueprint: false,
        before_delivery: false,
    };
    let office = Office::with("three-agent", gates, 5.0, &|_| {}).await;
    let m = &office.mock;
    m.on(
        turn("Nora"),
        MockReply::tools(vec![
            call("wiki_write", json!({ "path": "docs/PRD.md", "content": "# PRD\n\nAdd two numbers.\n" })),
            call(
                "submit_handoff",
                json!({
                    "route_condition": "COMPLETED",
                    "executive_summary": "PRD written, one build task planned.",
                    "plan": { "tasks": [task("sum", "Sum function", "FULLSTACK_DEV", "BUILD", &[])] }
                }),
            ),
        ]),
    );
    m.on(turn("Kai"), submit("COMPLETED", "Built sum()."));
    m.on(turn("Mia"), submit("APPROVED", "Verified sum()."));
    office.start().await;
    office
        .until("the requirements gate", |s| s.gate_pending())
        .await;

    let gate = office.task("Requirements sign-off").await;
    assert_eq!(gate.kind, TaskKind::Gate);
    assert_eq!(gate.status, TaskStatus::PausedHitl);
    assert_eq!(
        office.task("Sum function").await.status,
        TaskStatus::Backlog,
        "nobody starts before the gate"
    );
    let snapshot = office
        .engine
        .snapshot(Some(&office.project_id))
        .await
        .unwrap();
    assert_eq!(snapshot.budget.unwrap().state, BudgetState::Gate);
    assert!(
        snapshot
            .approvals
            .iter()
            .any(|a| a.kind == ApprovalKind::Gate)
    );
    assert!(office.alerts().iter().any(|a| a.alert_type == "GATE"));

    office
        .cmd(ClientCommand::ApproveGate {
            task_id: gate.id.clone(),
            approved: true,
            feedback: Some("Keep it tiny.".into()),
            append_to_doc: Some("docs/PRD.md".into()),
        })
        .await;
    office.completed().await;
    let rt = office.rt();
    let prd = std::fs::read_to_string(rt.workdir.join("docs/PRD.md")).unwrap();
    assert!(prd.contains("Keep it tiny."), "{prd}");
    let log = std::fs::read_to_string(rt.workdir.join("docs/DECISION_LOG.md")).unwrap();
    assert!(
        log.contains("Approved requirements sign-off with a note: Keep it tiny."),
        "{log}"
    );
    office.stop().await;
}

/// TC-ROUTE-01: QA's rejection goes back to the exact backend developer who submitted, not to
/// the other two, with `rework_count == 1`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_route_01_rework_returns_to_the_exact_sender() {
    let office = Office::new("scrum-only").await;
    office
        .hire(from_template(&office, "PM_ANALYST", "Nora"))
        .await;
    for name in ["Ravi", "Bea", "Ben"] {
        office
            .hire(from_template(&office, "BACKEND_DEV", name))
            .await;
    }
    office
        .hire(from_template(&office, "QA_TESTER", "Mia"))
        .await;
    let m = &office.mock;
    m.on(
        turn("Nora"),
        plan(vec![
            task("a", "Endpoint A", "BACKEND_DEV", "BUILD", &[]),
            task("b", "Endpoint B", "BACKEND_DEV", "BUILD", &[]),
            task("c", "Endpoint C", "BACKEND_DEV", "BUILD", &[]),
        ]),
    );
    m.on(
        role_on("BACKEND_DEV", "· Endpoint A"),
        submit("COMPLETED", "Endpoint A returns the list."),
    );
    m.on(
        role_on("BACKEND_DEV", "· Endpoint B"),
        submit("COMPLETED", "Endpoint B creates an item."),
    );
    m.on(
        role_on("BACKEND_DEV", "· Endpoint B"),
        submit("COMPLETED", "Endpoint B now returns 201."),
    );
    m.on(
        role_on("BACKEND_DEV", "· Endpoint C"),
        submit("COMPLETED", "Endpoint C deletes an item."),
    );
    m.on(
        turn("Mia").and_last("· Endpoint A"),
        submit("APPROVED", "Endpoint A passes its checks."),
    );
    m.on(
        turn("Mia").and_last("· Endpoint B"),
        reject(
            "POST /items returns 200 instead of 201.",
            "src/api/items.js",
            "Wrong status code",
        ),
    );
    m.on(
        turn("Mia").and_last("· Endpoint B"),
        submit("APPROVED", "B passes now."),
    );
    m.on(
        turn("Mia").and_last("· Endpoint C"),
        submit("APPROVED", "Endpoint C passes its checks."),
    );
    office.start().await;
    office.completed().await;

    let b = office.task("Endpoint B").await;
    assert_eq!(b.status, TaskStatus::Done);
    assert_eq!(b.rework_count, 1);
    // Who built B?
    let author = office
        .sink
        .events()
        .into_iter()
        .find_map(|r| match r.event {
            ServerEvent::HandoffDelivered { handoff }
                if handoff.task_id == b.id && handoff.handoff_type == "CODE_SUBMIT" =>
            {
                handoff.from_agent_id
            }
            _ => None,
        })
        .expect("B was submitted");
    let mia = office.agent("Mia").await;
    let rework = office
        .transitions()
        .into_iter()
        .find(|(t, to, _)| *t == b.id && *to == TaskStatus::RejectedRework)
        .expect("B went back for rework");
    assert_eq!(
        rework.2.as_deref(),
        Some(author.as_str()),
        "the rejection went to the exact sender"
    );
    // Nobody else ever held B.
    for (t, _, holder) in office.transitions() {
        if t == b.id
            && let Some(h) = holder
        {
            assert!(
                h == author || h == mia.id,
                "B was held by someone else: {h}"
            );
        }
    }
    // And the rework request came from the same desk.
    let name = office.state(|s| s.agents[&author].name.clone()).await;
    let b_requests: Vec<_> = office
        .mock
        .requests()
        .into_iter()
        .filter(|r| {
            r.system.contains("(role key: BACKEND_DEV)") && r.last_message.contains("· Endpoint B")
        })
        .collect();
    assert_eq!(b_requests.len(), 2);
    for r in &b_requests {
        assert!(r.system.contains(&format!("You are {name},")));
    }
    assert!(
        b_requests[1]
            .last_message
            .contains("This is rework round 1")
    );
    assert!(
        b_requests[1].last_message.contains("Wrong status code"),
        "the defect report reached the author"
    );
    office.stop().await;
}

/// TC-ROUTE-02: three rejections with `max_rework_cycles = 3` block the task, stop automatic
/// routing and raise a Critical alert; the CEO's directive unblocks it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_route_02_failure_loop_circuit_breaker() {
    let office = Office::new("three-agent").await;
    let m = &office.mock;
    m.on(
        turn("Nora"),
        plan(vec![task(
            "sum",
            "Sum function",
            "FULLSTACK_DEV",
            "BUILD",
            &[],
        )]),
    );
    for i in 1..=3 {
        m.on(
            turn("Kai"),
            submit("COMPLETED", &format!("Attempt {i} at sum().")),
        );
        m.on(
            turn("Mia"),
            reject(
                &format!("Rejection {i}: sum(2, 3) returns 6."),
                "src/sum.js",
                "Off by one",
            ),
        );
    }
    office.start().await;
    office.task_is("Sum function", TaskStatus::Blocked).await;

    let sum = office.task("Sum function").await;
    assert_eq!(sum.rework_count, 3);
    let alert = office
        .alerts()
        .into_iter()
        .find(|a| a.alert_type == "FAILURE_LOOP")
        .expect("Sam raised the failure-loop alert");
    assert_eq!(alert.severity, AlertSeverity::Critical);
    assert!(alert.message.contains("3 times"), "{}", alert.message);
    let kai = office.agent("Kai").await;
    assert_eq!(kai.state, AgentState::Blocked);
    // Routing halted: nobody calls a model any more.
    let calls = office.mock.request_count();
    assert_eq!(calls, 1 + 3 + 3);
    tokio::time::sleep(ms(400)).await;
    assert_eq!(
        office.mock.request_count(),
        calls,
        "automatic routing stopped"
    );

    // The CEO steps in with a directive; Kai reworks and Mia approves.
    m.on(
        turn("Kai").and_last("Use checked arithmetic"),
        submit("COMPLETED", "Fixed the off-by-one."),
    );
    m.on(turn("Mia"), submit("APPROVED", "sum(2, 3) is 5."));
    office
        .cmd(ClientCommand::ResumeAgent {
            agent_id: kai.id.clone(),
            directive: Some("Use checked arithmetic and add the 2 + 3 test.".into()),
            scope: DirectiveScope::Task,
        })
        .await;
    office.completed().await;
    assert!(
        office
            .state(|s| s.tasks.values().all(|t| t.status == TaskStatus::Done))
            .await
    );
    assert!(
        office.sink.count(
            |e| matches!(e, ServerEvent::AlertResolved { alert_id, .. } if *alert_id == alert.id)
        ) > 0,
        "the failure-loop alert closed"
    );
    office.stop().await;
}
