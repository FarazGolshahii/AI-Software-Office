//! Crash recovery and the disk guard (plan P1.7 "Recovery", QA plan CHAOS-01,
//! `security_sandboxing_resilience_specification.md` §7).
//!
//! At start-up, after SQLite has replayed its WAL (it does so on open):
//! 1. Turns that never finished are closed. The files each one had touched (recorded as it wrote
//!    them) roll back to its pre-turn snapshot, so no half-written file survives; those turns
//!    are marked `UNDONE`, the rest `INTERRUPTED`.
//! 2. Live projects load. Work that was mid-flight returns to the queue: `EXECUTING` tasks become
//!    `READY` and their agent keeps first claim (the conversation died with the process, so the
//!    agent starts over from its inbox, the task branch and the files on disk), or
//!    `PAUSED_HITL` when a dead turn's files could not be rolled back, so the CEO looks first.
//!    Agents that were thinking, coding, testing, walking or waiting for a slot become idle;
//!    approvals, questions, gates, the bench and budget freezes stay exactly as they were.
//! 3. The budget breakers and the disk check run again, Sam's ticker starts, an Info alert
//!    tells the CEO what happened, and the scheduler resumes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use office_db::{projects as db_projects, work as db_work};
use office_protocol::*;
use office_scrum::AlertSpec;

use crate::Engine;
use crate::runtime::ProjectRuntime;
use crate::worker::conversation_key;

/// Sam's tick checks free disk space at most this often.
const DISK_CHECK_MS: i64 = 30_000;

/// What recovery did to one project (tests and the recovery alert read it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecoveryReport {
    /// Tasks back in the queue (`READY`, or `IN_REVIEW` for their reviewer).
    pub resumed: Vec<String>,
    /// Tasks held for the CEO because a dead turn's files could not be rolled back.
    pub held: Vec<String>,
    /// Files restored to their pre-turn content.
    pub rolled_back: Vec<String>,
    /// Turns closed.
    pub interrupted_turns: usize,
}

/// Runs crash recovery over every project in the database.
pub(crate) async fn recover(engine: &Engine) -> Result<(), ErrorInfo> {
    let open = engine
        .db
        .read(db_work::open_turns)
        .await
        .map_err(ErrorInfo::from)?;
    let mut by_task: BTreeMap<TaskId, Vec<Turn>> = BTreeMap::new();
    for turn in open {
        by_task.entry(turn.task_id.clone()).or_default().push(turn);
    }
    let projects = engine
        .db
        .read(db_projects::list)
        .await
        .map_err(ErrorInfo::from)?;
    for project in projects {
        if project.status == ProjectStatus::Archived {
            continue;
        }
        let rt = match engine.load_runtime(&project.id).await {
            Ok(rt) => rt,
            Err(e) => {
                tracing::warn!("cannot load project {}: {e}", project.name);
                continue;
            }
        };
        let task_ids: BTreeSet<TaskId> = rt.state.lock().await.tasks.keys().cloned().collect();
        let turns: Vec<Turn> = task_ids
            .iter()
            .filter_map(|t| by_task.remove(t))
            .flatten()
            .collect();
        let live = matches!(
            project.status,
            ProjectStatus::Active | ProjectStatus::Paused
        );
        let report = resume_project(engine, &rt, turns, live).await;
        if live {
            announce(engine, &rt, &report).await;
            engine.start_ticker(&rt);
        }
    }
    // Turns of archived or deleted projects: just close them.
    let leftover: Vec<Turn> = by_task.into_values().flatten().collect();
    if !leftover.is_empty() {
        close_turns(engine, leftover, &BTreeSet::new()).await;
    }
    for rt in engine.runtimes() {
        engine.schedule(&rt).await;
    }
    Ok(())
}

/// Closes dead turns: rolled-back ones as `UNDONE`, the rest as `INTERRUPTED`.
async fn close_turns(engine: &Engine, turns: Vec<Turn>, rolled_back: &BTreeSet<TurnId>) {
    let now = now_ms();
    let closed: Vec<Turn> = turns
        .into_iter()
        .map(|mut t| {
            t.ended_at = Some(now);
            t.outcome = Some(if rolled_back.contains(&t.id) {
                TurnOutcome::Undone
            } else {
                TurnOutcome::Interrupted
            });
            t
        })
        .collect();
    let c2 = closed.clone();
    if let Err(e) = engine
        .db
        .write(move |tx| {
            for t in &c2 {
                db_work::update_turn(tx, t)?;
            }
            Ok(())
        })
        .await
    {
        tracing::warn!("cannot close interrupted turns: {e}");
    }
}

