//! Client commands and queries (`technical_prd.md` §7.2, plan §4.2, ADR-0018).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use office_db::{
    agents as db_agents, config as db_config, decisions as db_decisions, money as db_money,
    projects as db_projects, tasks as db_tasks, wiki as db_wiki, work as db_work,
};
use office_llm::Message;
use office_protocol::*;
use office_sandbox::git::{self, OfficeRepo};
use office_scrum::{AlertSpec, DecisionLog};
use serde_json::json;

use crate::runtime::{ProjectRuntime, ProjectState, StopCause};
use crate::worker::conversation_key;
use crate::{Engine, dag, floor, prompt};

type CmdResult = Result<Option<CommandResult>, ErrorInfo>;

fn created(id: impl Into<String>) -> CmdResult {
    Ok(Some(CommandResult::Created { id: id.into() }))
}

fn db(e: office_db::DbError) -> ErrorInfo {
    e.into()
}

impl Engine {
    /// Executes one client command. `actor` is `user` for people.
    pub async fn handle(&self, command: ClientCommand, actor: &str) -> CmdResult {
        let _ = actor;
        match command {
            ClientCommand::SubmitProjectPrompt {
                prompt,
                budget_limit_usd,
                workspace_path,
                name,
            } => {
                let workspace = workspace_path
                    .ok_or_else(|| ErrorInfo::invalid("workspace_path is required"))?;
                let name = name.unwrap_or_else(|| {
                    prompt
                        .split_whitespace()
                        .take(6)
                        .collect::<Vec<_>>()
                        .join(" ")
                });
                let id = self
                    .create_project(name, workspace, prompt, budget_limit_usd, None, None, None)
                    .await?;
                self.start_project(&id, None, None, None, None, Vec::new())
                    .await?;
                created(id)
            }
            ClientCommand::CreateProject {
                name,
                workspace_path,
                brief,
                budget_limit_usd,
                budget_daily_usd,
                gates,
                team_preset,
            } => {
                let id = self
                    .create_project(
                        name,
                        workspace_path,
                        brief,
                        budget_limit_usd,
                        budget_daily_usd,
                        gates,
                        team_preset,
                    )
                    .await?;
                created(id)
            }
            ClientCommand::SaveDraft {
                project_id,
                name,
                brief,
                budget_limit_usd,
                budget_daily_usd,
                gates,
            } => {
                self.save_draft(
                    &project_id,
                    name,
                    brief,
                    budget_limit_usd,
                    budget_daily_usd,
                    gates,
                )
                .await?;
                Ok(None)
            }
            ClientCommand::StartProject {
                project_id,
                brief,
                budget_limit_usd,
                budget_daily_usd,
                gates,
                attachments,
            } => {
                self.start_project(
                    &project_id,
                    brief,
                    budget_limit_usd,
                    budget_daily_usd,
                    gates,
                    attachments,
                )
                .await?;
                Ok(None)
            }
            ClientCommand::SwitchProject { project_id } => {
                let p2 = project_id.clone();
                self.db
                    .read(move |c| db_projects::get(c, &p2))
                    .await
                    .map_err(db)?;
                self.set_active_project(Some(project_id.clone())).await;
                Ok(Some(CommandResult::Snapshot {
                    snapshot: Box::new(self.snapshot(Some(&project_id)).await?),
                }))
            }
            ClientCommand::ArchiveProject { project_id } => {
                self.archive_project(&project_id).await?;
                Ok(None)
            }
            ClientCommand::UpdateBudgetLimit {
                project_id,
                new_limit_usd,
                resume_all,
                warn_again,
            } => {
                let pid = self.resolve_project(project_id.as_deref())?;
                self.update_budget(&pid, new_limit_usd, resume_all, warn_again)
                    .await?;
                Ok(None)
            }
            ClientCommand::SetDailyCap {
                project_id,
                daily_cap_usd,
            } => {
                if daily_cap_usd.is_some_and(|c| c <= 0.0) {
                    return Err(ErrorInfo::invalid("the daily cap must be positive"));
                }
                let rt = self.runtime(&project_id)?;
                let mut state = rt.state.lock().await;
                state.settings.budget_daily_usd = daily_cap_usd;
                self.save_settings(&rt, &state).await?;
                self.check_budget(&rt, &mut state).await;
                Ok(None)
            }
            ClientCommand::PauseAll { project_id } => {
                let pid = self.resolve_project(project_id.as_deref())?;
                self.set_running(&pid, false).await?;
                Ok(None)
            }
            ClientCommand::ResumeAll { project_id } => {
                let pid = self.resolve_project(project_id.as_deref())?;
                self.set_running(&pid, true).await?;
                Ok(None)
            }
            ClientCommand::HireAgent {
                project_id,
                blueprint,
                desk_slot,
            } => {
                let pid = self.resolve_project(project_id.as_deref())?;
                let id = self
                    .hire(&pid, blueprint, desk_slot, RevisionSource::Template, true)
                    .await?;
                created(id)
            }
            ClientCommand::FireOrFreezeAgent { agent_id, action } => {
                self.fire_or_freeze(&agent_id, action).await?;
                Ok(None)
            }
            ClientCommand::UpdateAgentBlueprint {
                agent_id,
                blueprint,
                note,
            } => {
                let rev = self
                    .update_blueprint(&agent_id, blueprint, note, RevisionSource::Edit)
                    .await?;
                created(format!("{agent_id}@v{rev}"))
            }
            ClientCommand::RollbackAgentRevision { agent_id, rev } => {
                let (rt, _) = self.find_agent(&agent_id).await?;
                let (a, r) = (agent_id.clone(), rev);
                let old = self
                    .db
                    .read(move |c| db_agents::get_revision(c, &a, r))
                    .await
                    .map_err(db)?;
                let new_rev = self
                    .update_blueprint(
                        &agent_id,
                        old.blueprint,
                        format!("Rolled back to v{rev}"),
                        RevisionSource::Rollback,
                    )
                    .await?;
                let name = rt
                    .state
                    .lock()
                    .await
                    .agent(&agent_id)
                    .map(|a| a.name.clone())
                    .unwrap_or_default();
                self.decide(
                    &rt,
                    format!("Rolled {name}'s prompt back to v{rev} (saved as v{new_rev})."),
                )
                .await;
                created(format!("{agent_id}@v{new_rev}"))
            }
            ClientCommand::InterruptAgent {
                agent_id,
                directive,
            } => self.interrupt(&agent_id, directive).await,
            ClientCommand::ResumeAgent {
                agent_id,
                directive,
                scope,
            } => {
                self.resume(&agent_id, directive, scope).await?;
                Ok(None)
            }
            ClientCommand::AssignTaskManually { task_id, agent_id }
            | ClientCommand::ReassignTask { task_id, agent_id } => {
                self.assign(&task_id, Some(&agent_id)).await?;
                Ok(None)
            }
            ClientCommand::UndoLastTurn { agent_id } => self.undo_last_turn(&agent_id).await,
            ClientCommand::DiscardTurnAndReassign {
                agent_id,
                to_agent_id,
            } => {
                let (rt, task_id) = {
                    let (rt, agent) = self.find_agent(&agent_id).await?;
                    (
                        rt,
                        agent
                            .current_task_id
                            .ok_or_else(|| ErrorInfo::invalid("the agent holds no task"))?,
                    )
                };
                self.stop_worker(&rt, &agent_id, StopCause::Reassign).await;
                let _ = self.undo_last_turn(&agent_id).await;
                rt.drop_conversation(&conversation_key(&task_id, &agent_id));
                self.assign(&task_id, to_agent_id.as_deref()).await?;
                Ok(None)
            }
            ClientCommand::ReorderTask {
                task_id,
                before,
                after,
            } => {
                let rt = self.task_runtime(&task_id).await?;
                let mut state = rt.state.lock().await;
                let rank_of = |id: &Option<String>| {
                    id.as_deref()
                        .and_then(|i| state.tasks.get(i))
                        .map(|t| t.board_rank.clone())
                };
                let (lo, hi) = (rank_of(&after), rank_of(&before));
                let rank = rank_between(lo.as_deref(), hi.as_deref());
                if let Some(t) = state.tasks.get_mut(&task_id) {
                    t.board_rank = rank;
                }
                self.save_task(&rt, &mut state, &task_id).await?;
                Ok(None)
            }
            ClientCommand::SetTaskPriority { task_id, priority } => {
                if !(1..=3).contains(&priority) {
                    return Err(ErrorInfo::invalid("priority is 1 (high) to 3 (low)"));
                }
                let rt = self.task_runtime(&task_id).await?;
                let mut state = rt.state.lock().await;
                if let Some(t) = state.tasks.get_mut(&task_id) {
                    t.priority = priority;
                }
                self.save_task(&rt, &mut state, &task_id).await?;
                drop(state);
                self.schedule(&rt).await;
                Ok(None)
            }
            ClientCommand::ApproveGate {
                task_id,
                approved,
                feedback,
                append_to_doc,
            } => {
                self.approve_gate(&task_id, approved, feedback, append_to_doc)
                    .await?;
                Ok(None)
            }
            ClientCommand::ResolveApproval {
                approval_id,
                decision,
                text,
            } => {
                self.resolve_approval(&approval_id, decision, text).await?;
                Ok(None)
            }
            ClientCommand::DismissAlert { alert_id } => {
                let id = alert_id.clone();
                let alert = self
                    .db
                    .read(move |c| db_decisions::get_alert(c, &id))
                    .await
                    .map_err(db)?;
                let id = alert_id.clone();
                if self
                    .db
                    .write(move |tx| {
                        db_decisions::set_alert_status(tx, &id, AlertStatus::Dismissed, now_ms())
                    })
                    .await
                    .map_err(db)?
                {
                    self.emit(
                        Some(&alert.project_id),
                        "user",
                        ServerEvent::AlertResolved {
                            alert_id,
                            status: AlertStatus::Dismissed,
                        },
                    );
                }
                Ok(None)
            }
            ClientCommand::RequestStandup { project_id } => {
                let pid = self.resolve_project(project_id.as_deref())?;
                let briefing = self.standup(&pid).await?;
                self.emit(
                    Some(&pid),
                    "sam",
                    ServerEvent::StandupReady {
                        briefing: briefing.clone(),
                    },
                );
                Ok(Some(CommandResult::Briefing { briefing }))
            }
            ClientCommand::PinDoc { doc_id, pinned } => {
                let id = doc_id.clone();
                let mut doc = self
                    .db
                    .read(move |c| db_wiki::get_doc(c, &id))
                    .await
                    .map_err(db)?;
                doc.pinned = pinned;
                if pinned {
                    doc.group = WikiGroup::Pinned;
                }
                doc.updated_at = self.now();
                let d2 = doc.clone();
                self.db
                    .write(move |tx| db_wiki::upsert_doc(tx, &d2))
                    .await
                    .map_err(db)?;
                self.emit(
                    Some(&doc.project_id.clone()),
                    "user",
                    ServerEvent::WikiDocUpdated {
                        doc,
                        revision: None,
                    },
                );
                Ok(None)
            }
            ClientCommand::AddDoc {
                project_id,
                path,
                title,
                group,
                content,
                source_path,
            } => {
                let id = self
                    .add_doc(&project_id, &path, title, group, content, source_path)
                    .await?;
                created(id)
            }
            ClientCommand::ExportTeamPreset { project_id, name } => {
                let rt = self.runtime(&project_id)?;
                let state = rt.state.lock().await;
                let preset = TeamPreset {
                    format: TeamPreset::FORMAT.into(),
                    version: 1,
                    name: name.clone(),
                    description: format!("Exported from {}", state.project.name),
                    members: state.team().into_iter().map(|(_, b)| b).collect(),
                };
                let file_name = format!("{}.office-team.json", slugify(&name));
                Ok(Some(CommandResult::TeamPreset {
                    json: serde_json::to_string_pretty(&preset).unwrap_or_default(),
                    file_name,
                }))
            }
            ClientCommand::ImportTeamPreset {
                project_id,
                preset_json,
            } => {
                let preset = crate::templates::parse_team(&preset_json)?;
                let mut ids = Vec::new();
                for member in preset.members {
                    ids.push(
                        self.hire(&project_id, member, None, RevisionSource::Import, true)
                            .await?,
                    );
                }
                created(ids.join(","))
            }
            ClientCommand::UpdateSettings { app, project } => {
                if let Some(app) = app {
                    self.update_app_settings(app).await?;
                }
                if let Some(p) = project {
                    let rt = self.runtime(&p.project_id)?;
                    let mut state = rt.state.lock().await;
                    if let Some(g) = p.gates {
                        state.settings.gates = g;
                    }
                    if let Some(w) = p.warn_fraction {
                        if !(0.05..0.99).contains(&w) {
                            return Err(ErrorInfo::invalid(
                                "warn_fraction must be between 0.05 and 0.99",
                            ));
                        }
                        state.settings.warn_fraction = w;
                    }
                    if let Some(m) = p.max_rework_cycles {
                        state.settings.max_rework_cycles = m.max(1);
                    }
                    if let Some(m) = p.merge_after_qa {
                        state.settings.merge_after_qa = m;
                    }
                    if let Some(s) = p.snapshot_each_turn {
                        state.settings.snapshot_each_turn = s;
                    }
                    self.save_settings(&rt, &state).await?;
                }
                Ok(None)
            }
            ClientCommand::SaveProviderKey {
                kind,
                provider_id,
                base_url,
                api_key,
            } => {
                let id = provider_id.unwrap_or_else(|| kind.as_str().to_ascii_lowercase());
                let key_ref = format!("{id}_default");
                if let Some(key) = api_key.filter(|k| !k.trim().is_empty()) {
                    self.secrets
                        .set(&key_ref, key.trim())
                        .map_err(|e| ErrorInfo::internal(format!("keychain: {e}")))?;
                }
                let provider = Provider {
                    id: id.clone(),
                    kind,
                    display_name: match kind {
                        ProviderKind::OpenRouter => "OpenRouter",
                        ProviderKind::Anthropic => "Anthropic",
                        ProviderKind::OpenAiCompatible => "OpenAI-compatible",
                        ProviderKind::Ollama => "Ollama (local)",
                    }
                    .into(),
                    base_url: base_url.unwrap_or_else(|| {
                        office_llm::ProviderConfig::default_base_url(kind).into()
                    }),
                    key_ref: (kind != ProviderKind::Ollama).then_some(key_ref),
                    status: ProviderStatus::NotConnected,
                    last_tested_at: None,
                    models: Vec::new(),
                };
                let p2 = provider.clone();
                self.db
                    .write(move |tx| db_config::upsert_provider(tx, &p2))
                    .await
                    .map_err(db)?;
                self.refresh_providers().await;
                self.emit(None, "user", ServerEvent::ProviderStatus { provider });
                created(id)
            }
            ClientCommand::TestProvider { provider_id } => self.test_provider(&provider_id).await,
            ClientCommand::UpdatePricing { prices } => {
                let now = self.now();
                let rows: Vec<ModelPrice> = prices
                    .into_iter()
                    .map(|p| ModelPrice {
                        updated_at: now,
                        source: RuleSource::User,
                        ..p
                    })
                    .collect();
                if rows.iter().any(|p| {
                    p.input_per_mtok < 0.0
                        || p.output_per_mtok < 0.0
                        || p.cached_input_per_mtok < 0.0
                }) {
                    return Err(ErrorInfo::invalid("prices cannot be negative"));
                }
                let r2 = rows.clone();
                self.db
                    .write(move |tx| {
                        for p in &r2 {
                            db_money::upsert_price(tx, p)?;
                        }
                        Ok(())
                    })
                    .await
                    .map_err(db)?;
                if let Ok(mut table) = self.pricing.write() {
                    for p in rows {
                        table.upsert(p);
                    }
                }
                Ok(None)
            }
            ClientCommand::GetSnapshot { project_id } => Ok(Some(CommandResult::Snapshot {
                snapshot: Box::new(self.snapshot(project_id.as_deref()).await?),
            })),
            ClientCommand::GetTaskHistory { task_id } => self.task_history(&task_id).await,
            ClientCommand::GetTurnFiles { turn_id } => self.turn_files(&turn_id).await,
            ClientCommand::GetDoc { doc_id, rev } => {
                let id = doc_id.clone();
                let (doc, revisions) = self
                    .db
                    .read(move |c| Ok((db_wiki::get_doc(c, &id)?, db_wiki::revisions(c, &id)?)))
                    .await
                    .map_err(db)?;
                let rev_label = rev.unwrap_or_else(|| doc.current_rev.clone());
                let (id, r) = (doc_id.clone(), rev_label.clone());
                let content = match self
                    .db
                    .read(move |c| db_wiki::revision_content(c, &id, &r))
                    .await
                {
                    Ok(c) => c,
                    Err(_) => match self.runtime(&doc.project_id) {
                        Ok(rt) => {
                            std::fs::read_to_string(rt.workdir.join(&doc.path)).unwrap_or_default()
                        }
                        Err(_) => String::new(),
                    },
                };
                Ok(Some(CommandResult::Doc {
                    doc,
                    rev_label,
                    content,
                    revisions,
                }))
            }
            ClientCommand::GetLedgerPage {
                project_id,
                before_id,
                limit,
            } => {
                let entries = self
                    .db
                    .read(move |c| db_money::page(c, &project_id, before_id, limit.clamp(1, 500)))
                    .await
                    .map_err(db)?;
                let next_before_id = (entries.len() as u32 == limit)
                    .then(|| entries.last().map(|e| e.id))
                    .flatten();
                Ok(Some(CommandResult::LedgerPage {
                    entries,
                    next_before_id,
                }))
            }
            ClientCommand::GetCompiledPrompt { agent_id, task_id } => {
                self.compiled_prompt(&agent_id, task_id.as_deref()).await
            }
            ClientCommand::GetRevisions { agent_id } => {
                let revisions = self
                    .db
                    .read(move |c| db_agents::list_revisions(c, &agent_id))
                    .await
                    .map_err(db)?;
                Ok(Some(CommandResult::Revisions { revisions }))
            }
            ClientCommand::EstimateCost {
                model_id,
                prompt_tokens,
                completion_tokens,
                cache_prompts,
            } => {
                let usage = |cached| office_llm::Usage {
                    prompt_tokens,
                    cached_tokens: cached,
                    completion_tokens,
                };
                let table = self.pricing.read().map(|p| p.clone()).unwrap_or_default();
                let cached = if cache_prompts {
                    prompt_tokens * 7 / 10
                } else {
                    0
                };
                let per_turn = table.cost(&model_id, usage(cached), false);
                let estimate = CostEstimate {
                    model_id: model_id.clone(),
                    per_turn_usd: per_turn.usd,
                    per_task_low_usd: per_turn.usd * 4.0,
                    per_task_high_usd: per_turn.usd * 12.0,
                    assumptions: format!(
                        "{prompt_tokens} prompt tokens ({}% cached) and {completion_tokens} output tokens per turn; 4–12 turns per task{}",
                        if cache_prompts { 70 } else { 0 },
                        if per_turn.estimated {
                            "; the model is not in the pricing table, so a conservative price was used"
                        } else {
                            ""
                        }
                    ),
                };
                Ok(Some(CommandResult::CostEstimate { estimate }))
            }
            ClientCommand::ValidateTopology {
                project_id,
                blueprint,
                agent_id,
            } => {
                let rt = self.runtime(&project_id)?;
                let state = rt.state.lock().await;
                let report = Self::topology_report(&state, &blueprint, agent_id.as_deref());
                Ok(Some(CommandResult::Topology { report }))
            }
        }
    }

