//! Scheduling, dependency resolution, gates and handoff routing (plan P1.7).
//!
//! Routing rules for a handoff whose route targets role `R` (`agent_prompts_and_sop.md` §3):
//! - **Deliver**: when other tasks depend on this one, the task is `DONE` and the packet lands in
//!   each dependent's inbox (the next role starts from it). Several routes with the same
//!   condition fan out in parallel.
//! - **Review**: otherwise the task moves to `IN_REVIEW` with `R` (QA, security, …).
//! - `$PREVIOUS_SENDER`: back to whoever submitted it, `rework_count + 1`; at
//!   `max_rework_cycles` the task is `BLOCKED`, routing stops and Sam raises a Critical alert.
//! - `DONE` completes the task; CEO targets and `require_human_gate` create a route gate.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use office_db::{tasks as db_tasks, work as db_work};
use office_protocol::*;
use office_scrum::AlertSpec;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::runtime::{ProjectRuntime, ProjectState, WorkerHandle};
use crate::{Engine, dag, floor};

fn rank(seq: u32) -> String {
    format!("a{seq:08}")
}

impl Engine {
    /// Matches waiting work to idle agents and starts their workers.
    pub async fn schedule(&self, rt: &Arc<ProjectRuntime>) {
        if self
            .shutting_down
            .load(std::sync::atomic::Ordering::Relaxed)
            || !self.config.autopilot
        {
            return;
        }
        let mut state = rt.state.lock().await;
        if state.project.status != ProjectStatus::Active
            || !state.running
            || state.frozen.is_some()
            || state.disk_low
        {
            return;
        }
        let mut agents: Vec<Agent> = state.agents.values().cloned().collect();
        agents.sort_by_key(|a| (a.created_at, a.id.clone()));
        for agent in agents {
            let Some(current) = state.agents.get(&agent.id) else {
                continue;
            };
            if current.state != AgentState::Idle
                || current.role == SCRUM_MASTER
                || rt.has_worker(&agent.id)
            {
                continue;
            }
            let auto = state
                .blueprints
                .get(&agent.id)
                .is_none_or(|b| b.capabilities_and_sandbox.auto_accept_from_queue);
            let pick = state
                .tasks
                .values()
                .filter(|t| t.kind == TaskKind::Work)
                .filter_map(|t| {
                    let mine = t.assigned_agent_id.as_deref() == Some(agent.id.as_str());
                    let order = match t.status {
                        TaskStatus::RejectedRework | TaskStatus::Assigned | TaskStatus::Ready
                            if mine =>
                        {
                            0
                        }
                        TaskStatus::InReview if mine => 0,
                        TaskStatus::InReview
                            if t.assigned_agent_id.is_none()
                                && t.holder_role == agent.role
                                && auto =>
                        {
                            1
                        }
                        TaskStatus::Ready
                            if t.assigned_agent_id.is_none()
                                && t.assigned_role == agent.role
                                && auto =>
                        {
                            2
                        }
                        _ => return None,
                    };
                    Some((order, t.priority, t.board_rank.clone(), t.seq, t.id.clone()))
                })
                .min();
            if let Some((_, _, _, _, task_id)) = pick
                && let Err(e) = self
                    .assign_and_start(rt, &mut state, &agent.id, &task_id)
                    .await
            {
                tracing::warn!("cannot start {} on {task_id}: {e}", agent.name);
            }
        }
    }

    /// Claims a task for an agent and starts the worker.
    pub(crate) async fn assign_and_start(
        &self,
        rt: &Arc<ProjectRuntime>,
        state: &mut ProjectState,
        agent_id: &str,
        task_id: &str,
    ) -> Result<(), ErrorInfo> {
        let status = state.task(task_id)?.status;
        if let Some(t) = state.tasks.get_mut(task_id) {
            t.assigned_agent_id = Some(agent_id.to_owned());
        }
        if status == TaskStatus::Ready {
            self.move_task(
                rt,
                state,
                task_id,
                TaskStatus::Assigned,
                Some("claimed".into()),
            )
            .await?;
        } else {
            self.save_task(rt, state, task_id).await?;
        }
        let key = state.task(task_id)?.key.clone();
        self.set_agent_state(
            rt,
            state,
            agent_id,
            AgentState::Thinking,
            None,
            Some(Some(task_id.to_owned())),
            Some(format!("Starting {key}")),
        )
        .await?;
        self.start_worker(rt, agent_id, task_id);
        Ok(())
    }

