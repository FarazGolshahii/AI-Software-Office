//! TC-BUDGET-01/02: the 80 % warning, the 100 % freeze at step boundaries, and the top-up
//! that resumes every agent without repeating a call.

use office_protocol::*;

use crate::common::*;

const WORKERS: [&str; 4] = ["Ana", "Ben", "Cyd", "Dev"];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_budget_01_02_warn_freeze_and_resume_without_repeats() {
    let office = Office::with("scrum-only", no_gates(), 0.8, &|_| {}).await;
    // $1 per million tokens: every scripted call below reports 150,000 tokens, i.e. $0.15.
    // Nora's plan and the four first steps come to $0.75: past the 80 % warning ($0.64), under
    // the $0.80 cap. Whichever second step finishes first crosses the cap.
    office
        .cmd(ClientCommand::UpdatePricing {
            prices: vec![
                flat_price("anthropic/claude-sonnet-5"),
                flat_price("deepseek/deepseek-v4"),
            ],
        })
        .await;
    office
        .hire(from_template(&office, "PM_ANALYST", "Nora"))
        .await;
    for name in WORKERS {
        let mut bp = from_template(&office, "BACKEND_DEV", name);
        bp.collaboration_topology.hands_off_to = vec![route("COMPLETED", ROUTE_DONE, "DONE")];
        bp.collaboration_topology.collaborates_with.clear();
        office.hire(bp).await;
    }
    let m = &office.mock;
    let cost = |r: office_testkit::MockReply| r.with_usage(150_000, 0, 0);
    m.on(
        turn("Nora"),
        cost(plan(vec![
            task("a", "Task A", "BACKEND_DEV", "BUILD", &[]),
            task("b", "Task B", "BACKEND_DEV", "BUILD", &[]),
            task("c", "Task C", "BACKEND_DEV", "BUILD", &[]),
            task("d", "Task D", "BACKEND_DEV", "BUILD", &[]),
        ])),
    );
    for name in WORKERS {
        m.on(turn(name), cost(progress(0)).with_delay(ms(60), ms(0)));
        // Workers start their tasks at different times (the scheduler assigns them one by one),
        // so the second steps are answered only once all nine calls so far have arrived: the
        // plan, four first steps and four second steps. All four are then in flight when the
        // cap trips, and none can reach a third step first.
        m.on(
            turn(name),
            cost(progress(1))
                .with_delay(ms(60), ms(0))
                .after_requests(9),
        );
        m.on(
            turn(name),
            cost(submit("COMPLETED", &format!("{name} finished the task.")))
                .with_delay(ms(60), ms(0)),
        );
    }
    office.start().await;

    // 80 %: Sam warns once.
    let warned = office
        .sink
        .wait_for(WAIT, |e| matches!(e, ServerEvent::ScrumAlert { alert } if alert.alert_type == "BUDGET_SOFT_CAP"))
        .await;
    assert!(warned, "no soft-cap warning\n{}", office.dump().await);

    // 100 %: every worker stops at its next step boundary, task parked.
    office
        .until("all four frozen by the cap", |s| {
            WORKERS.iter().all(|n| {
                s.agent_by_name(n).is_some_and(|a| {
                    a.state == AgentState::Frozen
                        && a.frozen_reason == Some(FrozenReason::BudgetCap)
                        && a.current_task_id
                            .as_ref()
                            .and_then(|t| s.tasks.get(t))
                            .is_some_and(|t| t.status == TaskStatus::PausedHitl)
                })
            })
        })
        .await;
    let cap = office
        .alerts()
        .into_iter()
        .find(|a| a.alert_type == "BUDGET_CAP")
        .expect("the cap alert");
    assert_eq!(cap.severity, AlertSeverity::Critical);
    let snapshot = office
        .engine
        .snapshot(Some(&office.project_id))
        .await
        .unwrap();
    assert_eq!(snapshot.budget.as_ref().unwrap().state, BudgetState::Frozen);
    assert!(!snapshot.running);
    // Nora's plan, round one (4 calls) and round two (4 calls; the 6th crossed the cap while
    // the 7th, 8th and 9th were already streaming). Nothing after that.
    assert_eq!(office.mock.request_count(), 9, "{}", office.dump().await);
    tokio::time::sleep(ms(300)).await;
    assert_eq!(
        office.mock.request_count(),
        9,
        "nobody calls a model while frozen"
    );
    let spent = office.state(|s| s.project.spent_usd).await;
    assert!((spent - 1.35).abs() < 1e-9, "spent ${spent}");

    // TC-BUDGET-02: raise the cap; everyone resumes where they stopped.
    office
        .cmd(ClientCommand::UpdateBudgetLimit {
            project_id: Some(office.project_id.clone()),
            new_limit_usd: 3.0,
            resume_all: true,
            warn_again: true,
        })
        .await;
    office.completed().await;
    assert_eq!(office.mock.request_count(), 13, "no call was repeated");
    for title in ["Task A", "Task B", "Task C", "Task D"] {
        let t = office.task(title).await;
        let progress_calls = office.sink.count(
            |e| matches!(e, ServerEvent::ProgressUpdated { task_id, .. } if *task_id == t.id),
        );
        assert_eq!(
            progress_calls, 2,
            "{title} ran each report_progress exactly once"
        );
    }
    for name in WORKERS {
        let turns = office.turns_of(name);
        assert_eq!(turns.len(), 3);
        // The resumed call continues the conversation: both earlier results are in it.
        let body = turns[2].body.to_string();
        assert_eq!(
            body.matches("Progress noted").count(),
            2,
            "{name}'s resumed turn kept its history"
        );
    }
    assert!(
        office.sink.count(
            |e| matches!(e, ServerEvent::AlertResolved { alert_id, .. } if *alert_id == cap.id)
        ) > 0
    );
    let spent = office.state(|s| s.project.spent_usd).await;
    assert!((spent - 1.95).abs() < 1e-9, "spent ${spent}");
    let log = std::fs::read_to_string(office.rt().workdir.join("docs/DECISION_LOG.md")).unwrap();
    assert!(
        log.contains("Raised the budget cap from $0.80 to $3.00"),
        "{log}"
    );
    office.stop().await;
}
