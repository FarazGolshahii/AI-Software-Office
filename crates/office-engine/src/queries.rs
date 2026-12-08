//! Read-side queries for the Phase 2 screens: role templates and starter teams, the Settings
//! page, the workspace check of Onboarding, the approval gate review, the delivery report and
//! the integration diff (plan P2.5, P2.7, P2.14, P2.18, P2.20).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use office_db::{
    config as db_config, decisions as db_decisions, money as db_money, projects as db_projects,
    wiki as db_wiki, work as db_work,
};
use office_protocol::*;
use office_sandbox::git;

use crate::Engine;
use crate::commands::{CmdResult, db};
use crate::templates::TEAM_SEEDS;

/// Biggest document sent to the gate page (text) and the biggest file in the merge view.
const MAX_DOC_BYTES: usize = 256 * 1024;
const MAX_DIFF_FILES: usize = 400;
const MAX_DIFF_FILE_BYTES: usize = 512 * 1024;

fn team_description(key: &str, seats: usize) -> String {
    match key {
        "full-stack" => {
            "Analyst, architect, designer, two developers, QA and Sam: the whole pipeline.".into()
        }
        "core-five" => "Analyst, architect, two developers and QA, plus Sam. No designer.".into(),
        "scrum-only" => "Sam alone. You hire everyone else yourself.".into(),
        _ => format!("{seats} seats"),
    }
}

/// `MARKDOWN`, `CSS`, `SVG`, `IMAGE` or `TEXT` from a path.
pub fn doc_kind(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" | "mdx" => "MARKDOWN",
        "css" | "scss" => "CSS",
        "svg" => "SVG",
        "png" | "jpg" | "jpeg" | "gif" | "webp" => "IMAGE",
        _ => "TEXT",
    }
}

fn mime_of(path: &str) -> &'static str {
    match Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    }
}

/// Standard base64 (RFC 4648) for `data:` URLs.
pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Reads a document for the gate page: text capped at 256 KiB, images as `data:` URLs.
fn read_document(root: &Path, path: &str) -> Option<(String, bool, i64)> {
    let full = root.join(path);
    let meta = std::fs::metadata(&full).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default();
    let bytes = std::fs::read(&full).ok()?;
    if doc_kind(path) == "IMAGE" {
        if bytes.len() > 4 * MAX_DOC_BYTES {
            return Some((String::new(), true, modified));
        }
        return Some((
            format!("data:{};base64,{}", mime_of(path), base64(&bytes)),
            false,
            modified,
        ));
    }
    let truncated = bytes.len() > MAX_DOC_BYTES;
    let mut text = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_DOC_BYTES)]).into_owned();
    if truncated {
        // Do not cut a multi-byte character in half.
        while !text.is_empty() && text.ends_with('\u{FFFD}') {
            text.pop();
        }
    }
    Some((text, truncated, modified))
}

/// Title for a file: the first markdown heading, else the file name.
fn title_of(path: &str, content: &str, kind: &str) -> String {
    if kind == "MARKDOWN"
        && let Some(line) = content.lines().find(|l| l.starts_with("# "))
    {
        return line.trim_start_matches("# ").trim().to_owned();
    }
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

/// Lines added and removed between two texts (multiset of lines; cheap and good enough for
/// the outputs list).
pub fn line_delta(old: Option<&str>, new: Option<&str>) -> (u32, u32) {
    let mut counts: BTreeMap<&str, i64> = BTreeMap::new();
    for l in old.unwrap_or_default().lines() {
        *counts.entry(l).or_default() -= 1;
    }
    for l in new.unwrap_or_default().lines() {
        *counts.entry(l).or_default() += 1;
    }
    let added = counts.values().filter(|v| **v > 0).sum::<i64>();
    let removed = -counts.values().filter(|v| **v < 0).sum::<i64>();
    (added as u32, removed as u32)
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|b| *b == 0)
}

