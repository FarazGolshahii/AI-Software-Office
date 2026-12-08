//! The scenario director (plan P0.6 and P1.10).
//!
//! It moves one project through a script instead of through model turns, so the golden
//! scenario's checkpoints come out identical at any playback speed. Every change still goes
//! through the engine's own operations (guarded transitions, SQLite, events, alerts, the
//! budget breakers), so a client connected to the daemon cannot tell a directed office from a
//! working one. Run the engine with `autopilot = false` so agents do not pick up work on
//! their own while directed.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use office_db::{money as db_money, projects as db_projects, tasks as db_tasks, work as db_work};
use office_protocol::*;
use office_scrum::AlertSpec;
use serde_json::{Value, json};

use crate::runtime::ProjectRuntime;
use crate::{Engine, transitions};

/// A task the script inserts with its exact number (`TSK-<seq>`).
#[derive(Debug, Clone)]
pub struct ScriptTask {
    pub seq: u32,
    pub kind: TaskKind,
    pub title: String,
    pub description: String,
    pub role: String,
    pub phase: Phase,
    pub priority: u8,
    pub depends_on: Vec<u32>,
    pub acceptance_criteria: Vec<(String, CriterionStatus)>,
}

/// One scripted model call.
#[derive(Debug, Clone)]
pub struct ScriptSpend {
    pub agent: String,
    pub task: Option<u32>,
    pub model: String,
    pub usd: f64,
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub completion_tokens: u64,
    pub fallback: bool,
    pub purpose: LedgerPurpose,
    /// Ledger time (epoch ms); the office clock when `None`.
    pub at: Option<i64>,
}

/// What a scripted handoff carries besides its summary.
#[derive(Debug, Clone, Default)]
pub struct HandoffExtras {
    /// A reviewer's findings (`QA_REJECT`).
    pub defect: Option<DefectReport>,
    /// What the sender ran to prove the work (the delivery report's verification).
    pub evidence: Option<VerificationEvidence>,
    /// Left for the next agent; the delivery report's open questions.
    pub questions: Vec<String>,
    /// User stories in the analyst's plan (the delivery report's cost per story).
    pub stories: Option<u32>,
}

/// Drives one project.
#[derive(Clone)]
pub struct Director {
    engine: Engine,
    project_id: ProjectId,
}

fn err(message: impl Into<String>) -> ErrorInfo {
    ErrorInfo::invalid(message)
}

impl Director {
    pub fn new(engine: &Engine, project_id: &str) -> Result<Director, ErrorInfo> {
        Ok(Director {
            engine: engine.clone(),
            project_id: engine.runtime(project_id)?.id.clone(),
        })
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// The project's live runtime (it is replaced when the project starts, so look it up each time).
    pub fn runtime(&self) -> Result<Arc<ProjectRuntime>, ErrorInfo> {
        self.engine.runtime(&self.project_id)
    }

    /// Agent id by name (case-insensitive).
    pub async fn agent_id(&self, name: &str) -> Result<AgentId, ErrorInfo> {
        let rt = self.runtime()?;
        let state = rt.state.lock().await;
        state
            .agent_by_name(name)
            .map(|a| a.id.clone())
            .ok_or_else(|| err(format!("nobody named {name} works here")))
    }

    /// Task id by number.
    pub async fn task_id(&self, seq: u32) -> Result<TaskId, ErrorInfo> {
        let rt = self.runtime()?;
        let state = rt.state.lock().await;
        state
            .tasks
            .values()
            .find(|t| t.seq == seq)
            .map(|t| t.id.clone())
            .ok_or_else(|| err(format!("there is no TSK-{seq}")))
    }

    /// Renames the project's slug (and so its integration branch) while it is a draft.
    pub async fn set_slug(&self, slug: &str) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let mut state = rt.state.lock().await;
        if state.project.status != ProjectStatus::Draft {
            return Err(err("the slug can only change before the start"));
        }
        state.project.slug = slugify(slug);
        let p = state.project.clone();
        self.engine
            .db
            .write(move |tx| db_projects::update(tx, &p))
            .await
            .map_err(ErrorInfo::from)?;
        self.engine.emit(
            Some(&rt.id),
            "system",
            ServerEvent::ProjectUpdated {
                project: state.project.clone(),
            },
        );
        Ok(())
    }

