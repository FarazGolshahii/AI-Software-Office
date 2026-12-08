//! State-changing operations shared by the scheduler, the workers and the command handlers.
//! Each one updates the in-memory state, writes SQLite and emits events, in that order.

use std::sync::Arc;

use office_db::{
    agents as db_agents, decisions as db_decisions, money as db_money, projects as db_projects,
    tasks as db_tasks, wiki as db_wiki,
};
use office_llm::{Completion, Usage};
use office_protocol::*;
use office_sandbox::PathPolicy;
use office_scrum::{AlertSpec, DecisionEntry};
use serde_json::json;

use crate::runtime::{ProjectRuntime, ProjectState};
use crate::{Engine, transitions};

fn db_err(e: office_db::DbError) -> ErrorInfo {
    e.into()
}

impl Engine {
    /// Moves a task through the guarded state machine.
    pub(crate) async fn move_task(
        &self,
        rt: &ProjectRuntime,
        state: &mut ProjectState,
        task_id: &str,
        to: TaskStatus,
        reason: Option<String>,
    ) -> Result<(), ErrorInfo> {
        let task = state
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| ErrorInfo::not_found(format!("task {task_id}")))?;
        let from = task.status;
        transitions::check(task.kind, &task.key, from, to)?;
        let now = self.now();
        task.status = to;
        task.updated_at = now;
        if to == TaskStatus::Executing && task.started_at.is_none() {
            task.started_at = Some(now);
        }
        if to == TaskStatus::Done {
            task.completed_at = Some(now);
        } else if from == TaskStatus::Done {
            task.completed_at = None;
        }
        let snapshot = task.clone();
        self.db
            .write(move |tx| db_tasks::update(tx, &snapshot))
            .await
            .map_err(db_err)?;
        let task = &state.tasks[task_id];
        if from != to || to == TaskStatus::InReview {
            self.emit(
                Some(&rt.id),
                "system",
                ServerEvent::TaskTransitioned {
                    task_id: task.id.clone(),
                    from_status: from,
                    to_status: to,
                    assigned_agent_id: task.assigned_agent_id.clone(),
                    rework_count: task.rework_count,
                    reason,
                },
            );
        }
        self.emit(
            Some(&rt.id),
            "system",
            ServerEvent::TaskUpdated { task: task.clone() },
        );
        Ok(())
    }

    /// Persists a task's fields (no status change) and emits `TaskUpdated`.
    pub(crate) async fn save_task(
        &self,
        rt: &ProjectRuntime,
        state: &mut ProjectState,
        task_id: &str,
    ) -> Result<(), ErrorInfo> {
        let task = state
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| ErrorInfo::not_found(format!("task {task_id}")))?;
        task.updated_at = self.now();
        let snapshot = task.clone();
        self.db
            .write(move |tx| db_tasks::update(tx, &snapshot))
            .await
            .map_err(db_err)?;
        self.emit(
            Some(&rt.id),
            "system",
            ServerEvent::TaskUpdated {
                task: state.tasks[task_id].clone(),
            },
        );
        Ok(())
    }

    /// Changes an agent's state. `current_task`: `None` keeps it, `Some(x)` sets it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn set_agent_state(
        &self,
        rt: &ProjectRuntime,
        state: &mut ProjectState,
        agent_id: &str,
        new_state: AgentState,
        frozen_reason: Option<FrozenReason>,
        current_task: Option<Option<String>>,
        bubble: Option<String>,
    ) -> Result<(), ErrorInfo> {
        let agent = state
            .agents
            .get_mut(agent_id)
            .ok_or_else(|| ErrorInfo::not_found(format!("agent {agent_id}")))?;
        let prev = agent.state;
        let frozen_reason = if new_state == AgentState::Frozen {
            frozen_reason
                .or(agent.frozen_reason)
                .or(Some(FrozenReason::Benched))
        } else {
            None
        };
        let changed = prev != new_state
            || agent.frozen_reason != frozen_reason
            || current_task
                .as_ref()
                .is_some_and(|t| *t != agent.current_task_id)
            || bubble != agent.status_bubble;
        agent.state = new_state;
        agent.frozen_reason = frozen_reason;
        if let Some(t) = current_task {
            agent.current_task_id = t;
        }
        agent.status_bubble = bubble;
        if !changed {
            return Ok(());
        }
        let (id, task) = (agent.id.clone(), agent.current_task_id.clone());
        let t2 = task.clone();
        self.db
            .write(move |tx| db_agents::set_state(tx, &id, new_state, frozen_reason, t2.as_deref()))
            .await
            .map_err(db_err)?;
        if new_state == AgentState::Idle {
            if prev != AgentState::Idle {
                state.idle_since.insert(agent_id.to_owned(), now_ms());
            }
        } else {
            state.idle_since.remove(agent_id);
        }
        let agent = &state.agents[agent_id];
        self.emit(
            Some(&rt.id),
            agent_id,
            ServerEvent::AgentStateChanged {
                agent_id: agent_id.to_owned(),
                prev_state: prev,
                new_state,
                task_id: task,
                frozen_reason,
                status_bubble: agent.status_bubble.clone(),
            },
        );
        Ok(())
    }

    /// Persists every field of an agent and emits `AgentUpdated`.
    pub(crate) async fn save_agent(
        &self,
        rt: &ProjectRuntime,
        state: &ProjectState,
        agent_id: &str,
        system_prompt: Option<String>,
    ) -> Result<(), ErrorInfo> {
        let agent = state.agent(agent_id)?.clone();
        let a2 = agent.clone();
        self.db
            .write(move |tx| db_agents::update(tx, &a2, system_prompt.as_deref()))
            .await
            .map_err(db_err)?;
        self.emit(Some(&rt.id), "user", ServerEvent::AgentUpdated { agent });
        Ok(())
    }

    /// Opens an alert unless one with the same key is open (or cooling down for rule alerts).
    pub(crate) async fn raise_alert(&self, rt: &ProjectRuntime, spec: AlertSpec) -> Option<Alert> {
        let now = self.now();
        if office_scrum::rules::RULE_TYPES.contains(&spec.alert_type.as_str())
            && let Ok(raised) = rt.raised_at.lock()
            && let Some(at) = raised.get(&spec.dedupe_key)
            && now - at < self.config.alert_cooldown_ms
        {
            return None;
        }
        let alert = spec.into_alert(new_id("alr"), &rt.id, now);
        let a2 = alert.clone();
        match self
            .db
            .write(move |tx| db_decisions::insert_alert(tx, &a2))
            .await
        {
            Ok(true) => {
                if let Ok(mut raised) = rt.raised_at.lock() {
                    raised.insert(alert.dedupe_key.clone(), now);
                }
                self.emit(
                    Some(&rt.id),
                    "sam",
                    ServerEvent::ScrumAlert {
                        alert: alert.clone(),
                    },
                );
                Some(alert)
            }
            Ok(false) => None,
            Err(e) => {
                tracing::warn!("cannot store alert: {e}");
                None
            }
        }
    }

    /// Closes the open alert with this key.
    pub(crate) async fn resolve_alert_key(
        &self,
        rt: &ProjectRuntime,
        key: &str,
        status: AlertStatus,
    ) {
        let (pid, k) = (rt.id.clone(), key.to_owned());
        let Ok(Some(alert)) = self
            .db
            .read(move |c| db_decisions::open_alert_by_key(c, &pid, &k))
            .await
        else {
            return;
        };
        let id = alert.id.clone();
        if let Ok(true) = self
            .db
            .write(move |tx| db_decisions::set_alert_status(tx, &id, status, now_ms()))
            .await
        {
            self.emit(
                Some(&rt.id),
                "sam",
                ServerEvent::AlertResolved {
                    alert_id: alert.id,
                    status,
                },
            );
        }
    }

    /// A line in the Activity feed.
    pub(crate) fn activity(
        &self,
        rt: &ProjectRuntime,
        actor: &str,
        text: impl Into<String>,
        task_id: Option<&str>,
        agent_id: Option<&str>,
    ) {
        let activity = Activity {
            id: new_id("act"),
            project_id: Some(rt.id.clone()),
            ts: self.now(),
            actor: actor.to_owned(),
            text: text.into(),
            task_id: task_id.map(str::to_owned),
            agent_id: agent_id.map(str::to_owned),
        };
        self.emit(
            Some(&rt.id),
            actor,
            ServerEvent::ActivityLogged { activity },
        );
    }

    /// Records a decision in `docs/DECISION_LOG.md` (plan P1.8) and the library.
    pub(crate) async fn decide(&self, rt: &ProjectRuntime, text: impl Into<String>) {
        let entry = DecisionEntry {
            time: office_scrum::clock(self.now()),
            text: text.into(),
        };
        let log = rt.decisions.clone();
        let written = tokio::task::spawn_blocking(move || log.record(&entry)).await;
        let Ok(Ok(content)) = written else {
            tracing::warn!("cannot write the decision log");
            return;
        };
        // Sam keeps the log, so the library names them. From the database: a caller may hold
        // the project state.
        let pid = rt.id.clone();
        let sam = self
            .db
            .read(move |c| db_agents::list_active(c, &pid))
            .await
            .ok()
            .and_then(|agents| agents.into_iter().find(|a| a.role == SCRUM_MASTER))
            .map(|a| a.id);
        self.upsert_doc(
            rt,
            office_scrum::decision_log::PATH,
            "Decision log",
            WikiGroup::Decisions,
            true,
            sam,
            "auto",
            "",
            &content,
        )
        .await;
    }

    /// Creates or updates a library document and its revision.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn upsert_doc(
        &self,
        rt: &ProjectRuntime,
        path: &str,
        title: &str,
        group: WikiGroup,
        pinned: bool,
        author: Option<String>,
        rev_label: &str,
        note: &str,
        content: &str,
    ) -> Option<WikiDoc> {
        use sha2::{Digest, Sha256};
        let now = self.now();
        let sha = hex::encode(Sha256::digest(content.as_bytes()));
        let (pid, p) = (rt.id.clone(), path.to_owned());
        let existing = self
            .db
            .read(move |c| db_wiki::doc_by_path(c, &pid, &p))
            .await
            .ok()
            .flatten();
        let doc = WikiDoc {
            id: existing
                .as_ref()
                .map(|d| d.id.clone())
                .unwrap_or_else(|| new_id("doc")),
            project_id: rt.id.clone(),
            path: path.to_owned(),
            title: existing
                .as_ref()
                .map(|d| d.title.clone())
                .unwrap_or_else(|| title.to_owned()),
            group: existing.as_ref().map(|d| d.group).unwrap_or(group),
            pinned: existing.as_ref().map(|d| d.pinned).unwrap_or(pinned),
            status_kind: existing
                .as_ref()
                .map(|d| d.status_kind)
                .unwrap_or(DocStatusKind::Neutral),
            status_text: existing
                .as_ref()
                .map(|d| d.status_text.clone())
                .unwrap_or_default(),
            owner_agent_id: existing
                .as_ref()
                .and_then(|d| d.owner_agent_id.clone())
                .or(author.clone().filter(|a| a.starts_with("agt_"))),
            current_rev: rev_label.to_owned(),
            updated_at: now,
        };
        let revision = WikiRevision {
            doc_id: doc.id.clone(),
            rev_label: rev_label.to_owned(),
            note: note.to_owned(),
            author_id: author,
            content_sha: sha,
            created_at: now,
        };
        let (d2, r2, text) = (doc.clone(), revision.clone(), content.to_owned());
        match self
            .db
            .write(move |tx| {
                db_wiki::upsert_doc(tx, &d2)?;
                db_wiki::insert_revision(tx, &r2, &text)?;
                Ok(())
            })
            .await
        {
            Ok(()) => {
                self.emit(
                    Some(&rt.id),
                    "system",
                    ServerEvent::WikiDocUpdated {
                        doc: doc.clone(),
                        revision: Some(revision),
                    },
                );
                Some(doc)
            }
            Err(e) => {
                tracing::warn!("cannot store document {path}: {e}");
                None
            }
        }
    }

    /// Creates an approval and announces it.
    pub(crate) async fn create_approval(
        &self,
        rt: &ProjectRuntime,
        kind: ApprovalKind,
        task_id: Option<&str>,
        agent_id: Option<&str>,
        payload: serde_json::Value,
    ) -> Result<Approval, ErrorInfo> {
        let approval = Approval {
            id: new_id("apr"),
            project_id: rt.id.clone(),
            task_id: task_id.map(str::to_owned),
            agent_id: agent_id.map(str::to_owned),
            kind,
            payload,
            status: ApprovalStatus::Pending,
            resolution: None,
            created_at: self.now(),
            resolved_at: None,
        };
        let a2 = approval.clone();
        self.db
            .write(move |tx| db_decisions::insert_approval(tx, &a2))
            .await
            .map_err(db_err)?;
        self.emit(
            Some(&rt.id),
            agent_id.unwrap_or("system"),
            ServerEvent::ApprovalRequested {
                approval: approval.clone(),
            },
        );
        Ok(approval)
    }

    /// The path policy for an agent's current revision (cached per revision).
    pub(crate) fn path_policy(
        &self,
        rt: &ProjectRuntime,
        agent: &Agent,
        blueprint: &AgentBlueprint,
    ) -> Result<Arc<PathPolicy>, ErrorInfo> {
        if let Ok(cache) = rt.policies.lock()
            && let Some((rev, p)) = cache.get(&agent.id)
            && *rev == agent.current_rev
        {
            return Ok(p.clone());
        }
        let caps = &blueprint.capabilities_and_sandbox;
        let policy = Arc::new(
            PathPolicy::new(&rt.workdir, &caps.writable_paths, &caps.read_only_paths)
                .map_err(|e| ErrorInfo::internal(e.to_string()))?,
        );
        if let Ok(mut cache) = rt.policies.lock() {
            cache.insert(agent.id.clone(), (agent.current_rev, policy.clone()));
        }
        Ok(policy)
    }

    /// Prices a model call, writes the ledger and runs the budget breakers.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn record_usage(
        &self,
        rt: &ProjectRuntime,
        state: &mut ProjectState,
        agent_id: &str,
        task_id: Option<&str>,
        turn_id: Option<&str>,
        purpose: LedgerPurpose,
        model: &str,
        usage: Usage,
        is_fallback: bool,
    ) -> f64 {
        let free = self
            .llm
            .registry()
            .resolve(model)
            .is_some_and(|p| p.is_free());
        let cost = self
            .pricing
            .read()
            .map(|p| p.cost(model, usage, free).usd)
            .unwrap_or(0.0);
        let now = self.now();
        let entry = LedgerEntry {
            id: 0,
            project_id: rt.id.clone(),
            agent_id: agent_id.to_owned(),
            task_id: task_id.map(str::to_owned),
            turn_id: turn_id.map(str::to_owned),
            purpose,
            model_id: model.to_owned(),
            is_fallback,
            prompt_tokens: usage.prompt_tokens,
            cached_tokens: usage.cached_tokens,
            completion_tokens: usage.completion_tokens,
            cost_usd: cost,
            timestamp: now,
        };
        let (e2, pid, tid) = (entry.clone(), rt.id.clone(), task_id.map(str::to_owned));
        let result = self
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
            .await;
        let Ok((id, spent, task_spent)) = result else {
            tracing::warn!("cannot write the ledger");
            return cost;
        };
        state.project.spent_usd = spent;
        if let (Some(t), Some(ts)) = (task_id, task_spent)
            && let Some(task) = state.tasks.get_mut(t)
        {
            task.spent_usd = ts;
        }
        self.emit(
            Some(&rt.id),
            agent_id,
            ServerEvent::LedgerEntry {
                entry: LedgerEntry { id, ..entry },
            },
        );
        self.check_budget(rt, state).await;
        cost
    }

    /// The soft warning at 80 % and the freeze at 100 % (and the daily cap).
    pub(crate) async fn check_budget(&self, rt: &ProjectRuntime, state: &mut ProjectState) {
        let limit = state.project.budget_limit_usd;
        let spent = state.project.spent_usd;
        let warn_at = limit * state.settings.warn_fraction;
        if limit > 0.0 && spent >= warn_at && spent < limit {
            let spec = AlertSpec::new(
                AlertSeverity::Warning,
                "BUDGET_SOFT_CAP",
                format!("BUDGET_SOFT_CAP:{limit:.2}"),
            )
            .titled(
                format!(
                    "Sam warned at {:.0}% of the budget",
                    state.settings.warn_fraction * 100.0
                ),
                format!(
                    "{} of {} spent.",
                    office_scrum::money(spent),
                    office_scrum::money(limit)
                ),
            )
            .action("RAISE_CAP", "Raise the cap", None);
            if self.raise_alert(rt, spec).await.is_some() {
                self.activity(
                    rt,
                    &state.sam_actor(),
                    format!(
                        "warned at {:.0}% of the budget.",
                        state.settings.warn_fraction * 100.0
                    ),
                    None,
                    None,
                );
            }
        }
        let mut reason = None;
        if limit > 0.0 && spent >= limit {
            reason = Some(format!("hit the {} cap", office_scrum::money(limit)));
        } else if let Some(daily) = state.settings.budget_daily_usd {
            let since = local_midnight_ms();
            let pid = rt.id.clone();
            let today = self
                .db
                .read(move |c| db_money::spent_since(c, &pid, since))
                .await
                .unwrap_or(0.0);
            if today >= daily {
                reason = Some(format!("hit the {} daily cap", office_scrum::money(daily)));
            }
        }
        if let Some(reason) = reason
            && state.frozen.is_none()
        {
            self.freeze_office(rt, state, reason).await;
        } else {
            self.emit_budget(rt, state).await;
        }
    }

    /// Freezes spending: idle agents pause now, working ones at their next step boundary.
    pub(crate) async fn freeze_office(
        &self,
        rt: &ProjectRuntime,
        state: &mut ProjectState,
        reason: String,
    ) {
        state.frozen = Some(reason.clone());
        let ids: Vec<AgentId> = state
            .agents
            .values()
            .filter(|a| a.state == AgentState::Idle && a.role != SCRUM_MASTER)
            .map(|a| a.id.clone())
            .collect();
        for id in ids {
            let _ = self
                .set_agent_state(
                    rt,
                    state,
                    &id,
                    AgentState::Frozen,
                    Some(FrozenReason::BudgetCap),
                    None,
                    Some("Paused · budget cap".into()),
                )
                .await;
        }
        let spec = AlertSpec::new(AlertSeverity::Critical, "BUDGET_CAP", "BUDGET_CAP")
            .titled(
                "Budget cap reached",
                format!("The office {reason}. Every agent paused cleanly; nothing is lost."),
            )
            .action("RAISE_CAP", "Raise the cap", None);
        self.raise_alert(rt, spec).await;
        self.activity(
            rt,
            "budget",
            format!("{reason}. Every agent paused cleanly."),
            None,
            None,
        );
        self.emit_budget(rt, state).await;
    }

    /// Publishes the budget.
    pub(crate) async fn emit_budget(&self, rt: &ProjectRuntime, state: &ProjectState) {
        let budget = self.budget_snapshot(state).await;
        self.emit(
            Some(&rt.id),
            "system",
            ServerEvent::BudgetUpdated { budget },
        );
    }

    /// Records a priced model completion for a task.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn record_completion(
        &self,
        rt: &ProjectRuntime,
        state: &mut ProjectState,
        agent_id: &str,
        task_id: Option<&str>,
        turn_id: Option<&str>,
        purpose: LedgerPurpose,
        completion: &Completion,
    ) -> f64 {
        self.record_usage(
            rt,
            state,
            agent_id,
            task_id,
            turn_id,
            purpose,
            &completion.model,
            completion.usage,
            completion.is_fallback,
        )
        .await
    }

    /// The handoff walk: `MOVING` for the walk's length, then back to idle (plan P3.7 draws it).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn walk(
        &self,
        rt: &Arc<ProjectRuntime>,
        agent: &Agent,
        to: FloorPoint,
        to_agent: Option<&Agent>,
        label: String,
        handoff: Option<(&str, &str)>,
        escalation: bool,
    ) {
        let from = FloorPoint {
            x: agent.desk_x + 1.0,
            y: agent.desk_y + 1.55,
        };
        self.emit(
            Some(&rt.id),
            &agent.id,
            ServerEvent::AgentWalkTriggered {
                agent_id: agent.id.clone(),
                from_desk: from,
                to_desk: to,
                path_nodes: None,
                handoff_id: handoff.map(|(id, _)| id.to_owned()),
                handoff_type: handoff.map(|(_, t)| t.to_owned()),
                label,
                to_agent_id: to_agent.map(|a| a.id.clone()),
                escalation,
            },
        );
        let tiles = (to.x - from.x).abs() + (to.y - from.y).abs();
        let ms = (tiles * self.config.walk_ms_per_tile as f64 * 2.0) as u64
            + if self.config.walk_ms_per_tile > 0 {
                self.config.handoff_pause_ms
            } else {
                0
            };
        if ms == 0 {
            return;
        }
        let (engine, rt, agent_id) = (self.clone(), rt.clone(), agent.id.clone());
        tokio::spawn(async move {
            {
                let mut state = rt.state.lock().await;
                if state
                    .agents
                    .get(&agent_id)
                    .is_some_and(|a| a.state == AgentState::Idle)
                {
                    let _ = engine
                        .set_agent_state(
                            &rt,
                            &mut state,
                            &agent_id,
                            AgentState::Moving,
                            None,
                            None,
                            Some("Delivering a handoff".into()),
                        )
                        .await;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
            {
                let mut state = rt.state.lock().await;
                if state
                    .agents
                    .get(&agent_id)
                    .is_some_and(|a| a.state == AgentState::Moving)
                {
                    let _ = engine
                        .set_agent_state(
                            &rt,
                            &mut state,
                            &agent_id,
                            AgentState::Idle,
                            None,
                            None,
                            None,
                        )
                        .await;
                }
            }
            engine.schedule(&rt).await;
        });
    }

    /// The project's agent by role, preferring idle ones.
    pub(crate) fn pick_agent_for_role<'a>(
        state: &'a ProjectState,
        role: &str,
    ) -> Option<&'a Agent> {
        let mut candidates: Vec<&Agent> = state
            .agents
            .values()
            .filter(|a| a.role == role && a.frozen_reason != Some(FrozenReason::Benched))
            .collect();
        candidates.sort_by_key(|a| (a.state != AgentState::Idle, a.created_at));
        candidates.first().copied()
    }

    /// Security alert for a blocked tool call (Alerts "Security block").
    pub(crate) async fn security_alert(
        &self,
        rt: &ProjectRuntime,
        agent: &Agent,
        task_id: Option<&str>,
        what: &str,
        reason: &str,
    ) {
        let mut spec = AlertSpec::new(
            AlertSeverity::Security,
            "SANDBOX_VIOLATION",
            format!("SANDBOX_VIOLATION:{}:{}", agent.id, now_ms()),
        )
        .titled(
            format!(
                "Blocked {} from {}",
                if what.contains(' ') {
                    "command"
                } else {
                    "action"
                },
                agent.name
            ),
            reason.to_owned(),
        )
        .agent(agent.id.clone())
        .details(json!({ "command": what, "code": "ERR_SANDBOX_VIOLATION", "reason": reason }))
        .action(
            "OPEN_POLICY",
            "See the command policy",
            Some(json!({ "route": "/settings#policy" })),
        );
        if let Some(t) = task_id {
            spec = spec.task(t.to_owned());
        }
        self.raise_alert(rt, spec).await;
        self.activity(
            rt,
            &agent.id,
            format!("was blocked: {what}"),
            task_id,
            Some(&agent.id),
        );
    }
}

/// Epoch ms of today's local midnight (the daily cap resets there).
pub(crate) fn local_midnight_ms() -> i64 {
    use chrono::{Local, TimeZone};
    let today = Local::now().date_naive();
    today
        .and_hms_opt(0, 0, 0)
        .and_then(|m| Local.from_local_datetime(&m).earliest())
        .map(|m| m.timestamp_millis())
        // A DST gap at midnight: fall back to 24 h ago, which never undercounts.
        .unwrap_or_else(|| now_ms() - 86_400_000)
}