    async fn set_active_project(&self, id: Option<String>) {
        if let Ok(mut a) = self.active_project.write() {
            *a = id.clone();
        }
        let _ = self
            .db
            .write(move |tx| db_config::set_setting(tx, "active_project_id", &id, now_ms()))
            .await;
    }

    pub(crate) async fn save_settings(
        &self,
        rt: &ProjectRuntime,
        state: &ProjectState,
    ) -> Result<(), ErrorInfo> {
        let s = state.settings.clone();
        self.db
            .write(move |tx| db_projects::upsert_settings(tx, &s, now_ms()))
            .await
            .map_err(db)?;
        self.emit(
            Some(&rt.id),
            "user",
            ServerEvent::ProjectSettingsUpdated {
                settings: state.settings.clone(),
            },
        );
        Ok(())
    }

    /// Loads a project into memory (live projects and drafts).
    pub(crate) async fn load_runtime(
        &self,
        project_id: &str,
    ) -> Result<Arc<ProjectRuntime>, ErrorInfo> {
        let pid = project_id.to_owned();
        let (project, settings, agents, tasks) = self
            .db
            .read(move |c| {
                Ok((
                    db_projects::get(c, &pid)?,
                    db_projects::get_settings(c, &pid)?,
                    db_agents::list_active(c, &pid)?,
                    db_tasks::list(c, &pid)?,
                ))
            })
            .await
            .map_err(db)?;
        let mut blueprints = HashMap::new();
        for a in &agents {
            let (id, rev) = (a.id.clone(), a.current_rev);
            if let Ok(r) = self
                .db
                .read(move |c| db_agents::get_revision(c, &id, rev))
                .await
            {
                blueprints.insert(a.id.clone(), r.blueprint);
            }
        }
        let workspace = std::path::PathBuf::from(&project.workspace_path);
        let repo = if project.status != ProjectStatus::Draft && git::inspect(&workspace).has_commits
        {
            let (ws, slug) = (workspace.clone(), project.slug.clone());
            tokio::task::spawn_blocking(move || OfficeRepo::open_or_create(&ws, &slug))
                .await
                .map_err(|e| ErrorInfo::internal(e.to_string()))?
                .map_err(|e| ErrorInfo::internal(e.to_string()))
                .map(Some)?
        } else {
            None
        };
        let workdir = repo
            .as_ref()
            .map(|r| r.worktree().to_path_buf())
            .unwrap_or_else(|| workspace.clone());
        let now = self.now();
        let idle_since = agents
            .iter()
            .filter(|a| a.state == AgentState::Idle)
            .map(|a| (a.id.clone(), now))
            .collect();
        let (sink, pid) = (self.sink.clone(), project.id.clone());
        let leases =
            crate::leases::LeaseManager::new(Some(Arc::new(move |lease: &Lease, change| {
                sink.emit(
                    Some(&pid),
                    &lease.agent_id,
                    ServerEvent::LeaseChanged {
                        path: lease.path.clone(),
                        agent_id: lease.agent_id.clone(),
                        task_id: lease.task_id.clone(),
                        kind: lease.kind,
                        change,
                    },
                );
            })));
        let rt = Arc::new(ProjectRuntime {
            id: project.id.clone(),
            decisions: DecisionLog::new(&workdir),
            state: tokio::sync::Mutex::new(ProjectState {
                project,
                settings,
                agents: agents.into_iter().map(|a| (a.id.clone(), a)).collect(),
                blueprints,
                tasks: tasks.into_iter().map(|t| (t.id.clone(), t)).collect(),
                frozen: None,
                running: true,
                idle_since,
                disk_low: false,
            }),
            repo,
            workdir,
            leases,
            workers: Default::default(),
            conversations: Default::default(),
            memory: Default::default(),
            raised_at: Default::default(),
            redactors: Default::default(),
            policies: Default::default(),
            ticker: Default::default(),
            disk_checked_at: Default::default(),
        });
        if let Ok(mut projects) = self.projects.write() {
            projects.insert(rt.id.clone(), rt.clone());
        }
        Ok(rt)
    }

    #[allow(clippy::too_many_arguments)]
    async fn create_project(
        &self,
        name: String,
        workspace: String,
        brief: String,
        budget: f64,
        daily: Option<f64>,
        gates: Option<GateSettings>,
        team: Option<String>,
    ) -> Result<String, ErrorInfo> {
        if name.trim().is_empty() {
            return Err(ErrorInfo::invalid("the project needs a name"));
        }
        if !positive(budget) {
            return Err(ErrorInfo::invalid("the budget must be more than $0"));
        }
        let path = std::path::Path::new(&workspace);
        if !path.is_dir() {
            std::fs::create_dir_all(path)
                .map_err(|e| ErrorInfo::invalid(format!("cannot use {workspace}: {e}")))?;
        }
        let workspace = office_sandbox::paths::dunce_canonical(path)
            .map_err(|e| ErrorInfo::invalid(e.to_string()))?
            .display()
            .to_string();
        let mut slug = slugify(&name);
        let existing: Vec<String> = self
            .db
            .read(db_projects::list)
            .await
            .map_err(db)?
            .into_iter()
            .map(|p| p.slug)
            .collect();
        let base = slug.clone();
        let mut n = 2;
        while existing.contains(&slug) {
            slug = format!("{base}-{n}");
            n += 1;
        }
        let now = self.now();
        let project = Project {
            id: new_id("prj"),
            name: name.trim().to_owned(),
            slug,
            workspace_path: workspace,
            brief,
            status: ProjectStatus::Draft,
            phase: Phase::Discovery,
            budget_limit_usd: budget,
            spent_usd: 0.0,
            created_at: now,
            updated_at: now,
            started_at: None,
            completed_at: None,
        };
        let settings = ProjectSettings {
            project_id: project.id.clone(),
            gates: gates.unwrap_or_default(),
            budget_daily_usd: daily,
            warn_fraction: 0.8,
            max_rework_cycles: 3,
            merge_after_qa: true,
            snapshot_each_turn: true,
        };
        let (p2, s2) = (project.clone(), settings.clone());
        self.db
            .write(move |tx| {
                db_projects::insert(tx, &p2)?;
                db_projects::upsert_settings(tx, &s2, now)?;
                Ok(())
            })
            .await
            .map_err(|e| match e {
                e if e.is_constraint() => {
                    ErrorInfo::conflict("another live project already uses this workspace")
                }
                e => e.into(),
            })?;
        let rt = self.load_runtime(&project.id).await?;
        let preset = self
            .templates
            .team(team.as_deref().unwrap_or("full-stack"))?;
        for member in preset.members {
            self.hire(&project.id, member, None, RevisionSource::Template, false)
                .await?;
        }
        self.set_active_project(Some(project.id.clone())).await;
        let state = rt.state.lock().await;
        self.emit(
            Some(&project.id),
            "user",
            ServerEvent::ProjectUpdated {
                project: state.project.clone(),
            },
        );
        self.emit(
            Some(&project.id),
            "user",
            ServerEvent::DeskLayoutChanged {
                layout: floor::layout_for(&state.agents_vec()),
            },
        );
        Ok(project.id)
    }

