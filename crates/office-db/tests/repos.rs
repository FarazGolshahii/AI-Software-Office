//! Repository tests (plan P1.2): every aggregate round-trips through SQLite, constraints hold,
//! and the event log, ledger and vacuum behave as the daemon expects.

use office_db::*;
use office_protocol::*;
use serde_json::json;

fn open() -> (tempfile::TempDir, Db) {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("office.db")).unwrap();
    (dir, db)
}

fn seed(db: &Db) -> (Project, Agent, Agent) {
    let mut project = samples::project();
    project.workspace_path = "/tmp/ws".into();
    let mut kai = samples::agent();
    kai.current_task_id = None;
    let mut omar = samples::agent();
    omar.id = "agt_omar".into();
    omar.name = "Omar".into();
    omar.role = "ARCHITECT".into();
    omar.desk_slot = "A2".into();
    omar.current_task_id = None;
    let (p, k, o) = (project.clone(), kai.clone(), omar.clone());
    db.write_blocking(move |tx| {
        projects::insert(tx, &p)?;
        projects::upsert_settings(tx, &samples::settings(), 1)?;
        agents::insert(tx, &k, "prompt kai")?;
        agents::insert(tx, &o, "prompt omar")?;
        Ok(())
    })
    .unwrap();
    (project, kai, omar)
}

#[test]
fn projects_and_settings_round_trip() {
    let (_dir, db) = open();
    let (project, _, _) = seed(&db);
    let pid = project.id.clone();
    let got = db.read_blocking(move |c| projects::get(c, &pid)).unwrap();
    assert_eq!(got, project);
    let pid = project.id.clone();
    let settings = db
        .read_blocking(move |c| projects::get_settings(c, &pid))
        .unwrap();
    assert_eq!(settings.max_rework_cycles, 3);
    assert!(settings.gates.after_blueprint);

    let pid = project.id.clone();
    let spent = db
        .write_blocking(move |tx| projects::add_spent(tx, &pid, 0.25, 2))
        .unwrap();
    assert!((spent - 1.67).abs() < 1e-9);
    let pid = project.id.clone();
    let seq = db
        .read_blocking(move |c| projects::next_task_seq(c, &pid))
        .unwrap();
    assert_eq!(seq, 101);
    let summaries = db.read_blocking(projects::summaries).unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].tasks_total, 0);
}

#[test]
fn one_live_project_per_workspace() {
    let (_dir, db) = open();
    let (project, _, _) = seed(&db);
    let mut second = project.clone();
    second.id = "prj_2".into();
    second.slug = "other".into();
    let err = db
        .write_blocking(move |tx| projects::insert(tx, &second))
        .unwrap_err();
    assert!(err.is_constraint(), "{err}");
}

#[test]
fn agents_revisions_and_constraints() {
    let (_dir, db) = open();
    let (_, kai, _) = seed(&db);
    let rev = AgentRevision {
        agent_id: kai.id.clone(),
        rev: 1,
        blueprint: samples::blueprint(),
        note: "hired".into(),
        source: RevisionSource::Template,
        created_at: 5,
    };
    let r = rev.clone();
    db.write_blocking(move |tx| agents::insert_revision(tx, &r))
        .unwrap();
    let id = kai.id.clone();
    let back = db
        .read_blocking(move |c| agents::get_revision(c, &id, 1))
        .unwrap();
    assert_eq!(back, rev);
    let id = kai.id.clone();
    assert_eq!(
        db.read_blocking(move |c| agents::max_revision(c, &id))
            .unwrap(),
        1
    );

    // FROZEN requires a reason (schema CHECK).
    let id = kai.id.clone();
    let err = db
        .write_blocking(move |tx| agents::set_state(tx, &id, AgentState::Frozen, None, None))
        .unwrap_err();
    assert!(err.is_constraint());
    let id = kai.id.clone();
    db.write_blocking(move |tx| {
        agents::set_state(
            tx,
            &id,
            AgentState::Frozen,
            Some(FrozenReason::Benched),
            None,
        )
    })
    .unwrap();
    let id = kai.id.clone();
    let got = db.read_blocking(move |c| agents::get(c, &id)).unwrap();
    assert_eq!(got.state, AgentState::Frozen);
    assert_eq!(got.frozen_reason, Some(FrozenReason::Benched));

    // Role keys are upper case (ADR-0006).
    let mut bad = samples::agent();
    bad.id = "agt_bad".into();
    bad.name = "Bad".into();
    bad.desk_slot = "A4".into();
    bad.role = "frontend".into();
    bad.current_task_id = None;
    let err = db
        .write_blocking(move |tx| agents::insert(tx, &bad, ""))
        .unwrap_err();
    assert!(err.is_constraint());

    // Two active agents cannot share a desk.
    let mut twin = samples::agent();
    twin.id = "agt_twin".into();
    twin.name = "Twin".into();
    twin.current_task_id = None;
    let err = db
        .write_blocking(move |tx| agents::insert(tx, &twin, ""))
        .unwrap_err();
    assert!(err.is_constraint());
}