/// Rolls back one project's dead turns and puts its in-flight work back in the queue.
pub(crate) async fn resume_project(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    mut turns: Vec<Turn>,
    live: bool,
) -> RecoveryReport {
    let mut report = RecoveryReport {
        interrupted_turns: turns.len(),
        ..RecoveryReport::default()
    };
    // Newest first, so a file two dead turns touched ends at the oldest snapshot.
    turns.sort_by_key(|t| std::cmp::Reverse(t.started_at));
    let mut dirty: BTreeSet<TaskId> = BTreeSet::new();
    let mut undone: BTreeSet<TurnId> = BTreeSet::new();
    let mut touched: BTreeMap<TaskId, Vec<String>> = BTreeMap::new();
    for turn in &turns {
        let paths: Vec<String> = turn.files.iter().map(|f| f.path.clone()).collect();
        if paths.is_empty() {
            continue;
        }
        touched
            .entry(turn.task_id.clone())
            .or_default()
            .extend(paths.iter().cloned());
        match (rt.repo.clone(), turn.snapshot_tree.clone()) {
            (Some(repo), Some(snapshot)) => {
                let p2 = paths.clone();
                match tokio::task::spawn_blocking(move || repo.restore_paths(&snapshot, &p2)).await
                {
                    Ok(Ok(changed)) => {
                        report.rolled_back.extend(changed);
                        undone.insert(turn.id.clone());
                    }
                    Ok(Err(e)) => {
                        tracing::warn!("cannot roll back turn {}: {e}", turn.id);
                        dirty.insert(turn.task_id.clone());
                    }
                    Err(e) => {
                        tracing::warn!("cannot roll back turn {}: {e}", turn.id);
                        dirty.insert(turn.task_id.clone());
                    }
                }
            }
            // No snapshot (no git, or snapshots off): the files may be half-written.
            _ => {
                dirty.insert(turn.task_id.clone());
            }
        }
    }
    report.rolled_back.sort();
    report.rolled_back.dedup();
    close_turns(engine, turns.clone(), &undone).await;
    for turn in turns.iter().filter(|t| undone.contains(&t.id)) {
        let mut t = turn.clone();
        t.outcome = Some(TurnOutcome::Undone);
        engine.emit(
            Some(&rt.id),
            &t.agent_id.clone(),
            ServerEvent::TurnFinished { turn: t },
        );
    }
    if !live {
        return report;
    }

    let mut state = rt.state.lock().await;
    state.running = state.project.status != ProjectStatus::Paused
        && !state
            .agents
            .values()
            .any(|a| a.frozen_reason == Some(FrozenReason::Paused));
    state.disk_low = state
        .agents
        .values()
        .any(|a| a.frozen_reason == Some(FrozenReason::DiskLow));
    let ids: Vec<TaskId> = state.tasks.keys().cloned().collect();
    for id in ids {
        let task = state.tasks[&id].clone();
        if task.kind != TaskKind::Work {
            continue;
        }
        // A holder that no longer works here loses the claim.
        let holder = task
            .assigned_agent_id
            .clone()
            .filter(|a| state.agents.contains_key(a));
        if holder.is_none() && task.assigned_agent_id.is_some() {
            if let Some(t) = state.tasks.get_mut(&id) {
                t.assigned_agent_id = None;
            }
            let _ = engine.save_task(rt, &mut state, &id).await;
        }
        let in_flight = match task.status {
            TaskStatus::Executing => true,
            TaskStatus::InReview => holder.is_some() && dirty.contains(&id),
            _ => false,
        };
        if !in_flight && !(task.status == TaskStatus::InReview && holder.is_some()) {
            continue;
        }
        let files = touched.get(&id).cloned().unwrap_or_default();
        if dirty.contains(&id) {
            let _ = engine
                .move_task(
                    rt,
                    &mut state,
                    &id,
                    TaskStatus::PausedHitl,
                    Some("the office restarted mid-turn".into()),
                )
                .await;
            report.held.push(task.key.clone());
            let mut spec = AlertSpec::new(AlertSeverity::NeedsYou, "RECOVERY_REVIEW", format!("RECOVERY_REVIEW:{id}"))
                .titled(
                    format!("Check {} before it continues", task.key),
                    format!(
                        "The office stopped in the middle of a turn and could not roll back {}. Look at the files, then resume the agent.",
                        if files.is_empty() { "its files".to_owned() } else { files.join(", ") }
                    ),
                )
                .task(id.clone());
            if let Some(h) = &holder {
                spec = spec.agent(h.clone()).action(
                    "RESUME",
                    "Resume",
                    Some(serde_json::json!({ "agent_id": h })),
                );
            }
            engine.raise_alert(rt, spec).await;
            if let Some(h) = &holder {
                let _ = engine
                    .set_agent_state(
                        rt,
                        &mut state,
                        h,
                        AgentState::PausedHitl,
                        None,
                        Some(Some(id.clone())),
                        Some("Needs you".into()),
                    )
                    .await;
            }
        } else {
            if task.status == TaskStatus::Executing {
                // Back in the queue; its agent keeps first claim.
                let _ = engine
                    .move_task(
                        rt,
                        &mut state,
                        &id,
                        TaskStatus::Ready,
                        Some("the office restarted".into()),
                    )
                    .await;
            }
            report.resumed.push(task.key.clone());
        }
        if let Some(h) = &holder {
            let rolled: Vec<&String> = files
                .iter()
                .filter(|f| report.rolled_back.contains(f))
                .collect();
            let note = if rolled.is_empty() {
                format!(
                    "The office restarted while you were working on {}. Your conversation was lost: re-read what you need and continue from the files on disk.",
                    task.key
                )
            } else {
                format!(
                    "The office restarted while you were working on {}. Your unfinished turn was rolled back, so these files are back as they were before it: {}. Re-read what you need and continue.",
                    task.key,
                    rolled
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            rt.with_conversation(&conversation_key(&id, h), |c| c.notices.push(note));
        }
    }
    // Agents that were mid-turn are idle again; a task in flight stays theirs.
    let agents: Vec<Agent> = state.agents.values().cloned().collect();
    for agent in agents {
        if !matches!(
            agent.state,
            AgentState::Thinking
                | AgentState::Coding
                | AgentState::Testing
                | AgentState::Moving
                | AgentState::WaitingSlot
                | AgentState::WaitingForPeer
        ) {
            continue;
        }
        let keep = agent.current_task_id.clone().filter(|t| {
            state.tasks.get(t).is_some_and(|t| {
                t.assigned_agent_id.as_deref() == Some(agent.id.as_str())
                    && t.status != TaskStatus::Done
            })
        });
        let _ = engine
            .set_agent_state(
                rt,
                &mut state,
                &agent.id,
                AgentState::Idle,
                None,
                Some(keep),
                None,
            )
            .await;
    }
    // The breakers run again (a cap reached before the crash freezes again).
    engine.check_budget(rt, &mut state).await;
    drop(state);
    engine.check_disk(rt, true).await;
    report
}

/// The recovery notice (CHAOS-01's "executive recovery notice").
async fn announce(engine: &Engine, rt: &Arc<ProjectRuntime>, report: &RecoveryReport) {
    if report.interrupted_turns == 0 && report.resumed.is_empty() && report.held.is_empty() {
        return;
    }
    let mut parts = Vec::new();
    if !report.resumed.is_empty() {
        parts.push(format!(
            "{} resumed from the last safe point",
            list(&report.resumed)
        ));
    }
    if !report.rolled_back.is_empty() {
        parts.push(format!(
            "{} rolled back to before the unfinished turn",
            plural(report.rolled_back.len(), "file")
        ));
    }
    if !report.held.is_empty() {
        parts.push(format!("{} waits for you", list(&report.held)));
    }
    let message = if parts.is_empty() {
        "Nothing was lost.".to_owned()
    } else {
        format!("{}. Nothing else was lost.", capitalize(&parts.join("; ")))
    };
    let spec = AlertSpec::new(
        AlertSeverity::Info,
        "RECOVERY",
        format!("RECOVERY:{}", now_ms()),
    )
    .titled(
        "The office restarted after an unexpected stop",
        message.clone(),
    )
    .details(serde_json::json!({
        "resumed": report.resumed,
        "held": report.held,
        "rolled_back": report.rolled_back,
        "interrupted_turns": report.interrupted_turns,
    }));
    engine.raise_alert(rt, spec).await;
    engine.activity(
        rt,
        "system",
        format!("recovered after an unexpected stop: {message}"),
        None,
        None,
    );
}

fn list(keys: &[String]) -> String {
    match keys.len() {
        0 => String::new(),
        1 => keys[0].clone(),
        n => format!("{} and {}", keys[..n - 1].join(", "), keys[n - 1]),
    }
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

impl Engine {
    /// Pauses everyone under `low_disk_mb` of free space (Critical alert) and resumes them once
    /// there is 20 % more than that again. `force` skips the 30-second throttle.
    pub(crate) async fn check_disk(&self, rt: &Arc<ProjectRuntime>, force: bool) {
        let now = now_ms();
        let last = rt.disk_checked_at.load(Ordering::Relaxed);
        if !force && now - last < DISK_CHECK_MS {
            return;
        }
        rt.disk_checked_at.store(now, Ordering::Relaxed);
        let path = rt.workdir.clone();
        let Ok(Some(free)) = tokio::task::spawn_blocking(move || free_disk_mb(&path)).await else {
            return;
        };
        let threshold = self.config.low_disk_mb;
        let mut state = rt.state.lock().await;
        if state.project.status != ProjectStatus::Active {
            return;
        }
        if free < threshold && !state.disk_low {
            state.disk_low = true;
            let idle: Vec<AgentId> = state
                .agents
                .values()
                .filter(|a| a.state == AgentState::Idle && a.role != SCRUM_MASTER)
                .map(|a| a.id.clone())
                .collect();
            for id in idle {
                let _ = self
                    .set_agent_state(
                        rt,
                        &mut state,
                        &id,
                        AgentState::Frozen,
                        Some(FrozenReason::DiskLow),
                        None,
                        Some("Paused · low disk".into()),
                    )
                    .await;
            }
            let spec = AlertSpec::new(AlertSeverity::Critical, "DISK_LOW", "DISK_LOW")
                .titled(
                    "Low disk space: everyone paused",
                    format!(
                        "Only {free} MB is free where the workspace lives (the office needs {threshold} MB). Free some space; the office resumes on its own."
                    ),
                )
                .details(serde_json::json!({ "free_mb": free, "threshold_mb": threshold }));
            self.raise_alert(rt, spec).await;
            self.activity(
                rt,
                "system",
                format!("paused everyone: only {free} MB of disk is free."),
                None,
                None,
            );
            self.emit_budget(rt, &state).await;
        } else if state.disk_low && free >= threshold.saturating_add(threshold / 5) {
            state.disk_low = false;
            let frozen: Vec<Agent> = state
                .agents
                .values()
                .filter(|a| a.frozen_reason == Some(FrozenReason::DiskLow))
                .cloned()
                .collect();
            for a in frozen {
                let task = a.current_task_id.clone();
                if let Some(t) = &task
                    && state
                        .tasks
                        .get(t)
                        .is_some_and(|t| t.status == TaskStatus::PausedHitl)
                {
                    let _ = self
                        .move_task(
                            rt,
                            &mut state,
                            t,
                            TaskStatus::Assigned,
                            Some("disk space is back".into()),
                        )
                        .await;
                }
                let _ = self
                    .set_agent_state(
                        rt,
                        &mut state,
                        &a.id,
                        AgentState::Idle,
                        None,
                        Some(task),
                        None,
                    )
                    .await;
            }
            self.resolve_alert_key(rt, "DISK_LOW", AlertStatus::Resolved)
                .await;
            self.activity(
                rt,
                "system",
                format!("resumed: {free} MB of disk is free again."),
                None,
                None,
            );
            self.emit_budget(rt, &state).await;
            drop(state);
            self.schedule(rt).await;
        }
    }
}

/// Free space in MB on the volume holding `path` (the longest matching mount point).
pub fn free_disk_mb(path: &Path) -> Option<u64> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('\\', "/");
        let s = s.trim_start_matches("//?/").to_owned();
        if cfg!(windows) {
            s.to_ascii_lowercase()
        } else {
            s
        }
    };
    let target = norm(path);
    disks
        .list()
        .iter()
        .filter(|d| {
            let mount = norm(d.mount_point());
            let mount = mount.trim_end_matches('/');
            target == mount || target.starts_with(&format!("{mount}/")) || mount.is_empty()
        })
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space() / (1024 * 1024))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_disk_space_is_measured_for_the_temp_dir() {
        let dir = std::env::temp_dir();
        let free = free_disk_mb(&dir);
        assert!(free.is_some(), "no volume found for {}", dir.display());
    }

    #[test]
    fn notice_lists_read_naturally() {
        assert_eq!(list(&["TSK-101".into()]), "TSK-101");
        assert_eq!(
            list(&["TSK-101".into(), "TSK-102".into(), "TSK-103".into()]),
            "TSK-101, TSK-102 and TSK-103"
        );
        assert_eq!(plural(2, "file"), "2 files");
        assert_eq!(capitalize("tSK"), "TSK");
    }
}
