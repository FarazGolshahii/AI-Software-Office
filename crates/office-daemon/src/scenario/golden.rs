//! The golden scenario (plan P0.6, Appendix D): the design's story played by the engine's
//! director from timed beats, each checkpoint checked against the fixture.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{Context, anyhow};
use office_engine::director::{Director, HandoffExtras, ScriptSpend, ScriptTask};
use office_engine::{EngineConfig, Templates};
use office_protocol::*;
use office_scrum::AlertSpec;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Home, Report, RunOptions, hold, parse_clock, start_daemon};
use crate::daemon::{Daemon, Tune};

#[derive(Debug, Clone, Deserialize)]
pub struct Golden {
    pub id: String,
    pub project: GoldenProject,
    pub team: Vec<Member>,
    pub tasks: Vec<GoldenTask>,
    pub checkpoints: BTreeMap<String, Value>,
    pub branches: BTreeMap<String, Value>,
    #[serde(default)]
    pub beats: Vec<Beat>,
    #[serde(default)]
    pub branch_beats: BTreeMap<String, Vec<Beat>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GoldenProject {
    pub name: String,
    pub slug: String,
    pub budget_limit_usd: f64,
    #[serde(default)]
    pub budget_daily_usd: Option<f64>,
    pub gates: GateSettings,
    pub brief: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub title: String,
    pub role: String,
    pub tint: String,
    pub desk: String,
    pub primary_model: String,
    #[serde(default)]
    pub fallback_model: Option<String>,
    pub joined: String,
    #[serde(default)]
    pub task_spend_cap_usd: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GoldenTask {
    pub seq: u32,
    #[serde(default)]
    pub kind: Option<String>,
    pub title: String,
    pub role: String,
    pub phase: Phase,
    pub priority: u8,
    pub depends_on: Vec<u32>,
    #[serde(default)]
    pub acceptance_criteria: Vec<Criterion2>,
    #[serde(default)]
    pub note: Option<String>,
    /// The team member whose queue the task sits in from the start (`null`: anyone of the role).
    #[serde(default)]
    pub owner: Option<String>,
}

/// `{ "text": …, "status": "done" | "doing" | "todo" }`.
#[derive(Debug, Clone, Deserialize)]
pub struct Criterion2 {
    pub text: String,
    pub status: String,
}

impl Criterion2 {
    fn pair(&self) -> (String, CriterionStatus) {
        let status = match self.status.to_ascii_lowercase().as_str() {
            "done" => CriterionStatus::Done,
            "doing" => CriterionStatus::Doing,
            _ => CriterionStatus::Todo,
        };
        (self.text.clone(), status)
    }
}

/// One timed step of the story.
#[derive(Debug, Clone, Deserialize)]
pub struct Beat {
    /// Scenario clock, `HH:MM[:SS]`.
    pub t: String,
    #[serde(flatten)]
    pub action: Action,
}

/// What a beat does. Agents are named by their fixture id (`nora`, `kai`, …).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    /// Creates the draft project with the kickoff team.
    Create,
    Start,
    /// Inserts the fixture's tasks (`TSK-102` … `TSK-118`, the gate included).
    Plan,
    Hire {
        agent: String,
    },
    Bench {
        agent: String,
    },
    Unbench {
        agent: String,
    },
    /// A prompt edit that appends one rule (a new revision).
    EditPrompt {
        agent: String,
        rule: String,
        #[serde(default)]
        note: String,
    },
    Task {
        task: u32,
        status: TaskStatus,
        #[serde(default)]
        agent: Option<String>,
        #[serde(default)]
        unassign: bool,
        #[serde(default)]
        holder: Option<String>,
        #[serde(default)]
        rework: Option<u32>,
        #[serde(default)]
        reason: Option<String>,
    },
    State {
        agent: String,
        state: AgentState,
        #[serde(default)]
        bubble: Option<String>,
        #[serde(default)]
        task: Option<u32>,
        #[serde(default)]
        clear_task: bool,
        #[serde(default)]
        frozen: Option<FrozenReason>,
    },
    Spend {
        agent: String,
        #[serde(default)]
        task: Option<u32>,
        #[serde(default)]
        model: Option<String>,
        usd: f64,
        #[serde(default, rename = "in")]
        prompt: Option<u64>,
        #[serde(default)]
        cached: Option<u64>,
        #[serde(default)]
        out: Option<u64>,
        #[serde(default)]
        fallback: bool,
        #[serde(default)]
        purpose: Option<LedgerPurpose>,
    },
    Progress {
        task: u32,
        steps: Vec<String>,
        current: u32,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        criteria: Option<Vec<Criterion2>>,
    },
    Doc {
        #[serde(default)]
        agent: Option<String>,
        path: String,
        title: String,
        group: WikiGroup,
        #[serde(default)]
        pinned: bool,
        rev: String,
        #[serde(default)]
        note: String,
        #[serde(default)]
        status: Option<DocStatusKind>,
        #[serde(default)]
        status_text: Option<String>,
        content: String,
    },
    DocStatus {
        path: String,
        status: DocStatusKind,
        #[serde(default)]
        status_text: String,
    },
    /// An agent reads a library document into its context ("Read into context").
    Read {
        agent: String,
        path: String,
        reason: String,
    },
    Handoff {
        task: u32,
        from: String,
        #[serde(default)]
        to: Option<String>,
        handoff_type: String,
        #[serde(default = "completed")]
        condition: String,
        summary: String,
        #[serde(default)]
        defect: Option<DefectReport>,
        /// What the sender ran (the Complete artboard's verification).
        #[serde(default)]
        evidence: Option<VerificationEvidence>,
        /// Left for whoever comes next (the Complete artboard's open questions).
        #[serde(default)]
        questions: Vec<String>,
        /// User stories in the analyst's plan.
        #[serde(default)]
        stories: Option<u32>,
        #[serde(default)]
        inbox: Option<u32>,
    },
    /// The task's files go on its branch (`null`: as a document beat left them in the
    /// worktree); they land when the task is done.
    Commit {
        task: u32,
        files: BTreeMap<String, Option<String>>,
        #[serde(default)]
        summary: String,
    },
    Walk {
        agent: String,
        #[serde(default)]
        to: Option<String>,
        label: String,
        #[serde(default)]
        handoff_type: Option<String>,
    },
    Consult {
        from: String,
        to: String,
        #[serde(default)]
        task: Option<u32>,
        question: String,
        answer: String,
        usd: f64,
        model: String,
    },
    Stream {
        agent: String,
        #[serde(default)]
        task: Option<u32>,
        stream: StreamType,
        #[serde(default)]
        path: Option<String>,
        text: String,
    },
    Alert {
        severity: AlertSeverity,
        #[serde(rename = "type")]
        kind: String,
        title: String,
        #[serde(default)]
        message: String,
        #[serde(default)]
        agent: Option<String>,
        #[serde(default)]
        task: Option<u32>,
        #[serde(default)]
        details: Option<Value>,
        #[serde(default)]
        key: Option<String>,
        #[serde(default)]
        actions: Vec<ButtonSpec>,
    },
    Approval {
        kind: ApprovalKind,
        agent: String,
        #[serde(default)]
        task: Option<u32>,
        command: String,
        title: String,
    },
    /// Answers every pending approval of a kind, as the CEO.
    Answer {
        kind: ApprovalKind,
        decision: ApprovalDecision,
        #[serde(default)]
        text: Option<String>,
    },
    Resolve {
        #[serde(rename = "type")]
        kind: String,
    },
    ResolveAll,
    ApproveGate {
        task: u32,
        #[serde(default)]
        note: Option<String>,
        #[serde(default)]
        doc: Option<String>,
    },
    Tap {
        agent: String,
        #[serde(default)]
        directive: Option<String>,
    },
    Resume {
        agent: String,
        #[serde(default)]
        directive: Option<String>,
        scope: DirectiveScope,
    },
    Activity {
        who: String,
        text: String,
        #[serde(default)]
        task: Option<u32>,
    },
    Decide {
        text: String,
    },
    Sandbox {
        busy: u32,
    },
    /// Workers reach their step boundary under a freeze.
    Settle,
    Checkpoint {
        name: String,
    },
}

/// A button on a scripted alert; `agent` and `task` become the real ids in its payload.
#[derive(Debug, Clone, Deserialize)]
pub struct ButtonSpec {
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub task: Option<u32>,
    #[serde(default)]
    pub role: Option<String>,
}

fn completed() -> String {
    "COMPLETED".into()
}

impl Action {
    fn label(&self) -> String {
        format!("{self:?}").chars().take(90).collect()
    }
}

impl Golden {
    /// Branch names (`happy`, `runaway`).
    pub fn branch_names(&self) -> Vec<String> {
        self.branches
            .iter()
            .filter(|(k, v)| !k.starts_with('$') && v.is_array())
            .map(|(k, _)| k.clone())
            .collect()
    }