#[test]
fn tasks_dependencies_and_listing() {
    let (_dir, db) = open();
    let (project, kai, _) = seed(&db);
    let mut gate = samples::task();
    gate.id = "tsk_gate".into();
    gate.seq = 107;
    gate.key = task_key(107);
    gate.kind = TaskKind::Gate;
    gate.assigned_agent_id = None;
    gate.status = TaskStatus::Done;
    gate.depends_on = vec![];
    gate.progress = None;
    let mut work = samples::task();
    work.assigned_agent_id = Some(kai.id.clone());
    work.depends_on = vec!["tsk_gate".into()];
    let (g, w) = (gate.clone(), work.clone());
    db.write_blocking(move |tx| {
        tasks::insert(tx, &g)?;
        tasks::insert(tx, &w)?;
        Ok(())
    })
    .unwrap();
    let id = work.id.clone();
    let back = db.read_blocking(move |c| tasks::get(c, &id)).unwrap();
    assert_eq!(back, work);
    let pid = project.id.clone();
    let all = db.read_blocking(move |c| tasks::list(c, &pid)).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].seq, 107);
    assert_eq!(all[1].depends_on, vec!["tsk_gate".to_owned()]);
    let pid = project.id.clone();
    let deps = db
        .read_blocking(move |c| tasks::dependencies(c, &pid))
        .unwrap();
    assert_eq!(deps.len(), 1);
    // Self-dependency is refused.
    let id = work.id.clone();
    let err = db
        .write_blocking(move |tx| tasks::add_dependency(tx, &id, &id.clone()))
        .unwrap_err();
    assert!(matches!(err, DbError::Invalid(_)), "{err}");
    let pid = project.id.clone();
    assert_eq!(
        db.read_blocking(move |c| projects::next_task_seq(c, &pid))
            .unwrap(),
        112
    );
}

