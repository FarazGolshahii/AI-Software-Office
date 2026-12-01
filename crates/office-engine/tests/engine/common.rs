//! The test office: an engine on a temporary home, the mock LLM, real tools and real git.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use office_db::Db;
use office_engine::{
    Engine, EngineConfig, ProjectRuntime, ProjectState, RecordingSink, Services, Templates,
};
use office_llm::{LlmClient, MemoryStore, ProviderRegistry, RetryPolicy};
use office_protocol::*;
use office_sandbox::tools::FileTools;
use office_sandbox::wasi::{ToolHost, default_tools_dir};
use office_sandbox::{ProcessRunner, Redactor, RunnerConfig};
use office_testkit::{Matcher, MockLlmServer, MockReply};
use serde_json::{Value, json};

/// Longest wait for anything in these tests.
pub const WAIT: Duration = Duration::from_secs(45);

pub fn no_gates() -> GateSettings {
    GateSettings {
        after_requirements: false,
        after_blueprint: false,
        before_delivery: false,
    }
}

/// Starts an engine on `home` that talks to `mock`.
pub async fn boot(
    home: &Path,
    mock: &MockLlmServer,
    tune: &dyn Fn(&mut EngineConfig),
) -> (Engine, Arc<RecordingSink>, Db) {
    let db = Db::open(home.join("office.db")).expect("open the database");
    let sink = Arc::new(RecordingSink::new());
    let redactor = Arc::new(RwLock::new(Redactor::default()));
    let llm = LlmClient::new(
        ProviderRegistry::new(vec![mock.provider()]),
        RetryPolicy::fast(),
    );
    let dir = default_tools_dir();
    let host = ToolHost::load(&dir).unwrap_or_else(|e| {
        panic!(
            "precompiled WASI tools in {}: {e} (run `cargo xtask build-wasm`)",
            dir.display()
        )
    });
    let runner = ProcessRunner::new(RunnerConfig::default(), redactor.clone());
    let mut config = EngineConfig::for_tests(home.to_path_buf());
    tune(&mut config);
    let services = Services {
        db: db.clone(),
        sink: sink.clone(),
        llm,
        secrets: Arc::new(MemoryStore::new()),
        tools: Some(FileTools::new(Arc::new(host))),
        runner,
        redactor,
    };
    let engine = Engine::start(config, services)
        .await
        .expect("the engine starts");
    (engine, sink, db)
}

/// One project in its own temporary office.
pub struct Office {
    pub dir: tempfile::TempDir,
    pub home: PathBuf,
    pub workspace: PathBuf,
    pub engine: Engine,
    pub sink: Arc<RecordingSink>,
    pub mock: Arc<MockLlmServer>,
    pub db: Db,
    pub project_id: String,
}

impl Office {
    /// A draft project staffed from `team`, no gates, a $5 cap.
    pub async fn new(team: &str) -> Office {
        Self::with(team, no_gates(), 5.0, &|_| {}).await
    }

    pub async fn with(
        team: &str,
        gates: GateSettings,
        budget: f64,
        tune: &dyn Fn(&mut EngineConfig),
    ) -> Office {
        let dir = tempfile::tempdir().expect("temp dir");
        let home = dir.path().join("home");
        let workspace = dir.path().join("task-saas");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(workspace.join("README.md"), "# Task SaaS\n").unwrap();
        let mock = Arc::new(MockLlmServer::start().await);
        let (engine, sink, db) = boot(&home, &mock, tune).await;
        let created = engine
            .handle(
                ClientCommand::CreateProject {
                    name: "Task SaaS".into(),
                    workspace_path: workspace.display().to_string(),
                    brief: "A tiny task tracker: add tasks, list them, mark them done.".into(),
                    budget_limit_usd: budget,
                    budget_daily_usd: None,
                    gates: Some(gates),
                    team_preset: Some(team.into()),
                },
                "user",
            )
            .await
            .expect("create the project");
        let Some(CommandResult::Created { id }) = created else {
            panic!("unexpected result {created:?}")
        };
        Office {
            dir,
            home,
            workspace,
            engine,
            sink,
            mock,
            db,
            project_id: id,
        }
    }