    /// Back-dates the start (the delivery report's "Delivered · 42 min").
    pub async fn set_started_at(&self, at: i64) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let mut state = rt.state.lock().await;
        state.project.started_at = Some(at);
        let p = state.project.clone();
        self.engine
            .db
            .write(move |tx| db_projects::update(tx, &p))
            .await
            .map_err(ErrorInfo::from)?;
        self.engine.emit(
            Some(&rt.id),
            "system",
            ServerEvent::ProjectUpdated {
                project: state.project.clone(),
            },
        );
        Ok(())
    }

    /// Inserts tasks with their exact numbers, dependencies first, then unlocks what is ready.
    pub async fn insert_tasks(&self, tasks: Vec<ScriptTask>) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let mut state = rt.state.lock().await;
        let mut ids: BTreeMap<u32, TaskId> = state
            .tasks
            .values()
            .map(|t| (t.seq, t.id.clone()))
            .collect();
        for t in &tasks {
            if ids.contains_key(&t.seq) {
                return Err(err(format!("TSK-{} already exists", t.seq)));
            }
            ids.insert(t.seq, new_id("tsk"));
        }
        let now = self.engine.now();
        let mut pending: VecDeque<Task> = tasks
            .into_iter()
            .map(|s| Task {
                id: ids[&s.seq].clone(),
                project_id: rt.id.clone(),
                seq: s.seq,
                key: task_key(s.seq),
                kind: s.kind,
                phase: s.phase,
                title: s.title,
                description: s.description,
                assigned_role: if s.kind == TaskKind::Gate {
                    CEO_ROLE.into()
                } else {
                    s.role.clone()
                },
                holder_role: if s.kind == TaskKind::Gate {
                    CEO_ROLE.into()
                } else {
                    s.role
                },
                assigned_agent_id: None,
                previous_sender_id: None,
                status: TaskStatus::Backlog,
                priority: s.priority.clamp(1, 3),
                board_rank: format!("a{:08}", s.seq),
                rework_count: 0,
                git_branch: None,
                acceptance_criteria: s
                    .acceptance_criteria
                    .into_iter()
                    .enumerate()
                    .map(|(i, (text, status))| Criterion {
                        id: format!("c{}", i + 1),
                        text,
                        status,
                    })
                    .collect(),
                progress: None,
                spend_cap_usd: None,
                spent_usd: 0.0,
                depends_on: s
                    .depends_on
                    .iter()
                    .filter_map(|d| ids.get(d).cloned())
                    .collect(),
                created_at: now,
                updated_at: now,
                started_at: None,
                completed_at: None,
            })
            .collect();
        // Dependencies before dependents (foreign keys).
        let mut ordered = Vec::new();
        let mut placed: std::collections::BTreeSet<TaskId> = state.tasks.keys().cloned().collect();
        let mut stalls = 0;
        while let Some(t) = pending.pop_front() {
            if t.depends_on.iter().all(|d| placed.contains(d)) {
                placed.insert(t.id.clone());
                ordered.push(t);
                stalls = 0;
            } else {
                pending.push_back(t);
                stalls += 1;
                if stalls > pending.len() {
                    return Err(ErrorInfo::new(
                        ErrorCode::ErrCyclicDependency,
                        "the scripted tasks form a cycle",
                    ));
                }
            }
        }
        let rows = ordered.clone();
        self.engine
            .db
            .write(move |tx| {
                for t in &rows {
                    db_tasks::insert(tx, t)?;
                }
                Ok(())
            })
            .await
            .map_err(ErrorInfo::from)?;
        for t in ordered {
            state.tasks.insert(t.id.clone(), t.clone());
            self.engine
                .emit(Some(&rt.id), "system", ServerEvent::TaskUpdated { task: t });
        }
        self.engine.refresh_readiness(&rt, &mut state).await;
        self.engine.refresh_phase(&rt, &mut state).await;
        Ok(())
    }

    /// Moves a task to `to` along the shortest legal path, optionally setting who holds it
    /// and which role holds it (`IN_REVIEW` with QA). Unlocks dependents when it is done.
    /// `agent`: `None` keeps the holder, `Some(None)` clears it (queued), `Some(Some(name))`
    /// gives the task to that agent.
    pub async fn move_task(
        &self,
        seq: u32,
        to: TaskStatus,
        agent: Option<Option<&str>>,
        holder_role: Option<&str>,
        reason: &str,
    ) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let id = self.task_id(seq).await?;
        let agent_id = match agent {
            Some(Some(a)) => Some(Some(self.agent_id(a).await?)),
            Some(None) => Some(None),
            None => None,
        };
        let mut state = rt.state.lock().await;
        let (kind, from) = {
            let t = state.task(&id)?;
            (t.kind, t.status)
        };
        if let Some(t) = state.tasks.get_mut(&id) {
            if let Some(new_holder) = &agent_id {
                // Whoever held it before hands it to review: they become the previous sender.
                if let Some(prev) = &t.assigned_agent_id
                    && Some(prev) != new_holder.as_ref()
                    && to == TaskStatus::InReview
                {
                    t.previous_sender_id = Some(prev.clone());
                }
                t.assigned_agent_id = new_holder.clone();
            }
            if let Some(role) = holder_role {
                t.holder_role = role.to_owned();
            } else if matches!(
                to,
                TaskStatus::Done
                    | TaskStatus::Executing
                    | TaskStatus::RejectedRework
                    | TaskStatus::Blocked
            ) {
                t.holder_role = t.assigned_role.clone();
            }
        }
        let path = legal_path(kind, from, to).ok_or_else(|| {
            ErrorInfo::illegal_transition(format!("TSK-{seq} cannot get from {from} to {to}"))
        })?;
        if path.is_empty() {
            self.engine.save_task(&rt, &mut state, &id).await?;
        }
        for step in path {
            self.engine
                .move_task(&rt, &mut state, &id, step, Some(reason.to_owned()))
                .await?;
        }
        if to == TaskStatus::Done {
            if let Some(t) = state.tasks.get_mut(&id)
                && let Some(p) = &mut t.progress
            {
                p.current = p.steps.len().saturating_sub(1) as u32;
            }
            // What it committed lands, as `finish_task` lands it after QA.
            let task = state.task(&id)?.clone();
            self.engine.land_task_branch(&rt, &state, &task).await;
            self.engine.refresh_readiness(&rt, &mut state).await;
            self.engine.refresh_phase(&rt, &mut state).await;
        }
        self.engine.emit_budget(&rt, &state).await;
        Ok(())
    }

    /// Puts a task in an agent's queue without starting it, as a planner naming its owner would
    /// (the Kanban artboard's "Ravi · Backend · Queued").
    pub async fn assign(&self, seq: u32, agent: &str) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let id = self.task_id(seq).await?;
        let agent_id = self.agent_id(agent).await?;
        let mut state = rt.state.lock().await;
        if let Some(t) = state.tasks.get_mut(&id) {
            t.assigned_agent_id = Some(agent_id);
        }
        self.engine.save_task(&rt, &mut state, &id).await
    }

    pub async fn set_rework(&self, seq: u32, rework: u32) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let id = self.task_id(seq).await?;
        let mut state = rt.state.lock().await;
        if let Some(t) = state.tasks.get_mut(&id) {
            t.rework_count = rework;
        }
        self.engine.save_task(&rt, &mut state, &id).await
    }

    /// Sets an agent's state, bubble and (optionally) current task.
    pub async fn agent_state(
        &self,
        name: &str,
        new_state: AgentState,
        bubble: Option<String>,
        frozen: Option<FrozenReason>,
        task: Option<Option<u32>>,
    ) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let agent_id = self.agent_id(name).await?;
        let task = match task {
            Some(Some(seq)) => Some(Some(self.task_id(seq).await?)),
            Some(None) => Some(None),
            None => None,
        };
        let mut state = rt.state.lock().await;
        self.engine
            .set_agent_state(&rt, &mut state, &agent_id, new_state, frozen, task, bubble)
            .await
    }

    /// A model call with an exact cost; runs the budget breakers like a real one.
    pub async fn spend(&self, s: ScriptSpend) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let agent_id = self.agent_id(&s.agent).await?;
        let task_id = match s.task {
            Some(seq) => Some(self.task_id(seq).await?),
            None => None,
        };
        let mut state = rt.state.lock().await;
        let entry = LedgerEntry {
            id: 0,
            project_id: rt.id.clone(),
            agent_id: agent_id.clone(),
            task_id: task_id.clone(),
            turn_id: None,
            purpose: s.purpose,
            model_id: s.model,
            is_fallback: s.fallback,
            prompt_tokens: s.prompt_tokens,
            cached_tokens: s.cached_tokens,
            completion_tokens: s.completion_tokens,
            cost_usd: s.usd,
            timestamp: s.at.unwrap_or_else(|| self.engine.now()),
        };
        let (e2, pid, tid, cost) = (entry.clone(), rt.id.clone(), task_id.clone(), s.usd);
        let now = self.engine.now();
        let (id, spent, task_spent) = self
            .engine
            .db
            .write(move |tx| {
                let id = db_money::insert_entry(tx, &e2)?;
                let spent = db_projects::add_spent(tx, &pid, cost, now)?;
                let task_spent = match &tid {
                    Some(t) => Some(db_tasks::add_spent(tx, t, cost)?),
                    None => None,
                };
                Ok((id, spent, task_spent))
            })
            .await
            .map_err(ErrorInfo::from)?;
        state.project.spent_usd = spent;
        if let (Some(t), Some(ts)) = (&task_id, task_spent)
            && let Some(task) = state.tasks.get_mut(t)
        {
            task.spent_usd = ts;
        }
        self.engine.emit(
            Some(&rt.id),
            &agent_id,
            ServerEvent::LedgerEntry {
                entry: LedgerEntry { id, ..entry },
            },
        );
        if let Some(t) = &task_id {
            let task = state.tasks[t].clone();
            self.engine
                .emit(Some(&rt.id), "system", ServerEvent::TaskUpdated { task });
        }
        self.engine.check_budget(&rt, &mut state).await;
        Ok(())
    }

    /// What workers do at their next step boundary under a freeze: park the task, freeze.
    pub async fn settle_freeze(&self) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let mut state = rt.state.lock().await;
        let Some(_) = state.frozen.clone() else {
            return Ok(());
        };
        let busy: Vec<Agent> = state
            .agents
            .values()
            .filter(|a| a.role != SCRUM_MASTER && a.state != AgentState::Frozen)
            .cloned()
            .collect();
        for a in busy {
            if let Some(t) = &a.current_task_id
                && state
                    .tasks
                    .get(t)
                    .is_some_and(|t| t.status.is_active() && t.status != TaskStatus::PausedHitl)
            {
                self.engine
                    .move_task(
                        &rt,
                        &mut state,
                        t,
                        TaskStatus::PausedHitl,
                        Some("budget cap".into()),
                    )
                    .await?;
            }
            self.engine
                .set_agent_state(
                    &rt,
                    &mut state,
                    &a.id,
                    AgentState::Frozen,
                    Some(FrozenReason::BudgetCap),
                    None,
                    Some("Paused · budget cap".into()),
                )
                .await?;
        }
        self.engine.emit_budget(&rt, &state).await;
        Ok(())
    }

    /// `report_progress` as the agent would call it.
    pub async fn progress(
        &self,
        seq: u32,
        steps: Vec<String>,
        current: u32,
        label: Option<String>,
        criteria: Option<Vec<(String, CriterionStatus)>>,
    ) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let id = self.task_id(seq).await?;
        let mut state = rt.state.lock().await;
        let Some(task) = state.tasks.get_mut(&id) else {
            return Err(err("task gone"));
        };
        let current = current.min(steps.len().saturating_sub(1) as u32);
        let label = label.or_else(|| steps.get(current as usize).cloned());
        task.progress = Some(TaskProgress {
            steps,
            current,
            label,
            thought: None,
            updated_at: self.engine.now(),
        });
        if let Some(criteria) = criteria {
            task.acceptance_criteria = criteria
                .into_iter()
                .enumerate()
                .map(|(i, (text, status))| Criterion {
                    id: format!("c{}", i + 1),
                    text,
                    status,
                })
                .collect();
        }
        let (progress, criteria) = (task.progress.clone(), task.acceptance_criteria.clone());
        let agent = task
            .assigned_agent_id
            .clone()
            .unwrap_or_else(|| "system".into());
        self.engine.save_task(&rt, &mut state, &id).await?;
        self.engine.emit(
            Some(&rt.id),
            &agent,
            ServerEvent::ProgressUpdated {
                task_id: id,
                progress,
                acceptance_criteria: criteria,
            },
        );
        Ok(())
    }

    /// Writes a library document (file and revision).
    #[allow(clippy::too_many_arguments)]
    pub async fn doc(
        &self,
        author: Option<&str>,
        path: &str,
        title: &str,
        group: WikiGroup,
        pinned: bool,
        rev: &str,
        note: &str,
        status: Option<(DocStatusKind, String)>,
        content: &str,
    ) -> Result<WikiDoc, ErrorInfo> {
        let rt = self.runtime()?;
        let rel = office_sandbox::paths::normalize(path).map_err(|e| err(e.to_string()))?;
        let target = rt.workdir.join(&rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ErrorInfo::internal(e.to_string()))?;
        }
        std::fs::write(&target, content).map_err(|e| ErrorInfo::internal(e.to_string()))?;
        let author_id = match author {
            Some(a) => Some(self.agent_id(a).await?),
            None => Some("user".to_owned()),
        };
        let mut doc = self
            .engine
            .upsert_doc(
                &rt, &rel, title, group, pinned, author_id, rev, note, content,
            )
            .await
            .ok_or_else(|| ErrorInfo::internal("cannot store the document"))?;
        if let Some((kind, text)) = status {
            doc.status_kind = kind;
            doc.status_text = text;
            doc.group = group;
            doc.pinned = pinned;
            let d2 = doc.clone();
            self.engine
                .db
                .write(move |tx| office_db::wiki::upsert_doc(tx, &d2))
                .await
                .map_err(ErrorInfo::from)?;
            self.engine.emit(
                Some(&rt.id),
                "system",
                ServerEvent::WikiDocUpdated {
                    doc: doc.clone(),
                    revision: None,
                },
            );
        }
        Ok(doc)
    }

    /// Writes a task's files into the worktree (`None`: already there, from a document beat)
    /// and commits them on `ai-office/task-<seq>`, as an author's handoff does. They land on
    /// the integration branch when the task is done.
    pub async fn commit(
        &self,
        seq: u32,
        files: &[(String, Option<String>)],
        summary: &str,
    ) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let id = self.task_id(seq).await?;
        let mut paths = Vec::with_capacity(files.len());
        for (path, content) in files {
            let rel = office_sandbox::paths::normalize(path).map_err(|e| err(e.to_string()))?;
            if let Some(text) = content {
                let target = rt.workdir.join(&rel);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| ErrorInfo::internal(e.to_string()))?;
                }
                std::fs::write(&target, text).map_err(|e| ErrorInfo::internal(e.to_string()))?;
            }
            paths.push(rel);
        }
        let mut state = rt.state.lock().await;
        self.engine
            .commit_task_files(&rt, &mut state, &id, &paths, summary)
            .await;
        Ok(())
    }

    /// Changes a document's status pill without a new revision ("Approved at the gate").
    pub async fn doc_status(
        &self,
        path: &str,
        kind: DocStatusKind,
        text: &str,
    ) -> Result<WikiDoc, ErrorInfo> {
        let rt = self.runtime()?;
        let rel = office_sandbox::paths::normalize(path).map_err(|e| err(e.to_string()))?;
        let (pid, p) = (rt.id.clone(), rel.clone());
        let mut doc = self
            .engine
            .db
            .read(move |c| office_db::wiki::doc_by_path(c, &pid, &p))
            .await
            .map_err(ErrorInfo::from)?
            .ok_or_else(|| err(format!("there is no document {rel}")))?;
        doc.status_kind = kind;
        doc.status_text = text.to_owned();
        doc.updated_at = self.engine.now();
        let d2 = doc.clone();
        self.engine
            .db
            .write(move |tx| office_db::wiki::upsert_doc(tx, &d2))
            .await
            .map_err(ErrorInfo::from)?;
        self.engine.emit(
            Some(&rt.id),
            "system",
            ServerEvent::WikiDocUpdated {
                doc: doc.clone(),
                revision: None,
            },
        );
        Ok(doc)
    }

    /// An agent reads a library document into its context (the Library's "Read into context"),
    /// as a worker does at the start of a task or with `wiki_read`.
    pub async fn read(&self, agent: &str, path: &str, reason: &str) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let agent_id = self.agent_id(agent).await?;
        let rel = office_sandbox::paths::normalize(path).map_err(|e| err(e.to_string()))?;
        let (pid, p) = (rt.id.clone(), rel.clone());
        let doc = self
            .engine
            .db
            .read(move |c| office_db::wiki::doc_by_path(c, &pid, &p))
            .await
            .map_err(ErrorInfo::from)?
            .ok_or_else(|| err(format!("there is no document {rel}")))?;
        let at = self.engine.now();
        let (did, aid, why) = (doc.id.clone(), agent_id.clone(), reason.to_owned());
        self.engine
            .db
            .write(move |tx| office_db::wiki::record_read(tx, &did, &aid, &why, at))
            .await
            .map_err(ErrorInfo::from)?;
        self.engine.emit(
            Some(&rt.id),
            &agent_id,
            ServerEvent::DocRead {
                doc_id: doc.id,
                agent_id: agent_id.clone(),
                reason: reason.to_owned(),
                at,
            },
        );
        Ok(())
    }

    pub async fn alert(&self, spec: AlertSpec) -> Option<Alert> {
        let Ok(rt) = self.runtime() else { return None };
        self.engine.raise_alert(&rt, spec).await
    }

    /// Closes every open alert of a type.
    pub async fn resolve_alerts(&self, alert_type: &str) {
        let Ok(rt) = self.runtime() else { return };
        let pid = rt.id.clone();
        let open = self
            .engine
            .db
            .read(move |c| office_db::decisions::open_alerts(c, &pid))
            .await
            .unwrap_or_default();
        for a in open.into_iter().filter(|a| a.alert_type == alert_type) {
            self.engine
                .resolve_alert_key(&rt, &a.dedupe_key, AlertStatus::Resolved)
                .await;
        }
    }

    /// Closes every open alert.
    pub async fn resolve_all_alerts(&self) {
        let Ok(rt) = self.runtime() else { return };
        let pid = rt.id.clone();
        let open = self
            .engine
            .db
            .read(move |c| office_db::decisions::open_alerts(c, &pid))
            .await
            .unwrap_or_default();
        for a in open {
            self.engine
                .resolve_alert_key(&rt, &a.dedupe_key, AlertStatus::Resolved)
                .await;
        }
    }

    /// An approval request with its "Needs you" alert.
    pub async fn approval(
        &self,
        kind: ApprovalKind,
        agent: &str,
        seq: Option<u32>,
        payload: Value,
        title: &str,
        message: &str,
    ) -> Result<Approval, ErrorInfo> {
        let rt = self.runtime()?;
        let agent_id = self.agent_id(agent).await?;
        let task_id = match seq {
            Some(s) => Some(self.task_id(s).await?),
            None => None,
        };
        let approval = self
            .engine
            .create_approval(
                &rt,
                kind,
                task_id.as_deref(),
                Some(&agent_id),
                payload.clone(),
            )
            .await?;
        let mut spec = AlertSpec::new(
            AlertSeverity::NeedsYou,
            kind.as_str(),
            format!("APPROVAL:{}", approval.id),
        )
        .titled(title, message)
        .agent(agent_id)
        .details(payload)
        .action(
            "APPROVE",
            "Approve once",
            Some(json!({ "approval_id": approval.id })),
        )
        .action("DENY", "Deny", Some(json!({ "approval_id": approval.id })));
        if let Some(t) = task_id {
            spec = spec.task(t);
        }
        spec.approval_id = Some(approval.id.clone());
        self.engine.raise_alert(&rt, spec).await;
        Ok(approval)
    }

    /// A handoff walk. `to = None` walks to the CEO's desk. The walker stays `MOVING` until
    /// the script says otherwise.
    pub async fn walk(
        &self,
        from: &str,
        to: Option<&str>,
        label: &str,
        handoff_type: Option<&str>,
    ) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let walker = self.agent_id(from).await?;
        let target = match to {
            Some(t) => Some(self.agent_id(t).await?),
            None => None,
        };
        let mut state = rt.state.lock().await;
        let agent = state.agent(&walker)?.clone();
        let (to_desk, to_agent) = match &target {
            Some(t) => {
                let a = state.agent(t)?;
                (
                    FloorPoint {
                        x: a.desk_x + 1.0,
                        y: a.desk_y + 1.55,
                    },
                    Some(a.id.clone()),
                )
            }
            None => (crate::floor::CEO_DESK, None),
        };
        self.engine.emit(
            Some(&rt.id),
            &agent.id,
            ServerEvent::AgentWalkTriggered {
                agent_id: agent.id.clone(),
                from_desk: FloorPoint {
                    x: agent.desk_x + 1.0,
                    y: agent.desk_y + 1.55,
                },
                to_desk,
                path_nodes: None,
                handoff_id: handoff_type.map(|_| new_id("hof")),
                handoff_type: handoff_type.map(str::to_owned),
                label: label.to_owned(),
                to_agent_id: to_agent,
                escalation: to.is_none(),
            },
        );
        self.engine
            .set_agent_state(
                &rt,
                &mut state,
                &agent.id,
                AgentState::Moving,
                None,
                None,
                Some(label.to_owned()),
            )
            .await
    }

    /// A handoff packet on record (inbox of `seq`), as `submit_handoff` would leave it.
    #[allow(clippy::too_many_arguments)]
    pub async fn handoff(
        &self,
        seq: u32,
        from: &str,
        to: Option<&str>,
        handoff_type: &str,
        condition: &str,
        summary: &str,
        extras: HandoffExtras,
        inbox: Option<u32>,
    ) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let task_id = self.task_id(seq).await?;
        let from_id = self.agent_id(from).await?;
        let to_id = match to {
            Some(t) => Some(self.agent_id(t).await?),
            None => None,
        };
        let inbox_id = match inbox {
            Some(s) => self.task_id(s).await?,
            None => task_id.clone(),
        };
        let packet = HandoffPacket {
            handoff_id: new_id("hof"),
            task_id: task_id.clone(),
            from_agent_id: from_id.clone(),
            route_condition: condition.to_owned(),
            target_role: String::new(),
            handoff_type: handoff_type.to_owned(),
            executive_summary: summary.to_owned(),
            artifacts_modified: Vec::new(),
            verification_evidence: extras.evidence,
            defect_report: extras.defect,
            open_questions_for_next_agent: extras.questions,
            // Only the story count: the script inserts its tasks itself.
            plan: extras.stories.map(|stories| ProjectPlan {
                tasks: Vec::new(),
                stories: Some(stories),
            }),
        };
        let handoff = Handoff {
            id: packet.handoff_id.clone(),
            project_id: rt.id.clone(),
            task_id,
            from_agent_id: Some(from_id.clone()),
            to_agent_id: to_id,
            handoff_type: handoff_type.to_owned(),
            route_condition: condition.to_owned(),
            summary: summary.to_owned(),
            artifact_paths: Vec::new(),
            packet,
            created_at: self.engine.now(),
        };
        let h2 = handoff.clone();
        self.engine
            .db
            .write(move |tx| {
                db_work::insert_handoff(tx, &h2)?;
                db_work::add_to_inbox(tx, &inbox_id, &h2.id)?;
                Ok(())
            })
            .await
            .map_err(ErrorInfo::from)?;
        self.engine.emit(
            Some(&rt.id),
            &from_id,
            ServerEvent::HandoffDelivered { handoff },
        );
        Ok(())
    }

    /// A consult: question, answer, cost billed to the colleague who answered.
    #[allow(clippy::too_many_arguments)]
    pub async fn consult(
        &self,
        from: &str,
        to: &str,
        seq: Option<u32>,
        question: &str,
        answer: &str,
        usd: f64,
        model: &str,
    ) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let from_id = self.agent_id(from).await?;
        let to_id = self.agent_id(to).await?;
        let task_id = match seq {
            Some(s) => Some(self.task_id(s).await?),
            None => None,
        };
        let mut consult = Consult {
            id: new_id("cns"),
            project_id: rt.id.clone(),
            from_agent_id: from_id.clone(),
            to_agent_id: to_id.clone(),
            task_id: task_id.clone(),
            question: question.to_owned(),
            answer: None,
            asked_at: self.engine.now(),
            answered_at: None,
            cost_usd: 0.0,
        };
        let c2 = consult.clone();
        self.engine
            .db
            .write(move |tx| db_work::upsert_consult(tx, &c2))
            .await
            .map_err(ErrorInfo::from)?;
        self.engine.emit(
            Some(&rt.id),
            &from_id,
            ServerEvent::ConsultStarted {
                consult: consult.clone(),
            },
        );
        let to_name = rt.state.lock().await.agent(&to_id)?.name.clone();
        self.engine.activity(
            &rt,
            &from_id,
            format!("asked {to_name}: {question}"),
            task_id.as_deref(),
            Some(&from_id),
        );
        self.spend(ScriptSpend {
            agent: to.to_owned(),
            task: seq,
            model: model.to_owned(),
            usd,
            prompt_tokens: 1_800,
            cached_tokens: 0,
            completion_tokens: 60,
            fallback: false,
            purpose: LedgerPurpose::Consult,
            at: None,
        })
        .await?;
        consult.answer = Some(answer.to_owned());
        consult.answered_at = Some(self.engine.now());
        consult.cost_usd = usd;
        let c2 = consult.clone();
        self.engine
            .db
            .write(move |tx| db_work::upsert_consult(tx, &c2))
            .await
            .map_err(ErrorInfo::from)?;
        self.engine.emit(
            Some(&rt.id),
            &to_id,
            ServerEvent::ConsultAnswered { consult },
        );
        Ok(())
    }

    /// Live tokens on an agent's THOUGHT or CODE stream.
    pub async fn stream(
        &self,
        agent: &str,
        seq: Option<u32>,
        stream: StreamType,
        path: Option<&str>,
        text: &str,
    ) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let agent_id = self.agent_id(agent).await?;
        let task_id = match seq {
            Some(s) => Some(self.task_id(s).await?),
            None => None,
        };
        let chars: Vec<char> = text.chars().collect();
        for piece in chars.chunks(24) {
            self.engine.emit(
                Some(&rt.id),
                &agent_id,
                ServerEvent::TokenStreamChunk {
                    agent_id: agent_id.clone(),
                    task_id: task_id.clone(),
                    stream_type: stream,
                    delta_text: piece.iter().collect(),
                    path: path.map(str::to_owned),
                },
            );
        }
        Ok(())
    }

    /// A line in the Activity feed; `who` is an agent name, `user`, `sam`, `budget` or `system`.
    pub async fn activity(&self, who: &str, text: &str, seq: Option<u32>) -> Result<(), ErrorInfo> {
        let rt = self.runtime()?;
        let actor = match who {
            "user" | "system" | "budget" => who.to_owned(),
            name => self
                .agent_id(name)
                .await
                .unwrap_or_else(|_| name.to_owned()),
        };
        let task_id = match seq {
            Some(s) => Some(self.task_id(s).await?),
            None => None,
        };
        let agent = actor.starts_with("agt_").then(|| actor.clone());
        self.engine
            .activity(&rt, &actor, text, task_id.as_deref(), agent.as_deref());
        Ok(())
    }

    pub async fn decide(&self, text: &str) {
        let Ok(rt) = self.runtime() else { return };
        self.engine.decide(&rt, text).await;
    }

    /// The sandbox racks (`SandboxStatus`).
    pub fn sandbox(&self, busy: u32) {
        let mut info = self.engine.sandbox_info();
        info.runners_busy = busy;
        self.engine
            .emit(None, "system", ServerEvent::SandboxStatus { status: info });
    }

    /// Runs a client command as the CEO.
    pub async fn command(
        &self,
        command: ClientCommand,
    ) -> Result<Option<CommandResult>, ErrorInfo> {
        self.engine.handle(command, "user").await
    }

    /// The project's live state, for checks.
    pub async fn with_state<R>(
        &self,
        f: impl FnOnce(&crate::ProjectState) -> R,
    ) -> Result<R, ErrorInfo> {
        let rt = self.runtime()?;
        let state = rt.state.lock().await;
        Ok(f(&state))
    }

    /// Phase and completion, as the engine keeps them after every handoff.
    pub async fn refresh(&self) {
        let Ok(rt) = self.runtime() else { return };
        let mut state = rt.state.lock().await;
        self.engine.refresh_readiness(&rt, &mut state).await;
        self.engine.refresh_phase(&rt, &mut state).await;
        self.engine.emit_budget(&rt, &state).await;
    }
}

