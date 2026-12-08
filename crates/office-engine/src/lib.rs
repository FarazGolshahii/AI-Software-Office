//! DAG workflow engine and agent runtime (plan P1.7 and P1.9).
//!
//! - Specs: `docs/technical_prd.md` §4.2; `docs/agent_prompts_and_sop.md` §3–§7;
//!   `docs/security_sandboxing_resilience_specification.md` §6–§7; `docs/implementation_plan.md`
//!   steps P1.7 and P1.9.
//! - Owns the guarded task state machine ([`transitions`]), dependency resolution and topology
//!   checks ([`dag`]), the scheduler and routing ([`routing`]), file leases ([`leases`]), the
//!   5-layer prompt compiler ([`prompt`]), the agent turn loop ([`worker`]), tap on the shoulder,
//!   budget breakers, crash recovery ([`recovery`]), starter templates ([`templates`]) and the
//!   floor layout model ([`floor`]).
//! - Every change is written to SQLite and published through an [`EventSink`] in order.

pub mod commands;
pub mod dag;
pub mod director;
pub mod floor;
mod history;
pub mod leases;
pub mod prompt;
pub mod queries;
pub mod recovery;
pub mod routing;
pub mod runtime;
pub mod sink;
pub mod snapshot;
pub mod templates;
pub mod transitions;
pub mod worker;

mod ops;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use office_db::Db;
use office_llm::{LlmClient, PricingTable, SecretStore};
use office_protocol::*;
use office_sandbox::tools::FileTools;
use office_sandbox::{CommandPolicy, ProcessRunner, Redactor};
use tokio::sync::Semaphore;

pub use runtime::{ProjectRuntime, ProjectState};
pub use sink::{EventSink, Recorded, RecordingSink};
pub use templates::Templates;

/// Tunables. Defaults follow the specs; tests and the scenario player shrink the timings.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// `~/.virtual-office`.
    pub home: PathBuf,
    /// Concurrent LLM streams (`max_active_streams`, default 4).
    pub max_active_streams: usize,
    /// Walk speed for handoff walks (280 ms per tile); 0 skips the walk.
    pub walk_ms_per_tile: u64,
    /// Pause at the receiving desk before walking home.
    pub handoff_pause_ms: u64,
    /// Sam's rule tick (2 s).
    pub scrum_tick: Duration,
    /// Waiting longer than this for a file lease fails the tool call.
    pub lease_timeout: Duration,
    /// Model calls one task may make before the office asks the CEO.
    pub max_turns_per_task: u32,
    /// Self-corrections allowed for an invalid handoff (3).
    pub max_handoff_attempts: u32,
    /// Free disk below this pauses everyone (500 MB).
    pub low_disk_mb: u64,
    /// Alert cooldown for rule alerts that cleared and came back.
    pub alert_cooldown_ms: i64,
    /// Idle time before Sam suggests work (30 s).
    pub idle_threshold_ms: i64,
    /// Agents pick up work on their own and Sam's rules tick. The scenario director turns
    /// this off and moves the office itself ([`director`]).
    pub autopilot: bool,
}

impl EngineConfig {
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            max_active_streams: 4,
            walk_ms_per_tile: 280,
            handoff_pause_ms: 400,
            scrum_tick: Duration::from_secs(2),
            lease_timeout: Duration::from_secs(30),
            max_turns_per_task: 40,
            max_handoff_attempts: 3,
            low_disk_mb: 500,
            alert_cooldown_ms: 10 * 60_000,
            idle_threshold_ms: 30_000,
            autopilot: true,
        }
    }

    /// Fast timings for deterministic tests.
    pub fn for_tests(home: PathBuf) -> Self {
        Self {
            walk_ms_per_tile: 0,
            handoff_pause_ms: 0,
            scrum_tick: Duration::from_millis(200),
            lease_timeout: Duration::from_secs(5),
            ..Self::new(home)
        }
    }
}

/// What the engine runs on.
pub struct Services {
    pub db: Db,
    pub sink: Arc<dyn EventSink>,
    pub llm: Arc<LlmClient>,
    pub secrets: Arc<dyn SecretStore>,
    /// WASI file tools; `None` when the precompiled tools are missing (file tools then fail).
    pub tools: Option<FileTools>,
    pub runner: Arc<ProcessRunner>,
    pub redactor: Arc<RwLock<Redactor>>,
}