    async fn save_draft(
        &self,
        id: &str,
        name: Option<String>,
        brief: Option<String>,
        budget: Option<f64>,
        daily: Option<f64>,
        gates: Option<GateSettings>,
    ) -> Result<(), ErrorInfo> {
        let rt = self.runtime(id)?;
        let mut state = rt.state.lock().await;
        if state.project.status != ProjectStatus::Draft {
            return Err(ErrorInfo::invalid("only drafts can be edited this way"));
        }
        if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
            state.project.name = n;
        }
        if let Some(b) = brief {
            state.project.brief = b;
        }
        if let Some(b) = budget {
            if !positive(b) {
                return Err(ErrorInfo::invalid("the budget must be more than $0"));
            }
            state.project.budget_limit_usd = b;
        }
        if daily.is_some() {
            state.settings.budget_daily_usd = daily;
        }
        if let Some(g) = gates {
            state.settings.gates = g;
        }
        state.project.updated_at = self.now();
        let p = state.project.clone();
        self.db
            .write(move |tx| db_projects::update(tx, &p))
            .await
            .map_err(db)?;
        self.save_settings(&rt, &state).await?;
        self.emit(
            Some(id),
            "user",
            ServerEvent::ProjectUpdated {
                project: state.project.clone(),
            },
        );
        Ok(())
    }

    async fn start_project(
        &self,
        id: &str,
        brief: Option<String>,
        budget: Option<f64>,
        daily: Option<f64>,
        gates: Option<GateSettings>,
        attachments: Vec<String>,
    ) -> Result<(), ErrorInfo> {
        self.save_draft(id, None, brief, budget, daily, gates)
            .await?;
        let workspace = {
            let rt = self.runtime(id)?;
            let state = rt.state.lock().await;
            let has_analyst = state.agents.values().any(|a| {
                a.role == "PM_ANALYST"
                    || state.blueprints.get(&a.id).is_some_and(|b| {
                        b.collaboration_topology
                            .receives_from
                            .iter()
                            .any(|r| r.source_role == "USER_PROMPT")
                    })
            });
            if !has_analyst {
                return Err(ErrorInfo::invalid(
                    "hire a product analyst (or a role that receives from USER_PROMPT) before starting",
                ));
            }
            if state.project.brief.trim().is_empty() {
                return Err(ErrorInfo::invalid("write a brief before starting"));
            }
            std::path::PathBuf::from(&state.project.workspace_path)
        };
        // Agents need a git repository to work safely (ADR-0010): "Initialize Git here".
        let info = git::inspect(&workspace);
        let mut initialised = false;
        if !info.has_commits {
            if info.is_repo {
                return Err(ErrorInfo::invalid(
                    "the repository has no commits yet; commit once, then start",
                ));
            }
            let ws = workspace.clone();
            tokio::task::spawn_blocking(move || git::init(&ws))
                .await
                .map_err(|e| ErrorInfo::internal(e.to_string()))?
                .map_err(|e| ErrorInfo::internal(e.to_string()))?;
            initialised = true;
        }
        // Mark active, then reload so the runtime opens the integration worktree.
        {
            let rt = self.runtime(id)?;
            let mut state = rt.state.lock().await;
            let now = self.now();
            state.project.status = ProjectStatus::Active;
            state.project.started_at = Some(now);
            state.project.updated_at = now;
            let p = state.project.clone();
            self.db
                .write(move |tx| db_projects::update(tx, &p))
                .await
                .map_err(db)?;
        }
        let rt = self.load_runtime(id).await?;
        let mut state = rt.state.lock().await;
        for path in attachments {
            let src = std::path::Path::new(&path);
            if let (Ok(text), Some(name)) = (std::fs::read_to_string(src), src.file_name()) {
                let rel = format!("docs/references/{}", name.to_string_lossy());
                let target = rt.workdir.join(&rel);
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::write(&target, &text).is_ok() {
                    self.upsert_doc(
                        &rt,
                        &rel,
                        &name.to_string_lossy(),
                        WikiGroup::Other,
                        false,
                        Some("user".into()),
                        "v1",
                        "attached at kickoff",
                        &text,
                    )
                    .await;
                }
            }
        }
        if !state.tasks.values().any(|t| t.phase == Phase::Discovery) {
            let analyst_role = state
                .agents
                .values()
                .find(|a| a.role == "PM_ANALYST")
                .or_else(|| {
                    state.agents.values().find(|a| {
                        state.blueprints.get(&a.id).is_some_and(|b| {
                            b.collaboration_topology
                                .receives_from
                                .iter()
                                .any(|r| r.source_role == "USER_PROMPT")
                        })
                    })
                })
                .map(|a| a.role.clone())
                .unwrap_or_else(|| "PM_ANALYST".into());
            let now = self.now();
            let seq = state.next_seq();
            let task = Task {
                id: new_id("tsk"),
                project_id: id.to_owned(),
                seq,
                key: task_key(seq),
                kind: TaskKind::Work,
                phase: Phase::Discovery,
                title: "PRD and user stories".into(),
                description: "Turn the CEO's brief into docs/PRD.md (users, user stories with acceptance criteria) and plan the team's tasks. Ask the CEO when something important is unclear.".into(),
                assigned_role: analyst_role.clone(),
                holder_role: analyst_role,
                assigned_agent_id: None,
                previous_sender_id: None,
                status: TaskStatus::Ready,
                priority: 1,
                board_rank: format!("a{seq:08}"),
                rework_count: 0,
                git_branch: None,
                acceptance_criteria: vec![
                    Criterion { id: "c1".into(), text: "docs/PRD.md lists users, stories and acceptance criteria".into(), status: CriterionStatus::Todo },
                    Criterion { id: "c2".into(), text: "Every story maps to planned tasks".into(), status: CriterionStatus::Todo },
                ],
                progress: None,
                spend_cap_usd: None,
                spent_usd: 0.0,
                depends_on: Vec::new(),
                created_at: now,
                updated_at: now,
                started_at: None,
                completed_at: None,
            };
            let t2 = task.clone();
            self.db
                .write(move |tx| db_tasks::insert(tx, &t2))
                .await
                .map_err(db)?;
            state.tasks.insert(task.id.clone(), task.clone());
            self.emit(Some(id), "system", ServerEvent::TaskUpdated { task });
        }
        self.emit(
            Some(id),
            "user",
            ServerEvent::ProjectUpdated {
                project: state.project.clone(),
            },
        );
        let gates = state.settings.gates;
        let gate_text = [
            ("after requirements", gates.after_requirements),
            ("after the blueprint", gates.after_blueprint),
            ("before delivery", gates.before_delivery),
        ]
        .iter()
        .filter(|(_, on)| *on)
        .map(|(n, _)| *n)
        .collect::<Vec<_>>()
        .join(", ");
        self.activity(
            &rt,
            "user",
            format!(
                "started the project with a {} cap.",
                office_scrum::money(state.project.budget_limit_usd)
            ),
            None,
            None,
        );
        if initialised {
            let spec = AlertSpec::new(AlertSeverity::Info, "GIT_INITIALISED", "GIT_INITIALISED")
                .titled("Git initialised in your workspace", "The office made a first commit of your files so agents can work on their own branch.");
            self.raise_alert(&rt, spec).await;
        }
        self.decide(
            &rt,
            format!(
                "Started {} with a {} cap{}; gates: {}.",
                state.project.name,
                office_scrum::money(state.project.budget_limit_usd),
                state
                    .settings
                    .budget_daily_usd
                    .map(|d| format!(" and a {} daily cap", office_scrum::money(d)))
                    .unwrap_or_default(),
                if gate_text.is_empty() {
                    "none".to_owned()
                } else {
                    gate_text
                }
            ),
        )
        .await;
        self.emit_budget(&rt, &state).await;
        drop(state);
        self.start_ticker(&rt);
        self.set_active_project(Some(id.to_owned())).await;
        self.schedule(&rt).await;
        Ok(())
    }

    async fn archive_project(&self, id: &str) -> Result<(), ErrorInfo> {
        if let Ok(rt) = self.runtime(id) {
            let agents: Vec<AgentId> = rt.state.lock().await.agents.keys().cloned().collect();
            for a in agents {
                self.stop_worker(&rt, &a, StopCause::Shutdown).await;
            }
            if let Ok(mut t) = rt.ticker.lock()
                && let Some(t) = t.take()
            {
                t.abort();
            }
        }
        let p = id.to_owned();
        self.db
            .write(move |tx| db_projects::set_status(tx, &p, ProjectStatus::Archived, now_ms()))
            .await
            .map_err(db)?;
        if let Ok(mut projects) = self.projects.write() {
            projects.remove(id);
        }
        if self.active_project().as_deref() == Some(id) {
            self.set_active_project(None).await;
        }
        let p = id.to_owned();
        let project = self
            .db
            .read(move |c| db_projects::get(c, &p))
            .await
            .map_err(db)?;
        self.emit(Some(id), "user", ServerEvent::ProjectUpdated { project });
        Ok(())
    }

    /// Raises the cap; resumes everyone frozen by it (TC-BUDGET-02).
    async fn update_budget(
        &self,
        id: &str,
        new_limit: f64,
        resume_all: bool,
        warn_again: bool,
    ) -> Result<(), ErrorInfo> {
        let rt = self.runtime(id)?;
        let mut state = rt.state.lock().await;
        if !positive(new_limit) {
            return Err(ErrorInfo::invalid("the cap must be more than $0"));
        }
        let old = state.project.budget_limit_usd;
        state.project.budget_limit_usd = new_limit;
        state.project.updated_at = self.now();
        let p = state.project.clone();
        self.db
            .write(move |tx| db_projects::update(tx, &p))
            .await
            .map_err(db)?;
        self.emit(
            Some(id),
            "user",
            ServerEvent::ProjectUpdated {
                project: state.project.clone(),
            },
        );
        if warn_again {
            self.resolve_alert_key(
                &rt,
                &format!("BUDGET_SOFT_CAP:{old:.2}"),
                AlertStatus::Resolved,
            )
            .await;
        }
        self.decide(
            &rt,
            format!(
                "Raised the budget cap from {} to {}.",
                office_scrum::money(old),
                office_scrum::money(new_limit)
            ),
        )
        .await;
        self.activity(
            &rt,
            "user",
            format!("raised the cap to {}.", office_scrum::money(new_limit)),
            None,
            None,
        );
        if state.frozen.is_some() && state.project.spent_usd < new_limit {
            state.frozen = None;
            self.resolve_alert_key(&rt, "BUDGET_CAP", AlertStatus::Resolved)
                .await;
            let frozen: Vec<Agent> = state
                .agents
                .values()
                .filter(|a| a.frozen_reason == Some(FrozenReason::BudgetCap))
                .cloned()
                .collect();
            for a in frozen {
                if resume_all
                    && let Some(t) = &a.current_task_id
                    && state
                        .tasks
                        .get(t)
                        .is_some_and(|t| t.status == TaskStatus::PausedHitl)
                {
                    let _ = self
                        .move_task(
                            &rt,
                            &mut state,
                            t,
                            TaskStatus::Assigned,
                            Some("budget raised".into()),
                        )
                        .await;
                }
                let keep = if resume_all {
                    a.current_task_id.clone()
                } else {
                    None
                };
                let _ = self
                    .set_agent_state(
                        &rt,
                        &mut state,
                        &a.id,
                        AgentState::Idle,
                        None,
                        Some(keep),
                        None,
                    )
                    .await;
            }
        }
        self.check_budget(&rt, &mut state).await;
        drop(state);
        self.schedule(&rt).await;
        Ok(())
    }

    async fn set_running(&self, id: &str, running: bool) -> Result<(), ErrorInfo> {
        let rt = self.runtime(id)?;
        let mut state = rt.state.lock().await;
        state.running = running;
        if running {
            let paused: Vec<AgentId> = state
                .agents
                .values()
                .filter(|a| a.frozen_reason == Some(FrozenReason::Paused))
                .map(|a| a.id.clone())
                .collect();
            for a in paused {
                let task = state.agents[&a].current_task_id.clone();
                let _ = self
                    .set_agent_state(
                        &rt,
                        &mut state,
                        &a,
                        AgentState::Idle,
                        None,
                        Some(task),
                        None,
                    )
                    .await;
            }
        } else {
            let idle: Vec<AgentId> = state
                .agents
                .values()
                .filter(|a| a.state == AgentState::Idle && a.role != SCRUM_MASTER)
                .map(|a| a.id.clone())
                .collect();
            for a in idle {
                let _ = self
                    .set_agent_state(
                        &rt,
                        &mut state,
                        &a,
                        AgentState::Frozen,
                        Some(FrozenReason::Paused),
                        None,
                        Some("Paused".into()),
                    )
                    .await;
            }
        }
        self.emit(Some(id), "user", ServerEvent::OfficeRunState { running });
        self.activity(
            &rt,
            "user",
            if running {
                "resumed the office."
            } else {
                "paused the office."
            },
            None,
            None,
        );
        drop(state);
        if running {
            self.schedule(&rt).await;
        }
        Ok(())
    }

    /// Validates and seats a new agent (TC-DAG-02: it takes the next READY task at once).
    pub(crate) async fn hire(
        &self,
        project_id: &str,
        mut blueprint: AgentBlueprint,
        desk: Option<String>,
        source: RevisionSource,
        announce: bool,
    ) -> Result<String, ErrorInfo> {
        let rt = self.runtime(project_id)?;
        let mut state = rt.state.lock().await;
        blueprint.role_key = blueprint.role_key.trim().to_ascii_uppercase();
        validate_blueprint(&blueprint)?;
        let fixed = blueprint.role_key == SCRUM_MASTER;
        if fixed && state.agents.values().any(|a| a.role == SCRUM_MASTER) {
            return Err(ErrorInfo::conflict("the office already has a Scrum Master"));
        }
        if !fixed
            && blueprint
                .avatar_config
                .badge_color
                .eq_ignore_ascii_case(SCRUM_MASTER_TINT)
        {
            return Err(ErrorInfo::invalid(
                "navy is reserved for the Scrum Master; pick another tint",
            ));
        }
        // Names are unique on the floor; imported presets get a suffix instead of failing.
        if state.agent_by_name(&blueprint.name).is_some() {
            if source == RevisionSource::Import || source == RevisionSource::Template {
                let base = blueprint.name.clone();
                let mut n = 2;
                while state.agent_by_name(&format!("{base} {n}")).is_some() {
                    n += 1;
                }
                blueprint.name = format!("{base} {n}");
            } else {
                return Err(ErrorInfo::conflict(format!(
                    "{} already works here; pick another name",
                    blueprint.name
                )));
            }
        }
        // The new routes must not create an unguarded cycle (TC-DAG-04).
        let report = Self::topology_report(&state, &blueprint, None);
        if let Some(e) = report.error {
            return Err(e);
        }
        let agents = state.agents_vec();
        let (slot_id, x, y) = if fixed {
            (
                floor::BOARD_SLOT.to_owned(),
                floor::BOARD_STATION.x,
                floor::BOARD_STATION.y,
            )
        } else {
            let wanted = desk
                .or_else(|| blueprint.avatar_config.desk_slot.clone())
                .filter(|d| d != floor::BOARD_SLOT);
            let slot = match wanted {
                Some(s) => match floor::claim_slot(&agents, &s) {
                    Ok(slot) => slot,
                    Err(e) if source != RevisionSource::Edit && desk_is_default(&blueprint, &s) => {
                        let _ = e;
                        floor::first_open_slot(&agents)
                    }
                    Err(e) => return Err(e),
                },
                None => floor::first_open_slot(&agents),
            };
            (slot.id, slot.x, slot.y)
        };
        let now = self.now();
        let agent = Agent {
            id: new_id("agt"),
            project_id: project_id.to_owned(),
            name: blueprint.name.clone(),
            title: blueprint.title.clone(),
            role: blueprint.role_key.clone(),
            category_tag: blueprint.category_tag.clone(),
            avatar_sprite: blueprint.avatar_config.sprite_id.clone(),
            avatar_tint: blueprint.avatar_config.badge_color.clone(),
            desk_slot: slot_id,
            desk_x: x,
            desk_y: y,
            state: AgentState::Idle,
            frozen_reason: None,
            is_fixed: fixed,
            current_task_id: None,
            current_rev: 1,
            primary_model: blueprint.llm_config.primary_model.clone(),
            fallback_model: blueprint.llm_config.fallback_model.clone(),
            allowed_tools: prompt::tool_names(
                &blueprint.capabilities_and_sandbox,
                !blueprint
                    .collaboration_topology
                    .collaborates_with
                    .is_empty(),
            )
            .into_iter()
            .map(str::to_owned)
            .collect(),
            status_bubble: None,
            created_at: now,
            dismissed_at: None,
        };
        let mut seated = blueprint.clone();
        seated.avatar_config.desk_slot = Some(agent.desk_slot.clone());
        let revision = AgentRevision {
            agent_id: agent.id.clone(),
            rev: 1,
            blueprint: seated.clone(),
            note: if source == RevisionSource::Import {
                "Imported".into()
            } else {
                "Hired".into()
            },
            source,
            created_at: now,
        };
        let (a2, r2, sp) = (
            agent.clone(),
            revision,
            seated.user_authored_prompt.render(),
        );
        self.db
            .write(move |tx| {
                db_agents::insert(tx, &a2, &sp)?;
                db_agents::insert_revision(tx, &r2)?;
                Ok(())
            })
            .await
            .map_err(|e| {
                if e.is_constraint() {
                    ErrorInfo::conflict(format!(
                        "{} or desk {} is taken",
                        agent.name, agent.desk_slot
                    ))
                } else {
                    e.into()
                }
            })?;
        state.agents.insert(agent.id.clone(), agent.clone());
        state.blueprints.insert(agent.id.clone(), seated);
        state.idle_since.insert(agent.id.clone(), now);
        self.emit(
            Some(project_id),
            "user",
            ServerEvent::AgentUpdated {
                agent: agent.clone(),
            },
        );
        self.emit(
            Some(project_id),
            "user",
            ServerEvent::DeskLayoutChanged {
                layout: floor::layout_for(&state.agents_vec()),
            },
        );
        if announce {
            self.activity(
                &rt,
                "user",
                format!("hired {} as {}.", agent.name, agent.title),
                None,
                Some(&agent.id),
            );
            self.decide(
                &rt,
                format!(
                    "Hired {} as {} at desk {}.",
                    agent.name, agent.title, agent.desk_slot
                ),
            )
            .await;
        }
        drop(state);
        self.schedule(&rt).await;
        Ok(agent.id)
    }

    async fn find_agent(&self, agent_id: &str) -> Result<(Arc<ProjectRuntime>, Agent), ErrorInfo> {
        for rt in self.runtimes() {
            let found = rt.state.lock().await.agents.get(agent_id).cloned();
            if let Some(a) = found {
                return Ok((rt, a));
            }
        }
        Err(ErrorInfo::not_found(format!("agent {agent_id}")))
    }

    async fn task_runtime(&self, task_id: &str) -> Result<Arc<ProjectRuntime>, ErrorInfo> {
        for rt in self.runtimes() {
            if rt.state.lock().await.tasks.contains_key(task_id) {
                return Ok(rt);
            }
        }
        Err(ErrorInfo::not_found(format!("task {task_id}")))
    }

    /// Cancels an agent's worker and waits for it. Returns the measured abort latency.
    pub(crate) async fn stop_worker(
        &self,
        rt: &ProjectRuntime,
        agent_id: &str,
        cause: StopCause,
    ) -> Option<f64> {
        let handle = rt
            .workers
            .lock()
            .ok()
            .and_then(|mut w| w.remove(agent_id))?;
        if let Ok(mut c) = handle.cause.lock() {
            *c = Some(cause);
        }
        let started = std::time::Instant::now();
        let stopped = handle.stopped.notified();
        handle.cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(2), stopped).await;
        let latency = started.elapsed().as_secs_f64() * 1e3;
        let _ = tokio::time::timeout(Duration::from_secs(5), handle.join).await;
        Some(latency)
    }

    async fn fire_or_freeze(&self, agent_id: &str, action: AgentAction) -> Result<(), ErrorInfo> {
        let (rt, agent) = self.find_agent(agent_id).await?;
        if agent.is_fixed && action != AgentAction::Resume {
            return Err(ErrorInfo::invalid(format!(
                "{} is the Scrum Master and cannot be benched or dismissed",
                agent.name
            )));
        }
        match action {
            AgentAction::Freeze | AgentAction::Fire => {
                let cause = if action == AgentAction::Fire {
                    StopCause::Fire
                } else {
                    StopCause::Bench
                };
                self.stop_worker(&rt, agent_id, cause).await;
                let mut state = rt.state.lock().await;
                // Its tasks go back to the queue; leases were released with the worker (TC-DAG-03).
                let held: Vec<TaskId> = state
                    .tasks
                    .values()
                    .filter(|t| {
                        t.assigned_agent_id.as_deref() == Some(agent_id)
                            && t.status != TaskStatus::Done
                    })
                    .map(|t| t.id.clone())
                    .collect();
                for t in held {
                    let task = state.tasks[&t].clone();
                    if let Some(tm) = state.tasks.get_mut(&t) {
                        tm.assigned_agent_id = None;
                    }
                    let to = if task.status == TaskStatus::InReview
                        || task.holder_role != task.assigned_role
                    {
                        TaskStatus::InReview
                    } else if matches!(task.status, TaskStatus::Backlog | TaskStatus::Blocked) {
                        task.status
                    } else {
                        TaskStatus::Ready
                    };
                    if to == task.status {
                        let _ = self.save_task(&rt, &mut state, &t).await;
                    } else if let Err(e) = self
                        .move_task(
                            &rt,
                            &mut state,
                            &t,
                            to,
                            Some(format!("{} left the task", agent.name)),
                        )
                        .await
                    {
                        tracing::warn!("{e}");
                    }
                    rt.drop_conversation(&conversation_key(&t, agent_id));
                }
                if action == AgentAction::Fire {
                    let now = self.now();
                    let mut gone = state.agents.remove(agent_id).expect("agent");
                    state.blueprints.remove(agent_id);
                    state.idle_since.remove(agent_id);
                    gone.dismissed_at = Some(now);
                    gone.state = AgentState::Idle;
                    gone.frozen_reason = None;
                    gone.current_task_id = None;
                    let g2 = gone.clone();
                    self.db
                        .write(move |tx| db_agents::update(tx, &g2, None))
                        .await
                        .map_err(db)?;
                    self.emit(
                        Some(&rt.id),
                        "user",
                        ServerEvent::AgentUpdated { agent: gone },
                    );
                    self.emit(
                        Some(&rt.id),
                        "user",
                        ServerEvent::DeskLayoutChanged {
                            layout: floor::layout_for(&state.agents_vec()),
                        },
                    );
                    self.activity(
                        &rt,
                        "user",
                        format!("dismissed {}.", agent.name),
                        None,
                        Some(agent_id),
                    );
                    self.decide(&rt, format!("Dismissed {} ({}).", agent.name, agent.title))
                        .await;
                } else {
                    self.set_agent_state(
                        &rt,
                        &mut state,
                        agent_id,
                        AgentState::Frozen,
                        Some(FrozenReason::Benched),
                        Some(None),
                        Some("Benched".into()),
                    )
                    .await?;
                    self.activity(
                        &rt,
                        "user",
                        format!("benched {}.", agent.name),
                        None,
                        Some(agent_id),
                    );
                    self.decide(&rt, format!("Benched {}.", agent.name)).await;
                }
                drop(state);
                self.schedule(&rt).await;
            }
            AgentAction::Resume => {
                let mut state = rt.state.lock().await;
                if agent.state == AgentState::Frozen {
                    let task = if agent.frozen_reason == Some(FrozenReason::Benched) {
                        None
                    } else {
                        agent.current_task_id.clone()
                    };
                    self.set_agent_state(
                        &rt,
                        &mut state,
                        agent_id,
                        AgentState::Idle,
                        None,
                        Some(task),
                        None,
                    )
                    .await?;
                    self.activity(
                        &rt,
                        "user",
                        format!("brought {} back.", agent.name),
                        None,
                        Some(agent_id),
                    );
                    self.decide(&rt, format!("Brought {} back from the bench.", agent.name))
                        .await;
                }
                drop(state);
                self.schedule(&rt).await;
            }
        }
        Ok(())
    }

    /// Writes a new revision for an agent (edit, tap rule, rollback) and applies it.
    async fn update_blueprint(
        &self,
        agent_id: &str,
        mut blueprint: AgentBlueprint,
        note: String,
        source: RevisionSource,
    ) -> Result<u32, ErrorInfo> {
        let (rt, agent) = self.find_agent(agent_id).await?;
        let mut state = rt.state.lock().await;
        blueprint.role_key = blueprint.role_key.trim().to_ascii_uppercase();
        validate_blueprint(&blueprint)?;
        if agent.is_fixed && blueprint.role_key != SCRUM_MASTER {
            return Err(ErrorInfo::invalid("the Scrum Master's role cannot change"));
        }
        if let Some(other) = state.agent_by_name(&blueprint.name)
            && other.id != agent_id
        {
            return Err(ErrorInfo::conflict(format!(
                "{} already works here",
                blueprint.name
            )));
        }
        let report = Self::topology_report(&state, &blueprint, Some(agent_id));
        if let Some(e) = report.error {
            return Err(e);
        }
        blueprint.avatar_config.desk_slot = Some(agent.desk_slot.clone());
        let a = agent_id.to_owned();
        let rev = self
            .db
            .read(move |c| db_agents::max_revision(c, &a))
            .await
            .map_err(db)?
            + 1;
        let revision = AgentRevision {
            agent_id: agent_id.to_owned(),
            rev,
            blueprint: blueprint.clone(),
            note,
            source,
            created_at: self.now(),
        };
        let r2 = revision.clone();
        self.db
            .write(move |tx| db_agents::insert_revision(tx, &r2))
            .await
            .map_err(db)?;
        if let Some(a) = state.agents.get_mut(agent_id) {
            a.name = blueprint.name.clone();
            a.title = blueprint.title.clone();
            a.role = blueprint.role_key.clone();
            a.category_tag = blueprint.category_tag.clone();
            a.avatar_sprite = blueprint.avatar_config.sprite_id.clone();
            a.avatar_tint = blueprint.avatar_config.badge_color.clone();
            a.primary_model = blueprint.llm_config.primary_model.clone();
            a.fallback_model = blueprint.llm_config.fallback_model.clone();
            a.allowed_tools = prompt::tool_names(
                &blueprint.capabilities_and_sandbox,
                !blueprint
                    .collaboration_topology
                    .collaborates_with
                    .is_empty(),
            )
            .into_iter()
            .map(str::to_owned)
            .collect();
            a.current_rev = rev;
        }
        let system_prompt = blueprint.user_authored_prompt.render();
        state.blueprints.insert(agent_id.to_owned(), blueprint);
        if let Ok(mut cache) = rt.policies.lock() {
            cache.remove(agent_id);
        }
        self.save_agent(&rt, &state, agent_id, Some(system_prompt))
            .await?;
        Ok(rev)
    }

    /// Tap on the shoulder: stop at once, release leases, wait for the CEO (ADR-0012).
    async fn interrupt(&self, agent_id: &str, directive: Option<String>) -> CmdResult {
        let (rt, agent) = self.find_agent(agent_id).await?;
        let leases: Vec<String> = rt
            .leases
            .held()
            .into_iter()
            .filter(|l| l.agent_id == agent_id)
            .map(|l| l.path)
            .collect();
        let latency = self
            .stop_worker(&rt, agent_id, StopCause::Interrupt)
            .await
            .unwrap_or(0.0);
        let mut state = rt.state.lock().await;
        let task_id = state
            .agents
            .get(agent_id)
            .and_then(|a| a.current_task_id.clone());
        if let Some(t) = &task_id
            && state
                .tasks
                .get(t)
                .is_some_and(|t| t.status.is_active() && t.status != TaskStatus::PausedHitl)
        {
            self.move_task(
                &rt,
                &mut state,
                t,
                TaskStatus::PausedHitl,
                Some("tap on the shoulder".into()),
            )
            .await?;
        }
        if agent.state != AgentState::Frozen {
            self.set_agent_state(
                &rt,
                &mut state,
                agent_id,
                AgentState::PausedHitl,
                None,
                None,
                Some("Paused for you".into()),
            )
            .await?;
        }
        if let (Some(text), Some(t)) = (directive.filter(|d| !d.trim().is_empty()), &task_id) {
            // A barrage keeps only the latest directive (CHAOS-03); every one is logged.
            rt.with_conversation(&conversation_key(t, agent_id), |c| {
                c.notices.retain(|n| !n.starts_with("CEO directive:"));
                c.notices.push(format!("CEO directive: {}", text.trim()));
            });
            self.decide(&rt, format!("{}: {}", agent.name, text.trim()))
                .await;
        }
        self.activity(
            &rt,
            "user",
            format!("tapped {} on the shoulder.", agent.name),
            task_id.as_deref(),
            Some(agent_id),
        );
        Ok(Some(CommandResult::Interrupted {
            latency_ms: latency,
            lease_paths: leases,
        }))
    }

    /// Resumes after a tap, optionally with a directive for the task or as a permanent rule.
    async fn resume(
        &self,
        agent_id: &str,
        directive: Option<String>,
        scope: DirectiveScope,
    ) -> Result<(), ErrorInfo> {
        let (rt, agent) = self.find_agent(agent_id).await?;
        let directive = directive
            .map(|d| d.trim().to_owned())
            .filter(|d| !d.is_empty());
        let mut created_rev = None;
        if let (Some(text), DirectiveScope::Rule) = (&directive, scope) {
            let mut bp = rt.state.lock().await.blueprint(agent_id)?.clone();
            let rules = &mut bp.user_authored_prompt.constraints_and_rules;
            if !rules.trim().is_empty() {
                rules.push('\n');
            }
            rules.push_str(&format!("- {text}"));
            created_rev = Some(
                self.update_blueprint(
                    agent_id,
                    bp,
                    format!("Rule from a tap: {text}"),
                    RevisionSource::TapRule,
                )
                .await?,
            );
        }
        let mut state = rt.state.lock().await;
        let task_id = state
            .agents
            .get(agent_id)
            .and_then(|a| a.current_task_id.clone());
        if let Some(text) = &directive {
            let record = Directive {
                id: new_id("dir"),
                agent_id: agent_id.to_owned(),
                task_id: task_id.clone(),
                text: text.clone(),
                scope,
                created_rev,
                created_at: self.now(),
            };
            let r2 = record.clone();
            self.db
                .write(move |tx| db_work::insert_directive(tx, &r2))
                .await
                .map_err(db)?;
            self.emit(
                Some(&rt.id),
                "user",
                ServerEvent::DirectiveRecorded { directive: record },
            );
            if let Some(t) = &task_id {
                rt.with_conversation(&conversation_key(t, agent_id), |c| {
                    c.notices.retain(|n| !n.starts_with("CEO directive:"));
                    c.notices.push(format!("CEO directive: {text}"));
                });
            }
            let saved = created_rev
                .map(|r| format!(" Saved to {}'s rules as prompt v{r}.", agent.name))
                .unwrap_or_default();
            self.decide(&rt, format!("{}: {text}.{saved}", agent.name))
                .await;
        }
        if let Some(t) = &task_id {
            let status = state.tasks.get(t).map(|t| t.status);
            match status {
                Some(TaskStatus::PausedHitl) => {
                    self.move_task(
                        &rt,
                        &mut state,
                        t,
                        TaskStatus::Assigned,
                        Some("resumed".into()),
                    )
                    .await?;
                }
                Some(TaskStatus::Blocked) => {
                    self.move_task(
                        &rt,
                        &mut state,
                        t,
                        TaskStatus::RejectedRework,
                        Some("resumed after your directive".into()),
                    )
                    .await?;
                    self.resolve_alert_key(
                        &rt,
                        &format!("FAILURE_LOOP:{t}"),
                        AlertStatus::Resolved,
                    )
                    .await;
                }
                _ => {}
            }
        }
        let keep = if agent.frozen_reason == Some(FrozenReason::Benched) {
            None
        } else {
            task_id.clone()
        };
        self.set_agent_state(
            &rt,
            &mut state,
            agent_id,
            AgentState::Idle,
            None,
            Some(keep),
            None,
        )
        .await?;
        self.resolve_alert_key(
            &rt,
            &format!("AGENT_STUCK:{}", task_id.unwrap_or_default()),
            AlertStatus::Resolved,
        )
        .await;
        self.activity(
            &rt,
            "user",
            format!("let {} continue.", agent.name),
            None,
            Some(agent_id),
        );
        drop(state);
        self.schedule(&rt).await;
        Ok(())
    }

    /// Manual assignment or reassignment (`None` puts the task back in the queue).
    async fn assign(&self, task_id: &str, agent_id: Option<&str>) -> Result<(), ErrorInfo> {
        let rt = self.task_runtime(task_id).await?;
        let (task, holder) = {
            let state = rt.state.lock().await;
            let task = state.task(task_id)?.clone();
            if task.kind == TaskKind::Gate {
                return Err(ErrorInfo::invalid("gates are approved, not assigned"));
            }
            if task.status == TaskStatus::Done {
                return Err(ErrorInfo::illegal_transition(format!(
                    "{} is done",
                    task.key
                )));
            }
            if let Some(a) = agent_id {
                state.agent(a)?;
            }
            (task.clone(), task.assigned_agent_id.clone())
        };
        if let Some(h) = &holder
            && Some(h.as_str()) != agent_id
        {
            self.stop_worker(&rt, h, StopCause::Reassign).await;
            let mut state = rt.state.lock().await;
            if state.agents.contains_key(h) {
                let _ = self
                    .set_agent_state(&rt, &mut state, h, AgentState::Idle, None, Some(None), None)
                    .await;
            }
            rt.drop_conversation(&conversation_key(task_id, h));
        }
        let mut state = rt.state.lock().await;
        if let Some(t) = state.tasks.get_mut(task_id) {
            t.assigned_agent_id = agent_id.map(str::to_owned);
        }
        let target = match task.status {
            TaskStatus::Blocked
            | TaskStatus::PausedHitl
            | TaskStatus::Executing
            | TaskStatus::Assigned
                if task.holder_role == task.assigned_role =>
            {
                if agent_id.is_some() {
                    TaskStatus::Assigned
                } else {
                    TaskStatus::Ready
                }
            }
            TaskStatus::Backlog | TaskStatus::Ready
                if agent_id.is_some() && dag::deps_done(&task, &state.tasks) =>
            {
                TaskStatus::Ready
            }
            other => other,
        };
        if target != task.status && crate::transitions::allowed(task.kind, task.status, target) {
            self.move_task(
                &rt,
                &mut state,
                task_id,
                target,
                Some("assigned by you".into()),
            )
            .await?;
        } else {
            self.save_task(&rt, &mut state, task_id).await?;
        }
        if task.status == TaskStatus::Blocked {
            self.resolve_alert_key(
                &rt,
                &format!("FAILURE_LOOP:{task_id}"),
                AlertStatus::Resolved,
            )
            .await;
        }
        if let Some(a) = agent_id {
            let name = state.agent(a).map(|a| a.name.clone()).unwrap_or_default();
            self.activity(
                &rt,
                "user",
                format!("assigned {} to {name}.", task.key),
                Some(task_id),
                Some(a),
            );
            self.decide(
                &rt,
                format!("Assigned {} {} to {name}.", task.key, task.title),
            )
            .await;
        }
        drop(state);
        self.schedule(&rt).await;
        Ok(())
    }

    /// "Undo last turn": restores the snapshot taken before the agent's last turn.
    async fn undo_last_turn(&self, agent_id: &str) -> CmdResult {
        let (rt, agent) = self.find_agent(agent_id).await?;
        if rt.has_worker(agent_id) {
            return Err(ErrorInfo::invalid(format!(
                "{} is working; tap them on the shoulder first",
                agent.name
            )));
        }
        let a = agent_id.to_owned();
        let mut turn = self
            .db
            .read(move |c| db_work::last_turn_with_files(c, &a))
            .await
            .map_err(db)?
            .ok_or_else(|| {
                ErrorInfo::invalid(format!(
                    "{} has no turn with file changes to undo",
                    agent.name
                ))
            })?;
        let (Some(repo), Some(snapshot)) = (rt.repo.clone(), turn.snapshot_tree.clone()) else {
            return Err(ErrorInfo::invalid(
                "that turn has no snapshot (no git repository, or snapshots are off)",
            ));
        };
        // Only the turn's own files: other agents' concurrent work stays as it is.
        let paths: Vec<String> = turn.files.iter().map(|f| f.path.clone()).collect();
        let restored = tokio::task::spawn_blocking(move || repo.restore_paths(&snapshot, &paths))
            .await
            .map_err(|e| ErrorInfo::internal(e.to_string()))?
            .map_err(|e| ErrorInfo::internal(e.to_string()))?;
        turn.outcome = Some(TurnOutcome::Undone);
        let t2 = turn.clone();
        self.db
            .write(move |tx| db_work::update_turn(tx, &t2))
            .await
            .map_err(db)?;
        self.emit(
            Some(&rt.id),
            "user",
            ServerEvent::TurnFinished { turn: turn.clone() },
        );
        // The agent forgets the undone turn too.
        rt.with_conversation(&conversation_key(&turn.task_id, agent_id), |c| {
            while let Some(last) = c.messages.last() {
                let tool = matches!(last, Message::Tool { .. });
                c.messages.pop();
                if !tool {
                    break;
                }
            }
            c.notices.push(format!(
                "The CEO undid your last turn; these files are back as before it: {}.",
                restored.join(", ")
            ));
        });
        self.activity(
            &rt,
            "user",
            format!(
                "undid {}'s last turn ({} files).",
                agent.name,
                restored.len()
            ),
            Some(&turn.task_id),
            Some(agent_id),
        );
        self.decide(
            &rt,
            format!(
                "Undid {}'s last turn; restored {}.",
                agent.name,
                restored.join(", ")
            ),
        )
        .await;
        Ok(Some(CommandResult::Value {
            value: json!({ "restored": restored, "turn_id": turn.id }),
        }))
    }

    /// Approves a gate (or sends its work back with a note).
    async fn approve_gate(
        &self,
        task_id: &str,
        approved: bool,
        feedback: Option<String>,
        append_to_doc: Option<String>,
    ) -> Result<(), ErrorInfo> {
        let rt = self.task_runtime(task_id).await?;
        let mut state = rt.state.lock().await;
        let gate = state.task(task_id)?.clone();
        if gate.kind != TaskKind::Gate || gate.status != TaskStatus::PausedHitl {
            return Err(ErrorInfo::illegal_transition(format!(
                "{} is not waiting for your approval",
                gate.key
            )));
        }
        let pid = rt.id.clone();
        let approvals = self
            .db
            .read(move |c| db_decisions::pending_approvals(c, &pid))
            .await
            .map_err(db)?;
        let approval = approvals
            .into_iter()
            .find(|a| a.task_id.as_deref() == Some(task_id));
        let note = feedback.clone().unwrap_or_default();
        if let Some(a) = &approval {
            let status = if approved {
                ApprovalStatus::ApprovedOnce
            } else {
                ApprovalStatus::SentBack
            };
            let (id, res) = (
                a.id.clone(),
                json!({ "approved": approved, "feedback": note }),
            );
            let resolved = self
                .db
                .write(move |tx| db_decisions::resolve_approval(tx, &id, status, &res, now_ms()))
                .await
                .map_err(db)?;
            self.emit(
                Some(&rt.id),
                "user",
                ServerEvent::ApprovalResolved { approval: resolved },
            );
        }
        self.resolve_alert_key(&rt, &format!("GATE:{task_id}"), AlertStatus::Resolved)
            .await;
        if let Some(doc) = append_to_doc.filter(|_| !note.trim().is_empty())
            && let Ok(rel) = office_sandbox::paths::normalize(&doc)
        {
            let path = rt.workdir.join(&rel);
            let mut text = std::fs::read_to_string(&path).unwrap_or_default();
            text.push_str(&format!(
                "\n\n> **CEO note at the {} ({})**: {}\n",
                gate.title.to_lowercase(),
                office_scrum::clock(self.now()),
                note.trim()
            ));
            if std::fs::write(&path, &text).is_ok() {
                self.upsert_doc(
                    &rt,
                    &rel,
                    &rel,
                    WikiGroup::Pinned,
                    true,
                    Some("user".into()),
                    "v+note",
                    "CEO note",
                    &text,
                )
                .await;
            }
        }
        let route = approval
            .as_ref()
            .filter(|a| a.kind == ApprovalKind::RouteGate)
            .map(|a| a.payload.clone());
        if approved {
            self.move_task(
                &rt,
                &mut state,
                task_id,
                TaskStatus::Done,
                Some("approved by you".into()),
            )
            .await?;
            self.decide(
                &rt,
                format!(
                    "Approved {}{}.",
                    gate.title.to_lowercase(),
                    if note.is_empty() {
                        String::new()
                    } else {
                        format!(" with a note: {note}")
                    }
                ),
            )
            .await;
            self.activity(
                &rt,
                "user",
                format!("approved {}.", gate.title.to_lowercase()),
                Some(task_id),
                None,
            );
            if let Some(payload) = route {
                // Continue the parked handoff without the gate.
                let original = payload["task_id"].as_str().unwrap_or_default().to_owned();
                let sender = payload["agent_id"].as_str().unwrap_or_default().to_owned();
                if let (Ok(mut packet), Ok(mut route)) = (
                    serde_json::from_value::<HandoffPacket>(payload["packet"].clone()),
                    serde_json::from_value::<HandsOffTo>(payload["route"].clone()),
                ) && state.agents.contains_key(&sender)
                {
                    route.require_human_gate = false;
                    if is_ceo_target(&route.target_role) {
                        route.target_role = ROUTE_DONE.into();
                    }
                    packet.target_role = route.target_role.clone();
                    packet.plan = None;
                    let task_status = state.tasks.get(&original).map(|t| t.status);
                    if task_status == Some(TaskStatus::PausedHitl) {
                        let reviewing = state
                            .tasks
                            .get(&original)
                            .is_some_and(|t| t.holder_role != t.assigned_role);
                        let back = if reviewing {
                            TaskStatus::InReview
                        } else {
                            TaskStatus::Executing
                        };
                        let _ = self
                            .move_task(
                                &rt,
                                &mut state,
                                &original,
                                back,
                                Some("gate approved".into()),
                            )
                            .await;
                    }
                    if let Some(t) = state.tasks.get_mut(&original) {
                        t.assigned_agent_id = Some(sender.clone());
                    }
                    self.route_handoff(
                        &rt,
                        &mut state,
                        &sender,
                        &original,
                        packet,
                        vec![route],
                        Vec::new(),
                    )
                    .await?;
                }
            }
            self.refresh_readiness(&rt, &mut state).await;
            self.refresh_phase(&rt, &mut state).await;
        } else {
            // Send back: the gate's inputs go back to their authors with the note.
            self.decide(
                &rt,
                format!("Sent {} back: {note}", gate.title.to_lowercase()),
            )
            .await;
            self.activity(
                &rt,
                "user",
                format!("sent {} back.", gate.title.to_lowercase()),
                Some(task_id),
                None,
            );
            let inputs: Vec<TaskId> = gate.depends_on.clone();
            for input in inputs {
                let Some(t) = state.tasks.get(&input).cloned() else {
                    continue;
                };
                if t.kind != TaskKind::Work || t.status != TaskStatus::Done {
                    continue;
                }
                let tid = input.clone();
                let handoffs = self
                    .db
                    .read(move |c| db_work::handoffs_for_task(c, &tid))
                    .await
                    .unwrap_or_default();
                let author = handoffs
                    .iter()
                    .filter_map(|h| h.from_agent_id.clone())
                    .find(|a| {
                        state
                            .agents
                            .get(a)
                            .is_some_and(|a| a.role == t.assigned_role)
                    })
                    .or_else(|| {
                        Self::pick_agent_for_role(&state, &t.assigned_role).map(|a| a.id.clone())
                    });
                if let Some(tm) = state.tasks.get_mut(&input) {
                    tm.assigned_agent_id = author.clone();
                    tm.rework_count += 1;
                }
                self.move_task(
                    &rt,
                    &mut state,
                    &input,
                    TaskStatus::RejectedRework,
                    Some("sent back at the gate".into()),
                )
                .await?;
                if let Some(a) = author {
                    rt.with_conversation(&conversation_key(&input, &a), |c| {
                        c.notices.push(format!(
                            "The CEO sent {} back at the {}: {note}",
                            t.key,
                            gate.title.to_lowercase()
                        ))
                    });
                }
            }
            if let Some(gm) = state.tasks.get_mut(task_id) {
                gm.description = format!("Sent back: {note}");
            }
            self.move_task(
                &rt,
                &mut state,
                task_id,
                TaskStatus::Backlog,
                Some("sent back".into()),
            )
            .await?;
            if let Some(payload) = route {
                let original = payload["task_id"].as_str().unwrap_or_default().to_owned();
                let sender = payload["agent_id"].as_str().unwrap_or_default().to_owned();
                if state.tasks.contains_key(&original) {
                    if let Some(t) = state.tasks.get_mut(&original) {
                        t.assigned_agent_id = Some(sender.clone()).filter(|s| !s.is_empty());
                    }
                    let _ = self
                        .move_task(
                            &rt,
                            &mut state,
                            &original,
                            TaskStatus::RejectedRework,
                            Some("you sent it back".into()),
                        )
                        .await;
                    rt.with_conversation(&conversation_key(&original, &sender), |c| {
                        c.notices
                            .push(format!("The CEO did not approve your handoff: {note}"))
                    });
                }
            }
        }
        self.emit_budget(&rt, &state).await;
        drop(state);
        self.schedule(&rt).await;
        Ok(())
    }

    /// Answers an approval (install, delete, question, spend cap).
    async fn resolve_approval(
        &self,
        approval_id: &str,
        decision: ApprovalDecision,
        text: Option<String>,
    ) -> Result<(), ErrorInfo> {
        let id = approval_id.to_owned();
        let approval = self
            .db
            .read(move |c| db_decisions::get_approval(c, &id))
            .await
            .map_err(db)?;
        if matches!(approval.kind, ApprovalKind::Gate | ApprovalKind::RouteGate) {
            let task = approval
                .task_id
                .clone()
                .ok_or_else(|| ErrorInfo::invalid("gate without a task"))?;
            let approved = !matches!(decision, ApprovalDecision::Deny);
            return self.approve_gate(&task, approved, text, None).await;
        }
        let rt = self.runtime(&approval.project_id)?;
        let status = match decision {
            ApprovalDecision::ApproveOnce => ApprovalStatus::ApprovedOnce,
            ApprovalDecision::ApproveAlways => ApprovalStatus::ApprovedAlways,
            ApprovalDecision::Deny => ApprovalStatus::Denied,
            ApprovalDecision::Answer => ApprovalStatus::Answered,
        };
        if approval.kind == ApprovalKind::Question
            && status != ApprovalStatus::Answered
            && status != ApprovalStatus::Denied
        {
            return Err(ErrorInfo::invalid(
                "answer the question with decision ANSWER and your text",
            ));
        }
        let (id, res) = (
            approval_id.to_owned(),
            json!({ "decision": decision.as_str(), "text": text }),
        );
        let resolved = self
            .db
            .write(move |tx| db_decisions::resolve_approval(tx, &id, status, &res, now_ms()))
            .await
            .map_err(db)?;
        self.emit(
            Some(&rt.id),
            "user",
            ServerEvent::ApprovalResolved { approval: resolved },
        );
        self.resolve_alert_key(
            &rt,
            &format!("APPROVAL:{approval_id}"),
            AlertStatus::Resolved,
        )
        .await;
        self.resolve_alert_key(
            &rt,
            &format!("QUESTION:{approval_id}"),
            AlertStatus::Resolved,
        )
        .await;
        let mut state = rt.state.lock().await;
        let agent = approval
            .agent_id
            .as_deref()
            .and_then(|a| state.agents.get(a))
            .cloned();
        let who = agent
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "the agent".into());
        let what = approval
            .payload
            .get("command")
            .or_else(|| approval.payload.get("question"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        if status == ApprovalStatus::ApprovedAlways
            && let (Some(a), Some(pattern)) = (
                &agent,
                approval.payload.get("pattern").and_then(|p| p.as_str()),
            )
        {
            let (pid, role, kind, pat) = (
                rt.id.clone(),
                a.role.clone(),
                approval.kind,
                pattern.to_owned(),
            );
            self.db
                .write(move |tx| {
                    db_decisions::add_standing_permission(tx, &pid, &role, kind, &pat, now_ms())
                })
                .await
                .map_err(db)?;
            self.decide(
                &rt,
                format!("Always allow `{pattern}` for {} on this project.", a.role),
            )
            .await;
        }
        if approval.kind == ApprovalKind::SpendCap
            && status != ApprovalStatus::Denied
            && let Some(t) = &approval.task_id
            && let Some(task) = state.tasks.get_mut(t)
        {
            let cap = approval.payload["cap_usd"].as_f64().unwrap_or(0.5);
            task.spend_cap_usd = Some(task.spent_usd + cap);
            let _ = self.save_task(&rt, &mut state, t).await;
            self.resolve_alert_key(&rt, &format!("SPEND_CAP:{t}"), AlertStatus::Resolved)
                .await;
        }
        let verb = match status {
            ApprovalStatus::ApprovedOnce => "approved",
            ApprovalStatus::ApprovedAlways => "always allowed",
            ApprovalStatus::Denied => "denied",
            _ => "answered",
        };
        self.decide(&rt, format!("{} {who}'s request: {what}", capitalize(verb)))
            .await;
        self.activity(
            &rt,
            "user",
            format!("{verb} {who}'s request."),
            approval.task_id.as_deref(),
            agent.as_ref().map(|a| a.id.as_str()),
        );
        // After a restart the parked call is gone: tell the agent the answer instead.
        if let (Some(a), Some(t)) = (&agent, &approval.task_id) {
            let key = conversation_key(t, &a.id);
            let parked = rt
                .conversations
                .lock()
                .ok()
                .and_then(|c| {
                    c.get(&key)
                        .and_then(|c| c.pending.as_ref().map(|p| p.approval_id == approval_id))
                })
                .unwrap_or(false);
            if !parked {
                let answer = text
                    .as_deref()
                    .map(|t| format!(": {t}"))
                    .unwrap_or_default();
                rt.with_conversation(&key, |c| {
                    c.notices.push(format!(
                        "Earlier you asked the CEO about `{what}`. They {verb} it{answer}."
                    ))
                });
            }
        }
        // The parked worker continues from where it stopped.
        if let (Some(a), Some(t)) = (&agent, &approval.task_id)
            && state
                .tasks
                .get(t)
                .is_some_and(|t| t.status == TaskStatus::PausedHitl)
        {
            let _ = self
                .move_task(
                    &rt,
                    &mut state,
                    t,
                    TaskStatus::Assigned,
                    Some(format!("you {verb} the request")),
                )
                .await;
            if a.state != AgentState::Frozen {
                let _ = self
                    .set_agent_state(
                        &rt,
                        &mut state,
                        &a.id,
                        AgentState::Idle,
                        None,
                        Some(Some(t.clone())),
                        None,
                    )
                    .await;
            }
        }
        drop(state);
        self.schedule(&rt).await;
        Ok(())
    }

    async fn standup(&self, project_id: &str) -> Result<Briefing, ErrorInfo> {
        let rt = self.runtime(project_id)?;
        let state = rt.state.lock().await;
        let pid = project_id.to_owned();
        let (ledger, alerts) = self
            .db
            .read(move |c| Ok((db_money::all(c, &pid)?, db_decisions::open_alerts(c, &pid)?)))
            .await
            .map_err(db)?;
        Ok(office_scrum::briefing(
            &state.project,
            &state.settings,
            &state.agents_vec(),
            &state.tasks_vec(),
            &ledger,
            &alerts,
            self.now(),
        ))
    }

    async fn add_doc(
        &self,
        project_id: &str,
        path: &str,
        title: Option<String>,
        group: WikiGroup,
        content: Option<String>,
        source: Option<String>,
    ) -> Result<String, ErrorInfo> {
        let rt = self.runtime(project_id)?;
        let rel = office_sandbox::paths::normalize(path)
            .map_err(|e| ErrorInfo::invalid(e.to_string()))?;
        let policy = office_sandbox::PathPolicy::unrestricted(&rt.workdir)
            .map_err(|e| ErrorInfo::internal(e.to_string()))?;
        if policy.is_denied(&rel) {
            return Err(ErrorInfo::sandbox(format!("{rel} is a protected path")));
        }
        let text = match (content, source) {
            (Some(c), _) => c,
            (None, Some(src)) => std::fs::read_to_string(&src)
                .map_err(|e| ErrorInfo::invalid(format!("{src}: {e}")))?,
            (None, None) => {
                return Err(ErrorInfo::invalid(
                    "give the document's content or a file to import",
                ));
            }
        };
        let target = rt.workdir.join(&rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ErrorInfo::internal(e.to_string()))?;
        }
        std::fs::write(&target, &text).map_err(|e| ErrorInfo::internal(e.to_string()))?;
        let title = title.unwrap_or_else(|| rel.rsplit('/').next().unwrap_or(&rel).to_owned());
        let doc = self
            .upsert_doc(
                &rt,
                &rel,
                &title,
                group,
                group == WikiGroup::Pinned,
                Some("user".into()),
                "v1",
                "added by you",
                &text,
            )
            .await
            .ok_or_else(|| ErrorInfo::internal("cannot store the document"))?;
        Ok(doc.id)
    }

    async fn update_app_settings(&self, app: AppSettingsPatch) -> Result<(), ErrorInfo> {
        let now = self.now();
        if let Some(n) = app.max_active_streams {
            let n = n.clamp(1, 8) as usize;
            let old = self
                .stream_limit
                .swap(n, std::sync::atomic::Ordering::Relaxed);
            if n > old {
                self.streams.add_permits(n - old);
            } else if n < old {
                let streams = self.streams.clone();
                let shrink = (old - n) as u32;
                tokio::spawn(async move {
                    if let Ok(p) = streams.acquire_many(shrink).await {
                        p.forget();
                    }
                });
            }
            self.db
                .write(move |tx| db_config::set_setting(tx, "max_active_streams", &n, now))
                .await
                .map_err(db)?;
        }
        if app.max_build_runners.is_some() || app.subprocess_timeout_s.is_some() {
            let runners = app.max_build_runners.map(|r| r.clamp(1, 4));
            let timeout = app.subprocess_timeout_s.map(|t| t.clamp(5, 3600));
            let config = office_sandbox::RunnerConfig {
                max_runners: runners.unwrap_or(self.runner.max_runners()) as usize,
                timeout: Duration::from_secs(u64::from(timeout.unwrap_or(120))),
                ..office_sandbox::RunnerConfig::default()
            };
            self.runner.reconfigure(config);
            self.db
                .write(move |tx| {
                    if let Some(r) = runners {
                        db_config::set_setting(tx, "max_build_runners", &r, now)?;
                    }
                    if let Some(t) = timeout {
                        db_config::set_setting(tx, "subprocess_timeout_s", &t, now)?;
                    }
                    Ok(())
                })
                .await
                .map_err(db)?;
        }
        let simple: Vec<(&str, serde_json::Value)> = [
            ("redact_secrets", app.redact_secrets.map(|v| json!(v))),
            (
                "tool_log_retention_days",
                app.tool_log_retention_days.map(|v| json!(v.clamp(1, 365))),
            ),
            (
                "keep_working_on_close",
                app.keep_working_on_close.map(|v| json!(v)),
            ),
            ("theme", app.theme.clone().map(|v| json!(v))),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect();
        if !simple.is_empty() {
            let rows: Vec<(String, serde_json::Value)> =
                simple.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
            self.db
                .write(move |tx| {
                    for (k, v) in &rows {
                        db_config::set_setting(tx, k, v, now)?;
                    }
                    Ok(())
                })
                .await
                .map_err(db)?;
        }
        if app.policy_add.is_some() || app.policy_remove.is_some() {
            let (add, remove) = (
                app.policy_add.unwrap_or_default(),
                app.policy_remove.unwrap_or_default(),
            );
            self.db
                .write(move |tx| {
                    for r in &add {
                        db_config::add_policy_rule(tx, r.tier, &r.pattern)?;
                    }
                    for id in &remove {
                        db_config::remove_policy_rule(tx, *id)?;
                    }
                    Ok(())
                })
                .await
                .map_err(db)?;
            let rules = self.db.read(db_config::policy_rules).await.map_err(db)?;
            if let Ok(mut p) = self.policy.write() {
                *p = office_sandbox::CommandPolicy::new(
                    rules.iter().map(|r| (r.tier, r.pattern.clone())),
                );
            }
        }
        Ok(())
    }

    async fn test_provider(&self, provider_id: &str) -> CmdResult {
        let id = provider_id.to_owned();
        let mut provider = self
            .db
            .read(move |c| db_config::provider(c, &id))
            .await
            .map_err(db)?;
        let api_key = provider
            .key_ref
            .as_deref()
            .and_then(|r| self.secrets.get(r).ok().flatten());
        let config = office_llm::ProviderConfig {
            id: provider.id.clone(),
            kind: provider.kind,
            base_url: provider.base_url.clone(),
            api_key,
            models: provider.models.clone(),
        };
        let registry = self.llm.registry();
        let (latency_ms, message) = match registry.test(&config).await {
            Ok((latency, models)) => {
                provider.status = if provider.kind == ProviderKind::Ollama {
                    ProviderStatus::Found
                } else {
                    ProviderStatus::Connected
                };
                let n = models.len();
                provider.models = models;
                (latency, format!("Connected · {n} models"))
            }
            Err(e) => {
                provider.status = ProviderStatus::Error;
                (0.0, e.to_string())
            }
        };
        provider.last_tested_at = Some(self.now());
        let p2 = provider.clone();
        self.db
            .write(move |tx| db_config::upsert_provider(tx, &p2))
            .await
            .map_err(db)?;
        self.refresh_providers().await;
        self.emit(
            None,
            "user",
            ServerEvent::ProviderStatus {
                provider: provider.clone(),
            },
        );
        Ok(Some(CommandResult::ProviderTest {
            provider,
            latency_ms,
            message,
        }))
    }

    async fn task_history(&self, task_id: &str) -> CmdResult {
        let rt = self.task_runtime(task_id).await?;
        let (pid, tid) = (rt.id.clone(), task_id.to_owned());
        let (events, turns) = self
            .db
            .read(move |c| {
                Ok((
                    office_db::events::for_task(c, &pid, &tid, 500)?,
                    db_work::turns_for_task(c, &tid)?,
                ))
            })
            .await
            .map_err(db)?;
        let items = events
            .into_iter()
            .filter(|e| {
                !matches!(
                    e.kind.as_str(),
                    "TaskUpdated" | "BudgetUpdated" | "LeaseChanged" | "DocRead"
                )
            })
            .map(|e| {
                let event: Option<ServerEvent> = serde_json::from_str(&e.payload_json).ok();
                let (summary, cost) = match event {
                    Some(ServerEvent::TaskTransitioned {
                        from_status,
                        to_status,
                        reason,
                        ..
                    }) => (
                        format!(
                            "{from_status} → {to_status}{}",
                            reason.map(|r| format!(" ({r})")).unwrap_or_default()
                        ),
                        None,
                    ),
                    Some(ServerEvent::ActivityLogged { activity }) => (activity.text, None),
                    Some(ServerEvent::LedgerEntry { entry }) => (
                        format!(
                            "{} · {} in / {} out",
                            entry.model_id, entry.prompt_tokens, entry.completion_tokens
                        ),
                        Some(entry.cost_usd),
                    ),
                    Some(ServerEvent::HandoffDelivered { handoff }) => (
                        format!("{} · {}", handoff.handoff_type, handoff.summary),
                        None,
                    ),
                    Some(ServerEvent::TurnFinished { turn }) => (
                        format!(
                            "Turn {} · {} files",
                            turn.outcome.map(|o| o.as_str()).unwrap_or("?"),
                            turn.files.len()
                        ),
                        Some(turn.cost_usd),
                    ),
                    Some(ServerEvent::ConsultAnswered { consult }) => (
                        format!(
                            "Consult: {} → {}",
                            consult.question,
                            consult.answer.unwrap_or_default()
                        ),
                        Some(consult.cost_usd),
                    ),
                    Some(other) => (other.kind().to_owned(), None),
                    None => (e.kind.clone(), None),
                };
                HistoryItem {
                    seq: e.seq,
                    ts: e.ts,
                    kind: e.kind,
                    actor: e.actor,
                    summary,
                    cost_usd: cost,
                }
            })
            .collect();
        Ok(Some(CommandResult::TaskHistory {
            task_id: task_id.to_owned(),
            items,
            turns,
        }))
    }

    async fn turn_files(&self, turn_id: &str) -> CmdResult {
        let tid = turn_id.to_owned();
        let turn = self
            .db
            .read(move |c| db_work::get_turn(c, &tid))
            .await
            .map_err(db)?;
        let rt = self.task_runtime(&turn.task_id).await?;
        let mut diff = String::new();
        if let (Some(repo), Some(before), Some(tools)) = (
            rt.repo.clone(),
            turn.snapshot_tree.clone(),
            self.tools.clone(),
        ) {
            let paths: Vec<String> = turn.files.iter().map(|f| f.path.clone()).collect();
            let workdir = rt.workdir.clone();
            let built = tokio::task::spawn_blocking(move || {
                let mut changes = Vec::new();
                for p in paths {
                    let old = repo
                        .read_at(&before, &p)
                        .ok()
                        .flatten()
                        .map(|b| String::from_utf8_lossy(&b).into_owned());
                    let new = std::fs::read(workdir.join(&p))
                        .ok()
                        .map(|b| String::from_utf8_lossy(&b).into_owned());
                    changes.push(office_sandbox::tools::FileChange { path: p, old, new });
                }
                tools.diff(&changes)
            })
            .await;
            if let Ok(Ok(d)) = built {
                diff = d.diff;
            }
        }
        Ok(Some(CommandResult::TurnFiles { turn, diff }))
    }

    async fn compiled_prompt(&self, agent_id: &str, task_id: Option<&str>) -> CmdResult {
        let (rt, agent) = self.find_agent(agent_id).await?;
        let state = rt.state.lock().await;
        let blueprint = state.blueprint(agent_id)?.clone();
        let team = state.team();
        let task = task_id
            .or(agent.current_task_id.as_deref())
            .and_then(|t| state.tasks.get(t))
            .cloned();
        let previous = task
            .as_ref()
            .and_then(|t| t.previous_sender_id.as_deref())
            .and_then(|id| state.agents.get(id))
            .cloned();
        let project = state.project.clone();
        let deps: Vec<Task> = task
            .as_ref()
            .map(|t| {
                t.depends_on
                    .iter()
                    .filter_map(|d| state.tasks.get(d).cloned())
                    .collect()
            })
            .unwrap_or_default();
        drop(state);
        let pid = rt.id.clone();
        let docs = self
            .db
            .read(move |c| db_wiki::pinned_docs(c, &pid))
            .await
            .unwrap_or_default();
        let doc_texts: Vec<(String, String)> = docs
            .iter()
            .filter_map(|d| {
                std::fs::read_to_string(rt.workdir.join(&d.path))
                    .ok()
                    .map(|t| (d.path.clone(), t))
            })
            .collect();
        let l5 = match &task {
            Some(t) => {
                let (tid, aid) = (t.id.clone(), agent_id.to_owned());
                let (mut inbox, directives) = self
                    .db
                    .read(move |c| {
                        Ok((
                            db_work::inbox(c, &tid)?,
                            db_work::task_directives(c, &aid, &tid)?,
                        ))
                    })
                    .await
                    .unwrap_or_default();
                let people: Vec<Agent> = team.iter().map(|(a, _)| a.clone()).collect();
                prompt::name_senders(&mut inbox, &people);
                let dep_refs: Vec<&Task> = deps.iter().collect();
                let texts: Vec<String> = directives.into_iter().map(|d| d.text).collect();
                prompt::layer5(
                    &project,
                    t,
                    &dep_refs,
                    &inbox,
                    &texts,
                    &[],
                    t.holder_role != t.assigned_role,
                )
            }
            None => "(no task right now)".to_owned(),
        };
        let peer_roles: Vec<String> = blueprint
            .collaboration_topology
            .collaborates_with
            .iter()
            .map(|c| c.target_role.clone())
            .collect();
        let tools = prompt::tool_specs(
            &blueprint.capabilities_and_sandbox,
            !peer_roles.is_empty(),
            &blueprint.collaboration_topology.hands_off_to,
            task.as_ref().is_some_and(|t| t.phase == Phase::Discovery),
            &peer_roles,
        );
        let compiled = prompt::compiled(
            &agent,
            prompt::ENVELOPE,
            &prompt::layer2(&blueprint),
            &prompt::layer3(&blueprint, &team, previous.as_ref()),
            &prompt::layer4(&doc_texts),
            &l5,
            &tools,
        );
        Ok(Some(CommandResult::CompiledPrompt { prompt: compiled }))
    }

    /// Validates a blueprint's routes against the current team (TC-DAG-04).
    pub(crate) fn topology_report(
        state: &ProjectState,
        blueprint: &AgentBlueprint,
        editing: Option<&str>,
    ) -> TopologyReport {
        let mut team: Vec<(String, CollaborationTopology)> = Vec::new();
        let mut merged: BTreeMap<String, CollaborationTopology> = BTreeMap::new();
        for (id, bp) in &state.blueprints {
            if Some(id.as_str()) == editing {
                continue;
            }
            let entry = merged.entry(bp.role_key.clone()).or_default();
            entry
                .hands_off_to
                .extend(bp.collaboration_topology.hands_off_to.iter().cloned());
        }
        let entry = merged.entry(blueprint.role_key.clone()).or_default();
        entry.hands_off_to.extend(
            blueprint
                .collaboration_topology
                .hands_off_to
                .iter()
                .cloned(),
        );
        for (role, topo) in merged {
            team.push((role, topo));
        }
        let refs: Vec<(String, &CollaborationTopology)> =
            team.iter().map(|(r, t)| (r.clone(), t)).collect();
        let check = dag::validate_topology(&refs);
        let error = (!check.cycle.is_empty()).then(|| {
            ErrorInfo::new(
                ErrorCode::ErrCyclicDependency,
                format!("{} would loop forever: no role in the cycle has a route out (DONE, the CEO or another role)", check.cycle.join(" → ")),
            )
        });
        let roster_previews = state
            .agents
            .values()
            .filter(|a| {
                blueprint
                    .collaboration_topology
                    .hands_off_to
                    .iter()
                    .any(|r| r.target_role == a.role)
                    || state.blueprints.get(&a.id).is_some_and(|b| {
                        b.collaboration_topology
                            .hands_off_to
                            .iter()
                            .any(|r| r.target_role == blueprint.role_key)
                    })
            })
            .filter_map(|a| state.blueprints.get(&a.id).map(|b| (a, b)))
            .map(|(a, b)| RosterPreview {
                agent_id: a.id.clone(),
                text: prompt::layer3(b, &state.team(), None),
            })
            .collect();
        TopologyReport {
            valid: error.is_none(),
            error,
            cycle: check.cycle,
            unfilled_targets: check.unfilled,
            roster_previews,
        }
    }

    /// Sam's 2-second tick (P1.8): rule alerts open while their condition holds.
    pub(crate) fn start_ticker(&self, rt: &Arc<ProjectRuntime>) {
        let (engine, rt2) = (self.clone(), rt.clone());
        let period = self.config.scrum_tick;
        let handle = tokio::spawn(async move {
            let mut tick = tokio::time::interval(period);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                engine.scrum_tick(&rt2).await;
                engine.check_disk(&rt2, false).await;
            }
        });
        if let Ok(mut t) = rt.ticker.lock() {
            if let Some(old) = t.take() {
                old.abort();
            }
            *t = Some(handle);
        }
    }

    pub(crate) async fn scrum_tick(&self, rt: &ProjectRuntime) {
        if !self.config.autopilot {
            return;
        }
        let specs = {
            let state = rt.state.lock().await;
            let config = office_scrum::RuleConfig {
                idle_threshold_ms: self.config.idle_threshold_ms,
                ..office_scrum::RuleConfig::default()
            };
            let agents = state.agents_vec();
            let tasks = state.tasks_vec();
            office_scrum::evaluate(
                &office_scrum::Telemetry {
                    now: now_ms(),
                    project: &state.project,
                    settings: &state.settings,
                    agents: &agents,
                    tasks: &tasks,
                    idle_since: &state.idle_since,
                    halted: !state.running || state.frozen.is_some() || state.disk_low,
                },
                &config,
            )
        };
        let wanted: Vec<String> = specs.iter().map(|s| s.dedupe_key.clone()).collect();
        for spec in specs {
            self.raise_alert(rt, spec).await;
        }
        let pid = rt.id.clone();
        let open = self
            .db
            .read(move |c| db_decisions::open_alerts(c, &pid))
            .await
            .unwrap_or_default();
        for alert in open {
            if office_scrum::rules::RULE_TYPES.contains(&alert.alert_type.as_str())
                && !wanted.contains(&alert.dedupe_key)
            {
                self.resolve_alert_key(rt, &alert.dedupe_key, AlertStatus::Resolved)
                    .await;
            }
        }
    }
}