/// The shortest sequence of allowed transitions from `from` to `to` (empty when equal).
pub fn legal_path(kind: TaskKind, from: TaskStatus, to: TaskStatus) -> Option<Vec<TaskStatus>> {
    use TaskStatus::*;
    if from == to {
        return Some(Vec::new());
    }
    let all = [
        Backlog,
        Ready,
        Assigned,
        Executing,
        InReview,
        RejectedRework,
        PausedHitl,
        Blocked,
        Done,
    ];
    let mut prev: BTreeMap<TaskStatus, TaskStatus> = BTreeMap::new();
    let mut queue = VecDeque::from([from]);
    while let Some(s) = queue.pop_front() {
        for next in all {
            if next != from && !prev.contains_key(&next) && transitions::allowed(kind, s, next) {
                prev.insert(next, s);
                if next == to {
                    let mut path = vec![to];
                    let mut cur = to;
                    while let Some(p) = prev.get(&cur).copied() {
                        if p == from {
                            break;
                        }
                        path.push(p);
                        cur = p;
                    }
                    path.reverse();
                    return Some(path);
                }
                queue.push_back(next);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use TaskStatus::*;

    #[test]
    fn shortest_legal_paths() {
        assert_eq!(
            legal_path(TaskKind::Work, Backlog, Executing).unwrap(),
            vec![Ready, Assigned, Executing]
        );
        assert_eq!(
            legal_path(TaskKind::Work, Executing, Done).unwrap(),
            vec![Done]
        );
        assert_eq!(
            legal_path(TaskKind::Work, Executing, Blocked).unwrap(),
            vec![InReview, Blocked]
        );
        assert_eq!(
            legal_path(TaskKind::Work, Ready, Ready).unwrap(),
            Vec::<TaskStatus>::new()
        );
        assert_eq!(
            legal_path(TaskKind::Gate, Backlog, Done).unwrap(),
            vec![Done]
        );
        assert!(legal_path(TaskKind::Gate, Backlog, Executing).is_none());
    }
}