/// Shared engine state.
pub struct Inner {
    pub config: EngineConfig,
    pub db: Db,
    pub sink: Arc<dyn EventSink>,
    pub llm: Arc<LlmClient>,
    pub secrets: Arc<dyn SecretStore>,
    pub tools: Option<FileTools>,
    pub runner: Arc<ProcessRunner>,
    pub redactor: Arc<RwLock<Redactor>>,
    pub policy: RwLock<CommandPolicy>,
    pub pricing: RwLock<PricingTable>,
    pub templates: Templates,
    pub projects: RwLock<HashMap<ProjectId, Arc<ProjectRuntime>>>,
    pub streams: Arc<Semaphore>,
    pub stream_limit: AtomicUsize,
    pub active_streams: AtomicU32,
    pub active_project: RwLock<Option<ProjectId>>,
    pub started: Instant,
    pub shutting_down: AtomicBool,
    /// Where a directed scenario holds the office clock (epoch ms); 0 runs the real clock.
    pub clock_held_ms: AtomicI64,
}

/// The office engine. Cheap to clone.
#[derive(Clone)]
pub struct Engine(pub(crate) Arc<Inner>);

impl std::ops::Deref for Engine {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl Engine {
    /// Builds the engine, installs templates, loads live projects and runs crash recovery.
    pub async fn start(config: EngineConfig, services: Services) -> Result<Engine, ErrorInfo> {
        let templates = Templates::new(&config.home);
        if let Err(e) = templates.install() {
            tracing::warn!("cannot install templates: {e}");
        }
        let rules = services
            .db
            .read(office_db::config::policy_rules)
            .await
            .map_err(ErrorInfo::from)?;
        let prices = services
            .db
            .read(office_db::money::prices)
            .await
            .map_err(ErrorInfo::from)?;
        let streams: usize = services
            .db
            .read(|c| office_db::config::get_setting(c, "max_active_streams", 4usize))
            .await
            .unwrap_or(config.max_active_streams)
            .clamp(1, 8);
        let active: Option<String> = services
            .db
            .read(|c| office_db::config::get_setting(c, "active_project_id", None::<String>))
            .await
            .unwrap_or(None);
        let engine = Engine(Arc::new(Inner {
            streams: Arc::new(Semaphore::new(streams)),
            stream_limit: AtomicUsize::new(streams),
            active_streams: AtomicU32::new(0),
            policy: RwLock::new(CommandPolicy::new(
                rules.iter().map(|r| (r.tier, r.pattern.clone())),
            )),
            pricing: RwLock::new(PricingTable::new(prices)),
            templates,
            projects: RwLock::new(HashMap::new()),
            active_project: RwLock::new(active),
            started: Instant::now(),
            shutting_down: AtomicBool::new(false),
            clock_held_ms: AtomicI64::new(0),
            config,
            db: services.db,
            sink: services.sink,
            llm: services.llm,
            secrets: services.secrets,
            tools: services.tools,
            runner: services.runner,
            redactor: services.redactor,
        }));
        engine.refresh_providers().await;
        recovery::recover(&engine).await?;
        Ok(engine)
    }

    /// The runtime of a live project.
    pub fn runtime(&self, project_id: &str) -> Result<Arc<ProjectRuntime>, ErrorInfo> {
        self.projects
            .read()
            .ok()
            .and_then(|p| p.get(project_id).cloned())
            .ok_or_else(|| ErrorInfo::not_found(format!("project {project_id} (not loaded)")))
    }

    pub fn runtimes(&self) -> Vec<Arc<ProjectRuntime>> {
        self.projects
            .read()
            .map(|p| p.values().cloned().collect())
            .unwrap_or_default()
    }

    /// The project clients follow by default.
    pub fn active_project(&self) -> Option<ProjectId> {
        self.active_project.read().ok().and_then(|a| a.clone())
    }

    /// The project a command without `project_id` means.
    pub fn resolve_project(&self, given: Option<&str>) -> Result<ProjectId, ErrorInfo> {
        given
            .map(str::to_owned)
            .or_else(|| self.active_project())
            .ok_or_else(|| {
                ErrorInfo::invalid("no project is selected; create or switch to one first")
            })
    }

