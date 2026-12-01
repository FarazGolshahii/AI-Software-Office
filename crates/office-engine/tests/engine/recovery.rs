//! Crash recovery (CHAOS-01 logic) and the low-disk guard.

use office_protocol::*;
use office_testkit::MockReply;
use serde_json::json;

use crate::common::*;

/// A power cut mid-turn: on restart the half-written file rolls back to the pre-turn
/// snapshot, the task resumes from its last safe point with a recovery notice, and the
/// database is intact.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chaos_01_restart_rolls_back_the_unfinished_turn_and_resumes() {
    let mut office = Office::new("three-agent").await;
    let m = office.mock.clone();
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
                json!({ "path": "src/sum.js", "content": "module.exports = (a, b) => a +" }),
            ),
            call(
                "consult_colleague",
                json!({ "target_role": "PM_ANALYST", "question": "Strings too?" }),
            ),
        ]),
    );
    m.on(consult_to("Nora"), MockReply::hanging());
    office.start().await;
    office.lease_on("src/sum.js").await;
    office.waiting_for_peer("Kai").await;
    let workdir = office.rt().workdir.clone();
    assert!(workdir.join("src/sum.js").exists());
    let sum = office.task("Sum function").await;
    assert_eq!(sum.status, TaskStatus::Executing);

    // Power cut, then the office starts again on the same home.
    m.on(
        turn("Kai"),
        submit("COMPLETED", "Restarted cleanly and finished sum()."),
    );
    m.on(
        turn("Mia"),
        submit("APPROVED", "Verified: sum(2, 3) returns 5."),
    );
    office.crash_and_restart().await;

    assert!(
        office.db.integrity_check().is_ok(),
        "PRAGMA integrity_check is ok"
    );
    office.completed().await;
    assert!(
        !workdir.join("src/sum.js").exists(),
        "the half-written file was rolled back"
    );

    let notice = office
        .alerts()
        .into_iter()
        .find(|a| a.alert_type == "RECOVERY")
        .expect("a recovery notice");
    assert_eq!(notice.severity, AlertSeverity::Info);
    assert!(
        notice.message.contains(&format!("{} resumed", sum.key)),
        "{}",
        notice.message
    );
    assert!(
        notice.message.contains("1 file rolled back"),
        "{}",
        notice.message
    );

    let kai = office.turns_of("Kai");
    let restarted = kai.last().unwrap();
    assert!(
        restarted.last_message.contains("The office restarted"),
        "{}",
        restarted.last_message
    );
    assert!(restarted.last_message.contains("src/sum.js"));

    let tid = sum.id.clone();
    let turns = office
        .db
        .read(move |c| office_db::work::turns_for_task(c, &tid))
        .await
        .unwrap();
    let dead = turns
        .iter()
        .find(|t| t.files.iter().any(|f| f.path == "src/sum.js"))
        .expect("the interrupted turn is on record");
    assert_eq!(dead.outcome, Some(TurnOutcome::Undone));
    assert!(dead.ended_at.is_some());
    office.stop().await;
}

/// Under the free-disk threshold everyone pauses with a Critical alert.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn low_disk_pauses_everyone() {
    let office = Office::with("three-agent", no_gates(), 5.0, &|c| {
        c.low_disk_mb = u64::MAX / 4
    })
    .await;
    let m = &office.mock;
    m.on(turn("Nora"), progress(0).with_delay(ms(200), ms(0)));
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
    office.start().await;
    let alerted = office
        .sink
        .wait_for(WAIT, |e| matches!(e, ServerEvent::ScrumAlert { alert } if alert.alert_type == "DISK_LOW" && alert.severity == AlertSeverity::Critical))
        .await;
    assert!(alerted, "no low-disk alert\n{}", office.dump().await);
    office
        .until("Nora pauses for the disk", |s| {
            s.agent_by_name("Nora").is_some_and(|a| {
                a.state == AgentState::Frozen && a.frozen_reason == Some(FrozenReason::DiskLow)
            })
        })
        .await;
    let discovery = office
        .state(|s| {
            s.tasks
                .values()
                .find(|t| t.phase == Phase::Discovery)
                .cloned()
                .unwrap()
        })
        .await;
    assert!(
        matches!(discovery.status, TaskStatus::Ready | TaskStatus::PausedHitl),
        "{}",
        discovery.status
    );
    assert!(
        !office
            .engine
            .snapshot(Some(&office.project_id))
            .await
            .unwrap()
            .running
    );
    assert!(
        office.mock.request_count() <= 1,
        "nobody starts another call"
    );
    office.stop().await;
}