    pub async fn start(&self) {
        self.cmd(ClientCommand::StartProject {
            project_id: self.project_id.clone(),
            brief: None,
            budget_limit_usd: None,
            budget_daily_usd: None,
            gates: None,
            attachments: Vec::new(),
        })
        .await;
    }

    /// Runs a command that must succeed.
    pub async fn cmd(&self, command: ClientCommand) -> Option<CommandResult> {
        let label = format!("{command:?}").chars().take(120).collect::<String>();
        self.engine
            .handle(command, "user")
            .await
            .unwrap_or_else(|e| panic!("{label} failed: {e}"))
    }

    pub async fn try_cmd(
        &self,
        command: ClientCommand,
    ) -> Result<Option<CommandResult>, ErrorInfo> {
        self.engine.handle(command, "user").await
    }

    /// Hires `blueprint` and returns the new agent's id.
    pub async fn hire(&self, blueprint: AgentBlueprint) -> String {
        match self
            .cmd(ClientCommand::HireAgent {
                project_id: Some(self.project_id.clone()),
                blueprint,
                desk_slot: None,
            })
            .await
        {
            Some(CommandResult::Created { id }) => id,
            other => panic!("unexpected hire result {other:?}"),
        }
    }

    pub fn rt(&self) -> Arc<ProjectRuntime> {
        self.engine
            .runtime(&self.project_id)
            .expect("the project is loaded")
    }

    pub async fn state<R>(&self, f: impl FnOnce(&ProjectState) -> R) -> R {
        let rt = self.rt();
        let state = rt.state.lock().await;
        f(&state)
    }

    pub async fn agent(&self, name: &str) -> Agent {
        self.state(|s| s.agent_by_name(name).cloned())
            .await
            .unwrap_or_else(|| panic!("no agent named {name}"))
    }

    pub async fn task(&self, title: &str) -> Task {
        self.state(|s| s.tasks.values().find(|t| t.title == title).cloned())
            .await
            .unwrap_or_else(|| panic!("no task titled {title}"))
    }