    /// The office clock (epoch ms): the real clock, unless a directed scenario holds it.
    pub fn now(&self) -> i64 {
        match self.clock_held_ms.load(Ordering::Relaxed) {
            0 => now_ms(),
            at => at,
        }
    }

    /// Holds the office clock at `at` until the next call (scenario playback only). It does not
    /// run on between beats, so everything a beat stamps carries the beat's own time: the
    /// durations a client works out read exactly as the script has them, run after run.
    pub fn set_clock(&self, at: i64) {
        self.clock_held_ms.store(at, Ordering::Relaxed);
    }

    /// Live LLM streams right now.
    pub fn active_streams(&self) -> u32 {
        self.active_streams.load(Ordering::Relaxed)
    }

    pub fn uptime_ms(&self) -> i64 {
        self.started.elapsed().as_millis() as i64
    }

    /// Sandbox state for the floor's racks and Settings.
    pub fn sandbox_info(&self) -> SandboxInfo {
        SandboxInfo {
            runners_busy: self.runner.busy(),
            runners_max: self.runner.max_runners(),
            command_tier: SandboxTier::Process,
            docker_available: false,
            wasm_tools_loaded: self.tools.is_some(),
        }
    }

    /// Stops every worker at a safe point, persists their tasks as `ASSIGNED` so they resume on
    /// the next start, and flushes the database (`technical_prd.md` §4.1).
    pub async fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::Relaxed);
        for rt in self.runtimes() {
            let handles: Vec<(AgentId, runtime::WorkerHandle)> = rt
                .workers
                .lock()
                .map(|mut w| w.drain().collect())
                .unwrap_or_default();
            for (_, h) in &handles {
                if let Ok(mut c) = h.cause.lock() {
                    *c = Some(runtime::StopCause::Shutdown);
                }
                h.cancel.cancel();
            }
            for (agent_id, h) in handles {
                let _ = tokio::time::timeout(Duration::from_secs(3), h.join).await;
                let mut state = rt.state.lock().await;
                let task_id = h.task_id.clone();
                if let Some(task) = state.tasks.get(&task_id).cloned()
                    && matches!(task.status, TaskStatus::Executing | TaskStatus::InReview)
                    && task.holder_role == task.assigned_role
                {
                    let _ = self
                        .move_task(
                            &rt,
                            &mut state,
                            &task_id,
                            TaskStatus::Assigned,
                            Some("office stopped".into()),
                        )
                        .await;
                }
                let _ = self
                    .set_agent_state(
                        &rt,
                        &mut state,
                        &agent_id,
                        AgentState::Idle,
                        None,
                        Some(None),
                        None,
                    )
                    .await;
            }
            if let Ok(mut t) = rt.ticker.lock()
                && let Some(t) = t.take()
            {
                t.abort();
            }
        }
        let _ = self.db.checkpoint().await;
    }

    /// Rebuilds the provider registry from the database and the keychain.
    pub async fn refresh_providers(&self) {
        let providers = self
            .db
            .read(office_db::config::providers)
            .await
            .unwrap_or_default();
        let mut configs = Vec::new();
        let mut keys = Vec::new();
        for p in providers {
            if p.status == ProviderStatus::NotConnected && p.key_ref.is_some() {
                // A key was saved but never tested; still usable.
            }
            let api_key = p
                .key_ref
                .as_deref()
                .and_then(|r| self.secrets.get(r).ok().flatten());
            if let Some(k) = &api_key {
                keys.push(k.clone());
            }
            configs.push(office_llm::ProviderConfig {
                id: p.id.clone(),
                kind: p.kind,
                base_url: p.base_url.clone(),
                api_key,
                models: p.models.clone(),
            });
        }
        if !configs.is_empty() {
            self.llm
                .set_registry(office_llm::ProviderRegistry::new(configs));
        }
        if let Ok(mut r) = self.redactor.write() {
            *r = Redactor::new(keys);
        }
    }

    /// Emits an event for a project.
    pub fn emit(&self, project_id: Option<&str>, actor: &str, event: ServerEvent) {
        self.sink.emit(project_id, actor, event);
    }
}