/// Checks a folder without changing it (Onboarding step 2).
pub fn inspect_workspace(path: &Path) -> WorkspaceCheck {
    let meta = std::fs::metadata(path);
    let exists = meta.is_ok();
    let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
    let writable = is_dir && {
        let probe = path.join(format!(
            ".virtual-office-probe-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        let ok = std::fs::write(&probe, b"probe").is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    };
    let info = if is_dir {
        git::inspect(path)
    } else {
        git::RepoInfo {
            is_repo: false,
            has_commits: false,
            branch: None,
            head: None,
        }
    };
    let entries = if is_dir {
        std::fs::read_dir(path)
            .map(|d| d.take(10_000).count() as u32)
            .unwrap_or_default()
    } else {
        0
    };
    WorkspaceCheck {
        path: path.to_string_lossy().into_owned(),
        exists,
        is_dir,
        writable,
        is_repo: info.is_repo,
        has_commits: info.has_commits,
        branch: info.branch,
        free_mb: if exists {
            crate::recovery::free_disk_mb(path)
        } else {
            None
        },
        entries,
        used_by: None,
    }
}

fn same_path(a: &str, b: &str) -> bool {
    let norm = |p: &str| {
        let s = p.replace('\\', "/").trim_end_matches('/').to_owned();
        if cfg!(windows) {
            s.to_ascii_lowercase()
        } else {
            s
        }
    };
    norm(a) == norm(b)
}

impl Engine {
    pub(crate) fn get_templates(&self) -> CmdResult {
        let roles = self.templates.roles();
        let teams = TEAM_SEEDS
            .iter()
            .map(|(key, name, roles)| TeamTemplate {
                key: (*key).into(),
                name: (*name).into(),
                description: team_description(key, roles.len()),
                roles: roles.iter().map(|r| (*r).into()).collect(),
            })
            .collect();
        Ok(Some(CommandResult::Templates { roles, teams }))
    }

    pub(crate) async fn get_settings(&self, project_id: Option<ProjectId>) -> CmdResult {
        let data_dir = self.config.home.to_string_lossy().into_owned();
        let streams = self.stream_limit.load(std::sync::atomic::Ordering::Relaxed) as u32;
        let (settings, pricing, policy, standing) = self
            .db
            .read(move |c| {
                let settings = AppSettings {
                    max_active_streams: db_config::get_setting(c, "max_active_streams", streams)?,
                    max_build_runners: db_config::get_setting(c, "max_build_runners", 2u32)?,
                    subprocess_timeout_s: db_config::get_setting(
                        c,
                        "subprocess_timeout_s",
                        120u32,
                    )?,
                    redact_secrets: db_config::get_setting(c, "redact_secrets", true)?,
                    tool_log_retention_days: db_config::get_setting(
                        c,
                        "tool_log_retention_days",
                        30u32,
                    )?,
                    keep_working_on_close: db_config::get_setting(
                        c,
                        "keep_working_on_close",
                        true,
                    )?,
                    theme: db_config::get_setting(c, "theme", "system".to_owned())?,
                    data_dir,
                };
                let standing = match &project_id {
                    Some(p) => db_decisions::standing_permissions(c, p)?,
                    None => Vec::new(),
                };
                Ok((
                    settings,
                    db_money::prices(c)?,
                    db_config::policy_rules(c)?,
                    standing,
                ))
            })
            .await
            .map_err(db)?;
        Ok(Some(CommandResult::Settings {
            settings,
            pricing,
            policy,
            standing,
        }))
    }

    pub(crate) async fn check_workspace(&self, path: &str) -> CmdResult {
        if path.trim().is_empty() {
            return Err(ErrorInfo::invalid("choose a folder"));
        }
        let p = PathBuf::from(path.trim());
        let mut check = tokio::task::spawn_blocking(move || inspect_workspace(&p))
            .await
            .map_err(|e| ErrorInfo::internal(e.to_string()))?;
        let projects = self.db.read(db_projects::list).await.map_err(db)?;
        check.used_by = projects
            .into_iter()
            .find(|p| {
                p.status != ProjectStatus::Archived && same_path(&p.workspace_path, &check.path)
            })
            .map(|p| p.name);
        Ok(Some(CommandResult::Workspace { check }))
    }

    pub(crate) async fn init_git_repo(&self, path: &str) -> CmdResult {
        let p = PathBuf::from(path.trim());
        if !p.is_dir() {
            return Err(ErrorInfo::not_found(format!("folder {}", p.display())));
        }
        let info = git::inspect(&p);
        if info.is_repo {
            return Err(ErrorInfo::new(
                ErrorCode::ErrConflict,
                if info.has_commits {
                    "this folder is already a git repository"
                } else {
                    "this repository has no commits yet; commit once, then try again"
                },
            ));
        }
        let ws = p.clone();
        tokio::task::spawn_blocking(move || git::init(&ws))
            .await
            .map_err(|e| ErrorInfo::internal(e.to_string()))?
            .map_err(|e| ErrorInfo::internal(e.to_string()))?;
        self.check_workspace(&p.to_string_lossy()).await
    }

    pub(crate) async fn gate_review(&self, task_id: &str) -> CmdResult {
        let rt = self.task_runtime(task_id).await?;
        let (task, deliverables, unlocks, spent, project_id, agents) = {
            let state = rt.state.lock().await;
            let task = state.task(task_id)?.clone();
            if task.kind != TaskKind::Gate {
                return Err(ErrorInfo::invalid(format!(
                    "{} is not an approval gate",
                    task.key
                )));
            }
            let deliverables: Vec<Task> = task
                .depends_on
                .iter()
                .filter_map(|d| state.tasks.get(d).cloned())
                .collect();
            // Everything downstream of the gate, up to (and including) the next gate.
            let mut unlocks: Vec<Task> = Vec::new();
            let mut seen: HashSet<String> = HashSet::new();
            let mut frontier = vec![task.id.clone()];
            while let Some(id) = frontier.pop() {
                for t in state.tasks.values() {
                    if t.depends_on.contains(&id) && seen.insert(t.id.clone()) {
                        if t.kind == TaskKind::Work {
                            frontier.push(t.id.clone());
                        }
                        unlocks.push(t.clone());
                    }
                }
            }
            unlocks.sort_by_key(|t| t.seq);
            (
                task,
                deliverables,
                unlocks,
                state.project.spent_usd,
                state.project.id.clone(),
                state.agents.clone(),
            )
        };
        let ids: Vec<String> = deliverables.iter().map(|t| t.id.clone()).collect();
        let pid = project_id.clone();
        let gid = task.id.clone();
        let (turns, docs, approvals, alerts) = self
            .db
            .read(move |c| {
                let mut turns = Vec::new();
                for id in &ids {
                    turns.push((id.clone(), db_work::turns_for_task(c, id)?));
                }
                Ok((
                    turns,
                    db_wiki::docs(c, &pid)?,
                    db_decisions::pending_approvals(c, &pid)?,
                    db_decisions::open_alerts(c, &pid)?,
                ))
            })
            .await
            .map_err(db)?;
        let approval = approvals
            .iter()
            .find(|a| {
                a.task_id.as_deref() == Some(gid.as_str())
                    && matches!(a.kind, ApprovalKind::Gate | ApprovalKind::RouteGate)
            })
            .cloned();

        // The documents: files the deliverables wrote, else library docs their authors own.
        let mut documents: Vec<GateDocument> = Vec::new();
        let mut seen_paths: BTreeSet<String> = BTreeSet::new();
        for d in &deliverables {
            let mut paths: Vec<String> = Vec::new();
            if let Some((_, ts)) = turns.iter().find(|(id, _)| *id == d.id) {
                for t in ts {
                    for f in &t.files {
                        if f.action != FileAction::Deleted && !paths.contains(&f.path) {
                            paths.push(f.path.clone());
                        }
                    }
                }
            }
            if paths.is_empty()
                && let Some(owner) = &d.assigned_agent_id
            {
                // In the order they were written, as the turns would list them.
                let mut owned: Vec<&WikiDoc> = docs
                    .iter()
                    .filter(|w| w.owner_agent_id.as_deref() == Some(owner.as_str()))
                    .collect();
                owned.sort_by_key(|w| w.updated_at);
                paths.extend(owned.into_iter().map(|w| w.path.clone()));
            }
            for path in paths {
                if !seen_paths.insert(path.clone()) {
                    continue;
                }
                let Some((content, truncated, modified)) = read_document(&rt.workdir, &path) else {
                    continue;
                };
                let kind = doc_kind(&path);
                let doc = docs.iter().find(|w| w.path == path);
                documents.push(GateDocument {
                    title: doc
                        .map(|w| w.title.clone())
                        .unwrap_or_else(|| title_of(&path, &content, kind)),
                    doc_id: doc.map(|w| w.id.clone()),
                    author_agent_id: d.assigned_agent_id.clone(),
                    rev_label: doc
                        .map(|w| w.current_rev.clone())
                        .unwrap_or_else(|| "v1".into()),
                    updated_at: doc.map(|w| w.updated_at).unwrap_or(modified),
                    kind: kind.into(),
                    content,
                    truncated,
                    path,
                });
            }
        }
        // Documents first, then the rest (CSS, images, text), each in authoring order.
        documents.sort_by_key(|d| match d.kind.as_str() {
            "MARKDOWN" => 0,
            "SVG" | "IMAGE" => 1,
            "CSS" => 2,
            _ => 3,
        });

        // Sam's pre-check (rules; the model check comes with P4.2).
        let mut checks = Vec::new();
        let open: Vec<&Task> = deliverables
            .iter()
            .filter(|t| t.status != TaskStatus::Done)
            .collect();
        checks.push(GateCheck {
            passed: open.is_empty(),
            text: if open.is_empty() {
                format!("All {} deliverables are finished.", deliverables.len())
            } else {
                format!(
                    "{} still in progress: {}.",
                    if open.len() == 1 {
                        "One deliverable is"
                    } else {
                        "Some deliverables are"
                    },
                    open.iter()
                        .map(|t| t.key.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            },
        });
        let without_docs: Vec<&Task> = deliverables
            .iter()
            .filter(|d| {
                !documents
                    .iter()
                    .any(|doc| doc.author_agent_id == d.assigned_agent_id)
            })
            .collect();
        checks.push(GateCheck {
            passed: without_docs.is_empty(),
            text: if without_docs.is_empty() {
                format!(
                    "{} documents to review, each from its author.",
                    documents.len()
                )
            } else {
                format!(
                    "No document found for {}. Check the workspace before you approve.",
                    without_docs
                        .iter()
                        .map(|t| t.key.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            },
        });
        for d in deliverables.iter().filter(|d| d.rework_count > 0) {
            checks.push(GateCheck {
                passed: false,
                text: format!(
                    "{} went through {} rework round{} before it passed. Your call whether that is settled.",
                    d.key,
                    d.rework_count,
                    if d.rework_count == 1 { "" } else { "s" }
                ),
            });
        }
        let questions = approvals
            .iter()
            .filter(|a| a.kind == ApprovalKind::Question)
            .count();
        checks.push(GateCheck {
            passed: questions == 0,
            text: if questions == 0 {
                "No open questions from the team.".into()
            } else {
                format!("{questions} question(s) from the team are still waiting for you.")
            },
        });
        let blocked = alerts
            .iter()
            .filter(|a| {
                a.severity == AlertSeverity::Security
                    && a.task_id
                        .as_ref()
                        .is_some_and(|t| deliverables.iter().any(|d| &d.id == t))
            })
            .count();
        checks.push(GateCheck {
            passed: blocked == 0,
            text: if blocked == 0 {
                "The sandbox blocked nothing while these were written.".into()
            } else {
                format!("The sandbox blocked {blocked} command(s) while these were written.")
            },
        });
        let _ = agents;
        Ok(Some(CommandResult::GateReview {
            review: Box::new(GateReview {
                task,
                approval,
                deliverables,
                documents,
                checks,
                unlocks,
                spent_usd: spent,
            }),
        }))
    }

    /// Files changed on the integration branch since the project started, both sides.
    async fn integration_changes(
        &self,
        rt: &crate::runtime::ProjectRuntime,
    ) -> Result<(String, String, Vec<DiffFile>, bool), ErrorInfo> {
        let Some(repo) = rt.repo.clone() else {
            return Err(ErrorInfo::new(
                ErrorCode::ErrUnsupported,
                "this project has no git repository, so there is no diff",
            ));
        };
        let branch = repo.integration_branch();
        tokio::task::spawn_blocking(move || {
            let (base, changes) = repo
                .integration_changes()
                .map_err(|e| ErrorInfo::internal(e.to_string()))?;
            let truncated = changes.len() > MAX_DIFF_FILES;
            let files = changes
                .into_iter()
                .take(MAX_DIFF_FILES)
                .map(|c| {
                    let binary = c.old.as_deref().is_some_and(is_binary)
                        || c.new.as_deref().is_some_and(is_binary);
                    let text = |b: Option<Vec<u8>>| {
                        b.filter(|b| !binary && b.len() <= MAX_DIFF_FILE_BYTES)
                            .map(|b| String::from_utf8_lossy(&b).into_owned())
                    };
                    let action = match (&c.old, &c.new) {
                        (None, Some(_)) => FileAction::Created,
                        (Some(_), None) => FileAction::Deleted,
                        _ => FileAction::Modified,
                    };
                    DiffFile {
                        path: c.path,
                        action,
                        old: text(c.old),
                        new: text(c.new),
                        binary,
                    }
                })
                .collect();
            Ok((base, branch, files, truncated))
        })
        .await
        .map_err(|e| ErrorInfo::internal(e.to_string()))?
    }

    pub(crate) async fn integration_diff(&self, project_id: &str) -> CmdResult {
        let rt = self.runtime(project_id)?;
        let (base, branch, files, truncated) = self.integration_changes(&rt).await?;
        Ok(Some(CommandResult::IntegrationDiff {
            diff: IntegrationDiff {
                base,
                branch,
                files,
                truncated,
            },
        }))
    }

    pub(crate) async fn delivery_report(&self, project_id: &str) -> CmdResult {
        let rt = self.runtime(project_id)?;
        let (project, tasks, agents, names, budget) = {
            let state = rt.state.lock().await;
            let budget = self.budget_snapshot(&state).await;
            (
                state.project.clone(),
                state.tasks.values().cloned().collect::<Vec<Task>>(),
                state.agents.keys().cloned().collect::<Vec<String>>(),
                state
                    .agents
                    .values()
                    .map(|a| (a.id.clone(), a.name.clone()))
                    .collect::<BTreeMap<String, String>>(),
                budget,
            )
        };
        let branch = rt
            .repo
            .as_ref()
            .map(|r| r.integration_branch())
            .unwrap_or_else(|| format!("{}{}", git::BRANCH_PREFIX, project.slug));
        let pid = project.id.clone();
        let (handoffs, directed) = self
            .db
            .read(move |c| {
                let mut directed: HashSet<String> = HashSet::new();
                for a in &agents {
                    for d in db_work::directives_for_agent(c, a)? {
                        if let Some(t) = d.task_id {
                            directed.insert(t);
                        }
                    }
                }
                Ok((db_work::handoffs_for_project(c, &pid)?, directed))
            })
            .await
            .map_err(db)?;

        let work: Vec<&Task> = tasks.iter().filter(|t| t.kind == TaskKind::Work).collect();
        let done: Vec<&&Task> = work
            .iter()
            .filter(|t| t.status == TaskStatus::Done)
            .collect();
        let started = project.started_at.unwrap_or(project.created_at);
        // Evidence that passed: nothing failed and no defect came with it.
        let passed = |h: &Handoff| {
            h.packet.defect_report.is_none()
                && h.packet
                    .verification_evidence
                    .as_ref()
                    .is_some_and(|ev| ev.exit_code.is_none_or(|c| c == 0))
        };
        // The business KPI: from the brief to the first QA-approved build, which is the first
        // approval whose test run passed; without evidence, the first build task done.
        let first_build_ms = handoffs
            .iter()
            .filter(|h| h.route_condition.eq_ignore_ascii_case("APPROVED") && passed(h))
            .map(|h| h.created_at)
            .min()
            .or_else(|| {
                work.iter()
                    .filter(|t| t.phase == Phase::Build && t.status == TaskStatus::Done)
                    .filter_map(|t| t.completed_at)
                    .min()
            })
            .map(|at| (at - started).max(0));
        let tasks_without_you = done.iter().filter(|t| !directed.contains(&t.id)).count() as u32;
        let mut stepped_in: Vec<&Task> = done
            .iter()
            .map(|t| **t)
            .filter(|t| directed.contains(&t.id))
            .collect();
        stepped_in.sort_by_key(|t| t.seq);
        let stepped_in: Vec<String> = stepped_in.into_iter().map(|t| t.key.clone()).collect();
        let planned_stories = handoffs
            .iter()
            .rev()
            .find_map(|h| h.packet.plan.as_ref().and_then(|p| p.stories));
        let user_stories = planned_stories
            .unwrap_or_else(|| work.iter().filter(|t| t.phase == Phase::Build).count() as u32);

        // Verification: the latest handoff with evidence for each task, in the order they ran.
        let mut tested: Vec<(&Task, &Handoff)> = work
            .iter()
            .filter_map(|t| {
                handoffs
                    .iter()
                    .filter(|h| h.task_id == t.id && h.packet.verification_evidence.is_some())
                    .max_by_key(|h| h.created_at)
                    .map(|h| (*t, h))
            })
            .collect();
        tested.sort_by_key(|(t, h)| (h.created_at, t.seq));
        let mut verification: Vec<VerificationItem> = Vec::new();
        for (t, h) in tested {
            let ev = h
                .packet
                .verification_evidence
                .clone()
                .unwrap_or(VerificationEvidence {
                    commands_executed: Vec::new(),
                    exit_code: None,
                    summary: String::new(),
                });
            verification.push(VerificationItem {
                task_id: t.id.clone(),
                key: t.key.clone(),
                title: t.title.clone(),
                passed: passed(h),
                commands: ev.commands_executed,
                summary: if ev.summary.is_empty() {
                    h.summary.clone()
                } else {
                    ev.summary
                },
            });
        }

        // Open questions left in each task's final handoff, oldest first.
        let mut last: Vec<(&Task, &Handoff)> = work
            .iter()
            .filter_map(|t| {
                handoffs
                    .iter()
                    .filter(|h| h.task_id == t.id)
                    .max_by_key(|h| h.created_at)
                    .map(|h| (*t, h))
            })
            .collect();
        last.sort_by_key(|(t, h)| (h.created_at, t.seq));
        let mut open_questions: Vec<String> = Vec::new();
        for (_, h) in last {
            for q in &h.packet.open_questions_for_next_agent {
                if !open_questions.contains(q) {
                    open_questions.push(q.clone());
                }
            }
        }
        open_questions.truncate(12);

        // How it went.
        let mut timeline = vec![TimelineEntry {
            at: started,
            label: "Project started".into(),
            kind: "START".into(),
            detail: String::new(),
        }];
        for t in tasks
            .iter()
            .filter(|t| t.kind == TaskKind::Gate && t.status == TaskStatus::Done)
        {
            if let Some(at) = t.completed_at {
                timeline.push(TimelineEntry {
                    at,
                    label: format!("{} approved", t.title),
                    kind: "GATE".into(),
                    detail: String::new(),
                });
            }
        }
        for phase in [
            Phase::Discovery,
            Phase::Blueprint,
            Phase::Build,
            Phase::Verify,
            Phase::Deliver,
        ] {
            let in_phase: Vec<&&Task> = work.iter().filter(|t| t.phase == phase).collect();
            if in_phase.is_empty() || in_phase.iter().any(|t| t.status != TaskStatus::Done) {
                continue;
            }
            if let Some(at) = in_phase.iter().filter_map(|t| t.completed_at).max() {
                let name = phase.as_str();
                let label = format!("{}{} done", &name[..1], name[1..].to_ascii_lowercase());
                timeline.push(TimelineEntry {
                    at,
                    label,
                    kind: "PHASE".into(),
                    detail: phase_detail(&in_phase, &names, &directed),
                });
            }
        }
        for t in work
            .iter()
            .filter(|t| t.rework_count > 0 && t.status == TaskStatus::Done)
        {
            if let Some(at) = t.completed_at {
                timeline.push(TimelineEntry {
                    at,
                    label: format!(
                        "{} passed after {} rework round{}",
                        t.key,
                        t.rework_count,
                        if t.rework_count == 1 { "" } else { "s" }
                    ),
                    kind: "REWORK".into(),
                    detail: String::new(),
                });
            }
        }
        if let Some(at) = project.completed_at {
            timeline.push(TimelineEntry {
                at,
                label: "Delivered".into(),
                kind: "DELIVERED".into(),
                detail: String::new(),
            });
        }
        timeline.sort_by_key(|e| e.at);

        let outputs = match self.integration_changes(&rt).await {
            Ok((_, _, files, _)) => files
                .into_iter()
                .map(|f| {
                    let (added, removed) = line_delta(f.old.as_deref(), f.new.as_deref());
                    DeliveredFile {
                        path: f.path,
                        action: f.action,
                        added,
                        removed,
                    }
                })
                .collect(),
            Err(_) => Vec::new(),
        };

        Ok(Some(CommandResult::DeliveryReport {
            report: Box::new(DeliveryReport {
                branch,
                total_cost_usd: project.spent_usd,
                first_build_ms,
                tasks_done: done.len() as u32,
                tasks_total: work.len() as u32,
                tasks_without_you,
                stepped_in,
                user_stories,
                verification,
                outputs,
                by_agent: budget.agent_breakdown,
                timeline,
                open_questions,
                project,
            }),
        }))
    }
}

/// "Omar and Lena, 4 tasks." for a phase in "How it went": who did its tasks (most tasks
/// first), and the tasks you stepped into; one task reads "Nora: PRD and user stories.".
fn phase_detail(
    in_phase: &[&&Task],
    names: &BTreeMap<String, String>,
    directed: &HashSet<String>,
) -> String {
    let mut by_agent: Vec<(String, usize, i64)> = Vec::new();
    for t in in_phase {
        let Some(name) = t.assigned_agent_id.as_ref().and_then(|id| names.get(id)) else {
            continue;
        };
        let at = t.completed_at.unwrap_or(i64::MAX);
        match by_agent.iter_mut().find(|(n, _, _)| n == name) {
            Some(entry) => {
                entry.1 += 1;
                entry.2 = entry.2.min(at);
            }
            None => by_agent.push((name.clone(), 1, at)),
        }
    }
    by_agent.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
    let who = and_list(&by_agent.into_iter().map(|(n, _, _)| n).collect::<Vec<_>>());
    if let [only] = in_phase {
        return if who.is_empty() {
            format!("{}.", only.title)
        } else {
            format!("{who}: {}.", only.title)
        };
    }
    let mut stepped: Vec<&&&Task> = in_phase
        .iter()
        .filter(|t| directed.contains(&t.id))
        .collect();
    stepped.sort_by_key(|t| t.seq);
    let stepped = and_list(&stepped.iter().map(|t| t.key.clone()).collect::<Vec<_>>());
    let mut out = if who.is_empty() {
        format!("{} tasks", in_phase.len())
    } else {
        format!("{who}, {} tasks", in_phase.len())
    };
    if !stepped.is_empty() {
        out.push_str(&format!("; you stepped in on {stepped}"));
    }
    out.push('.');
    out
}

/// `["Omar", "Lena", "Kai"]` → `Omar, Lena and Kai`.
fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc_4648_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn document_kinds_follow_the_extension() {
        assert_eq!(doc_kind("docs/ARCHITECTURE.md"), "MARKDOWN");
        assert_eq!(doc_kind("design/tokens.css"), "CSS");
        assert_eq!(doc_kind("design/board.svg"), "SVG");
        assert_eq!(doc_kind("design/board.PNG"), "IMAGE");
        assert_eq!(doc_kind("src/main.rs"), "TEXT");
    }

    #[test]
    fn line_delta_counts_added_and_removed_lines() {
        assert_eq!(line_delta(None, Some("a\nb\n")), (2, 0));
        assert_eq!(line_delta(Some("a\nb\n"), None), (0, 2));
        assert_eq!(line_delta(Some("a\nb\nc"), Some("a\nB\nc\nd")), (2, 1));
    }

    #[test]
    fn a_missing_folder_is_reported_without_errors() {
        let check = inspect_workspace(Path::new("Z:/definitely/not/here/office"));
        assert!(!check.exists);
        assert!(!check.is_dir);
        assert!(!check.writable);
        assert!(!check.is_repo);
    }

    #[test]
    fn a_plain_folder_is_writable_but_not_a_repo() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("README.md"), "# Hi\n").unwrap();
        let check = inspect_workspace(dir.path());
        assert!(check.exists && check.is_dir && check.writable);
        assert!(!check.is_repo);
        assert_eq!(check.entries, 1, "the write probe is cleaned up");
        assert!(check.free_mb.is_some());
    }

    #[test]
    fn titles_come_from_the_first_heading() {
        assert_eq!(
            title_of("docs/A.md", "intro\n# Architecture\n", "MARKDOWN"),
            "Architecture"
        );
        assert_eq!(
            title_of("design/tokens.css", ":root{}", "CSS"),
            "tokens.css"
        );
    }

    #[test]
    fn phases_say_who_did_the_work() {
        let task = |seq: u32, agent: &str, title: &str, done_at: i64| Task {
            id: format!("t{seq}"),
            seq,
            key: format!("TSK-{seq}"),
            title: title.into(),
            assigned_agent_id: Some(agent.into()),
            completed_at: Some(done_at),
            ..office_protocol::samples::task()
        };
        let names: BTreeMap<String, String> = [
            ("omar", "Omar"),
            ("lena", "Lena"),
            ("kai", "Kai"),
            ("ravi", "Ravi"),
        ]
        .into_iter()
        .map(|(id, n)| (id.to_string(), n.to_string()))
        .collect();
        let none = HashSet::new();

        let prd = task(101, "nora", "PRD and user stories", 1);
        assert_eq!(
            phase_detail(&[&&prd], &names, &none),
            "PRD and user stories.",
            "an unknown agent is left out"
        );
        let arch = task(102, "omar", "System architecture", 3);
        assert_eq!(
            phase_detail(&[&&arch], &names, &none),
            "Omar: System architecture."
        );

        let (a, b, c) = (
            task(103, "omar", "API", 4),
            task(104, "lena", "Tokens", 6),
            task(105, "lena", "Wireframes", 5),
        );
        assert_eq!(
            phase_detail(&[&&arch, &&a, &&b, &&c], &names, &none),
            "Omar and Lena, 4 tasks.",
            "ties go to whoever finished first"
        );

        let (k, r1, r2) = (
            task(111, "kai", "Board", 9),
            task(108, "ravi", "Auth", 8),
            task(109, "ravi", "Workspaces", 7),
        );
        let directed: HashSet<String> = ["t111".to_string(), "t108".to_string()]
            .into_iter()
            .collect();
        assert_eq!(
            phase_detail(&[&&k, &&r1, &&r2], &names, &directed),
            "Ravi and Kai, 3 tasks; you stepped in on TSK-108 and TSK-111."
        );
        assert_eq!(
            and_list(&["A".into(), "B".into(), "C".into()]),
            "A, B and C"
        );
        assert_eq!(and_list(&[]), "");
    }
}