#[test]
fn ledger_alerts_approvals_events_and_wiki() {
    let (_dir, db) = open();
    let (project, kai, omar) = seed(&db);
    let pid = project.id.clone();
    let (k, o) = (kai.id.clone(), omar.id.clone());
    db.write_blocking(move |tx| {
        let mut e = samples::ledger_entry();
        e.project_id = pid.clone();
        e.agent_id = k.clone();
        e.task_id = None;
        e.turn_id = None;
        money::insert_entry(tx, &e)?;
        e.agent_id = o.clone();
        e.model_id = "anthropic/claude-sonnet-5".into();
        e.cost_usd = 0.041;
        money::insert_entry(tx, &e)?;
        Ok(())
    })
    .unwrap();
    let pid = project.id.clone();
    let by_agent = db.read_blocking(move |c| money::by_agent(c, &pid)).unwrap();
    assert_eq!(by_agent[0].agent_id, omar.id);
    let pid = project.id.clone();
    let page = db
        .read_blocking(move |c| money::page(c, &pid, None, 1))
        .unwrap();
    assert_eq!(page.len(), 1);
    assert!((page[0].cost_usd - 0.041).abs() < 1e-12);
    let price = db
        .read_blocking(|c| money::price(c, "deepseek/deepseek-v4"))
        .unwrap()
        .unwrap();
    assert_eq!(price.output_per_mtok, 5.8);

    // Alerts dedupe while open.
    let mut alert = samples::alert();
    alert.project_id = project.id.clone();
    alert.task_id = None;
    alert.agent_id = Some(kai.id.clone());
    let a = alert.clone();
    assert!(
        db.write_blocking(move |tx| decisions::insert_alert(tx, &a))
            .unwrap()
    );
    let mut dup = alert.clone();
    dup.id = "alr_dup".into();
    assert!(
        !db.write_blocking(move |tx| decisions::insert_alert(tx, &dup))
            .unwrap()
    );
    let id = alert.id.clone();
    assert!(
        db.write_blocking(move |tx| decisions::set_alert_status(tx, &id, AlertStatus::Resolved, 9))
            .unwrap()
    );
    let mut again = alert.clone();
    again.id = "alr_again".into();
    assert!(
        db.write_blocking(move |tx| decisions::insert_alert(tx, &again))
            .unwrap()
    );
    let pid = project.id.clone();
    let last = db
        .read_blocking(move |c| decisions::last_alert_time(c, &pid, "FAILURE_LOOP:tsk_108"))
        .unwrap();
    assert!(last.is_some());

    // Approvals resolve once.
    let mut approval = samples::approval();
    approval.project_id = project.id.clone();
    approval.task_id = None;
    approval.agent_id = Some(kai.id.clone());
    let a = approval.clone();
    db.write_blocking(move |tx| decisions::insert_approval(tx, &a))
        .unwrap();
    let id = approval.id.clone();
    let resolved = db
        .write_blocking(move |tx| {
            decisions::resolve_approval(
                tx,
                &id,
                ApprovalStatus::ApprovedOnce,
                &json!({"by":"user"}),
                10,
            )
        })
        .unwrap();
    assert_eq!(resolved.status, ApprovalStatus::ApprovedOnce);
    let id = approval.id.clone();
    let err = db
        .write_blocking(move |tx| {
            decisions::resolve_approval(tx, &id, ApprovalStatus::Denied, &json!({}), 11)
        })
        .unwrap_err();
    assert!(matches!(err, DbError::Conflict(_)));

    // Events get increasing sequence numbers and filter by project.
    let pid = project.id.clone();
    let seqs = db
        .write_blocking(move |tx| {
            let a = office_db::events::append(tx, Some(&pid), 1, "TaskUpdated", "system", "{}")?;
            let b = office_db::events::append(tx, None, 2, "ProviderStatus", "system", "{}")?;
            let c =
                office_db::events::append(tx, Some("prj_other"), 3, "TaskUpdated", "system", "{}");
            Ok((a, b, c.is_err()))
        })
        .unwrap();
    assert!(seqs.1 > seqs.0);
    assert!(seqs.2, "events reference projects");
    let pid = project.id.clone();
    let after = db
        .read_blocking(move |c| office_db::events::after(c, Some(&pid), 0, 10))
        .unwrap();
    assert_eq!(after.len(), 2);

    // Library revisions keep their content.
    let mut doc = samples::wiki_doc();
    doc.project_id = project.id.clone();
    doc.owner_agent_id = Some(omar.id.clone());
    let d = doc.clone();
    db.write_blocking(move |tx| {
        wiki::upsert_doc(tx, &d)?;
        wiki::insert_revision(tx, &samples::wiki_revision(), "# API v3")?;
        Ok(())
    })
    .unwrap();
    let id = doc.id.clone();
    let content = db
        .read_blocking(move |c| wiki::revision_content(c, &id, "v3 draft"))
        .unwrap();
    assert_eq!(content, "# API v3");
    let pid = project.id.clone();
    assert_eq!(
        db.read_blocking(move |c| wiki::pinned_docs(c, &pid))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn library_readers_are_each_agents_latest_read_per_document() {
    let (_dir, db) = open();
    let (project, kai, omar) = seed(&db);
    let mut api = samples::wiki_doc();
    api.project_id = project.id.clone();
    api.owner_agent_id = Some(omar.id.clone());
    let mut arch = api.clone();
    arch.id = "doc_arch".into();
    arch.path = "docs/ARCHITECTURE.md".into();
    let (a, b, k, o) = (api.clone(), arch.clone(), kai.id.clone(), omar.id.clone());
    db.write_blocking(move |tx| {
        wiki::upsert_doc(tx, &a)?;
        wiki::upsert_doc(tx, &b)?;
        wiki::record_read(tx, &a.id, &k, "Task start · TSK-111", 100)?;
        wiki::record_read(tx, &a.id, &o, "Blueprint input", 200)?;
        wiki::record_read(tx, &b.id, &k, "Task start · TSK-111", 150)?;
        wiki::record_read(tx, &a.id, &k, "Consult: is task.status an enum?", 300)?;
        Ok(())
    })
    .unwrap();
    let read = |per_doc: u32, limit: u32| {
        let pid = project.id.clone();
        db.read_blocking(move |c| wiki::project_readers(c, &pid, per_doc, limit))
            .unwrap()
            .into_iter()
            .map(|r| (r.doc_id, r.agent_id, r.reason, r.at))
            .collect::<Vec<_>>()
    };
    // Kai's earlier read of the API contracts gives way to his latest one.
    assert_eq!(
        read(8, 100),
        vec![
            (
                api.id.clone(),
                kai.id.clone(),
                "Consult: is task.status an enum?".to_owned(),
                300
            ),
            (
                api.id.clone(),
                omar.id.clone(),
                "Blueprint input".to_owned(),
                200
            ),
            (
                arch.id.clone(),
                kai.id.clone(),
                "Task start · TSK-111".to_owned(),
                150
            ),
        ]
    );
    // At most `per_doc` readers of each document, and `limit` in all.
    let ats = |rows: Vec<(String, String, String, i64)>| {
        rows.into_iter().map(|r| r.3).collect::<Vec<_>>()
    };
    assert_eq!(ats(read(1, 100)), vec![300, 150]);
    assert_eq!(ats(read(8, 2)), vec![300, 200]);
    // Other projects' documents stay out.
    let none = db
        .read_blocking(|c| wiki::project_readers(c, "prj_other", 8, 100))
        .unwrap();
    assert!(none.is_empty());
}

#[test]
fn settings_policy_and_providers() {
    let (_dir, db) = open();
    let streams: u32 = db
        .read_blocking(|c| config::get_setting(c, "max_active_streams", 1))
        .unwrap();
    assert_eq!(streams, 4);
    db.write_blocking(|tx| config::set_setting(tx, "max_active_streams", &6, 1))
        .unwrap();
    let streams: u32 = db
        .read_blocking(|c| config::get_setting(c, "max_active_streams", 1))
        .unwrap();
    assert_eq!(streams, 6);

    let rules = db.read_blocking(config::policy_rules).unwrap();
    assert!(
        rules
            .iter()
            .any(|r| r.tier == PolicyTier::Deny && r.pattern == "sudo" && r.locked)
    );
    let err = db
        .write_blocking(|tx| config::add_policy_rule(tx, PolicyTier::Deny, "rm"))
        .unwrap_err();
    assert!(matches!(err, DbError::Invalid(_)));
    let id = db
        .write_blocking(|tx| config::add_policy_rule(tx, PolicyTier::Allow, "pnpm lint"))
        .unwrap();
    db.write_blocking(move |tx| config::remove_policy_rule(tx, id))
        .unwrap();
    let sudo = rules.iter().find(|r| r.pattern == "sudo").unwrap().id;
    assert!(
        db.write_blocking(move |tx| config::remove_policy_rule(tx, sudo))
            .is_err()
    );

    let p = samples::provider();
    db.write_blocking(move |tx| config::upsert_provider(tx, &p))
        .unwrap();
    let back = db
        .read_blocking(|c| config::provider(c, "openrouter"))
        .unwrap();
    assert_eq!(back, samples::provider());
}

#[tokio::test]
async fn tool_log_vacuum_removes_old_rows() {
    let (_dir, db) = open();
    let (project, kai, _) = seed(&db);
    let mut task = samples::task();
    task.project_id = project.id.clone();
    task.assigned_agent_id = Some(kai.id.clone());
    task.depends_on.clear();
    let mut turn = samples::turn();
    turn.agent_id = kai.id.clone();
    let day = 86_400_000;
    db.write(move |tx| {
        tasks::insert(tx, &task)?;
        work::insert_turn(tx, &turn)?;
        work::insert_tool_log(tx, &turn.id, "sandbox_exec", "old", "", Some(0), 1_000)?;
        work::insert_tool_log(tx, &turn.id, "sandbox_exec", "new", "", Some(0), 9 * day)?;
        Ok(())
    })
    .await
    .unwrap();
    let deleted = db.vacuum_tool_logs(7, 9 * day).await.unwrap();
    assert_eq!(deleted, 1);
    let left = db
        .read(|c| work::tool_logs_for_turn(c, "trn_01jdturn000000000000000000"))
        .await
        .unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].stdout, "new");
    db.checkpoint().await.unwrap();
    assert_eq!(db.integrity_check().unwrap(), "ok");
}

#[test]
fn concurrent_writers_never_see_busy() {
    // Stress A asks for zero SQLITE_BUSY: every write goes through the one writer thread.
    let (_dir, db) = open();
    let (project, kai, _) = seed(&db);
    let mut handles = Vec::new();
    for t in 0..8 {
        let db = db.clone();
        let pid = project.id.clone();
        let aid = kai.id.clone();
        handles.push(std::thread::spawn(move || {
            for i in 0..100 {
                let (pid, aid) = (pid.clone(), aid.clone());
                db.write_blocking(move |tx| {
                    office_db::events::append(tx, Some(&pid), i, "LedgerEntry", &aid, "{}")?;
                    projects::add_spent(tx, &pid, 0.001, i)?;
                    Ok(())
                })
                .unwrap_or_else(|e| panic!("writer {t} failed: {e}"));
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let pid = project.id.clone();
    let p = db.read_blocking(move |c| projects::get(c, &pid)).unwrap();
    assert!((p.spent_usd - (1.42 + 0.8)).abs() < 1e-6);
}