/// A finite amount above zero (NaN and infinity are refused too).
fn positive(usd: f64) -> bool {
    usd.is_finite() && usd > 0.0
}

/// Is `slot` just the template's suggested desk (so a taken one may be replaced)?
fn desk_is_default(blueprint: &AgentBlueprint, slot: &str) -> bool {
    blueprint.avatar_config.desk_slot.as_deref() == Some(slot)
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Checks the identity and limits of a blueprint.
pub fn validate_blueprint(b: &AgentBlueprint) -> Result<(), ErrorInfo> {
    if b.name.trim().is_empty() || b.name.len() > 40 {
        return Err(ErrorInfo::invalid("the name must be 1 to 40 characters"));
    }
    if !valid_role_key(&b.role_key) {
        return Err(ErrorInfo::invalid(format!(
            "`{}` is not a role key: use capitals, digits and _ (e.g. SECURITY_AUDITOR)",
            b.role_key
        )));
    }
    if b.title.trim().is_empty() {
        return Err(ErrorInfo::invalid("the job title is empty"));
    }
    if b.llm_config.primary_model.trim().is_empty() {
        return Err(ErrorInfo::invalid("choose a primary model"));
    }
    if !(0.0..=2.0).contains(&b.llm_config.temperature) {
        return Err(ErrorInfo::invalid("temperature is between 0 and 2"));
    }
    if b.llm_config.max_tokens_per_turn < 256 {
        return Err(ErrorInfo::invalid("allow at least 256 tokens per turn"));
    }
    if b.llm_config.task_spend_cap_usd.is_some_and(|c| c <= 0.0) {
        return Err(ErrorInfo::invalid("the per-task cap must be more than $0"));
    }
    for r in &b.collaboration_topology.hands_off_to {
        if r.condition.trim().is_empty() || r.target_role.trim().is_empty() {
            return Err(ErrorInfo::invalid(
                "every route needs a condition and a target",
            ));
        }
    }
    for g in b
        .capabilities_and_sandbox
        .writable_paths
        .iter()
        .chain(&b.capabilities_and_sandbox.read_only_paths)
    {
        if globset::Glob::new(g).is_err() || g.contains("..") {
            return Err(ErrorInfo::invalid(format!(
                "`{g}` is not a valid path pattern"
            )));
        }
    }
    Ok(())
}

/// A fractional rank strictly between `lo` and `hi` (drag to reprioritise, plan §3.2).
pub fn rank_between(lo: Option<&str>, hi: Option<&str>) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let val = |c: u8| DIGITS.iter().position(|d| *d == c).unwrap_or(0) as i32;
    let lo = lo.unwrap_or("").as_bytes();
    let hi = hi.map(str::as_bytes);
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        let a = lo.get(i).map_or(0, |c| val(*c));
        let b = match hi {
            Some(h) => h.get(i).map_or(36, |c| val(*c)),
            None => 36,
        };
        if b - a > 1 {
            out.push(DIGITS[((a + b) / 2) as usize]);
            break;
        }
        out.push(DIGITS[a as usize]);
        i += 1;
        if i > 64 {
            out.push(b'i');
            break;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| "i".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_fall_between_neighbours() {
        let a = "a00000101".to_owned();
        let b = "a00000102".to_owned();
        let mid = rank_between(Some(&a), Some(&b));
        assert!(a < mid && mid < b, "{a} < {mid} < {b}");
        let first = rank_between(None, Some(&a));
        assert!(first < a);
        let last = rank_between(Some(&b), None);
        assert!(last > b);
        let mut lo = a.clone();
        for _ in 0..30 {
            let m = rank_between(Some(&lo), Some(&b));
            assert!(lo < m && m < b);
            lo = m;
        }
    }

    #[test]
    fn blueprints_are_validated() {
        let mut b = office_protocol::samples::blueprint();
        assert!(validate_blueprint(&b).is_ok());
        b.role_key = "front end".into();
        assert!(validate_blueprint(&b).is_err());
        let mut b = office_protocol::samples::blueprint();
        b.capabilities_and_sandbox.writable_paths = vec!["../**".into()];
        assert!(validate_blueprint(&b).is_err());
    }
}