    /// Spawns the worker for `agent_id` on `task_id`.
    pub(crate) fn start_worker(&self, rt: &Arc<ProjectRuntime>, agent_id: &str, task_id: &str) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let cancel = CancellationToken::new();
        let cause = Arc::new(std::sync::Mutex::new(None));
        let stopped = Arc::new(tokio::sync::Notify::new());
        // Register before spawning so a fast worker can always find (and remove) its entry.
        let mut workers = rt.workers.lock().expect("worker table");
        let join = tokio::spawn(crate::worker::run(
            self.clone(),
            rt.clone(),
            crate::worker::WorkerArgs {
                id,
                agent_id: agent_id.to_owned(),
                task_id: task_id.to_owned(),
                cancel: cancel.clone(),
                cause: cause.clone(),
                stopped: stopped.clone(),
            },
        ));
        workers.insert(
            agent_id.to_owned(),
            WorkerHandle {
                id,
                task_id: task_id.to_owned(),
                cancel,
                cause,
                stopped,
                join,
                started: std::time::Instant::now(),
            },
        );
    }

    /// `BACKLOG` → `READY` once dependencies are done; gates wait for the CEO (ADR-0013).
    pub(crate) async fn refresh_readiness(&self, rt: &ProjectRuntime, state: &mut ProjectState) {
        loop {
            let mut changed = false;
            let ids: Vec<TaskId> = state.tasks.keys().cloned().collect();
            for id in ids {
                let task = state.tasks[&id].clone();
                let done = dag::deps_done(&task, &state.tasks);
                match (task.kind, task.status) {
                    (TaskKind::Work, TaskStatus::Backlog) if done => {
                        let _ = self
                            .move_task(
                                rt,
                                state,
                                &id,
                                TaskStatus::Ready,
                                Some("dependencies done".into()),
                            )
                            .await;
                        changed = true;
                    }
                    (TaskKind::Work, TaskStatus::Ready) if !done => {
                        let _ = self
                            .move_task(
                                rt,
                                state,
                                &id,
                                TaskStatus::Backlog,
                                Some("waiting on a dependency again".into()),
                            )
                            .await;
                        changed = true;
                    }
                    (TaskKind::Gate, TaskStatus::Backlog) if done => {
                        let _ = self
                            .move_task(
                                rt,
                                state,
                                &id,
                                TaskStatus::PausedHitl,
                                Some("waiting for you".into()),
                            )
                            .await;
                        self.open_gate(rt, state, &task).await;
                        changed = true;
                    }
                    (TaskKind::Gate, TaskStatus::PausedHitl) if !done => {
                        let _ = self
                            .move_task(rt, state, &id, TaskStatus::Backlog, None)
                            .await;
                        self.resolve_alert_key(rt, &format!("GATE:{id}"), AlertStatus::Resolved)
                            .await;
                        changed = true;
                    }
                    _ => {}
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// Announces a gate that is now waiting for the CEO.
    async fn open_gate(&self, rt: &ProjectRuntime, state: &ProjectState, gate: &Task) {
        let deliverables: Vec<serde_json::Value> = gate
            .depends_on
            .iter()
            .filter_map(|d| state.tasks.get(d))
            .map(|t| json!({ "task_id": t.id, "key": t.key, "title": t.title, "role": t.assigned_role }))
            .collect();
        let approval = self
            .create_approval(
                rt,
                ApprovalKind::Gate,
                Some(&gate.id),
                None,
                json!({ "title": gate.title, "deliverables": deliverables }),
            )
            .await
            .ok();
        let mut spec = AlertSpec::new(AlertSeverity::NeedsYou, "GATE", format!("GATE:{}", gate.id))
            .titled(
                format!("{} · waiting for you", gate.title),
                "Review the deliverables and approve, or send them back with a note.",
            )
            .task(gate.id.clone())
            .action(
                "OPEN_GATE",
                "Review the gate",
                Some(json!({ "task_id": gate.id })),
            );
        spec.approval_id = approval.map(|a| a.id);
        self.raise_alert(rt, spec).await;
        self.activity(
            rt,
            &state.sam_actor(),
            format!("{} waits for you.", gate.title),
            Some(&gate.id),
            None,
        );
    }

    /// Keeps `project.phase` on the earliest unfinished phase; completes the project at the end.
    pub(crate) async fn refresh_phase(&self, rt: &ProjectRuntime, state: &mut ProjectState) {
        let open: Vec<&Task> = state
            .tasks
            .values()
            .filter(|t| t.status != TaskStatus::Done)
            .collect();
        let has_work = state.tasks.values().any(|t| t.kind == TaskKind::Work);
        if open.is_empty() && has_work && state.project.status == ProjectStatus::Active {
            self.complete_project(rt, state).await;
            return;
        }
        let Some(phase) = open.iter().map(|t| t.phase).min_by_key(|p| p.index()) else {
            return;
        };
        if phase != state.project.phase {
            let from = state.project.phase;
            state.project.phase = phase;
            state.project.updated_at = self.now();
            let p = state.project.clone();
            let _ = self
                .db
                .write(move |tx| office_db::projects::update(tx, &p))
                .await;
            self.emit(
                Some(&rt.id),
                "system",
                ServerEvent::ProjectPhaseChanged {
                    project_id: rt.id.clone(),
                    from_phase: from,
                    to_phase: phase,
                },
            );
            self.emit(
                Some(&rt.id),
                "system",
                ServerEvent::ProjectUpdated {
                    project: state.project.clone(),
                },
            );
            if phase.index() > from.index() {
                let spec = AlertSpec::new(
                    AlertSeverity::Info,
                    "PHASE_DONE",
                    format!("PHASE_DONE:{from}"),
                )
                .titled(
                    format!("{} is done", title_case(from.as_str())),
                    format!("The office moved on to {}.", title_case(phase.as_str())),
                );
                self.raise_alert(rt, spec).await;
                self.activity(
                    rt,
                    &state.sam_actor(),
                    format!(
                        "closed {} and opened {}.",
                        title_case(from.as_str()),
                        title_case(phase.as_str())
                    ),
                    None,
                    None,
                );
            }
        }
    }

    async fn complete_project(&self, rt: &ProjectRuntime, state: &mut ProjectState) {
        let now = self.now();
        state.project.status = ProjectStatus::Completed;
        state.project.completed_at = Some(now);
        state.project.phase = Phase::Deliver;
        state.project.updated_at = now;
        let p = state.project.clone();
        let _ = self
            .db
            .write(move |tx| office_db::projects::update(tx, &p))
            .await;
        let ids: Vec<AgentId> = state
            .agents
            .values()
            .filter(|a| {
                a.state != AgentState::Idle && a.frozen_reason != Some(FrozenReason::Benched)
            })
            .map(|a| a.id.clone())
            .collect();
        for id in ids {
            let _ = self
                .set_agent_state(rt, state, &id, AgentState::Idle, None, Some(None), None)
                .await;
        }
        self.emit(
            Some(&rt.id),
            "system",
            ServerEvent::ProjectUpdated {
                project: state.project.clone(),
            },
        );
        let elapsed = state.project.started_at.map(|s| now - s).unwrap_or(0);
        self.activity(
            rt,
            &state.sam_actor(),
            format!(
                "moved the last card to Done. Delivered in {}.",
                office_scrum::duration(elapsed)
            ),
            None,
            None,
        );
        self.decide(
            rt,
            format!(
                "Delivered {} for {} after {}.",
                state.project.name,
                office_scrum::money(state.project.spent_usd),
                office_scrum::duration(elapsed)
            ),
        )
        .await;
        // Delivered with the code it describes.
        self.commit_decision_log(rt).await;
        self.emit_budget(rt, state).await;
    }

    /// Checks a handoff before it is applied; the message goes back to the model.
    pub(crate) fn validate_handoff(
        state: &ProjectState,
        agent: &Agent,
        task: &Task,
        packet: &mut HandoffPacket,
        discovery: bool,
    ) -> Result<Vec<HandsOffTo>, String> {
        let blueprint = state
            .blueprints
            .get(&agent.id)
            .ok_or("you have no blueprint")?;
        let routes: Vec<HandsOffTo> = if blueprint.collaboration_topology.hands_off_to.is_empty() {
            vec![HandsOffTo {
                condition: "COMPLETED".into(),
                target_role: ROUTE_DONE.into(),
                handoff_type: "DONE".into(),
                require_human_gate: false,
            }]
        } else {
            blueprint.collaboration_topology.hands_off_to.clone()
        };
        let condition = packet.route_condition.trim().to_ascii_uppercase();
        let matched: Vec<HandsOffTo> = routes
            .iter()
            .filter(|r| r.condition.eq_ignore_ascii_case(&condition))
            .cloned()
            .collect();
        if matched.is_empty() {
            let allowed: Vec<&str> = routes.iter().map(|r| r.condition.as_str()).collect();
            return Err(format!(
                "route_condition `{}` is not one of your routes: {}.",
                packet.route_condition,
                allowed.join(", ")
            ));
        }
        if packet.executive_summary.trim().len() < 10 {
            return Err("executive_summary must say in a sentence or two what you did.".into());
        }
        let back = matched.iter().any(|r| r.target_role == PREVIOUS_SENDER);
        if back {
            if task.previous_sender_id.is_none() && task.assigned_role == agent.role {
                return Err(format!(
                    "{} has no previous sender to send it back to; use another route.",
                    task.key
                ));
            }
            match &packet.defect_report {
                Some(d) if !d.blocking_issues.is_empty() => {}
                _ => {
                    return Err(
                        "sending work back needs a defect_report with at least one blocking issue."
                            .into(),
                    );
                }
            }
        }
        if discovery {
            let plan = packet
                .plan
                .as_ref()
                .ok_or("your task is discovery: include the plan (tasks for the team).")?;
            validate_plan(plan)?;
        }
        packet.route_condition = matched[0].condition.clone();
        packet.target_role = matched[0].target_role.clone();
        packet.handoff_type = matched[0].handoff_type.clone();
        packet.task_id = task.id.clone();
        packet.from_agent_id = agent.id.clone();
        Ok(matched)
    }

    /// Applies a validated handoff (`routes` from [`Engine::validate_handoff`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn route_handoff(
        &self,
        rt: &Arc<ProjectRuntime>,
        state: &mut ProjectState,
        agent_id: &str,
        task_id: &str,
        mut packet: HandoffPacket,
        routes: Vec<HandsOffTo>,
        files: Vec<String>,
    ) -> Result<(), ErrorInfo> {
        let agent = state.agent(agent_id)?.clone();
        let task = state.task(task_id)?.clone();
        let reviewing = task.holder_role != task.assigned_role;
        if packet.handoff_id.is_empty() {
            packet.handoff_id = new_id("hof");
        }
        // Discovery output: insert the plan before routing so dependents exist.
        if let Some(plan) = packet.plan.clone()
            && task.phase == Phase::Discovery
        {
            self.apply_plan(rt, state, task_id, &plan).await?;
        }
        // The author's files go on the task branch.
        if !reviewing && !files.is_empty() {
            self.commit_task_files(rt, state, task_id, &files, &packet.executive_summary)
                .await;
        }
        let primary = routes[0].clone();
        if routes.iter().any(|r| r.require_human_gate) || is_ceo_target(&primary.target_role) {
            return self
                .open_route_gate(rt, state, &agent, &task, packet, primary)
                .await;
        }
        let target = primary.target_role.clone();
        let mut to_agent: Option<Agent> = None;
        if target.eq_ignore_ascii_case(ROUTE_DONE) {
            self.finish_task(rt, state, task_id).await?;
        } else if target == PREVIOUS_SENDER {
            to_agent = self.rework(rt, state, &agent, task_id, &packet).await?;
        } else {
            let dependents: Vec<TaskId> = state
                .tasks
                .values()
                .filter(|t| {
                    t.depends_on.iter().any(|d| d == task_id)
                        && matches!(t.status, TaskStatus::Backlog | TaskStatus::Ready)
                })
                .map(|t| t.id.clone())
                .collect();
            if !dependents.is_empty() && !reviewing {
                self.finish_task(rt, state, task_id).await?;
                let mut walked = BTreeSet::new();
                for r in &routes {
                    if walked.insert(r.target_role.clone())
                        && let Some(receiver) = Self::pick_agent_for_role(state, &r.target_role)
                    {
                        to_agent.get_or_insert_with(|| receiver.clone());
                        self.walk(
                            rt,
                            &agent,
                            FloorPoint {
                                x: receiver.desk_x + 1.0,
                                y: receiver.desk_y + 1.55,
                            },
                            Some(receiver),
                            format!(
                                "{} · {} → {}",
                                humanize(&r.handoff_type),
                                task.key,
                                receiver.name
                            ),
                            Some((&packet.handoff_id, &r.handoff_type)),
                            false,
                        );
                    }
                }
                self.store_handoff(rt, &agent, &task, to_agent.as_ref(), &packet, &dependents)
                    .await;
                self.after_handoff(rt, state, &agent, &task, &packet, to_agent.as_ref())
                    .await;
                return Ok(());
            }
            // Review by the target role.
            if let Some(t) = state.tasks.get_mut(task_id) {
                t.holder_role = target.clone();
                t.previous_sender_id = Some(agent.id.clone());
                t.assigned_agent_id = None;
            }
            self.move_task(
                rt,
                state,
                task_id,
                TaskStatus::InReview,
                Some(format!("submitted to {target}")),
            )
            .await?;
            if let Some(receiver) = Self::pick_agent_for_role(state, &target) {
                to_agent = Some(receiver.clone());
                self.walk(
                    rt,
                    &agent,
                    FloorPoint {
                        x: receiver.desk_x + 1.0,
                        y: receiver.desk_y + 1.55,
                    },
                    Some(receiver),
                    format!(
                        "{} · {} → {}",
                        humanize(&primary.handoff_type),
                        task.key,
                        receiver.name
                    ),
                    Some((&packet.handoff_id, &primary.handoff_type)),
                    false,
                );
            }
        }
        self.store_handoff(
            rt,
            &agent,
            &task,
            to_agent.as_ref(),
            &packet,
            &[task_id.to_owned()],
        )
        .await;
        self.after_handoff(rt, state, &agent, &task, &packet, to_agent.as_ref())
            .await;
        Ok(())
    }

    async fn after_handoff(
        &self,
        rt: &Arc<ProjectRuntime>,
        state: &mut ProjectState,
        agent: &Agent,
        task: &Task,
        packet: &HandoffPacket,
        to_agent: Option<&Agent>,
    ) {
        let text = match (packet.target_role.as_str(), to_agent) {
            (t, _) if t.eq_ignore_ascii_case(ROUTE_DONE) => {
                format!("finished {} {}.", task.key, task.title)
            }
            (PREVIOUS_SENDER, Some(a)) => format!("sent {} back to {}.", task.key, a.name),
            (_, Some(a)) => format!(
                "handed {} to {} ({}).",
                task.key,
                a.name,
                humanize(&packet.handoff_type)
            ),
            (role, None) => format!("handed {} to the {role} queue.", task.key),
        };
        self.activity(rt, &agent.id, text, Some(&task.id), Some(&agent.id));
        if state.agents.contains_key(&agent.id) {
            let _ = self
                .set_agent_state(
                    rt,
                    state,
                    &agent.id,
                    AgentState::Idle,
                    None,
                    Some(None),
                    None,
                )
                .await;
        }
        self.refresh_readiness(rt, state).await;
        self.refresh_phase(rt, state).await;
    }

    async fn store_handoff(
        &self,
        rt: &ProjectRuntime,
        from: &Agent,
        task: &Task,
        to: Option<&Agent>,
        packet: &HandoffPacket,
        inboxes: &[TaskId],
    ) {
        let handoff = Handoff {
            id: packet.handoff_id.clone(),
            project_id: rt.id.clone(),
            task_id: task.id.clone(),
            from_agent_id: Some(from.id.clone()),
            to_agent_id: to.map(|a| a.id.clone()),
            handoff_type: packet.handoff_type.clone(),
            route_condition: packet.route_condition.clone(),
            summary: packet.executive_summary.clone(),
            artifact_paths: packet
                .artifacts_modified
                .iter()
                .map(|a| a.path.clone())
                .collect(),
            packet: packet.clone(),
            created_at: self.now(),
        };
        let (h2, boxes) = (handoff.clone(), inboxes.to_vec());
        if let Err(e) = self
            .db
            .write(move |tx| {
                db_work::insert_handoff(tx, &h2)?;
                for t in &boxes {
                    db_work::add_to_inbox(tx, t, &h2.id)?;
                }
                Ok(())
            })
            .await
        {
            tracing::warn!("cannot store handoff: {e}");
        }
        // A receiver already holding this task in memory hears about it on its next turn.
        if let Some(receiver) = to {
            for t in inboxes {
                rt.notify_if_started(
                    t,
                    &receiver.id,
                    format!(
                        "New handoff from {}: {}",
                        from.name, packet.executive_summary
                    ),
                );
            }
        }
        self.emit(
            Some(&rt.id),
            &from.id,
            ServerEvent::HandoffDelivered { handoff },
        );
    }

    /// `DONE`, landing the task branch when QA passed (`merge_after_qa`).
    pub(crate) async fn finish_task(
        &self,
        rt: &Arc<ProjectRuntime>,
        state: &mut ProjectState,
        task_id: &str,
    ) -> Result<(), ErrorInfo> {
        let task = state.task(task_id)?.clone();
        if let Some(t) = state.tasks.get_mut(task_id) {
            t.holder_role = t.assigned_role.clone();
            if let Some(p) = &mut t.progress {
                p.current = p.steps.len().saturating_sub(1) as u32;
            }
        }
        self.move_task(rt, state, task_id, TaskStatus::Done, Some("done".into()))
            .await?;
        self.land_task_branch(rt, state, &task).await;
        rt.drop_conversations_for(task_id);
        for key in [
            format!("FAILURE_LOOP:{task_id}"),
            format!("FAILURE_LOOP_WARNING:{task_id}"),
        ] {
            self.resolve_alert_key(rt, &key, AlertStatus::Resolved)
                .await;
        }
        Ok(())
    }

    /// Lands a done task's branch on the integration branch (`merge_after_qa`; nothing when the
    /// task never committed).
    pub(crate) async fn land_task_branch(
        &self,
        rt: &ProjectRuntime,
        state: &ProjectState,
        task: &Task,
    ) {
        if !state.settings.merge_after_qa || task.git_branch.is_none() {
            return;
        }
        let Some(repo) = rt.repo.clone() else {
            return;
        };
        let (seq, msg) = (
            task.seq,
            format!("{}: {} (landed by AI Office)", task.key, task.title),
        );
        match tokio::task::spawn_blocking(move || repo.land_task(seq, &msg)).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::warn!("cannot land {}: {e}", task.key),
            Err(e) => tracing::warn!("cannot land {}: {e}", task.key),
        }
    }

    /// Commits `docs/DECISION_LOG.md` on the integration branch, so the log travels with the
    /// code (plan P1.8; the Complete artboard's "What you got").
    pub(crate) async fn commit_decision_log(&self, rt: &ProjectRuntime) {
        let Some(repo) = rt.repo.clone() else {
            return;
        };
        let files = vec![office_scrum::decision_log::PATH.to_owned()];
        let message = "Decision log, kept by the Scrum Master".to_owned();
        match tokio::task::spawn_blocking(move || repo.commit_integration(&files, &message)).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::warn!("cannot commit the decision log: {e}"),
            Err(e) => tracing::warn!("cannot commit the decision log: {e}"),
        }
    }

    /// `$PREVIOUS_SENDER`: back to the submitter, or `BLOCKED` at the loop limit (TC-ROUTE-01/02).
    async fn rework(
        &self,
        rt: &Arc<ProjectRuntime>,
        state: &mut ProjectState,
        reviewer: &Agent,
        task_id: &str,
        packet: &HandoffPacket,
    ) -> Result<Option<Agent>, ErrorInfo> {
        let task = state.task(task_id)?.clone();
        let author_id = task.previous_sender_id.clone();
        let author = author_id
            .as_deref()
            .and_then(|id| state.agents.get(id))
            .cloned();
        let rework = task.rework_count + 1;
        let limit = state.settings.max_rework_cycles;
        if let Some(t) = state.tasks.get_mut(task_id) {
            t.rework_count = rework;
            t.holder_role = t.assigned_role.clone();
            t.assigned_agent_id = author.as_ref().map(|a| a.id.clone());
            t.previous_sender_id = Some(reviewer.id.clone());
        }
        if rework >= limit {
            self.move_task(
                rt,
                state,
                task_id,
                TaskStatus::Blocked,
                Some(format!("Rework {rework}/{limit}")),
            )
            .await?;
            let blocks: Vec<String> = state
                .tasks
                .values()
                .filter(|t| t.depends_on.iter().any(|d| d == task_id))
                .map(|t| t.key.clone())
                .collect();
            let issue = packet
                .defect_report
                .as_ref()
                .and_then(|d| d.blocking_issues.first());
            let mut spec = AlertSpec::new(AlertSeverity::Critical, "FAILURE_LOOP", format!("FAILURE_LOOP:{task_id}"))
                .titled(
                    format!("Failure loop on {} · {}", task.key, task.title),
                    format!(
                        "{} rejected {} {} times. Automatic routing stopped until you step in.",
                        reviewer.name, task.key, rework
                    ),
                )
                .task(task_id.to_owned())
                .details(json!({ "rework": rework, "max": limit, "from": reviewer.id, "defect": packet.defect_report, "blocks": blocks, "file": issue.map(|i| i.file.clone()) }));
            if let Some(a) = &author {
                spec = spec.agent(a.id.clone()).action(
                    "TAP",
                    format!("Tap {} on the shoulder", a.name),
                    Some(json!({ "agent_id": a.id })),
                );
            }
            spec = spec.action(
                "HIRE_HELP",
                "Hire a Senior Debugger",
                Some(json!({ "role": task.assigned_role })),
            );
            self.raise_alert(rt, spec).await;
            self.resolve_alert_key(
                rt,
                &format!("FAILURE_LOOP_WARNING:{task_id}"),
                AlertStatus::Resolved,
            )
            .await;
            self.activity(
                rt,
                &state.sam_actor(),
                format!("stopped automatic routing on {}.", task.key),
                Some(task_id),
                author.as_ref().map(|a| a.id.as_str()),
            );
            // The reviewer walks the escalation to your desk.
            self.walk(
                rt,
                reviewer,
                floor::CEO_DESK,
                None,
                format!("Escalation · {}", task.key),
                Some((&packet.handoff_id, &packet.handoff_type)),
                true,
            );
            if let Some(a) = &author {
                let _ = self
                    .set_agent_state(
                        rt,
                        state,
                        &a.id,
                        AgentState::Blocked,
                        None,
                        Some(Some(task_id.to_owned())),
                        Some(format!("{} needs you", task.key)),
                    )
                    .await;
            }
            return Ok(author);
        }
        self.move_task(
            rt,
            state,
            task_id,
            TaskStatus::RejectedRework,
            Some(format!("Rework {rework}/{limit}")),
        )
        .await?;
        if let Some(a) = &author {
            self.walk(
                rt,
                reviewer,
                FloorPoint {
                    x: a.desk_x + 1.0,
                    y: a.desk_y + 1.55,
                },
                Some(a),
                format!("Bug report · {} → {}", task.key, a.name),
                Some((&packet.handoff_id, &packet.handoff_type)),
                false,
            );
            rt.notify_if_started(
                task_id,
                &a.id,
                format!(
                    "{} sent {} back (rework {rework}/{limit}):\n{}",
                    reviewer.name,
                    task.key,
                    crate::prompt::render_defect(packet)
                ),
            );
        }
        Ok(author)
    }

    async fn open_route_gate(
        &self,
        rt: &Arc<ProjectRuntime>,
        state: &mut ProjectState,
        agent: &Agent,
        task: &Task,
        packet: HandoffPacket,
        route: HandsOffTo,
    ) -> Result<(), ErrorInfo> {
        let now = self.now();
        let seq = state.next_seq();
        let gate = Task {
            id: new_id("tsk"),
            project_id: rt.id.clone(),
            seq,
            key: task_key(seq),
            kind: TaskKind::Gate,
            phase: task.phase,
            title: format!("Approve {} → {}", task.key, route.target_role),
            description: packet.executive_summary.clone(),
            assigned_role: CEO_ROLE.into(),
            holder_role: CEO_ROLE.into(),
            assigned_agent_id: None,
            previous_sender_id: Some(agent.id.clone()),
            status: TaskStatus::PausedHitl,
            priority: task.priority,
            board_rank: rank(seq),
            rework_count: 0,
            git_branch: None,
            acceptance_criteria: Vec::new(),
            progress: None,
            spend_cap_usd: None,
            spent_usd: 0.0,
            depends_on: Vec::new(),
            created_at: now,
            updated_at: now,
            started_at: None,
            completed_at: None,
        };
        let g2 = gate.clone();
        self.db
            .write(move |tx| db_tasks::insert(tx, &g2))
            .await
            .map_err(ErrorInfo::from)?;
        state.tasks.insert(gate.id.clone(), gate.clone());
        self.emit(
            Some(&rt.id),
            "system",
            ServerEvent::TaskUpdated { task: gate.clone() },
        );
        self.move_task(
            rt,
            state,
            &task.id,
            TaskStatus::PausedHitl,
            Some("waiting for your approval".into()),
        )
        .await?;
        let approval = self
            .create_approval(
                rt,
                ApprovalKind::RouteGate,
                Some(&gate.id),
                Some(&agent.id),
                json!({ "task_id": task.id, "agent_id": agent.id, "route": route, "packet": packet }),
            )
            .await?;
        let mut spec = AlertSpec::new(AlertSeverity::NeedsYou, "GATE", format!("GATE:{}", gate.id))
            .titled(
                format!("{} wants your approval for {}", agent.name, task.key),
                packet.executive_summary.clone(),
            )
            .task(gate.id.clone())
            .agent(agent.id.clone())
            .action("OPEN_GATE", "Review", Some(json!({ "task_id": gate.id })));
        spec.approval_id = Some(approval.id);
        self.raise_alert(rt, spec).await;
        self.walk(
            rt,
            agent,
            floor::CEO_DESK,
            None,
            format!("For your approval · {}", task.key),
            Some((&packet.handoff_id, &route.handoff_type)),
            true,
        );
        let _ = self
            .set_agent_state(
                rt,
                state,
                &agent.id,
                AgentState::Idle,
                None,
                Some(None),
                None,
            )
            .await;
        Ok(())
    }

    /// Commits the files a task changed to `ai-office/task-<n>`.
    pub(crate) async fn commit_task_files(
        &self,
        rt: &ProjectRuntime,
        state: &mut ProjectState,
        task_id: &str,
        files: &[String],
        summary: &str,
    ) {
        let Some(repo) = rt.repo.clone() else {
            return;
        };
        let Ok(task) = state.task(task_id).cloned() else {
            return;
        };
        let (files, message) = (
            files.to_vec(),
            format!("{}: {}\n\n{}", task.key, task.title, summary),
        );
        let result =
            tokio::task::spawn_blocking(move || repo.commit_task(task.seq, &files, &message)).await;
        match result {
            Ok(Ok(_)) => {
                if let Some(t) = state.tasks.get_mut(task_id) {
                    t.git_branch = Some(office_sandbox::git::OfficeRepo::task_branch(t.seq));
                }
                let _ = self.save_task(rt, state, task_id).await;
            }
            Ok(Err(e)) => tracing::warn!("cannot commit {task_id}: {e}"),
            Err(e) => tracing::warn!("cannot commit {task_id}: {e}"),
        }
    }

    /// Inserts the analyst's plan as `TSK-n` tasks plus the project's gates (plan P1.7).
    pub(crate) async fn apply_plan(
        &self,
        rt: &ProjectRuntime,
        state: &mut ProjectState,
        discovery_id: &str,
        plan: &ProjectPlan,
    ) -> Result<Vec<TaskId>, ErrorInfo> {
        validate_plan(plan).map_err(ErrorInfo::invalid)?;
        let now = self.now();
        let mut seq = state.next_seq();
        let mut ids: BTreeMap<&str, (TaskId, u32)> = BTreeMap::new();
        for p in &plan.tasks {
            ids.insert(p.key.as_str(), (new_id("tsk"), seq));
            seq += 1;
        }
        let mut new_tasks: Vec<Task> = plan
            .tasks
            .iter()
            .map(|p| {
                let (id, s) = ids[p.key.as_str()].clone();
                Task {
                    id,
                    project_id: rt.id.clone(),
                    seq: s,
                    key: task_key(s),
                    kind: TaskKind::Work,
                    phase: if p.phase == Phase::Discovery {
                        Phase::Blueprint
                    } else {
                        p.phase
                    },
                    title: p.title.clone(),
                    description: p.description.clone(),
                    assigned_role: p.role.trim().to_ascii_uppercase(),
                    holder_role: p.role.trim().to_ascii_uppercase(),
                    assigned_agent_id: None,
                    previous_sender_id: None,
                    status: TaskStatus::Backlog,
                    priority: p.priority.clamp(1, 3),
                    board_rank: rank(s),
                    rework_count: 0,
                    git_branch: None,
                    acceptance_criteria: p
                        .acceptance_criteria
                        .iter()
                        .enumerate()
                        .map(|(i, text)| Criterion {
                            id: format!("c{}", i + 1),
                            text: text.clone(),
                            status: CriterionStatus::Todo,
                        })
                        .collect(),
                    progress: None,
                    spend_cap_usd: None,
                    spent_usd: 0.0,
                    depends_on: p
                        .depends_on
                        .iter()
                        .map(|d| ids[d.as_str()].0.clone())
                        .collect(),
                    created_at: now,
                    updated_at: now,
                    started_at: None,
                    completed_at: None,
                }
            })
            .collect();
        let gate = |title: &str, phase: Phase, deps: Vec<TaskId>, s: u32| Task {
            id: new_id("tsk"),
            project_id: rt.id.clone(),
            seq: s,
            key: task_key(s),
            kind: TaskKind::Gate,
            phase,
            title: title.to_owned(),
            description: String::new(),
            assigned_role: CEO_ROLE.into(),
            holder_role: CEO_ROLE.into(),
            assigned_agent_id: None,
            previous_sender_id: None,
            status: TaskStatus::Backlog,
            priority: 1,
            board_rank: rank(s),
            rework_count: 0,
            git_branch: None,
            acceptance_criteria: Vec::new(),
            progress: None,
            spend_cap_usd: None,
            spent_usd: 0.0,
            depends_on: deps,
            created_at: now,
            updated_at: now,
            started_at: None,
            completed_at: None,
        };
        let gates = state.settings.gates;
        let mut extra = Vec::new();
        // Roots start after discovery (or after the requirements gate).
        let mut root_dep = discovery_id.to_owned();
        if gates.after_requirements {
            let g = gate(
                "Requirements sign-off",
                Phase::Discovery,
                vec![discovery_id.to_owned()],
                seq,
            );
            seq += 1;
            root_dep = g.id.clone();
            extra.push(g);
        }
        for t in new_tasks.iter_mut().filter(|t| t.depends_on.is_empty()) {
            t.depends_on.push(root_dep.clone());
        }
        let phase_of: BTreeMap<TaskId, Phase> =
            new_tasks.iter().map(|t| (t.id.clone(), t.phase)).collect();
        if gates.after_blueprint {
            let blueprint: Vec<TaskId> = new_tasks
                .iter()
                .filter(|t| t.phase == Phase::Blueprint)
                .map(|t| t.id.clone())
                .collect();
            if !blueprint.is_empty() {
                let g = gate("Blueprint approval gate", Phase::Blueprint, blueprint, seq);
                seq += 1;
                for t in new_tasks
                    .iter_mut()
                    .filter(|t| t.phase.index() > Phase::Blueprint.index())
                {
                    let entry = t.depends_on.iter().all(|d| {
                        phase_of
                            .get(d)
                            .is_none_or(|p| p.index() <= Phase::Blueprint.index())
                    });
                    if entry {
                        t.depends_on.push(g.id.clone());
                    }
                }
                extra.push(g);
            }
        }
        if gates.before_delivery {
            let deliver: Vec<usize> = new_tasks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.phase == Phase::Deliver)
                .map(|(i, _)| i)
                .collect();
            let before: Vec<TaskId> = new_tasks
                .iter()
                .filter(|t| t.phase != Phase::Deliver)
                .map(|t| t.id.clone())
                .collect();
            let g = gate(
                "Delivery sign-off",
                Phase::Deliver,
                if deliver.is_empty() {
                    new_tasks.iter().map(|t| t.id.clone()).collect()
                } else {
                    before
                },
                seq,
            );
            for i in deliver {
                new_tasks[i].depends_on.push(g.id.clone());
            }
            extra.push(g);
        }
        let all: Vec<Task> = new_tasks.into_iter().chain(extra).collect();
        let nodes: Vec<(String, Vec<String>)> = state
            .tasks
            .values()
            .chain(all.iter())
            .map(|t| (t.id.clone(), t.depends_on.clone()))
            .collect();
        if let Some(cycle) = dag::find_cycle(&nodes) {
            return Err(ErrorInfo::new(
                ErrorCode::ErrCyclicDependency,
                format!("the plan has a dependency cycle: {}", cycle.join(" → ")),
            ));
        }
        // Dependencies first (foreign keys): a task may name a gate or a task listed after it.
        let mut placed: BTreeSet<TaskId> = state.tasks.keys().cloned().collect();
        let mut pending = all;
        let mut ordered: Vec<Task> = Vec::with_capacity(pending.len());
        while !pending.is_empty() {
            let (ready, rest): (Vec<Task>, Vec<Task>) = pending
                .into_iter()
                .partition(|t| t.depends_on.iter().all(|d| placed.contains(d)));
            if ready.is_empty() {
                return Err(ErrorInfo::new(
                    ErrorCode::ErrCyclicDependency,
                    "the plan's dependencies cannot be ordered",
                ));
            }
            placed.extend(ready.iter().map(|t| t.id.clone()));
            ordered.extend(ready);
            pending = rest;
        }
        let to_insert = ordered.clone();
        self.db
            .write(move |tx| {
                for t in &to_insert {
                    db_tasks::insert(tx, t)?;
                }
                Ok(())
            })
            .await
            .map_err(ErrorInfo::from)?;
        let mut created = Vec::new();
        for t in ordered {
            created.push(t.id.clone());
            state.tasks.insert(t.id.clone(), t.clone());
            self.emit(Some(&rt.id), "system", ServerEvent::TaskUpdated { task: t });
        }
        self.activity(
            rt,
            "system",
            format!("planned {} tasks.", plan.tasks.len()),
            Some(discovery_id),
            None,
        );
        Ok(created)
    }
}

