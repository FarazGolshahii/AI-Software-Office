//! The deterministic 2-second rules (`technical_prd.md` §4.4.1).

use std::collections::HashMap;

use office_protocol::*;
use serde_json::json;

/// Thresholds (Settings → loops and recovery).
#[derive(Debug, Clone)]
pub struct RuleConfig {
    /// Idle longer than this while work waits → "Sam suggests" (30 s).
    pub idle_threshold_ms: i64,
    /// A role's queue above this many times its head count → bottleneck (3×).
    pub bottleneck_factor: f64,
    /// Rework rounds that raise the failure-loop warning (2).
    pub failure_warning_at: u32,
}

impl Default for RuleConfig {
    fn default() -> Self {
        Self {
            idle_threshold_ms: 30_000,
            bottleneck_factor: 3.0,
            failure_warning_at: 2,
        }
    }
}

/// What the rules look at.
pub struct Telemetry<'a> {
    pub now: i64,
    pub project: &'a Project,
    pub settings: &'a ProjectSettings,
    pub agents: &'a [Agent],
    pub tasks: &'a [Task],
    /// When each agent last became idle.
    pub idle_since: &'a HashMap<AgentId, i64>,
    /// The office is paused or frozen: nobody can pick work up, so no idle alerts.
    pub halted: bool,
}

/// An alert the engine should hold open while its condition is true.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertSpec {
    pub severity: AlertSeverity,
    pub alert_type: String,
    pub title: String,
    pub message: String,
    pub actions: Vec<AlertAction>,
    pub task_id: Option<TaskId>,
    pub agent_id: Option<AgentId>,
    pub approval_id: Option<ApprovalId>,
    pub dedupe_key: String,
    pub details: Option<serde_json::Value>,
}

impl AlertSpec {
    pub fn new(severity: AlertSeverity, alert_type: &str, dedupe_key: impl Into<String>) -> Self {
        Self {
            severity,
            alert_type: alert_type.to_owned(),
            title: String::new(),
            message: String::new(),
            actions: Vec::new(),
            task_id: None,
            agent_id: None,
            approval_id: None,
            dedupe_key: dedupe_key.into(),
            details: None,
        }
    }

    pub fn titled(mut self, title: impl Into<String>, message: impl Into<String>) -> Self {
        self.title = title.into();
        self.message = message.into();
        self
    }

    pub fn action(
        mut self,
        kind: &str,
        label: impl Into<String>,
        payload: Option<serde_json::Value>,
    ) -> Self {
        if self.actions.len() < 2 {
            self.actions.push(AlertAction {
                kind: kind.to_owned(),
                label: label.into(),
                payload,
            });
        }
        self
    }

    pub fn task(mut self, id: impl Into<String>) -> Self {
        self.task_id = Some(id.into());
        self
    }

    pub fn agent(mut self, id: impl Into<String>) -> Self {
        self.agent_id = Some(id.into());
        self
    }

    pub fn details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }

    /// Builds the persisted alert.
    pub fn into_alert(self, id: String, project_id: &str, now: i64) -> Alert {
        Alert {
            id,
            project_id: project_id.to_owned(),
            severity: self.severity,
            alert_type: self.alert_type,
            title: self.title,
            message: self.message,
            actions: self.actions,
            task_id: self.task_id,
            agent_id: self.agent_id,
            approval_id: self.approval_id,
            status: AlertStatus::Open,
            dedupe_key: self.dedupe_key,
            details: self.details,
            created_at: now,
            resolved_at: None,
        }
    }
}

/// Alert types the rules own; the engine resolves open ones whose condition cleared.
pub const RULE_TYPES: &[&str] = &[
    "IDLE_STARVATION",
    "BOTTLENECK",
    "FAILURE_LOOP_WARNING",
    "NO_ONE_FOR_ROLE",
];

/// Counts as "waiting in a role's queue".
fn is_queued(status: TaskStatus) -> bool {
    matches!(
        status,
        TaskStatus::Ready
            | TaskStatus::Assigned
            | TaskStatus::Executing
            | TaskStatus::PausedHitl
            | TaskStatus::InReview
            | TaskStatus::RejectedRework
            | TaskStatus::Blocked
    )
}

fn role_label(role: &str) -> String {
    let lower = role.to_ascii_lowercase().replace('_', " ");
    let trimmed = lower
        .trim_end_matches(" dev")
        .trim_end_matches(" developer")
        .to_owned();
    let mut chars = trimmed.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => role.to_owned(),
    }
}