    /// Polls the live state until `f` holds.
    pub async fn until(&self, what: &str, f: impl Fn(&ProjectState) -> bool) {
        let deadline = Instant::now() + WAIT;
        loop {
            if self.state(|s| f(s)).await {
                return;
            }
            if Instant::now() > deadline {
                panic!("timed out waiting for {what}\n{}", self.dump().await);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    pub async fn task_is(&self, title: &str, status: TaskStatus) {
        let what = format!("{title} to be {status}");
        self.until(&what, |s| {
            s.tasks
                .values()
                .any(|t| t.title == title && t.status == status)
        })
        .await;
    }

    pub async fn completed(&self) {
        self.until("the project to complete", |s| {
            s.project.status == ProjectStatus::Completed
        })
        .await;
    }

    /// Waits until some lease is held on `path`.
    pub async fn lease_on(&self, path: &str) {
        let rt = self.rt();
        let deadline = Instant::now() + WAIT;
        while !rt.leases.held().iter().any(|l| l.path == path) {
            if Instant::now() > deadline {
                panic!("nobody took a lease on {path}\n{}", self.dump().await);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Waits until `name` is blocked on a `consult_colleague` call (its earlier calls are done).
    pub async fn waiting_for_peer(&self, name: &str) {
        let what = format!("{name} to wait for a colleague");
        self.until(&what, |s| {
            s.agent_by_name(name)
                .is_some_and(|a| a.state == AgentState::WaitingForPeer)
        })
        .await;
    }

    /// Requests a given agent made in its normal turns (not consults), in order.
    pub fn turns_of(&self, name: &str) -> Vec<office_testkit::RecordedRequest> {
        self.mock
            .requests()
            .into_iter()
            .filter(|r| {
                r.system.contains(&format!("You are {name},"))
                    && r.system.contains("How the office works")
            })
            .collect()
    }

    /// Alerts raised so far.
    pub fn alerts(&self) -> Vec<Alert> {
        self.sink
            .events()
            .into_iter()
            .filter_map(|r| match r.event {
                ServerEvent::ScrumAlert { alert } => Some(alert),
                _ => None,
            })
            .collect()
    }

    /// `(task_id, to_status, assigned_agent_id)` of every transition, in order.
    pub fn transitions(&self) -> Vec<(String, TaskStatus, Option<String>)> {
        self.sink
            .events()
            .into_iter()
            .filter_map(|r| match r.event {
                ServerEvent::TaskTransitioned {
                    task_id,
                    to_status,
                    assigned_agent_id,
                    ..
                } => Some((task_id, to_status, assigned_agent_id)),
                _ => None,
            })
            .collect()
    }

    /// Stops the engine like a power cut: workers and the ticker die mid-step, nothing is
    /// cleaned up. Then a new engine starts on the same home (crash recovery runs).
    pub async fn crash_and_restart(&mut self) {
        self.engine.shutting_down.store(true, Ordering::Relaxed);
        for rt in self.engine.runtimes() {
            let handles: Vec<_> = rt.workers.lock().unwrap().drain().map(|(_, h)| h).collect();
            for h in handles {
                h.join.abort();
                let _ = h.join.await;
            }
            if let Some(t) = rt.ticker.lock().unwrap().take() {
                t.abort();
            }
        }
        let (engine, sink, db) = boot(&self.home, &self.mock, &|_| {}).await;
        self.engine = engine;
        self.sink = sink;
        self.db = db;
    }

    pub async fn stop(&self) {
        self.engine.shutdown().await;
    }

    /// Everything useful when a wait times out.
    pub async fn dump(&self) -> String {
        let mut out = String::new();
        {
            let rt = self.rt();
            let s = rt.state.lock().await;
            out.push_str(&format!(
                "project {} · {} · running={} frozen={:?} disk_low={} spent=${:.2}\n",
                s.project.status,
                s.project.phase,
                s.running,
                s.frozen,
                s.disk_low,
                s.project.spent_usd
            ));
            for t in s.tasks_vec() {
                let who = t
                    .assigned_agent_id
                    .as_ref()
                    .and_then(|a| s.agents.get(a))
                    .map(|a| a.name.clone());
                out.push_str(&format!(
                    "  {} {} {:?} [{}] holder={} agent={:?} rework={}\n",
                    t.key, t.kind, t.title, t.status, t.holder_role, who, t.rework_count
                ));
            }
            for a in s.agents.values() {
                out.push_str(&format!(
                    "  {} {} {:?} task={:?} bubble={:?}\n",
                    a.name, a.state, a.frozen_reason, a.current_task_id, a.status_bubble
                ));
            }
        }
        out.push_str(&format!(
            "mock: {} requests, {} scripted replies left\n",
            self.mock.request_count(),
            self.mock.pending()
        ));
        for r in self.mock.requests().iter().rev().take(6) {
            let who = r
                .system
                .split("# You\n\nYou are ")
                .nth(1)
                .or_else(|| r.system.split("You are ").nth(1))
                .and_then(|s| s.split(',').next())
                .unwrap_or("?")
                .to_owned();
            out.push_str(&format!(
                "  ← {who}: {}\n",
                r.last_message
                    .chars()
                    .take(200)
                    .collect::<String>()
                    .replace('\n', " ⏎ ")
            ));
        }
        for a in self.alerts() {
            out.push_str(&format!(
                "  alert {} {}: {}\n",
                a.alert_type, a.title, a.message
            ));
        }
        let kinds = self.sink.kinds();
        out.push_str(&format!(
            "last events: {:?}\n",
            &kinds[kinds.len().saturating_sub(30)..]
        ));
        out
    }
}

// Scripts -----------------------------------------------------------------------------------

/// An agent's normal turn (the envelope is in its system prompt).
pub fn turn(name: &str) -> Matcher {
    Matcher::system(format!("You are {name},")).and_body("How the office works")
}

/// Any agent of `role` in a normal turn whose last message mentions `text`.
pub fn role_on(role: &str, text: &str) -> Matcher {
    Matcher::system(format!("(role key: {role})"))
        .and_body("How the office works")
        .and_last(text)
}

/// A colleague asked `name` a question (`consult_colleague`).
pub fn consult_to(name: &str) -> Matcher {
    Matcher::system(format!("You are {name},")).and_last("asks you a quick question")
}

pub fn call(name: &str, args: Value) -> (String, Value) {
    (name.to_owned(), args)
}

pub fn submit(condition: &str, summary: &str) -> MockReply {
    MockReply::tool(
        "submit_handoff",
        json!({ "route_condition": condition, "executive_summary": summary }),
    )
}

pub fn reject(summary: &str, file: &str, issue: &str) -> MockReply {
    MockReply::tool(
        "submit_handoff",
        json!({
            "route_condition": "REJECTED",
            "executive_summary": summary,
            "defect_report": {
                "severity": "HIGH",
                "blocking_issues": [{ "file": file, "issue": issue, "expected_fix": "Fix it and add a test." }],
                "reproduction_command": "node --test"
            }
        }),
    )
}

/// One task of an analyst's plan.
pub fn task(key: &str, title: &str, role: &str, phase: &str, deps: &[&str]) -> Value {
    json!({
        "key": key,
        "title": title,
        "description": format!("Build {title}."),
        "role": role,
        "phase": phase,
        "priority": 2,
        "depends_on": deps,
        "acceptance_criteria": [format!("{title} works")]
    })
}

/// The analyst's discovery handoff with a plan.
pub fn plan(tasks: Vec<Value>) -> MockReply {
    let stories = tasks.len();
    MockReply::tool(
        "submit_handoff",
        json!({
            "route_condition": "COMPLETED",
            "executive_summary": "Wrote the PRD and planned the work for the team.",
            "plan": { "tasks": tasks, "stories": stories }
        }),
    )
}

pub fn progress(step: u32) -> MockReply {
    MockReply::tool(
        "report_progress",
        json!({ "steps": ["Read the task", "Build it", "Verify it"], "current": step, "thought": "On it." }),
    )
}

pub fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

// Blueprints --------------------------------------------------------------------------------

/// A role template from the office home, renamed.
pub fn from_template(office: &Office, template: &str, name: &str) -> AgentBlueprint {
    let mut bp = Templates::new(&office.home)
        .role(template)
        .expect("template")
        .blueprint;
    bp.name = name.to_owned();
    bp.avatar_config.desk_slot = None;
    bp
}

pub fn route(condition: &str, target: &str, handoff_type: &str) -> HandsOffTo {
    HandsOffTo {
        condition: condition.into(),
        target_role: target.into(),
        handoff_type: handoff_type.into(),
        require_human_gate: false,
    }
}

/// A model price of $1 per million tokens (input, cached input) and nothing for output, so
/// a scripted usage of N prompt tokens costs exactly N / 1,000,000 dollars.
pub fn flat_price(model: &str) -> ModelPrice {
    ModelPrice {
        model_id: model.into(),
        provider_kind: ProviderKind::OpenRouter,
        input_per_mtok: 1.0,
        cached_input_per_mtok: 1.0,
        output_per_mtok: 0.0,
        updated_at: 0,
        source: RuleSource::User,
    }
}

pub fn executing(s: &ProjectState, title: &str) -> bool {
    s.tasks
        .values()
        .any(|t| t.title == title && t.status == TaskStatus::Executing)
}