impl ProjectRuntime {
    /// Forgets every agent's conversation about a finished task.
    pub fn drop_conversations_for(&self, task_id: &str) {
        if let Ok(mut c) = self.conversations.lock() {
            let prefix = format!("{task_id}:");
            c.retain(|k, _| !k.starts_with(&prefix));
        }
    }
}

/// Checks a plan: unique keys, known references, no cycles, valid role keys.
pub fn validate_plan(plan: &ProjectPlan) -> Result<(), String> {
    if plan.tasks.is_empty() {
        return Err("the plan has no tasks.".into());
    }
    let mut keys = BTreeSet::new();
    for t in &plan.tasks {
        if t.key.trim().is_empty() || !keys.insert(t.key.as_str()) {
            return Err(format!("task key `{}` is empty or repeated.", t.key));
        }
        if t.title.trim().is_empty() {
            return Err(format!("task `{}` has no title.", t.key));
        }
        if !valid_role_key(t.role.trim().to_ascii_uppercase().as_str()) {
            return Err(format!(
                "task `{}` has an invalid role `{}` (use a role key like BACKEND_DEV).",
                t.key, t.role
            ));
        }
    }
    for t in &plan.tasks {
        for d in &t.depends_on {
            if !keys.contains(d.as_str()) {
                return Err(format!(
                    "task `{}` depends on `{d}`, which is not in the plan.",
                    t.key
                ));
            }
        }
    }
    let nodes: Vec<(String, Vec<String>)> = plan
        .tasks
        .iter()
        .map(|t| (t.key.clone(), t.depends_on.clone()))
        .collect();
    if let Some(cycle) = dag::find_cycle(&nodes) {
        return Err(format!("the plan has a cycle: {}.", cycle.join(" → ")));
    }
    Ok(())
}

