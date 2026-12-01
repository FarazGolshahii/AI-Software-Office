//! The Phase 1 exit harness (plan P1.10): `office-daemon run --scenario <dir> [--mock | --live]`.
//!
//! Two kinds of scenario live in `crates/office-testkit/fixtures/`:
//! - **Golden** (`saas_mvp`): the design's story, *Task Management SaaS MVP*. A
//!   [`Director`](office_engine::director::Director) plays its timed beats through the engine's
//!   own operations (the scheduler is off, so no model is called) and every checkpoint of
//!   plan Appendix D is checked against the fixture. The office clock follows the scenario,
//!   so costs, burn rate and times read exactly as the design draws them at any speed.
//! - **Pipeline** (`three_agent`): the real agent loop builds and tests a small Node app,
//!   Analyst → Coder → QA, with model turns from a script (`--mock`, through `MockLlmServer`)
//!   or from your connected provider (`--live`).
//!
//! Both run a full daemon, so a client can connect while a scenario plays (`--serve` keeps it
//! running at the end).

mod golden;
mod pipeline;

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use serde_json::Value;

use crate::daemon::{Daemon, DaemonConfig, Tune};
use crate::paths::DataDir;

/// Playback speed: `1`, `10x`, … or `instant`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Speed {
    Times(f64),
    Instant,
}

impl std::str::FromStr for Speed {
    type Err = String;

    fn from_str(s: &str) -> Result<Speed, String> {
        let s = s.trim().to_ascii_lowercase();
        if matches!(s.as_str(), "instant" | "max" | "0") {
            return Ok(Speed::Instant);
        }
        let n: f64 = s
            .trim_end_matches('x')
            .parse()
            .map_err(|_| format!("`{s}` is not a speed (1, 10x, instant)"))?;
        if n > 0.0 {
            Ok(Speed::Times(n))
        } else {
            Err("the speed must be above 0".into())
        }
    }
}

impl Speed {
    /// Real time for `seconds` of scenario time.
    pub fn real(self, seconds: f64) -> Duration {
        match self {
            Speed::Instant => Duration::ZERO,
            Speed::Times(x) => Duration::from_secs_f64((seconds / x).max(0.0)),
        }
    }
}

/// What `run` was asked to do.
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// A fixture folder (with `scenario.json`) or the file itself.
    pub scenario: PathBuf,
    /// Real providers instead of the script (pipeline scenarios).
    pub live: bool,
    pub speed: Speed,
    /// Golden: `happy` or `runaway`; both when absent (unless serving).
    pub branch: Option<String>,
    /// Golden: stop at this checkpoint and keep serving.
    pub stop_at: Option<String>,
    /// Keep the daemon running at the end, until Ctrl+C.
    pub serve: bool,
    /// Office home; a temporary one when absent.
    pub home: Option<PathBuf>,
    pub port: u16,
    pub json: bool,
    pub dev: bool,
}

/// One verified fact.
#[derive(Debug, Clone)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

/// The outcome of one scenario run.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub title: String,
    pub checks: Vec<Check>,
    pub notes: Vec<String>,
}

impl Report {
    pub fn new(title: impl Into<String>) -> Report {
        Report {
            title: title.into(),
            ..Report::default()
        }
    }

    pub fn check(&mut self, name: impl Into<String>, ok: bool, detail: impl Into<String>) {
        self.checks.push(Check {
            name: name.into(),
            ok,
            detail: detail.into(),
        });
    }

    pub fn note(&mut self, text: impl Into<String>) {
        self.notes.push(text.into());
    }

    pub fn passed(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|c| c.ok)
    }

    pub fn failures(&self) -> Vec<&Check> {
        self.checks.iter().filter(|c| !c.ok).collect()
    }

    pub fn print(&self) {
        println!("\n== {} ==", self.title);
        for c in &self.checks {
            println!(
                "  [{}] {:<34} {}",
                if c.ok { "ok" } else { "XX" },
                c.name,
                c.detail
            );
        }
        for n in &self.notes {
            println!("  · {n}");
        }
        let failed = self.failures().len();
        println!(
            "  {} · {} checks, {} failed",
            if failed == 0 { "PASSED" } else { "FAILED" },
            self.checks.len(),
            failed
        );
    }
}