    fn member(&self, id: &str) -> anyhow::Result<&Member> {
        self.team
            .iter()
            .find(|m| m.id == id)
            .ok_or_else(|| anyhow!("no team member `{id}` in the fixture"))
    }

    /// An agent's name from its fixture id (or the text itself: `user`, `sam`, `budget`).
    fn name(&self, id: &str) -> String {
        self.team
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| id.to_owned())
    }

    fn blueprint(&self, m: &Member, templates: &Templates) -> anyhow::Result<AgentBlueprint> {
        let mut bp = templates
            .role(&m.role)
            .map_err(|e| anyhow!("{e}"))?
            .blueprint;
        bp.name = m.name.clone();
        bp.title = m.title.clone();
        bp.role_key = m.role.clone();
        bp.avatar_config.badge_color = m.tint.clone();
        bp.avatar_config.desk_slot = Some(m.desk.clone());
        bp.llm_config.primary_model = m.primary_model.clone();
        bp.llm_config.fallback_model = m.fallback_model.clone();
        if m.task_spend_cap_usd.is_some() {
            bp.llm_config.task_spend_cap_usd = m.task_spend_cap_usd;
        }
        Ok(bp)
    }
}

/// Today's local midnight: the scenario's clock times are today's.
fn local_midnight_ms() -> i64 {
    use chrono::{Local, TimeZone};
    let today = Local::now().date_naive();
    today
        .and_hms_opt(0, 0, 0)
        .and_then(|m| Local.from_local_datetime(&m).earliest())
        .map(|m| m.timestamp_millis())
        .unwrap_or_else(|| now_ms() - now_ms() % 86_400_000)
}

struct Player<'a> {
    golden: &'a Golden,
    daemon: Daemon,
    templates: Templates,
    workspace: std::path::PathBuf,
    director: Option<Director>,
    project_id: Option<String>,
    events: Arc<Mutex<Vec<Arc<Envelope>>>>,
    report: Report,
}

