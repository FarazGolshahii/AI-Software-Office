//! The CEO's controls: tap on the shoulder (TC-LOCK-02, CHAOS-03), peer consults (TC-PEER-01)
//! and live prompt editing with rollback (TC-UI-03).

use office_engine::worker::conversation_key;
use office_protocol::*;
use office_testkit::{MockReply, MockTurn};
use serde_json::json;

use crate::common::*;

/// TC-LOCK-02 + CHAOS-03: a tap stops the agent within milliseconds and its lease is released
/// as the turn's guards drop; a barrage of ten taps keeps only the latest directive while the
/// decision log records all ten in order; resuming continues the same conversation without
/// repeating the interrupted call.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tap_on_the_shoulder_releases_leases_and_keeps_the_latest_directive() {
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
    m.on(
        turn("Kai"),
        MockReply::tools(vec![
            call(
                "fs_write",
                json!({ "path": "src/sum.js", "content": "module.exports = (a, b) => a + b;\n" }),
            ),
            call(
                "consult_colleague",
                json!({ "target_role": "PM_ANALYST", "question": "Should sum accept strings?" }),
            ),
        ]),
    );
    m.on(consult_to("Nora"), MockReply::hanging());
    office.start().await;
    office.lease_on("src/sum.js").await;
    office.waiting_for_peer("Kai").await;
    let kai = office.agent("Kai").await;
    let sum = office.task("Sum function").await;
    let rt = office.rt();

    let Some(CommandResult::Interrupted {
        latency_ms,
        lease_paths,
    }) = office
        .cmd(ClientCommand::InterruptAgent {
            agent_id: kai.id.clone(),
            directive: Some("D01 numbers only".into()),
        })
        .await
    else {
        panic!("no interrupt result")
    };
    eprintln!("tap on the shoulder: worker stopped {latency_ms:.2} ms after the command");
    assert!(latency_ms < 50.0, "the tap took {latency_ms:.1} ms");
    assert_eq!(lease_paths, vec!["src/sum.js".to_owned()]);
    assert!(
        rt.leases.held().is_empty(),
        "the lease dropped with the turn"
    );
    assert!(!rt.has_worker(&kai.id));
    assert_eq!(office.agent("Kai").await.state, AgentState::PausedHitl);
    assert_eq!(
        office.task("Sum function").await.status,
        TaskStatus::PausedHitl
    );

    // CHAOS-03: nine more taps in quick succession.
    for i in 2..=10 {
        office
            .cmd(ClientCommand::InterruptAgent {
                agent_id: kai.id.clone(),
                directive: Some(format!("D{i:02} numbers only")),
            })
            .await;
    }
    let notices = rt
        .conversations
        .lock()
        .unwrap()
        .get(&conversation_key(&sum.id, &kai.id))
        .map(|c| c.notices.clone())
        .expect("Kai's conversation is kept");
    let directives: Vec<&String> = notices
        .iter()
        .filter(|n| n.starts_with("CEO directive:"))
        .collect();
    assert_eq!(directives.len(), 1, "{notices:?}");
    assert!(directives[0].contains("D10"));
    let log = std::fs::read_to_string(rt.workdir.join("docs/DECISION_LOG.md")).unwrap();
    let positions: Vec<usize> = (1..=10)
        .map(|i| {
            log.find(&format!("Kai: D{i:02} numbers only"))
                .unwrap_or_else(|| panic!("D{i:02} missing from\n{log}"))
        })
        .collect();
    assert!(
        positions.windows(2).all(|w| w[0] > w[1]),
        "newest first, in the exact order: {positions:?}"
    );

    // Resume: Kai continues his own conversation with only the latest directive.
    m.on(
        turn("Kai"),
        submit("COMPLETED", "sum() now takes numbers only."),
    );
    m.on(turn("Mia"), submit("APPROVED", "Looks right."));
    office
        .cmd(ClientCommand::ResumeAgent {
            agent_id: kai.id.clone(),
            directive: None,
            scope: DirectiveScope::Task,
        })
        .await;
    office.completed().await;
    let kai_turns = office.turns_of("Kai");
    assert_eq!(kai_turns.len(), 2);
    let resumed = &kai_turns[1];
    assert!(
        resumed.last_message.contains("D10") && !resumed.last_message.contains("D09"),
        "{}",
        resumed.last_message
    );
    let body = resumed.body.to_string();
    assert!(
        body.contains("Not executed"),
        "the interrupted consult was answered, not repeated"
    );
    assert!(
        body.contains("Wrote src/sum.js"),
        "the finished write stays in Kai's memory"
    );
    office.stop().await;
}