/// Runs a scenario and returns one report per run (golden: per branch).
pub async fn run(opts: RunOptions) -> anyhow::Result<Vec<Report>> {
    let file = if opts.scenario.is_dir() {
        opts.scenario.join("scenario.json")
    } else {
        opts.scenario.clone()
    };
    let text = std::fs::read_to_string(&file)
        .with_context(|| format!("cannot read {}", file.display()))?;
    let value: Value =
        serde_json::from_str(&text).with_context(|| format!("{} is not JSON", file.display()))?;
    match value.get("kind").and_then(Value::as_str) {
        Some("pipeline") => Ok(vec![
            pipeline::run(
                serde_json::from_value(value).context("pipeline scenario")?,
                &opts,
            )
            .await?,
        ]),
        _ => {
            let golden: golden::Golden =
                serde_json::from_value(value).context("golden scenario")?;
            let branches: Vec<String> = match (&opts.branch, opts.serve || opts.stop_at.is_some()) {
                (Some(b), _) => vec![b.clone()],
                (None, true) => vec!["happy".to_owned()],
                (None, false) => golden.branch_names(),
            };
            let mut reports = Vec::new();
            for branch in branches {
                reports.push(golden::run(&golden, &branch, &opts).await?);
            }
            Ok(reports)
        }
    }
}

/// A home for one run: the given folder, or a temporary one removed afterwards.
pub(crate) struct Home {
    pub data: DataDir,
    _temp: Option<tempfile::TempDir>,
}

impl Home {
    pub fn new(explicit: Option<&Path>, label: &str) -> anyhow::Result<Home> {
        match explicit {
            Some(p) => {
                std::fs::create_dir_all(p)?;
                Ok(Home {
                    data: DataDir::new(p),
                    _temp: None,
                })
            }
            None => {
                let temp = tempfile::Builder::new()
                    .prefix(&format!("office-{label}-"))
                    .tempdir()?;
                Ok(Home {
                    data: DataDir::new(temp.path().join("home")),
                    _temp: Some(temp),
                })
            }
        }
    }

    /// A sibling folder for a workspace.
    pub fn workspace(&self, name: &str) -> PathBuf {
        let root = self
            .data
            .home
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(std::env::temp_dir);
        root.join("workspaces").join(name)
    }
}

/// Starts a daemon for a scenario.
pub(crate) async fn start_daemon(
    home: &Home,
    opts: &RunOptions,
    tune: Option<Tune>,
    llm: Option<std::sync::Arc<office_llm::LlmClient>>,
) -> anyhow::Result<Daemon> {
    let mut config = DaemonConfig::new(home.data.clone());
    config.port = opts.port;
    config.json_debug = opts.json;
    config.dev_origins = opts.dev || cfg!(debug_assertions);
    config.tune = tune;
    config.llm = llm;
    // A scenario's home is its own: no keychain writes unless the run is live.
    if !opts.live {
        config.secrets = Some(std::sync::Arc::new(office_llm::MemoryStore::new()));
    }
    let daemon = Daemon::start(config).await?;
    println!(
        "office daemon serving {} (token in {})",
        daemon.endpoint.url,
        home.data.endpoint_file().display()
    );
    Ok(daemon)
}

/// Waits for Ctrl+C (or a control-channel shutdown) when serving.
pub(crate) async fn hold(daemon: &Daemon, why: &str) {
    println!(
        "{why}: the office keeps serving {} until you press Ctrl+C.",
        daemon.endpoint.url
    );
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = daemon.stopped() => {}
    }
}

/// `"13:52"` or `"14:11:30"` → seconds after midnight.
pub(crate) fn parse_clock(text: &str) -> anyhow::Result<i64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    let num = |s: &str| {
        s.parse::<i64>()
            .with_context(|| format!("`{text}` is not a time"))
    };
    match parts.as_slice() {
        [h, m] => Ok(num(h)? * 3600 + num(m)? * 60),
        [h, m, s] => Ok(num(h)? * 3600 + num(m)? * 60 + num(s)?),
        _ => anyhow::bail!("`{text}` is not a time (HH:MM or HH:MM:SS)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_and_clock_times() {
        assert_eq!("instant".parse::<Speed>().unwrap(), Speed::Instant);
        assert_eq!("10x".parse::<Speed>().unwrap(), Speed::Times(10.0));
        assert_eq!("1".parse::<Speed>().unwrap(), Speed::Times(1.0));
        assert!("-2".parse::<Speed>().is_err());
        assert_eq!(Speed::Times(10.0).real(60.0), Duration::from_secs(6));
        assert_eq!(parse_clock("13:52").unwrap(), 13 * 3600 + 52 * 60);
        assert_eq!(parse_clock("14:11:30").unwrap(), 14 * 3600 + 11 * 60 + 30);
        assert!(parse_clock("noon").is_err());
    }
}
