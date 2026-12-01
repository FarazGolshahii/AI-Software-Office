//! Wiring and lifecycle (plan P1.3, tech PRD §4.1).
//!
//! Start: data directory → single-instance lock → SQLite (integrity check, migrations) → event
//! bus → sandbox (WASI tools, process runner) → engine (templates, crash recovery) → loopback
//! WebSocket → control channel → `run/endpoint.json`.
//!
//! Stop: connections are told the daemon is going away, every worker pauses at a safe point
//! (its task is kept `ASSIGNED` and resumes on the next start), the event queue is flushed,
//! the WAL is checkpointed, then the endpoint file and the lock are released.

use std::sync::atomic::AtomicU32;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use office_db::Db;
use office_engine::{Engine, EngineConfig, EventSink, Services};
use office_llm::{KeyringStore, LlmClient, ProviderRegistry, RetryPolicy, SecretStore};
use office_protocol::*;
use office_sandbox::tools::FileTools;
use office_sandbox::wasi::{ToolHost, ToolKind, default_tools_dir};
use office_sandbox::{ProcessRunner, Redactor, RunnerConfig};
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::bus::EventBus;
use crate::control::{self, ControlState};
use crate::lock::{InstanceLock, LockError};
use crate::paths::{DataDir, write_private};
use crate::server::{self, ServerState, allowed_origins};

/// Engine tunables applied after the defaults.
pub type Tune = Arc<dyn Fn(&mut EngineConfig) + Send + Sync>;

/// How to start a daemon.
#[derive(Clone)]
pub struct DaemonConfig {
    pub data: DataDir,
    /// Loopback port for the data channel; 0 picks a free one.
    pub port: u16,
    /// Honour `encoding: JSON` from clients (`--json`).
    pub json_debug: bool,
    /// Also accept the Vite dev server's origin (`--dev`).
    pub dev_origins: bool,
    /// Control channel name; `None` uses the data directory's default.
    pub control: Option<String>,
    pub serve_control: bool,
    pub write_endpoint: bool,
    /// Tests and the scenario player bring their own model client and key store.
    pub llm: Option<Arc<LlmClient>>,
    pub secrets: Option<Arc<dyn SecretStore>>,
    pub tune: Option<Tune>,
    /// Shared with the log so provider keys are redacted there too.
    pub redactor: Option<Arc<RwLock<Redactor>>>,
    /// `DaemonStatus` cadence.
    pub status_every: Duration,
}

impl DaemonConfig {
    pub fn new(data: DataDir) -> DaemonConfig {
        DaemonConfig {
            data,
            port: 0,
            json_debug: false,
            dev_origins: cfg!(debug_assertions),
            control: None,
            serve_control: true,
            write_endpoint: true,
            llm: None,
            secrets: None,
            tune: None,
            redactor: None,
            status_every: Duration::from_secs(5),
        }
    }
}

/// `run/endpoint.json`: how clients reach this daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Endpoint {
    pub url: String,
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub protocol: u16,
    pub version: String,
    pub control: String,
    pub started_at: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error(transparent)]
    Lock(#[from] LockError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("database: {0}")]
    Db(String),
    #[error("engine: {0}")]
    Engine(String),
}

/// A running daemon.
pub struct Daemon {
    pub engine: Engine,
    pub bus: Arc<EventBus>,
    pub endpoint: Endpoint,
    pub data: DataDir,
    pub server: Arc<ServerState>,
    shutdown: CancellationToken,
    server_task: JoinHandle<()>,
    control_task: Option<JoinHandle<()>>,
    status_task: JoinHandle<()>,
    wrote_endpoint: bool,
    _lock: InstanceLock,
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the OS random source");
    hex::encode(bytes)
}

/// Resident memory of this process, in bytes.
pub fn rss_bytes() -> u64 {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let pid = Pid::from_u32(std::process::id());
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    system.process(pid).map_or(0, |p| p.memory())
}