fn title_case(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let mut c = lower.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// `QA_REJECT` → "Qa reject" → readable label.
pub fn humanize(handoff_type: &str) -> String {
    match handoff_type {
        "QA_REJECT" | "REWORK_REQUESTED" => "Bug report".into(),
        "CODE_SUBMIT" => "Code for review".into(),
        "SPEC_DELIVERY" | "SPEC_READY" => "Spec".into(),
        "QA_PASS" => "QA passed".into(),
        "SECURITY_SIGNED_OFF" => "Security sign-off".into(),
        other => title_case(&other.replace('_', " ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planned(key: &str, deps: &[&str]) -> PlannedTask {
        PlannedTask {
            key: key.into(),
            title: format!("Task {key}"),
            description: String::new(),
            role: "BACKEND_DEV".into(),
            phase: Phase::Build,
            priority: 2,
            depends_on: deps.iter().map(|d| (*d).to_owned()).collect(),
            acceptance_criteria: vec![],
        }
    }

    #[test]
    fn plans_are_validated() {
        let ok = ProjectPlan {
            tasks: vec![planned("a", &[]), planned("b", &["a"])],
            stories: None,
        };
        assert!(validate_plan(&ok).is_ok());
        let missing = ProjectPlan {
            tasks: vec![planned("a", &["zzz"])],
            stories: None,
        };
        assert!(
            validate_plan(&missing)
                .unwrap_err()
                .contains("not in the plan")
        );
        let cyclic = ProjectPlan {
            tasks: vec![planned("a", &["b"]), planned("b", &["a"])],
            stories: None,
        };
        assert!(validate_plan(&cyclic).unwrap_err().contains("cycle"));
        let dup = ProjectPlan {
            tasks: vec![planned("a", &[]), planned("a", &[])],
            stories: None,
        };
        assert!(validate_plan(&dup).is_err());
        let mut bad_role = planned("a", &[]);
        bad_role.role = "backend dev".into();
        assert!(
            validate_plan(&ProjectPlan {
                tasks: vec![bad_role],
                stories: None
            })
            .is_err()
        );
        assert_eq!(humanize("QA_REJECT"), "Bug report");
    }
}
