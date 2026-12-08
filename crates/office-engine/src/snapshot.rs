//! Office snapshots for clients (`OfficeSnapshot`) and the live budget.

use office_db::{
    config as db_config, decisions as db_decisions, events as db_events, money as db_money,
    projects as db_projects, wiki as db_wiki,
};
use office_protocol::*;

use crate::runtime::ProjectState;
use crate::{Engine, floor};

/// Readers per document in a snapshot: the Library lists eight.
const READERS_PER_DOC: u32 = 8;
/// Reader records in a snapshot in all (`LIMITS.docReads` in the client's `src/data/state.ts`).
const READERS_IN_ALL: u32 = 400;

impl Engine {
    /// Top-bar budget state (plan §1.3).
    pub(crate) fn budget_state(state: &ProjectState) -> BudgetState {
        match state.project.status {
            ProjectStatus::Draft => return BudgetState::Draft,
            ProjectStatus::Completed => return BudgetState::Done,
            _ => {}
        }
        if state.frozen.is_some() {
            BudgetState::Frozen
        } else if state.gate_pending() {
            BudgetState::Gate
        } else if state.project.budget_limit_usd > 0.0
            && state.project.spent_usd
                >= state.project.budget_limit_usd * state.settings.warn_fraction
        {
            BudgetState::Warning
        } else {
            BudgetState::Live
        }
    }

    /// The live budget with breakdowns and Sam's projection.
    pub(crate) async fn budget_snapshot(&self, state: &ProjectState) -> BudgetSnapshot {
        let now = self.now();
        let pid = state.project.id.clone();
        let since_window = now - office_scrum::projection::BURN_WINDOW_MS;
        let midnight = crate::ops::local_midnight_ms();
        let result = self
            .db
            .read(move |c| {
                Ok((
                    db_money::by_agent(c, &pid)?,
                    db_money::by_model(c, &pid)?,
                    db_money::spent_since(c, &pid, midnight)?,
                    db_money::since(c, &pid, since_window)?,
                ))
            })
            .await;
        let (agent_breakdown, model_breakdown, spent_today, window) = result.unwrap_or_default();
        let tasks = state.tasks_vec();
        let projection = office_scrum::projection(
            &window,
            &tasks,
            state.project.spent_usd,
            state.project.budget_limit_usd,
            state.settings.warn_fraction,
            now,
        );
        BudgetSnapshot {
            project_id: state.project.id.clone(),
            limit_usd: state.project.budget_limit_usd,
            spent_usd: state.project.spent_usd,
            daily_cap_usd: state.settings.budget_daily_usd,
            spent_today_usd: spent_today,
            warn_fraction: state.settings.warn_fraction,
            state: Self::budget_state(state),
            burn_per_hour_usd: office_scrum::burn_per_hour(&window, now),
            agent_breakdown,
            model_breakdown,
            projection: Some(projection),
        }
    }

    /// Everything a client needs to draw the office (sent on connect and after large gaps).
    pub async fn snapshot(&self, project_id: Option<&str>) -> Result<OfficeSnapshot, ErrorInfo> {
        let last_seq = self
            .db
            .read(db_events::max_seq)
            .await
            .map_err(ErrorInfo::from)?;
        let projects = self
            .db
            .read(db_projects::summaries)
            .await
            .map_err(ErrorInfo::from)?;
        let providers = self
            .db
            .read(db_config::providers)
            .await
            .map_err(ErrorInfo::from)?;
        let pid = project_id
            .map(str::to_owned)
            .or_else(|| self.active_project());
        let mut snapshot = OfficeSnapshot {
            last_seq,
            projects,
            project: None,
            settings: None,
            agents: Vec::new(),
            tasks: Vec::new(),
            dependencies: Vec::new(),
            budget: None,
            alerts: Vec::new(),
            approvals: Vec::new(),
            leases: Vec::new(),
            docs: Vec::new(),
            doc_readers: Vec::new(),
            activity: Vec::new(),
            layout: floor::layout(0),
            sandbox: self.sandbox_info(),
            providers,
            running: true,
            // The daemon's event bus holds the live streams; it adds them on the way out.
            streams: None,
        };
        let Some(pid) = pid else {
            return Ok(snapshot);
        };
        let p2 = pid.clone();
        let (alerts, approvals, docs, doc_readers, activity_events) = self
            .db
            .read(move |c| {
                Ok((
                    db_decisions::open_alerts(c, &p2)?,
                    db_decisions::pending_approvals(c, &p2)?,
                    db_wiki::docs(c, &p2)?,
                    db_wiki::project_readers(c, &p2, READERS_PER_DOC, READERS_IN_ALL)?,
                    db_events::latest(c, &p2, &["ActivityLogged"], 40)?,
                ))
            })
            .await
            .map_err(ErrorInfo::from)?;
        snapshot.alerts = alerts;
        snapshot.approvals = approvals;
        snapshot.docs = docs;
        snapshot.doc_readers = doc_readers;
        snapshot.activity = activity_events
            .iter()
            .filter_map(|e| serde_json::from_str::<ServerEvent>(&e.payload_json).ok())
            .filter_map(|e| match e {
                ServerEvent::ActivityLogged { activity } => Some(activity),
                _ => None,
            })
            .collect();
        match self.runtime(&pid) {
            Ok(rt) => {
                let state = rt.state.lock().await;
                snapshot.project = Some(state.project.clone());
                snapshot.settings = Some(state.settings.clone());
                snapshot.agents = state.agents_vec();
                snapshot.tasks = state.tasks_vec();
                snapshot.dependencies = snapshot
                    .tasks
                    .iter()
                    .flat_map(|t| {
                        t.depends_on.iter().map(|d| Dependency {
                            task_id: t.id.clone(),
                            depends_on_task_id: d.clone(),
                        })
                    })
                    .collect();
                snapshot.layout = floor::layout_for(&snapshot.agents);
                snapshot.running = state.project.status == ProjectStatus::Active
                    && state.running
                    && state.frozen.is_none()
                    && !state.disk_low;
                snapshot.budget = Some(self.budget_snapshot(&state).await);
                snapshot.leases = rt.leases.held();
            }
            Err(_) => {
                // An archived or delivered project: read it from the database.
                let p2 = pid.clone();
                let (project, settings, agents, tasks, deps) = self
                    .db
                    .read(move |c| {
                        Ok((
                            db_projects::get(c, &p2)?,
                            db_projects::get_settings(c, &p2)?,
                            office_db::agents::list_active(c, &p2)?,
                            office_db::tasks::list(c, &p2)?,
                            office_db::tasks::dependencies(c, &p2)?,
                        ))
                    })
                    .await
                    .map_err(ErrorInfo::from)?;
                snapshot.layout = floor::layout_for(&agents);
                snapshot.running = false;
                snapshot.project = Some(project);
                snapshot.settings = Some(settings);
                snapshot.agents = agents;
                snapshot.tasks = tasks;
                snapshot.dependencies = deps;
            }
        }
        Ok(snapshot)
    }
}