/// TC-PEER-01: the frontend developer consults the backend developer mid-task; the backend
/// developer answers from its own context, and its own task carries on untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_peer_01_consult_answers_from_the_peers_context() {
    let office = Office::new("full-stack").await;
    let m = &office.mock;
    m.on(
        turn("Nora"),
        plan(vec![
            task("be", "Auth API", "BACKEND_DEV", "BUILD", &[]),
            task("fe", "Login page", "FRONTEND_DEV", "BUILD", &[]),
        ]),
    );
    m.on(
        turn("Ravi"),
        MockReply::tool(
            "fs_write",
            json!({ "path": "src/api/auth.js", "content": "// Expects `Authorization: Bearer <jwt>`.\nexport const token = (req) => req.headers.authorization;\n" }),
        ),
    );
    m.on(
        turn("Ravi"),
        submit("COMPLETED", "The auth API reads a Bearer token.").with_delay(ms(1500), ms(0)),
    );
    m.on(
        turn("Kai"),
        MockReply::tool(
            "consult_colleague",
            json!({ "target_role": "BACKEND_DEV", "question": "What is the auth header format?" }),
        )
        .with_delay(ms(300), ms(0)),
    );
    m.on(
        consult_to("Ravi"),
        MockReply::text("Send `Authorization: Bearer <jwt>`."),
    );
    m.on(
        turn("Kai"),
        submit("COMPLETED", "The login page sends the Bearer header."),
    );
    m.push(MockTurn::new(turn("Mia"), submit("APPROVED", "Reviewed and passing.")).times(2));
    office.start().await;
    office.completed().await;

    let requests = office.mock.requests();
    let consult = requests
        .iter()
        .find(|r| r.last_message.contains("asks you a quick question"))
        .expect("a consult request");
    assert!(
        consult.system.contains("You are Ravi,"),
        "Ravi answers as himself"
    );
    assert!(
        consult
            .last_message
            .contains("What is the auth header format?")
    );
    assert!(
        consult.last_message.contains("Wrote src/api/auth.js"),
        "from his working memory: {}",
        consult.last_message
    );
    assert!(consult.tool_names.is_empty(), "a consult has no tools");

    let kai = office.turns_of("Kai");
    assert!(
        kai[1].last_message.contains("Ravi (BACKEND_DEV) answered")
            && kai[1].last_message.contains("Bearer <jwt>")
    );
    let ravi = office.turns_of("Ravi");
    assert_eq!(ravi.len(), 2);
    let own = ravi[1].body.to_string();
    assert!(
        own.contains("Wrote src/api/auth.js"),
        "Ravi's own conversation continued"
    );
    assert!(
        !own.contains("auth header format"),
        "the consult stayed out of Ravi's task"
    );

    let Some(CommandResult::LedgerPage { entries, .. }) = office
        .cmd(ClientCommand::GetLedgerPage {
            project_id: office.project_id.clone(),
            before_id: None,
            limit: 50,
        })
        .await
    else {
        panic!("no ledger")
    };
    let ravi_id = office.agent("Ravi").await.id;
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.purpose == LedgerPurpose::Consult && e.agent_id == ravi_id)
            .count(),
        1
    );
    assert_eq!(
        office
            .sink
            .count(|e| matches!(e, ServerEvent::ConsultAnswered { .. })),
        1
    );
    office.stop().await;
}

/// TC-UI-03: edit an agent's prompt (rev 2), run a turn, roll back to rev 1 (saved as rev 3);
/// SQLite keeps every revision and the next model turn uses rev 1 byte for byte.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_ui_03_prompt_edit_and_rollback_reach_the_next_turn() {
    let office = Office::new("three-agent").await;
    let kai = office.agent("Kai").await;
    let rev1 = office.state(|s| s.blueprints[&kai.id].clone()).await;
    let mut edited = rev1.clone();
    edited
        .user_authored_prompt
        .mission_and_persona
        .push_str(" REV2: answer only in haiku.");
    office
        .cmd(ClientCommand::UpdateAgentBlueprint {
            agent_id: kai.id.clone(),
            blueprint: edited,
            note: "Haiku experiment".into(),
        })
        .await;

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
    m.on(turn("Kai"), progress(0).with_delay(ms(400), ms(0)));
    m.on(turn("Kai"), submit("COMPLETED", "Built sum()."));
    m.on(
        turn("Mia"),
        submit("APPROVED", "Verified: sum(2, 3) returns 5."),
    );
    office.start().await;
    // Kai's first turn runs on rev 2; roll back while it is in flight.
    let deadline = std::time::Instant::now() + WAIT;
    while office.turns_of("Kai").is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "Kai never started\n{}",
            office.dump().await
        );
        tokio::time::sleep(ms(10)).await;
    }
    office
        .cmd(ClientCommand::RollbackAgentRevision {
            agent_id: kai.id.clone(),
            rev: 1,
        })
        .await;
    office.completed().await;

    let turns = office.turns_of("Kai");
    assert_eq!(turns.len(), 2);
    assert!(turns[0].system.contains("REV2: answer only in haiku."));
    assert!(!turns[1].system.contains("REV2"));
    let rev1_text = office_engine::prompt::layer2(&rev1);
    assert!(
        turns[1].system.contains(&rev1_text),
        "the next turn uses rev 1 byte for byte"
    );

    let Some(CommandResult::Revisions { revisions }) = office
        .cmd(ClientCommand::GetRevisions {
            agent_id: kai.id.clone(),
        })
        .await
    else {
        panic!("no revisions")
    };
    let by_rev = |n: u32| {
        revisions
            .iter()
            .find(|r| r.rev == n)
            .unwrap_or_else(|| panic!("rev {n} missing"))
    };
    assert_eq!(revisions.len(), 3);
    assert_eq!(by_rev(2).source, RevisionSource::Edit);
    assert_eq!(by_rev(3).source, RevisionSource::Rollback);
    assert_eq!(by_rev(3).blueprint, by_rev(1).blueprint);
    assert_eq!(office.agent("Kai").await.current_rev, 3);
    office.stop().await;
}
