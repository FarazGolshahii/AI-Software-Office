//! `office-daemon`: the standalone background process of the Virtual AI Software Office.
//!
//! ```text
//! office-daemon [serve]          run the office (default); --port, --json, --dev, -v
//! office-daemon run --scenario <dir> [--mock | --live] [--speed 1|10x|instant]
//!               [--branch happy|runaway] [--stop-at <checkpoint>] [--serve]
//! office-daemon doctor           check this machine and the office home
//! office-daemon ctl <health|version|endpoint|shutdown>
//! ```
//!
//! Exit codes: 0 success, 1 failure, 2 another daemon already runs for this home.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use office_daemon::lock::LockError;
use office_daemon::scenario::{self, RunOptions, Speed};
use office_daemon::{Daemon, DaemonConfig, DaemonError, DataDir, control, doctor, logging};
use office_sandbox::Redactor;

#[derive(Parser)]
#[command(
    name = "office-daemon",
    version,
    about = "The Virtual AI Software Office daemon"
)]
struct Cli {
    /// Office home (default: ~/.virtual-office, or OFFICE_HOME).
    #[arg(long, global = true)]
    home: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the office in the foreground (the default).
    Serve(ServeArgs),
    /// Play a scenario: the golden design story or the three-agent pipeline (plan P1.10).
    Run(RunArgs),
    /// Check this machine and the office home.
    Doctor,
    /// Ask a running daemon over its control channel.
    Ctl {
        #[arg(value_parser = ["health", "version", "endpoint", "shutdown"])]
        command: String,
    },
}

#[derive(Args, Default)]
struct ServeArgs {
    /// Loopback port for clients (0 picks a free one).
    #[arg(long, default_value_t = 0)]
    port: u16,
    /// Honour JSON frames (debugging).
    #[arg(long)]
    json: bool,
    /// Accept the Vite dev server origin (http://localhost:1420).
    #[arg(long)]
    dev: bool,
    /// Debug logs, echoed to the terminal.
    #[arg(short, long)]
    verbose: bool,
}

#[derive(Args)]
struct RunArgs {
    /// Fixture folder, e.g. crates/office-testkit/fixtures/saas_mvp.
    #[arg(long)]
    scenario: PathBuf,
    /// Scripted model turns (the default).
    #[arg(long, conflicts_with = "live")]
    mock: bool,
    /// Your connected providers instead of the script (pipeline scenarios).
    #[arg(long)]
    live: bool,
    /// Playback speed: 1, 10x, … or instant.
    #[arg(long, default_value = "instant")]
    speed: Speed,
    /// Golden scenario branch: happy or runaway (both when absent).
    #[arg(long)]
    branch: Option<String>,
    /// Stop at this checkpoint and keep serving (kickoff, gate, live, tap, warning, frozen, done).
    #[arg(long)]
    stop_at: Option<String>,
    /// Keep serving when the scenario ends, until Ctrl+C.
    #[arg(long)]
    serve: bool,
    #[arg(long, default_value_t = 0)]
    port: u16,
    #[arg(long)]
    json: bool,
    #[arg(long)]
    dev: bool,
    #[arg(short, long)]
    verbose: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(32)
        .thread_name("office")
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("cannot start the async runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    let data = DataDir::resolve(cli.home.clone());
    runtime.block_on(async move {
        match cli.command.unwrap_or(Command::Serve(ServeArgs::default())) {
            Command::Serve(args) => serve(data, args).await,
            Command::Run(args) => run(cli.home, args).await,
            Command::Doctor => {
                let findings = doctor::check(&data).await;
                if doctor::report(&findings) {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            Command::Ctl { command } => {
                match control::request(&data.control(), &command, Duration::from_secs(5)).await {
                    Ok(reply) => {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&reply).unwrap_or_default()
                        );
                        if reply["ok"].as_bool() == Some(true) {
                            ExitCode::SUCCESS
                        } else {
                            ExitCode::FAILURE
                        }
                    }
                    Err(e) => {
                        eprintln!("no daemon answered on {}: {e}", data.control());
                        ExitCode::FAILURE
                    }
                }
            }
        }
    })
}

async fn serve(data: DataDir, args: ServeArgs) -> ExitCode {
    let redactor = Arc::new(RwLock::new(Redactor::default()));
    if let Err(e) = logging::init(
        &data.logs_dir(),
        redactor.clone(),
        args.verbose,
        args.verbose,
    ) {
        eprintln!("cannot open the log in {}: {e}", data.logs_dir().display());
    }
    let mut config = DaemonConfig::new(data.clone());
    config.port = args.port;
    config.json_debug = args.json;
    config.dev_origins = args.dev || cfg!(debug_assertions);
    config.redactor = Some(redactor);
    let daemon = match Daemon::start(config).await {
        Ok(d) => d,
        Err(DaemonError::Lock(LockError::Busy(pid))) => {
            eprintln!(
                "another office daemon already runs for {} (pid {pid})",
                data.home.display()
            );
            return ExitCode::from(2);
        }
        Err(e) => {
            eprintln!("the office daemon could not start: {e}");
            tracing::error!("start failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "office daemon {} listening on {} (control {})",
        office_protocol::DAEMON_VERSION,
        daemon.endpoint.url,
        daemon.endpoint.control
    );
    tokio::select! {
        _ = shutdown_signal() => tracing::info!("stop signal received"),
        _ = daemon.stopped() => {}
    }
    daemon.shutdown().await;
    ExitCode::SUCCESS
}

async fn run(home: Option<PathBuf>, args: RunArgs) -> ExitCode {
    if args.verbose {
        let redactor = Arc::new(RwLock::new(Redactor::default()));
        let logs = std::env::temp_dir().join("office-scenario-logs");
        let _ = logging::init(&logs, redactor, true, true);
    }
    let _ = args.mock;
    let opts = RunOptions {
        scenario: args.scenario,
        live: args.live,
        speed: args.speed,
        branch: args.branch,
        stop_at: args.stop_at,
        serve: args.serve,
        home,
        port: args.port,
        json: args.json,
        dev: args.dev,
    };
    match scenario::run(opts).await {
        Ok(reports) => {
            for r in &reports {
                r.print();
            }
            if reports.iter().all(|r| r.passed()) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("the scenario stopped: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// Ctrl+C everywhere; SIGTERM on Unix; console close and system shutdown on Windows.
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_close, ctrl_shutdown};
        match (ctrl_close(), ctrl_shutdown()) {
            (Ok(mut close), Ok(mut shutdown)) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = close.recv() => {}
                    _ = shutdown.recv() => {}
                }
            }
            _ => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
}