/// Every rule condition that holds right now.
pub fn evaluate(t: &Telemetry<'_>, config: &RuleConfig) -> Vec<AlertSpec> {
    let mut out = Vec::new();
    if !matches!(t.project.status, ProjectStatus::Active) {
        return out;
    }
    let working: Vec<&Agent> = t
        .agents
        .iter()
        .filter(|a| a.dismissed_at.is_none() && a.role != SCRUM_MASTER)
        .collect();

    // Idle starvation: an agent idle past the threshold while READY work waits.
    if !t.halted {
        for agent in &working {
            if agent.state != AgentState::Idle {
                continue;
            }
            let Some(since) = t.idle_since.get(&agent.id) else {
                continue;
            };
            let idle_ms = t.now - since;
            if idle_ms < config.idle_threshold_ms {
                continue;
            }
            let ready = |own_role: bool| {
                t.tasks
                    .iter()
                    .filter(|task| {
                        task.kind == TaskKind::Work
                            && task.status == TaskStatus::Ready
                            && task.assigned_agent_id.is_none()
                            && (task.assigned_role == agent.role) == own_role
                    })
                    .min_by_key(|task| (task.priority, task.board_rank.clone(), task.seq))
            };
            let Some(task) = ready(true).or_else(|| ready(false)) else {
                continue;
            };
            let minutes = idle_ms / 60_000;
            let idle_text = if minutes >= 1 {
                format!("{minutes} minute{}", if minutes == 1 { "" } else { "s" })
            } else {
                format!("{} seconds", idle_ms / 1000)
            };
            let fits = task.assigned_role == agent.role;
            out.push(
                AlertSpec::new(
                    AlertSeverity::Info,
                    "IDLE_STARVATION",
                    format!("IDLE_STARVATION:{}", agent.id),
                )
                .titled(
                    format!("{} has been idle for {idle_text}", agent.name),
                    if fits {
                        format!(
                            "{} {} matches the role and has no blockers.",
                            task.key, task.title
                        )
                    } else {
                        format!(
                            "Nothing in the {} queue; {} {} is ready.",
                            role_label(&agent.role),
                            task.key,
                            task.title
                        )
                    },
                )
                .agent(agent.id.clone())
                .task(task.id.clone())
                .action(
                    "ASSIGN",
                    format!("Assign {} to {}", task.key, agent.name),
                    Some(json!({ "task_id": task.id, "agent_id": agent.id })),
                ),
            );
        }
    }

    // Bottlenecks: a role's queue against its head count.
    let mut roles: Vec<&str> = t
        .tasks
        .iter()
        .filter(|task| task.kind == TaskKind::Work && is_queued(task.status))
        .map(|task| task.assigned_role.as_str())
        .collect();
    roles.sort_unstable();
    roles.dedup();
    for role in roles {
        let queue = t
            .tasks
            .iter()
            .filter(|task| {
                task.kind == TaskKind::Work && task.assigned_role == role && is_queued(task.status)
            })
            .count();
        let staff: Vec<&&Agent> = working
            .iter()
            .filter(|a| a.role == role && a.frozen_reason != Some(FrozenReason::Benched))
            .collect();
        if staff.is_empty() {
            out.push(
                AlertSpec::new(
                    AlertSeverity::Warning,
                    "NO_ONE_FOR_ROLE",
                    format!("NO_ONE_FOR_ROLE:{role}"),
                )
                .titled(
                    format!("No one can take {} work", role_label(role)),
                    format!(
                        "{queue} open task{} need a {role}.",
                        if queue == 1 { "" } else { "s" }
                    ),
                )
                .action(
                    "HIRE",
                    format!("Hire a {}", role_label(role)),
                    Some(json!({ "role": role })),
                ),
            );
            continue;
        }
        if queue as f64 > config.bottleneck_factor * staff.len() as f64 {
            let busiest = staff
                .iter()
                .max_by_key(|a| {
                    t.tasks
                        .iter()
                        .filter(|task| task.assigned_agent_id.as_deref() == Some(a.id.as_str()))
                        .count()
                })
                .map(|a| (a.id.clone(), a.name.clone()));
            let mut spec = AlertSpec::new(
                AlertSeverity::Warning,
                "BOTTLENECK",
                format!("BOTTLENECK:{role}"),
            )
            .titled(
                format!("{} is the bottleneck", role_label(role)),
                format!(
                    "{queue} open tasks for {} {}. Others will wait on them.",
                    staff.len(),
                    if staff.len() == 1 { "agent" } else { "agents" }
                ),
            )
            .details(json!({ "role": role, "open_tasks": queue, "agents": staff.len() }));
            if let Some((id, name)) = busiest {
                spec = spec.action(
                    "HIRE_CLONE",
                    format!("Hire a clone of {name}"),
                    Some(json!({ "agent_id": id, "role": role })),
                );
            }
            out.push(spec.action("DISMISS", "Dismiss", None));
        }
    }

    // Failure loops: rework at the warning level (the limit itself is Critical, raised by the engine).
    for task in t.tasks.iter().filter(|task| task.kind == TaskKind::Work) {
        if task.rework_count >= config.failure_warning_at
            && task.rework_count < t.settings.max_rework_cycles
            && task.status != TaskStatus::Done
        {
            let mut spec = AlertSpec::new(
                AlertSeverity::Warning,
                "FAILURE_LOOP_WARNING",
                format!("FAILURE_LOOP_WARNING:{}", task.id),
            )
            .titled(
                format!(
                    "{} is looping · rework {}/{}",
                    task.key, task.rework_count, t.settings.max_rework_cycles
                ),
                format!(
                    "{} went back for rework {} times. At {} automatic routing stops.",
                    task.title, task.rework_count, t.settings.max_rework_cycles
                ),
            )
            .task(task.id.clone());
            if let Some(agent) = &task.assigned_agent_id {
                spec = spec.agent(agent.clone()).action(
                    "TAP",
                    "Tap on the shoulder",
                    Some(json!({ "agent_id": agent })),
                );
            }
            out.push(spec);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_protocol::samples;

    fn telemetry<'a>(
        project: &'a Project,
        settings: &'a ProjectSettings,
        agents: &'a [Agent],
        tasks: &'a [Task],
        idle: &'a HashMap<AgentId, i64>,
        now: i64,
    ) -> Telemetry<'a> {
        Telemetry {
            now,
            project,
            settings,
            agents,
            tasks,
            idle_since: idle,
            halted: false,
        }
    }

    fn agent(id: &str, name: &str, role: &str, state: AgentState) -> Agent {
        Agent {
            id: id.into(),
            name: name.into(),
            role: role.into(),
            state,
            current_task_id: None,
            ..samples::agent()
        }
    }

    fn task(id: &str, seq: u32, role: &str, status: TaskStatus, owner: Option<&str>) -> Task {
        Task {
            id: id.into(),
            seq,
            key: task_key(seq),
            assigned_role: role.into(),
            holder_role: role.into(),
            status,
            assigned_agent_id: owner.map(str::to_owned),
            rework_count: 0,
            ..samples::task()
        }
    }

    #[test]
    fn idle_starvation_after_thirty_seconds() {
        let project = samples::project();
        let settings = samples::settings();
        let agents = vec![agent("lena", "Lena", "UI_DESIGNER", AgentState::Idle)];
        let tasks = vec![task("t116", 116, "UI_DESIGNER", TaskStatus::Ready, None)];
        let mut idle = HashMap::new();
        idle.insert("lena".to_owned(), 0);
        let t = telemetry(&project, &settings, &agents, &tasks, &idle, 29_000);
        assert!(evaluate(&t, &RuleConfig::default()).is_empty());
        let t = telemetry(&project, &settings, &agents, &tasks, &idle, 6 * 60_000);
        let alerts = evaluate(&t, &RuleConfig::default());
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "Lena has been idle for 6 minutes");
        assert_eq!(alerts[0].actions[0].kind, "ASSIGN");
        assert_eq!(alerts[0].dedupe_key, "IDLE_STARVATION:lena");
    }

    #[test]
    fn bottleneck_at_more_than_three_times_head_count() {
        let project = samples::project();
        let settings = samples::settings();
        let agents = vec![agent("ravi", "Ravi", "BACKEND_DEV", AgentState::Blocked)];
        let mut tasks: Vec<Task> = (0..3)
            .map(|i| {
                task(
                    &format!("t{i}"),
                    108 + i,
                    "BACKEND_DEV",
                    TaskStatus::Ready,
                    None,
                )
            })
            .collect();
        let idle = HashMap::new();
        let t = telemetry(&project, &settings, &agents, &tasks, &idle, 0);
        assert!(
            evaluate(&t, &RuleConfig::default()).is_empty(),
            "3 is not more than 3×1"
        );
        tasks.push(task(
            "t4",
            114,
            "BACKEND_DEV",
            TaskStatus::InReview,
            Some("ravi"),
        ));
        let t = telemetry(&project, &settings, &agents, &tasks, &idle, 0);
        let alerts = evaluate(&t, &RuleConfig::default());
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "Backend is the bottleneck");
        assert_eq!(alerts[0].actions[0].label, "Hire a clone of Ravi");
    }

    #[test]
    fn failure_loop_warning_and_missing_roles() {
        let project = samples::project();
        let settings = samples::settings();
        let agents = vec![agent("ravi", "Ravi", "BACKEND_DEV", AgentState::Coding)];
        let mut looping = task(
            "t108",
            108,
            "BACKEND_DEV",
            TaskStatus::RejectedRework,
            Some("ravi"),
        );
        looping.rework_count = 2;
        let tasks = vec![
            looping,
            task("t113", 113, "SECURITY_AUDITOR", TaskStatus::Ready, None),
        ];
        let idle = HashMap::new();
        let t = telemetry(&project, &settings, &agents, &tasks, &idle, 0);
        let alerts = evaluate(&t, &RuleConfig::default());
        let types: Vec<&str> = alerts.iter().map(|a| a.alert_type.as_str()).collect();
        assert!(types.contains(&"FAILURE_LOOP_WARNING"), "{types:?}");
        assert!(types.contains(&"NO_ONE_FOR_ROLE"), "{types:?}");
    }
}