impl Daemon {
    pub async fn start(config: DaemonConfig) -> Result<Daemon, DaemonError> {
        let started = Instant::now();
        let data = config.data.clone();
        data.create()?;
        let lock = InstanceLock::acquire(&data.lock_file())?;
        let db = Db::open(data.db()).map_err(|e| DaemonError::Db(e.to_string()))?;
        let bus = EventBus::start(db.clone()).await;
        let redactor = config.redactor.clone().unwrap_or_default();

        let (runners, timeout_s): (u32, u32) = db
            .read(|c| {
                Ok((
                    office_db::config::get_setting(c, "max_build_runners", 2u32)?,
                    office_db::config::get_setting(c, "subprocess_timeout_s", 120u32)?,
                ))
            })
            .await
            .unwrap_or((2, 120));
        let runner = ProcessRunner::new(
            RunnerConfig {
                max_runners: runners.clamp(1, 4) as usize,
                timeout: Duration::from_secs(u64::from(timeout_s)),
                ..RunnerConfig::default()
            },
            redactor.clone(),
        );
        let tools_dir = default_tools_dir();
        let tools = match ToolHost::load(&tools_dir) {
            Ok(host) if host.has(ToolKind::Fs) => Some(FileTools::new(Arc::new(host))),
            Ok(_) => {
                tracing::warn!(
                    "no file tools in {}: run `cargo xtask build-wasm`",
                    tools_dir.display()
                );
                None
            }
            Err(e) => {
                tracing::warn!(
                    "cannot load the WASI tools from {}: {e}",
                    tools_dir.display()
                );
                None
            }
        };
        let llm = config.llm.clone().unwrap_or_else(|| {
            LlmClient::new(ProviderRegistry::new(Vec::new()), RetryPolicy::default())
        });
        let secrets = config
            .secrets
            .clone()
            .unwrap_or_else(|| Arc::new(KeyringStore::new()));
        let mut engine_config = EngineConfig::new(data.home.clone());
        if let Some(tune) = &config.tune {
            tune(&mut engine_config);
        }
        let services = Services {
            db: db.clone(),
            sink: bus.clone(),
            llm,
            secrets,
            tools,
            runner,
            redactor,
        };
        let engine = Engine::start(engine_config, services)
            .await
            .map_err(|e| DaemonError::Engine(e.to_string()))?;

        // The data channel, loopback only.
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", config.port)).await?;
        let port = listener.local_addr()?.port();
        let shutdown = CancellationToken::new();
        let server = Arc::new(ServerState {
            engine: engine.clone(),
            bus: bus.clone(),
            token: random_token(),
            origins: allowed_origins(config.dev_origins),
            json_debug: config.json_debug,
            shutdown: shutdown.clone(),
            clients: AtomicU32::new(0),
        });
        let app = server::router(server.clone());
        let stop = shutdown.clone();
        let server_task = tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app)
                .with_graceful_shutdown(async move { stop.cancelled().await })
                .await
            {
                tracing::error!("the WebSocket server stopped: {e}");
            }
        });
        let url = format!("ws://127.0.0.1:{port}/v1");
        let control_name = config.control.clone().unwrap_or_else(|| data.control());
        // Bound here, before the endpoint file is written: a client that finds the file can
        // always reach the control channel.
        let control_task = if config.serve_control {
            match control::Listener::bind(control_name.clone()) {
                Ok(listener) => {
                    let state = Arc::new(ControlState {
                        server: server.clone(),
                        url: url.clone(),
                        port,
                        started,
                        shutdown: shutdown.clone(),
                    });
                    let (name, stop) = (control_name.clone(), shutdown.clone());
                    Some(tokio::spawn(async move {
                        if let Err(e) = listener.serve(state, stop).await {
                            tracing::error!("the control channel {name} stopped: {e}");
                        }
                    }))
                }
                Err(e) => {
                    tracing::error!("the control channel {control_name} could not start: {e}");
                    None
                }
            }
        } else {
            None
        };
        let endpoint = Endpoint {
            url,
            port,
            token: server.token.clone(),
            pid: std::process::id(),
            protocol: PROTOCOL_VERSION,
            version: DAEMON_VERSION.to_owned(),
            control: control_name,
            started_at: now_ms(),
        };
        if config.write_endpoint {
            write_private(
                &data.endpoint_file(),
                serde_json::to_string_pretty(&endpoint)
                    .unwrap_or_default()
                    .as_bytes(),
            )?;
        }
        let status_task = {
            let (engine, bus, server, every) = (
                engine.clone(),
                bus.clone(),
                server.clone(),
                config.status_every,
            );
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(every);
                tick.tick().await;
                loop {
                    tick.tick().await;
                    let status = DaemonInfo {
                        version: DAEMON_VERSION.to_owned(),
                        protocol: PROTOCOL_VERSION,
                        pid: std::process::id(),
                        uptime_ms: started.elapsed().as_millis() as i64,
                        rss_bytes: tokio::task::spawn_blocking(rss_bytes).await.unwrap_or(0),
                        clients: server.clients.load(std::sync::atomic::Ordering::Relaxed),
                        active_streams: engine.active_streams(),
                    };
                    bus.emit(None, "system", ServerEvent::DaemonStatus { status });
                    bus.emit(
                        None,
                        "system",
                        ServerEvent::SandboxStatus {
                            status: engine.sandbox_info(),
                        },
                    );
                }
            })
        };
        tracing::info!(
            "office daemon {DAEMON_VERSION} serving {} (control {}) from {} in {} ms",
            endpoint.url,
            endpoint.control,
            data.home.display(),
            started.elapsed().as_millis()
        );
        Ok(Daemon {
            engine,
            bus,
            endpoint,
            data,
            server,
            shutdown,
            server_task,
            control_task,
            status_task,
            wrote_endpoint: config.write_endpoint,
            _lock: lock,
        })
    }

    /// Resolves when a shutdown was requested (control channel or [`Daemon::request_shutdown`]).
    pub async fn stopped(&self) {
        self.shutdown.cancelled().await;
    }

    pub fn request_shutdown(&self) {
        self.shutdown.cancel();
    }

    /// The token that stops this daemon (signal handlers, the tray).
    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown.clone()
    }

    /// Graceful stop.
    pub async fn shutdown(self) {
        let started = Instant::now();
        self.shutdown.cancel();
        self.engine.shutdown().await;
        self.bus.flush().await;
        let _ = tokio::time::timeout(Duration::from_secs(3), self.server_task).await;
        if let Some(task) = self.control_task {
            let _ = tokio::time::timeout(Duration::from_secs(1), task).await;
        }
        self.status_task.abort();
        if self.wrote_endpoint {
            let _ = std::fs::remove_file(self.data.endpoint_file());
        }
        tracing::info!(
            "office daemon stopped in {} ms",
            started.elapsed().as_millis()
        );
    }
}
