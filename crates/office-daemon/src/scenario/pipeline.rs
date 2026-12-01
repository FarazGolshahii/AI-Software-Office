//! The three-agent pipeline (technical PRD §10, plan P1.10): the real engine and agent loop
//! build and test a small app. `--mock` answers every model call from the fixture's script
//! through `MockLlmServer`; `--live` uses the providers connected in your own office.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use anyhow::anyhow;
use office_llm::{LlmClient, ProviderRegistry, RetryPolicy};
use office_protocol::*;
use office_testkit::{Matcher, MockLlmServer, MockReply, MockTurn};
use serde::Deserialize;
use serde_json::Value;

use super::{Home, Report, RunOptions, hold, start_daemon};
use crate::paths::DataDir;

#[derive(Debug, Clone, Deserialize)]
pub struct Pipeline {
    pub id: String,
    pub title: String,
    pub project: PipelineProject,
    /// Files the workspace starts with.
    #[serde(default)]
    pub workspace: BTreeMap<String, String>,
    /// Model turns for `--mock`, consumed in order per agent.
    #[serde(default)]
    pub script: Vec<ScriptedTurn>,
    pub expect: Expect,
    #[serde(default)]
    pub timeout_s: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PipelineProject {
    pub name: String,
    pub brief: String,
    pub budget_limit_usd: f64,
    /// Team preset key (`three-agent`).
    pub team: String,
    #[serde(default)]
    pub gates: Option<GateSettings>,
}

/// One scripted model reply.
#[derive(Debug, Clone, Deserialize)]
pub struct ScriptedTurn {
    /// The agent's name.
    pub agent: String,
    /// Only when the last message (the task or a tool result) contains this.
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub text: String,
    /// `[name, arguments]` pairs.
    #[serde(default)]
    pub tools: Vec<(String, Value)>,
    /// `[prompt, cached, completion]` tokens.
    #[serde(default)]
    pub usage: Option<[u64; 3]>,
    #[serde(default)]
    pub delay_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Expect {
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub tasks_done: Option<usize>,
    /// Run in the integration worktree at the end (no shell: a plain command line).
    #[serde(default)]
    pub test_command: Option<String>,
    #[serde(default)]
    pub max_cost_usd: Option<f64>,
}

/// Alerts that mean the run cannot finish on its own.
const STOPPERS: &[&str] = &[
    "AGENT_STUCK",
    "PROVIDER_UNAVAILABLE",
    "FAILURE_LOOP",
    "BUDGET_CAP",
    "SPEND_CAP",
    "DISK_LOW",
];

pub async fn run(p: Pipeline, opts: &RunOptions) -> anyhow::Result<Report> {
    let mode = if opts.live { "live" } else { "mock" };
    let mut report = Report::new(format!("{} ({mode})", p.title));
    let home = Home::new(opts.home.as_deref(), &format!("{}-{mode}", p.id))?;
    home.data.create()?;

    // Models: the script, or your connected providers.
    let mock = if opts.live {
        None
    } else {
        Some(MockLlmServer::start().await)
    };
    let llm = match &mock {
        Some(server) => {
            for turn in &p.script {
                let mut matcher = Matcher::system(format!("You are {},", turn.agent))
                    .and_body("How the office works");
                if let Some(w) = &turn.when {
                    matcher = matcher.and_last(w.clone());
                }
                let mut reply = if turn.tools.is_empty() {
                    MockReply::text(turn.text.clone())
                } else {
                    MockReply::tools(turn.tools.clone()).with_text(turn.text.clone())
                };
                if let Some([prompt, cached, completion]) = turn.usage {
                    reply = reply.with_usage(prompt, cached, completion);
                }
                if turn.delay_ms > 0 {
                    reply = reply.with_delay(Duration::from_millis(turn.delay_ms), Duration::ZERO);
                }
                server.push(MockTurn::new(matcher, reply));
            }
            Some(LlmClient::new(
                ProviderRegistry::new(vec![server.provider()]),
                RetryPolicy::default(),
            ))
        }
        None => {
            import_providers(&home.data).await?;
            None
        }
    };

    let workspace = home.workspace(&slugify(&p.project.name));
    std::fs::create_dir_all(&workspace)?;
    for (path, content) in &p.workspace {
        let target = workspace.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(target, content)?;
    }

    let daemon = start_daemon(&home, opts, None, llm).await?;
    let engine = daemon.engine.clone();
    let started = Instant::now();
    let created = engine
        .handle(
            ClientCommand::CreateProject {
                name: p.project.name.clone(),
                workspace_path: workspace.display().to_string(),
                brief: p.project.brief.clone(),
                budget_limit_usd: p.project.budget_limit_usd,
                budget_daily_usd: None,
                gates: Some(p.project.gates.unwrap_or(GateSettings {
                    after_requirements: false,
                    after_blueprint: false,
                    before_delivery: false,
                })),
                team_preset: Some(p.project.team.clone()),
            },
            "user",
        )
        .await
        .map_err(|e| anyhow!("{e}"))?;
    let Some(CommandResult::Created { id: project_id }) = created else {
        anyhow::bail!("the project was not created")
    };
    engine
        .handle(
            ClientCommand::StartProject {
                project_id: project_id.clone(),
                brief: None,
                budget_limit_usd: None,
                budget_daily_usd: None,
                gates: None,
                attachments: Vec::new(),
            },
            "user",
        )
        .await
        .map_err(|e| anyhow!("{e}"))?;
    let rt = engine.runtime(&project_id).map_err(|e| anyhow!("{e}"))?;

    // Wait for delivery; answer questions in live runs so the office stays autonomous.
    let timeout = Duration::from_secs(p.timeout_s.unwrap_or(if opts.live { 900 } else { 120 }));
    let outcome: Result<(), String> = loop {
        if rt.state.lock().await.project.status == ProjectStatus::Completed {
            break Ok(());
        }
        if started.elapsed() > timeout {
            break Err(format!("not delivered after {} s", timeout.as_secs()));
        }
        let pid = project_id.clone();
        let (alerts, approvals) = engine
            .db
            .read(move |c| {
                Ok((
                    office_db::decisions::open_alerts(c, &pid)?,
                    office_db::decisions::pending_approvals(c, &pid)?,
                ))
            })
            .await
            .unwrap_or_default();
        if let Some(stop) = alerts
            .iter()
            .find(|a| STOPPERS.contains(&a.alert_type.as_str()))
        {
            break Err(format!(
                "{}: {} {}",
                stop.alert_type, stop.title, stop.message
            ));
        }
        for a in approvals
            .into_iter()
            .filter(|a| !matches!(a.kind, ApprovalKind::Gate | ApprovalKind::RouteGate))
        {
            if !opts.live {
                break;
            }
            let (decision, text) = match a.kind {
                ApprovalKind::Question => (
                    ApprovalDecision::Answer,
                    Some(
                        "Use your best judgement and note the assumption in your handoff."
                            .to_owned(),
                    ),
                ),
                _ => (
                    ApprovalDecision::Deny,
                    Some("This run is unattended: work without it.".to_owned()),
                ),
            };
            report.note(format!("answered a {} request automatically", a.kind));
            let _ = engine
                .handle(
                    ClientCommand::ResolveApproval {
                        approval_id: a.id,
                        decision,
                        text,
                    },
                    "user",
                )
                .await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let elapsed = started.elapsed();
    daemon.bus.flush().await;
    report.check(
        "delivered",
        outcome.is_ok(),
        match &outcome {
            Ok(()) => format!("in {:.1} s", elapsed.as_secs_f64()),
            Err(e) => e.clone(),
        },
    );

    // What the office produced.
    let (tasks, spent, branch_ok, integration) = {
        let state = rt.state.lock().await;
        let tasks = state.tasks_vec();
        let spent = state.project.spent_usd;
        let (ok, tip) = match &rt.repo {
            Some(repo) => {
                let tip = repo.branch_tip(&repo.integration_branch()).ok().flatten();
                (tip.is_some(), tip.unwrap_or_default())
            }
            None => (false, String::new()),
        };
        (tasks, spent, ok, tip)
    };
    let work: Vec<&Task> = tasks.iter().filter(|t| t.kind == TaskKind::Work).collect();
    let done = work.iter().filter(|t| t.status == TaskStatus::Done).count();
    if let Some(want) = p.expect.tasks_done {
        report.check(
            "tasks done",
            done == want,
            format!("{done} of {} (want {want})", work.len()),
        );
    }
    let reworks: u32 = work.iter().map(|t| t.rework_count).sum();
    report.note(format!(
        "{} rework round(s) across {} tasks",
        reworks,
        work.len()
    ));
    for f in &p.expect.files {
        report.check(
            format!("file {f}"),
            rt.workdir.join(f).is_file(),
            rt.workdir.join(f).display().to_string(),
        );
    }
    report.check(
        "integration branch",
        branch_ok,
        format!(
            "{} at {}",
            rt.repo
                .as_ref()
                .map(|r| r.integration_branch())
                .unwrap_or_default(),
            integration.chars().take(10).collect::<String>()
        ),
    );
    let untouched = p
        .expect
        .files
        .iter()
        .filter(|f| !p.workspace.contains_key(*f))
        .all(|f| !workspace.join(f).exists());
    report.check(
        "your checkout untouched",
        untouched,
        "agents wrote only to the integration worktree",
    );
    if let Some(max) = p.expect.max_cost_usd {
        report.check("cost", spent <= max, format!("${spent:.4} (cap ${max:.2})"));
    } else {
        report.note(format!("cost ${spent:.4}"));
    }
    if let Some(cmd) = &p.expect.test_command {
        let (ok, detail) = run_check(cmd, &rt.workdir).await;
        report.check(format!("`{cmd}` in the worktree"), ok, detail);
    }
    if let Some(server) = &mock {
        report.check(
            "every scripted turn used",
            server.pending() == 0,
            format!(
                "{} model calls, {} scripted replies left",
                server.request_count(),
                server.pending()
            ),
        );
    }
    // Idle memory once the work is done (P1.10 exit: under 25 MB for the daemon alone).
    tokio::time::sleep(Duration::from_secs(1)).await;
    let rss = tokio::task::spawn_blocking(crate::daemon::rss_bytes)
        .await
        .unwrap_or(0);
    report.note(format!("process RSS after the run: {:.1} MB (daemon, engine, mock server and harness in one process)", rss as f64 / 1_048_576.0));

    if opts.serve {
        hold(&daemon, "The pipeline finished").await;
    }
    daemon.shutdown().await;
    Ok(report)
}

/// Copies the providers of your own office into a run's home (keys stay in the keychain).
async fn import_providers(target: &DataDir) -> anyhow::Result<()> {
    let source = DataDir::resolve(None);
    if source.home == target.home || !source.db().exists() {
        anyhow::bail!(
            "--live needs a connected provider: add one in Settings → Providers (or run Ollama) first"
        );
    }
    let src = office_db::Db::open(source.db()).map_err(|e| anyhow!("{e}"))?;
    let providers = src
        .read(office_db::config::providers)
        .await
        .map_err(|e| anyhow!("{e}"))?;
    if providers.is_empty() {
        anyhow::bail!(
            "--live needs a connected provider: add one in Settings → Providers (or run Ollama) first"
        );
    }
    let dst = office_db::Db::open(target.db()).map_err(|e| anyhow!("{e}"))?;
    dst.write(move |tx| {
        for p in &providers {
            office_db::config::upsert_provider(tx, p)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| anyhow!("{e}"))?;
    Ok(())
}

/// Runs a plain command line (no shell) in `dir`.
async fn run_check(line: &str, dir: &std::path::Path) -> (bool, String) {
    let mut words = line.split_whitespace();
    let Some(program) = words.next() else {
        return (false, "empty command".into());
    };
    let args: Vec<String> = words.map(str::to_owned).collect();
    let env: Vec<(String, String)> = std::env::vars().collect();
    let Some(resolved) = office_sandbox::runner::resolve_program(program, &env, dir) else {
        return (false, format!("`{program}` is not installed"));
    };
    let dir = dir.to_path_buf();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(resolved)
            .args(&args)
            .current_dir(dir)
            .output()
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r.map_err(|e| e.to_string()));
    match output {
        Ok(o) => {
            let text = String::from_utf8_lossy(&o.stdout);
            let summary = text
                .lines()
                .filter(|l| {
                    l.starts_with("# pass")
                        || l.starts_with("# fail")
                        || l.starts_with("ℹ pass")
                        || l.starts_with("ℹ fail")
                })
                .collect::<Vec<_>>()
                .join(", ");
            (
                o.status.success(),
                if summary.is_empty() {
                    format!("exit {}", o.status.code().unwrap_or(-1))
                } else {
                    summary
                },
            )
        }
        Err(e) => (false, e),
    }
}