/// Plays one branch and returns its report.
pub async fn run(golden: &Golden, branch: &str, opts: &RunOptions) -> anyhow::Result<Report> {
    let mut beats = golden.beats.clone();
    beats.extend(
        golden
            .branch_beats
            .get(branch)
            .ok_or_else(|| anyhow!("the fixture has no `{branch}` branch"))?
            .iter()
            .cloned(),
    );
    let home = Home::new(opts.home.as_deref(), &format!("{}-{branch}", golden.id))?;
    let tune: Tune = Arc::new(|c: &mut EngineConfig| {
        c.autopilot = false;
        c.walk_ms_per_tile = 0;
    });
    let daemon = start_daemon(&home, opts, Some(tune), None).await?;
    let events: Arc<Mutex<Vec<Arc<Envelope>>>> = Arc::default();
    {
        let mut rx = daemon.bus.subscribe();
        let sink = events.clone();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(e) => sink.lock().map(|mut v| v.push(e)).unwrap_or(()),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
    let mut player = Player {
        golden,
        templates: Templates::new(&home.data.home),
        workspace: home.workspace("task-saas"),
        daemon,
        director: None,
        project_id: None,
        events,
        report: Report::new(format!("Golden scenario `{}` · branch {branch}", golden.id)),
    };
    let epoch = local_midnight_ms();
    let started = Instant::now();
    let mut last: Option<i64> = None;
    let mut held = false;
    for beat in &beats {
        let t = parse_clock(&beat.t)?;
        if let Some(prev) = last {
            let wait = opts.speed.real((t - prev) as f64);
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
        last = Some(t);
        player.daemon.engine.set_clock(epoch + t * 1000);
        player
            .apply(&beat.action)
            .await
            .with_context(|| format!("beat at {}: {}", beat.t, beat.action.label()))?;
        if let Action::Checkpoint { name } = &beat.action {
            player.daemon.bus.flush().await;
            player.verify(name).await;
            if opts.stop_at.as_deref() == Some(name.as_str()) {
                hold(&player.daemon, &format!("Stopped at checkpoint `{name}`")).await;
                held = true;
                break;
            }
        }
    }
    player.report.note(format!(
        "{} beats in {} ms at {:?}; {} events on the wire",
        beats.len(),
        started.elapsed().as_millis(),
        opts.speed,
        player.events.lock().map(|e| e.len()).unwrap_or(0)
    ));
    if opts.serve && !held {
        hold(&player.daemon, "The scenario finished").await;
    }
    let Player { daemon, report, .. } = player;
    daemon.shutdown().await;
    Ok(report)
}

impl Player<'_> {
    fn director(&self) -> anyhow::Result<&Director> {
        self.director
            .as_ref()
            .ok_or_else(|| anyhow!("the project does not exist yet (`create` first)"))
    }

    fn pid(&self) -> anyhow::Result<String> {
        self.project_id
            .clone()
            .ok_or_else(|| anyhow!("the project does not exist yet (`create` first)"))
    }

    async fn cmd(&self, command: ClientCommand) -> anyhow::Result<Option<CommandResult>> {
        self.daemon
            .engine
            .handle(command, "user")
            .await
            .map_err(|e| anyhow!("{e}"))
    }

    async fn agent_id(&self, id: &str) -> anyhow::Result<String> {
        self.director()?
            .agent_id(&self.golden.name(id))
            .await
            .map_err(|e| anyhow!("{e}"))
    }

    async fn apply(&mut self, action: &Action) -> anyhow::Result<()> {
        let g = self.golden;
        let e = |err: ErrorInfo| anyhow!("{err}");
        match action {
            Action::Create => self.create().await?,
            Action::Start => {
                self.cmd(ClientCommand::StartProject {
                    project_id: self.pid()?,
                    brief: None,
                    budget_limit_usd: None,
                    budget_daily_usd: None,
                    gates: None,
                    attachments: Vec::new(),
                })
                .await?;
            }
            Action::Plan => {
                let d = self.director()?;
                let existing: Vec<u32> = d
                    .with_state(|s| s.tasks.values().map(|t| t.seq).collect())
                    .await
                    .map_err(e)?;
                let tasks: Vec<ScriptTask> = g
                    .tasks
                    .iter()
                    .filter(|t| !existing.contains(&t.seq))
                    .map(|t| ScriptTask {
                        seq: t.seq,
                        kind: if t.kind.as_deref() == Some("GATE") {
                            TaskKind::Gate
                        } else {
                            TaskKind::Work
                        },
                        title: t.title.clone(),
                        description: t.note.clone().unwrap_or_default(),
                        role: t.role.clone(),
                        phase: t.phase,
                        priority: t.priority,
                        depends_on: t.depends_on.clone(),
                        acceptance_criteria: t
                            .acceptance_criteria
                            .iter()
                            .map(Criterion2::pair)
                            .collect(),
                    })
                    .collect();
                d.insert_tasks(tasks).await.map_err(e)?;
                // Each task waits in its owner's queue (the Kanban artboard's "Ravi · Backend ·
                // Queued"); owners hired later take theirs when they arrive.
                for t in g.tasks.iter().filter(|t| !existing.contains(&t.seq)) {
                    if let Some(owner) = &t.owner
                        && d.agent_id(&g.name(owner)).await.is_ok()
                    {
                        d.assign(t.seq, &g.name(owner)).await.map_err(e)?;
                    }
                }
            }
            Action::Hire { agent } => {
                let m = g.member(agent)?;
                let bp = g.blueprint(m, &self.templates)?;
                self.cmd(ClientCommand::HireAgent {
                    project_id: Some(self.pid()?),
                    blueprint: bp,
                    desk_slot: Some(m.desk.clone()),
                })
                .await?;
                // Their tasks, planned before they arrived, wait in their queue.
                if let Some(d) = &self.director {
                    let free: Vec<u32> = d
                        .with_state(|s| {
                            s.tasks
                                .values()
                                .filter(|t| {
                                    t.status != TaskStatus::Done && t.assigned_agent_id.is_none()
                                })
                                .map(|t| t.seq)
                                .collect()
                        })
                        .await
                        .map_err(e)?;
                    for t in g.tasks.iter().filter(|t| {
                        t.owner.as_deref() == Some(agent.as_str()) && free.contains(&t.seq)
                    }) {
                        d.assign(t.seq, &m.name).await.map_err(e)?;
                    }
                }
            }
            Action::Bench { agent } => {
                let agent_id = self.agent_id(agent).await?;
                self.cmd(ClientCommand::FireOrFreezeAgent {
                    agent_id,
                    action: AgentAction::Freeze,
                })
                .await?;
            }
            Action::Unbench { agent } => {
                let agent_id = self.agent_id(agent).await?;
                self.cmd(ClientCommand::FireOrFreezeAgent {
                    agent_id,
                    action: AgentAction::Resume,
                })
                .await?;
            }
            Action::EditPrompt { agent, rule, note } => {
                let agent_id = self.agent_id(agent).await?;
                let mut bp = self
                    .director()?
                    .with_state(|s| s.blueprints.get(&agent_id).cloned())
                    .await
                    .map_err(e)?
                    .ok_or_else(|| anyhow!("{agent} has no blueprint"))?;
                let rules = &mut bp.user_authored_prompt.constraints_and_rules;
                if !rules.trim().is_empty() {
                    rules.push('\n');
                }
                rules.push_str(rule);
                self.cmd(ClientCommand::UpdateAgentBlueprint {
                    agent_id,
                    blueprint: bp,
                    note: note.clone(),
                })
                .await?;
            }
            Action::Task {
                task,
                status,
                agent,
                unassign,
                holder,
                rework,
                reason,
            } => {
                let d = self.director()?;
                if let Some(r) = rework {
                    d.set_rework(*task, *r).await.map_err(e)?;
                }
                let name = agent.as_deref().map(|a| g.name(a));
                let assign = if *unassign {
                    Some(None)
                } else {
                    name.as_deref().map(Some)
                };
                d.move_task(
                    *task,
                    *status,
                    assign,
                    holder.as_deref(),
                    reason.as_deref().unwrap_or("scenario"),
                )
                .await
                .map_err(e)?;
            }
            Action::State {
                agent,
                state,
                bubble,
                task,
                clear_task,
                frozen,
            } => {
                let task = if *clear_task {
                    Some(None)
                } else {
                    task.map(Some)
                };
                self.director()?
                    .agent_state(&g.name(agent), *state, bubble.clone(), *frozen, task)
                    .await
                    .map_err(e)?;
            }
            Action::Spend {
                agent,
                task,
                model,
                usd,
                prompt,
                cached,
                out,
                fallback,
                purpose,
            } => {
                let model = match model {
                    Some(m) => m.clone(),
                    None => g.member(agent)?.primary_model.clone(),
                };
                // Token counts the design does not give are estimated from the cost.
                let prompt_tokens = prompt.unwrap_or(((usd * 160_000.0) as u64).max(600));
                let completion_tokens = out.unwrap_or(prompt_tokens / 12);
                self.director()?
                    .spend(ScriptSpend {
                        agent: g.name(agent),
                        task: *task,
                        model,
                        usd: *usd,
                        prompt_tokens,
                        cached_tokens: cached.unwrap_or(0),
                        completion_tokens,
                        fallback: *fallback,
                        purpose: purpose.unwrap_or(LedgerPurpose::Turn),
                        at: None,
                    })
                    .await
                    .map_err(e)?;
            }
            Action::Progress {
                task,
                steps,
                current,
                label,
                criteria,
            } => {
                let criteria = criteria
                    .as_ref()
                    .map(|c| c.iter().map(Criterion2::pair).collect());
                self.director()?
                    .progress(*task, steps.clone(), *current, label.clone(), criteria)
                    .await
                    .map_err(e)?;
            }
            Action::Doc {
                agent,
                path,
                title,
                group,
                pinned,
                rev,
                note,
                status,
                status_text,
                content,
            } => {
                let author = agent.as_deref().map(|a| g.name(a));
                let status = status.map(|s| (s, status_text.clone().unwrap_or_default()));
                self.director()?
                    .doc(
                        author.as_deref(),
                        path,
                        title,
                        *group,
                        *pinned,
                        rev,
                        note,
                        status,
                        content,
                    )
                    .await
                    .map_err(e)?;
            }
            Action::DocStatus {
                path,
                status,
                status_text,
            } => {
                self.director()?
                    .doc_status(path, *status, status_text)
                    .await
                    .map_err(e)?;
            }
            Action::Read {
                agent,
                path,
                reason,
            } => {
                self.director()?
                    .read(&g.name(agent), path, reason)
                    .await
                    .map_err(e)?;
            }
            Action::Handoff {
                task,
                from,
                to,
                handoff_type,
                condition,
                summary,
                defect,
                evidence,
                questions,
                stories,
                inbox,
            } => {
                let to = to.as_deref().map(|t| g.name(t));
                let extras = HandoffExtras {
                    defect: defect.clone(),
                    evidence: evidence.clone(),
                    questions: questions.clone(),
                    stories: *stories,
                };
                self.director()?
                    .handoff(
                        *task,
                        &g.name(from),
                        to.as_deref(),
                        handoff_type,
                        condition,
                        summary,
                        extras,
                        *inbox,
                    )
                    .await
                    .map_err(e)?;
            }
            Action::Commit {
                task,
                files,
                summary,
            } => {
                let files: Vec<(String, Option<String>)> =
                    files.iter().map(|(p, c)| (p.clone(), c.clone())).collect();
                self.director()?
                    .commit(*task, &files, summary)
                    .await
                    .map_err(e)?;
            }
            Action::Walk {
                agent,
                to,
                label,
                handoff_type,
            } => {
                let to = to.as_deref().map(|t| g.name(t));
                self.director()?
                    .walk(
                        &g.name(agent),
                        to.as_deref(),
                        label,
                        handoff_type.as_deref(),
                    )
                    .await
                    .map_err(e)?;
            }
            Action::Consult {
                from,
                to,
                task,
                question,
                answer,
                usd,
                model,
            } => {
                self.director()?
                    .consult(
                        &g.name(from),
                        &g.name(to),
                        *task,
                        question,
                        answer,
                        *usd,
                        model,
                    )
                    .await
                    .map_err(e)?;
            }
            Action::Stream {
                agent,
                task,
                stream,
                path,
                text,
            } => {
                self.director()?
                    .stream(&g.name(agent), *task, *stream, path.as_deref(), text)
                    .await
                    .map_err(e)?;
            }
            Action::Alert {
                severity,
                kind,
                title,
                message,
                agent,
                task,
                details,
                key,
                actions,
            } => {
                let d = self.director()?;
                let agent_id = match agent {
                    Some(a) => Some(self.agent_id(a).await?),
                    None => None,
                };
                let task_id = match task {
                    Some(t) => Some(d.task_id(*t).await.map_err(e)?),
                    None => None,
                };
                let key = key.clone().unwrap_or_else(|| match (&task_id, &agent_id) {
                    (Some(t), _) => format!("{kind}:{t}"),
                    (None, Some(a)) => format!("{kind}:{a}"),
                    _ => kind.clone(),
                });
                let mut spec =
                    AlertSpec::new(*severity, kind, key).titled(title.clone(), message.clone());
                if let Some(a) = agent_id {
                    spec = spec.agent(a);
                }
                if let Some(t) = task_id {
                    spec = spec.task(t);
                }
                if let Some(dt) = details {
                    // A `from` naming a team member becomes their agent id, as in the engine's
                    // own alerts (the failure loop's reviewer).
                    let mut dt = dt.clone();
                    if let Some(who) = dt.get("from").and_then(Value::as_str).map(str::to_owned)
                        && g.member(&who).is_ok()
                    {
                        dt["from"] = json!(self.agent_id(&who).await?);
                    }
                    spec = spec.details(dt);
                }
                for b in actions {
                    let mut payload = serde_json::Map::new();
                    if let Some(a) = &b.agent {
                        payload.insert("agent_id".into(), json!(self.agent_id(a).await?));
                    }
                    if let Some(t) = b.task {
                        payload.insert("task_id".into(), json!(d.task_id(t).await.map_err(e)?));
                    }
                    if let Some(r) = &b.role {
                        payload.insert("role".into(), json!(r));
                    }
                    spec = spec.action(
                        &b.kind,
                        b.label.clone(),
                        (!payload.is_empty()).then_some(Value::Object(payload)),
                    );
                }
                d.alert(spec).await;
            }
            Action::Approval {
                kind,
                agent,
                task,
                command,
                title,
            } => {
                let role = g.member(agent)?.role.clone();
                self.director()?
                    .approval(
                        *kind,
                        &g.name(agent),
                        *task,
                        json!({ "command": command, "role": role, "pattern": command }),
                        title,
                        command,
                    )
                    .await
                    .map_err(e)?;
            }
            Action::Answer {
                kind,
                decision,
                text,
            } => {
                let pid = self.pid()?;
                let pending = self
                    .daemon
                    .engine
                    .db
                    .read(move |c| office_db::decisions::pending_approvals(c, &pid))
                    .await
                    .map_err(|e| anyhow!("{e}"))?;
                for a in pending.into_iter().filter(|a| a.kind == *kind) {
                    self.cmd(ClientCommand::ResolveApproval {
                        approval_id: a.id,
                        decision: *decision,
                        text: text.clone(),
                    })
                    .await?;
                }
            }
            Action::Resolve { kind } => self.director()?.resolve_alerts(kind).await,
            Action::ResolveAll => self.director()?.resolve_all_alerts().await,
            Action::ApproveGate { task, note, doc } => {
                let task_id = self.director()?.task_id(*task).await.map_err(e)?;
                self.cmd(ClientCommand::ApproveGate {
                    task_id,
                    approved: true,
                    feedback: note.clone(),
                    append_to_doc: doc.clone(),
                })
                .await?;
            }
            Action::Tap { agent, directive } => {
                let agent_id = self.agent_id(agent).await?;
                self.cmd(ClientCommand::InterruptAgent {
                    agent_id,
                    directive: directive.clone(),
                })
                .await?;
            }
            Action::Resume {
                agent,
                directive,
                scope,
            } => {
                let agent_id = self.agent_id(agent).await?;
                self.cmd(ClientCommand::ResumeAgent {
                    agent_id,
                    directive: directive.clone(),
                    scope: *scope,
                })
                .await?;
            }
            Action::Activity { who, text, task } => {
                self.director()?
                    .activity(&g.name(who), text, *task)
                    .await
                    .map_err(e)?;
            }
            Action::Decide { text } => self.director()?.decide(text).await,
            Action::Sandbox { busy } => self.director()?.sandbox(*busy),
            Action::Settle => self.director()?.settle_freeze().await.map_err(e)?,
            Action::Checkpoint { .. } => {}
        }
        Ok(())
    }

    async fn create(&mut self) -> anyhow::Result<()> {
        let g = self.golden;
        let members = g
            .team
            .iter()
            .filter(|m| m.joined == "template")
            .map(|m| g.blueprint(m, &self.templates))
            .collect::<anyhow::Result<Vec<_>>>()?;
        let preset = TeamPreset {
            format: TeamPreset::FORMAT.into(),
            version: 1,
            name: g.project.name.clone(),
            description: "The kickoff team of the golden scenario".into(),
            members,
        };
        let teams = self.templates.dir().join("teams");
        std::fs::create_dir_all(&teams)?;
        std::fs::write(
            teams.join(format!("{}.office-team.json", g.id)),
            serde_json::to_string_pretty(&preset)?,
        )?;
        std::fs::create_dir_all(&self.workspace)?;
        std::fs::write(
            self.workspace.join("README.md"),
            format!("# {}\n\n{}\n", g.project.name, g.project.brief),
        )?;
        let created = self
            .cmd(ClientCommand::CreateProject {
                name: g.project.name.clone(),
                workspace_path: self.workspace.display().to_string(),
                brief: g.project.brief.clone(),
                budget_limit_usd: g.project.budget_limit_usd,
                budget_daily_usd: g.project.budget_daily_usd,
                gates: Some(g.project.gates),
                team_preset: Some(g.id.clone()),
            })
            .await?;
        let Some(CommandResult::Created { id }) = created else {
            anyhow::bail!("the project was not created")
        };
        let director = Director::new(&self.daemon.engine, &id).map_err(|e| anyhow!("{e}"))?;
        director
            .set_slug(&g.project.slug)
            .await
            .map_err(|e| anyhow!("{e}"))?;
        self.project_id = Some(id);
        self.director = Some(director);
        Ok(())
    }

    /// Checks one checkpoint (plan Appendix D) against the live office.
    async fn verify(&mut self, name: &str) {
        let g = self.golden;
        let Some(cp) = g.checkpoints.get(name).cloned() else {
            self.report
                .check(name.to_owned(), false, "the fixture has no such checkpoint");
            return;
        };
        let snapshot = match self
            .daemon
            .engine
            .snapshot(self.project_id.as_deref())
            .await
        {
            Ok(s) => s,
            Err(err) => {
                self.report
                    .check(format!("{name} · snapshot"), false, err.to_string());
                return;
            }
        };
        let label = |what: &str| format!("{name} · {what}");
        let agent_named = |id: &str| {
            snapshot
                .agents
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(&g.name(id)))
                .cloned()
        };
        let money = |v: f64| format!("${v:.3}");

        // Top bar.
        if let Some(top) = cp.get("topbar") {
            let budget = snapshot.budget.clone();
            if let Some(want) = top.get("budget").and_then(Value::as_str) {
                let got = budget
                    .as_ref()
                    .map(|b| b.state.as_str().to_owned())
                    .unwrap_or_else(|| "none".into());
                self.report.check(
                    label("budget state"),
                    got.eq_ignore_ascii_case(want),
                    format!("{got} (want {})", want.to_ascii_uppercase()),
                );
            }
            if let Some(want) = top.get("spent_usd").and_then(Value::as_f64) {
                let got = budget.as_ref().map_or(0.0, |b| b.spent_usd);
                self.report.check(
                    label("spent"),
                    (got - want).abs() < 0.006,
                    format!("{} (want ${want:.2})", money(got)),
                );
            }
            if let Some(want) = top.get("burn_per_hour_usd").and_then(Value::as_f64) {
                let got = budget.as_ref().map_or(0.0, |b| b.burn_per_hour_usd);
                self.report.check(
                    label("burn per hour"),
                    (got - want).abs() < 0.006,
                    format!("{} (want ${want:.2})", money(got)),
                );
            }
            if let Some(want) = top.get("alerts").and_then(Value::as_u64) {
                let got = snapshot
                    .alerts
                    .iter()
                    .filter(|a| {
                        matches!(
                            a.severity,
                            AlertSeverity::Critical
                                | AlertSeverity::NeedsYou
                                | AlertSeverity::Warning
                        )
                    })
                    .count() as u64;
                let open: Vec<&str> = snapshot
                    .alerts
                    .iter()
                    .map(|a| a.alert_type.as_str())
                    .collect();
                self.report.check(
                    label("alerts that need you"),
                    got == want,
                    format!("{got} (want {want}) · open: {}", open.join(", ")),
                );
            }
            if let Some(want) = top.get("running").and_then(Value::as_bool) {
                self.report.check(
                    label("running"),
                    snapshot.running == want,
                    format!("{} (want {want})", snapshot.running),
                );
            }
        }

        // Counts.
        let work: Vec<&Task> = snapshot
            .tasks
            .iter()
            .filter(|t| t.kind == TaskKind::Work)
            .collect();
        if let Some(want) = cp.get("done_count").and_then(Value::as_u64) {
            let got = work.iter().filter(|t| t.status == TaskStatus::Done).count() as u64;
            self.report.check(
                label("tasks done"),
                got == want,
                format!("{got} of {} (want {want})", work.len()),
            );
        }
        if let Some(want) = cp.get("task_count").and_then(Value::as_u64) {
            self.report.check(
                label("tasks"),
                work.len() as u64 == want,
                format!("{} (want {want})", work.len()),
            );
        }

        // Agents.
        if let Some(agents) = cp.get("agents").and_then(Value::as_object) {
            let listed: Vec<String> = agents
                .keys()
                .filter(|k| *k != "*")
                .map(|k| g.name(k).to_ascii_lowercase())
                .collect();
            let mut bad = Vec::new();
            let mut seen = 0;
            for (id, want) in agents {
                let targets: Vec<Agent> = if id == "*" {
                    snapshot
                        .agents
                        .iter()
                        .filter(|a| {
                            a.role != SCRUM_MASTER && !listed.contains(&a.name.to_ascii_lowercase())
                        })
                        .cloned()
                        .collect()
                } else {
                    match agent_named(id) {
                        Some(a) => vec![a],
                        None => {
                            bad.push(format!("{} is not on the floor", g.name(id)));
                            continue;
                        }
                    }
                };
                let (state, reason) = match want {
                    Value::String(s) => (s.clone(), None),
                    other => (
                        other
                            .get("state")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        other
                            .get("reason")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    ),
                };
                for a in targets {
                    seen += 1;
                    let ok_state = a.state.as_str().eq_ignore_ascii_case(&state);
                    let ok_reason = reason
                        .as_deref()
                        .is_none_or(|r| a.frozen_reason.map(|f| f.as_str()) == Some(r));
                    if !(ok_state && ok_reason) {
                        bad.push(format!(
                            "{} is {}{} (want {state}{})",
                            a.name,
                            a.state,
                            a.frozen_reason.map(|f| format!("/{f}")).unwrap_or_default(),
                            reason.as_ref().map(|r| format!("/{r}")).unwrap_or_default()
                        ));
                    }
                }
            }
            self.report.check(
                label("agents"),
                bad.is_empty(),
                if bad.is_empty() {
                    format!("{seen} agents as drawn")
                } else {
                    bad.join("; ")
                },
            );
        }

        // Tasks.
        if let Some(tasks) = cp.get("tasks").and_then(Value::as_object) {
            let mut bad = Vec::new();
            for (seq, want) in tasks {
                let Some(t) = snapshot.tasks.iter().find(|t| t.seq.to_string() == *seq) else {
                    bad.push(format!("TSK-{seq} is missing"));
                    continue;
                };
                if let Some(status) = want.get("status").and_then(Value::as_str)
                    && !t.status.as_str().eq_ignore_ascii_case(status)
                {
                    bad.push(format!("TSK-{seq} is {} (want {status})", t.status));
                }
                if let Some(rework) = want.get("rework").and_then(Value::as_u64)
                    && u64::from(t.rework_count) != rework
                {
                    bad.push(format!(
                        "TSK-{seq} rework {} (want {rework})",
                        t.rework_count
                    ));
                }
            }
            self.report.check(
                label("board"),
                bad.is_empty(),
                if bad.is_empty() {
                    format!("{} tasks as drawn", tasks.len())
                } else {
                    bad.join("; ")
                },
            );
        }

        // Walk and consult on the wire.
        let events = self.events.lock().map(|e| e.clone()).unwrap_or_default();
        if let Some(walk) = cp.get("walk") {
            let from = walk
                .get("agent")
                .and_then(Value::as_str)
                .and_then(agent_named);
            let to = walk.get("to").and_then(Value::as_str).and_then(agent_named);
            let want_label = walk.get("label").and_then(Value::as_str).unwrap_or("");
            let found = events.iter().any(|e| match &e.event {
                ServerEvent::AgentWalkTriggered {
                    agent_id,
                    to_agent_id,
                    label: l,
                    ..
                } => {
                    from.as_ref().is_some_and(|f| &f.id == agent_id)
                        && to.as_ref().map(|t| &t.id) == to_agent_id.as_ref()
                        && l == want_label
                }
                _ => false,
            });
            self.report
                .check(label("handoff walk"), found, want_label.to_owned());
        }
        if let Some(c) = cp.get("consult") {
            let q = c.get("question").and_then(Value::as_str).unwrap_or("");
            let ans = c.get("answer").and_then(Value::as_str).unwrap_or("");
            let found = events.iter().any(|e| matches!(&e.event, ServerEvent::ConsultAnswered { consult } if consult.question == q && consult.answer.as_deref() == Some(ans)));
            self.report
                .check(label("consult"), found, format!("“{q}” → “{ans}”"));
        }

        // Library.
        if let Some(list) = cp.get("deliverables").and_then(Value::as_array) {
            let missing: Vec<String> = list
                .iter()
                .filter_map(|d| d.get("file").and_then(Value::as_str))
                .filter(|f| !snapshot.docs.iter().any(|doc| doc.path.ends_with(*f)))
                .map(str::to_owned)
                .collect();
            self.report.check(
                label("gate deliverables"),
                missing.is_empty(),
                if missing.is_empty() {
                    format!("{} in the library", list.len())
                } else {
                    format!("missing {}", missing.join(", "))
                },
            );
        }
        if let Some(list) = cp.get("library").and_then(Value::as_array) {
            let mut bad = Vec::new();
            for d in list {
                let path = d.get("path").and_then(Value::as_str).unwrap_or("");
                let Some(doc) = snapshot.docs.iter().find(|doc| doc.path == path) else {
                    bad.push(format!("{path} is missing"));
                    continue;
                };
                if let Some(v) = d.get("version").and_then(Value::as_str)
                    && doc.current_rev != v
                {
                    bad.push(format!("{path} is {} (want {v})", doc.current_rev));
                }
                if let Some(s) = d.get("status").and_then(Value::as_str)
                    && !doc.status_kind.as_str().eq_ignore_ascii_case(s)
                {
                    bad.push(format!("{path} is {} (want {s})", doc.status_kind));
                }
                if let Some(p) = d.get("pinned").and_then(Value::as_bool)
                    && doc.pinned != p
                {
                    bad.push(format!("{path} pinned {} (want {p})", doc.pinned));
                }
            }
            self.report.check(
                label("library"),
                bad.is_empty(),
                if bad.is_empty() {
                    format!("{} documents as drawn", list.len())
                } else {
                    bad.join("; ")
                },
            );
        }

        // Open alerts the design lists.
        let open_alert = |kind: &str, severity: Option<&str>| {
            snapshot.alerts.iter().any(|a| {
                a.alert_type == kind
                    && severity.is_none_or(|s| a.severity.as_str().eq_ignore_ascii_case(s))
            })
        };
        if let Some(list) = cp.get("alerts").and_then(Value::as_array) {
            let missing: Vec<String> = list
                .iter()
                .filter(|a| {
                    !open_alert(
                        a.get("type").and_then(Value::as_str).unwrap_or(""),
                        a.get("severity").and_then(Value::as_str),
                    )
                })
                .map(|a| {
                    a.get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                        .to_owned()
                })
                .collect();
            self.report.check(
                label("alert cards"),
                missing.is_empty(),
                if missing.is_empty() {
                    format!("{} open", list.len())
                } else {
                    format!("missing {}", missing.join(", "))
                },
            );
        }
        if let Some(a) = cp.get("alert") {
            let kind = a.get("type").and_then(Value::as_str).unwrap_or("");
            self.report.check(
                label("alert"),
                open_alert(kind, a.get("severity").and_then(Value::as_str)),
                kind.to_owned(),
            );
        }

        // Money by agent.
        if let Some(costs) = cp.get("cost_by_agent").and_then(Value::as_object) {
            let spent_by = |agent_id: &str| -> f64 {
                snapshot.budget.as_ref().map_or(0.0, |b| {
                    b.agent_breakdown
                        .iter()
                        .filter(|s| s.agent_id == agent_id)
                        .map(|s| s.spent_usd)
                        .sum()
                })
            };
            let total = snapshot.budget.as_ref().map_or(0.0, |b| b.spent_usd);
            let mut named = 0.0;
            let mut bad = Vec::new();
            for (id, want) in costs.iter().filter(|(k, _)| *k != "others") {
                let want = want.as_f64().unwrap_or(0.0);
                let got = agent_named(id).map_or(0.0, |a| spent_by(&a.id));
                named += got;
                if (got - want).abs() >= 0.006 {
                    bad.push(format!("{} {} (want ${want:.2})", g.name(id), money(got)));
                }
            }
            if let Some(want) = costs.get("others").and_then(Value::as_f64) {
                let got = total - named;
                if (got - want).abs() >= 0.006 {
                    bad.push(format!("others {} (want ${want:.2})", money(got)));
                }
            }
            self.report.check(
                label("cost by agent"),
                bad.is_empty(),
                if bad.is_empty() {
                    format!("{} agents match", costs.len())
                } else {
                    bad.join("; ")
                },
            );
        }

        // Work on hold under the cap.
        if let Some(list) = cp.get("on_hold").and_then(Value::as_array) {
            let mut bad = Vec::new();
            for h in list {
                let seq = h.get("task").and_then(Value::as_u64).unwrap_or(0) as u32;
                let waiting = h
                    .get("where")
                    .and_then(Value::as_str)
                    .is_some_and(|w| w.starts_with("Waiting"));
                let Some(t) = snapshot.tasks.iter().find(|t| t.seq == seq) else {
                    bad.push(format!("TSK-{seq} is missing"));
                    continue;
                };
                let ok = if waiting {
                    t.status != TaskStatus::Done && t.status != TaskStatus::PausedHitl
                } else {
                    t.status == TaskStatus::PausedHitl
                };
                if !ok {
                    bad.push(format!("TSK-{seq} is {}", t.status));
                }
            }
            self.report.check(
                label("on hold"),
                bad.is_empty(),
                if bad.is_empty() {
                    format!("{} tasks parked cleanly", list.len())
                } else {
                    bad.join("; ")
                },
            );
        }

        // Delivery.
        if let Some(kpis) = cp.get("kpis") {
            let project = snapshot.project.clone();
            let completed = project
                .as_ref()
                .is_some_and(|p| p.status == ProjectStatus::Completed);
            self.report.check(
                label("delivered"),
                completed,
                project
                    .as_ref()
                    .map(|p| p.status.to_string())
                    .unwrap_or_default(),
            );
            if let Some(want) = kpis.get("total_cost_usd").and_then(Value::as_f64) {
                let got = snapshot.budget.as_ref().map_or(0.0, |b| b.spent_usd);
                self.report.check(
                    label("total cost"),
                    (got - want).abs() < 0.006,
                    format!("{} (want ${want:.2})", money(got)),
                );
            }
            let sub = cp
                .get("topbar")
                .and_then(|t| t.get("sub"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if let Some(minutes) = sub
                .split('·')
                .nth(1)
                .and_then(|m| m.trim().trim_end_matches("min").trim().parse::<i64>().ok())
                && let Some(p) = &project
            {
                // Rounded to the minute, as the delivery report shows it.
                let got = p
                    .completed_at
                    .zip(p.started_at)
                    .map(|(c, s)| (c - s + 30_000) / 60_000)
                    .unwrap_or(-1);
                self.report.check(
                    label("delivery time"),
                    got == minutes,
                    format!("{got} min (want {minutes} min)"),
                );
            }
            // The delivery report (Complete artboard): KPI tiles, verification, what you got
            // and the open questions, as the fixture lists them.
            let report = match (completed, self.project_id.clone()) {
                (true, Some(project_id)) => self
                    .cmd(ClientCommand::GetDeliveryReport { project_id })
                    .await
                    .ok()
                    .flatten(),
                _ => None,
            };
            if let Some(CommandResult::DeliveryReport { report }) = report {
                if let Some(want) = kpis.get("first_working_build").and_then(Value::as_str) {
                    // "31 min (14:23)", rounded to the minute as the tile shows it.
                    let want_min = want
                        .split_whitespace()
                        .next()
                        .and_then(|m| m.parse::<i64>().ok());
                    let got = report.first_build_ms.map(|ms| (ms + 30_000) / 60_000);
                    self.report.check(
                        label("first working build"),
                        want_min.is_some() && got == want_min,
                        format!(
                            "{} (want {want})",
                            got.map_or("none".to_owned(), |m| format!("{m} min"))
                        ),
                    );
                }
                if let Some(want) = kpis.get("autonomous_tasks").and_then(Value::as_str) {
                    let got = format!("{} of {}", report.tasks_without_you, report.tasks_done);
                    self.report.check(
                        label("done without you"),
                        got == want,
                        format!("{got} (want {want})"),
                    );
                }
                if let Some(want) = kpis.get("stepped_in_on").and_then(Value::as_array) {
                    let want: Vec<String> = want
                        .iter()
                        .filter_map(Value::as_u64)
                        .map(|seq| format!("TSK-{seq}"))
                        .collect();
                    self.report.check(
                        label("stepped in on"),
                        report.stepped_in == want,
                        format!("{:?} (want {want:?})", report.stepped_in),
                    );
                }
                if let Some(want) = kpis.get("stories").and_then(Value::as_u64) {
                    self.report.check(
                        label("user stories"),
                        u64::from(report.user_stories) == want,
                        format!("{} (want {want})", report.user_stories),
                    );
                }
                if let Some(want) = kpis.get("cost_per_story_usd").and_then(Value::as_f64) {
                    let got = if report.user_stories > 0 {
                        report.total_cost_usd / f64::from(report.user_stories)
                    } else {
                        0.0
                    };
                    self.report.check(
                        label("cost per story"),
                        (got - want).abs() < 0.006,
                        format!("{} (want ${want:.2})", money(got)),
                    );
                }
                if let Some(suites) = cp.get("verification").and_then(Value::as_array) {
                    let ran: Vec<&str> = report
                        .verification
                        .iter()
                        .flat_map(|v| v.commands.iter().map(String::as_str))
                        .collect();
                    let missing: Vec<&str> = suites
                        .iter()
                        .filter_map(|s| s.get("cmd").and_then(Value::as_str))
                        .filter(|c| !ran.contains(c))
                        .collect();
                    let failed: Vec<&str> = report
                        .verification
                        .iter()
                        .filter(|v| !v.passed)
                        .map(|v| v.key.as_str())
                        .collect();
                    self.report.check(
                        label("verification"),
                        !ran.is_empty() && missing.is_empty() && failed.is_empty(),
                        format!("ran {ran:?}, missing {missing:?}, failed {failed:?}"),
                    );
                }
                if let Some(want) = cp.get("outputs").and_then(Value::as_array) {
                    // Each folder or file on the grid has something changed on the branch.
                    let missing: Vec<&str> = want
                        .iter()
                        .filter_map(Value::as_str)
                        .filter(|p| {
                            let folder = format!("{p}/");
                            !report
                                .outputs
                                .iter()
                                .any(|f| f.path == *p || f.path.starts_with(&folder))
                        })
                        .collect();
                    self.report.check(
                        label("what you got"),
                        missing.is_empty(),
                        format!(
                            "{} files changed, missing {missing:?}",
                            report.outputs.len()
                        ),
                    );
                }
                if let Some(want) = cp.get("open_questions").and_then(Value::as_array) {
                    let want: Vec<&str> = want.iter().filter_map(Value::as_str).collect();
                    self.report.check(
                        label("open questions"),
                        report.open_questions == want,
                        format!("{:?}", report.open_questions),
                    );
                }
            } else if completed {
                self.report
                    .check(label("delivery report"), false, "no delivery report");
            }
        }
    }
}
