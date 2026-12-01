//! The agent turn loop (plan P1.7): stream a model turn, run its tool calls through the
//! sandbox, feed the results back, repeat until `submit_handoff`.
//!
//! A worker drives one agent on one task. It stops at step boundaries for budget freezes,
//! "Pause all" and spend caps, parks on approvals and questions (the conversation is kept in
//! memory, so a resumed worker never repeats a tool call), and stops within milliseconds when
//! cancelled (tap on the shoulder): the model stream is dropped, unexecuted calls are answered
//! "not executed", and its file leases are released as the turn's guards drop.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use office_db::{decisions as db_decisions, wiki as db_wiki, work as db_work};
use office_llm::{ChatRequest, LlmError, Message, RouterNotice, StreamEvent, ToolCall, ToolSpec};
use office_protocol::*;
use office_sandbox::env::{sandbox_dirs, scrubbed_env};
use office_sandbox::tools::FileChange;
use office_sandbox::{
    PathPolicy, PolicyContext, RunSpec, SandboxError, Standing, StreamRedactor, Verdict,
};
use office_scrum::AlertSpec;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::Engine;
use crate::leases::LeaseGuard;
use crate::prompt::{self, names};
use crate::runtime::{Conversation, PendingCall, PendingKind, ProjectRuntime, StopCause};

/// Characters of a tool result fed back to the model.
const RESULT_LIMIT: usize = 12_000;

/// Key of an agent's conversation about a task.
pub fn conversation_key(task_id: &str, agent_id: &str) -> String {
    format!("{task_id}:{agent_id}")
}

/// Everything a worker needs to start.
pub struct WorkerArgs {
    pub id: u64,
    pub agent_id: AgentId,
    pub task_id: TaskId,
    pub cancel: CancellationToken,
    pub cause: Arc<Mutex<Option<StopCause>>>,
    pub stopped: Arc<tokio::sync::Notify>,
}

/// How a worker ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exit {
    /// The handoff was routed; the conversation is over.
    Finished,
    /// Parked (approval, question, budget, pause); states already set.
    Parked,
    /// Cancelled from outside; the handler sets states.
    Cancelled,
    /// Nothing to do (task taken away, agent gone).
    Gone,
}

/// Per-turn bookkeeping.
struct TurnScope {
    turn: Turn,
    files: BTreeMap<String, TurnFile>,
    leases: HashMap<String, LeaseGuard>,
    ran_shell: bool,
}

impl TurnScope {
    fn note_file(&mut self, path: &str, action: FileAction, added: u32, removed: u32) {
        let lease = self.leases.contains_key(path);
        let entry = self.files.entry(path.to_owned()).or_insert(TurnFile {
            path: path.to_owned(),
            action,
            added: 0,
            removed: 0,
            lease,
        });
        if entry.action != FileAction::Created || action == FileAction::Deleted {
            entry.action = action;
        }
        entry.added += added;
        entry.removed += removed;
        entry.lease |= lease;
    }
}

/// What the boundary check hands the turn.
struct Ctx {
    agent: Agent,
    blueprint: AgentBlueprint,
    task: Task,
    reviewing: bool,
    discovery: bool,
    policy: Arc<PathPolicy>,
    tools: Vec<ToolSpec>,
    system: Vec<office_llm::SystemBlock>,
    first_message: Option<String>,
}

impl Ctx {
    /// The speech bubble while the agent works ("Reviewing TSK-104" for QA and other reviewers).
    fn bubble(&self) -> String {
        if self.reviewing {
            format!("Reviewing {}", self.task.key)
        } else {
            format!("Working on {}", self.task.key)
        }
    }
}

enum CallResult {
    Text {
        content: String,
        is_error: bool,
    },
    Pause(PendingCall),
    Handoff {
        packet: Box<HandoffPacket>,
        routes: Vec<HandsOffTo>,
    },
    Cancelled,
}

pub(crate) async fn run(engine: Engine, rt: Arc<ProjectRuntime>, args: WorkerArgs) {
    let key = conversation_key(&args.task_id, &args.agent_id);
    let mut conv = rt.take_conversation(&key);
    let exit = drive(&engine, &rt, &args, &mut conv).await;
    rt.forget_memory(&args.agent_id);
    if exit != Exit::Finished {
        rt.put_conversation(&key, conv);
    }
    if let Ok(mut workers) = rt.workers.lock()
        && workers.get(&args.agent_id).is_some_and(|w| w.id == args.id)
    {
        workers.remove(&args.agent_id);
    }
    args.stopped.notify_one();
    if exit != Exit::Cancelled {
        engine.schedule(&rt).await;
    }
}

async fn drive(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    args: &WorkerArgs,
    conv: &mut Conversation,
) -> Exit {
    let key = conversation_key(&args.task_id, &args.agent_id);
    loop {
        let ctx = match boundary(engine, rt, args, conv).await {
            Ok(ctx) => ctx,
            Err(exit) => return exit,
        };
        // A parked call whose approval was resolved.
        if let Some(pending) = conv.pending.clone() {
            match resolve_pending(engine, rt, &ctx, args, &pending).await {
                Some(result) => {
                    conv.messages.push(Message::Tool {
                        tool_call_id: pending.call.id.clone(),
                        name: pending.call.name.clone(),
                        content: clip(&result.0),
                        is_error: result.1,
                    });
                    conv.pending = None;
                }
                None => {
                    park(engine, rt, &ctx, "Waiting for you").await;
                    return Exit::Parked;
                }
            }
        }
        // Calls left over from the last assistant message.
        if !conv.remaining.is_empty() {
            let calls = std::mem::take(&mut conv.remaining);
            let mut scope = open_turn(engine, rt, &ctx, "-").await;
            let outcome = execute_calls(engine, rt, &ctx, args, conv, &calls, &mut scope).await;
            match finish_calls(engine, rt, &ctx, args, conv, scope, outcome).await {
                Some(exit) => return exit,
                None => continue,
            }
        }
        if let Some(first) = &ctx.first_message
            && conv.messages.is_empty()
        {
            conv.messages.push(Message::user(first.clone()));
        }
        rt.drain_notices(&key, conv);
        if !conv.notices.is_empty() {
            let text = format!("Updates while you worked:\n\n{}", conv.notices.join("\n\n"));
            conv.notices.clear();
            // Keep user and assistant turns alternating.
            match conv.messages.last_mut() {
                Some(Message::User { text: last }) => {
                    last.push_str("\n\n");
                    last.push_str(&text);
                }
                _ => conv.messages.push(Message::user(text)),
            }
        }

        // The model turn.
        let blueprint = &ctx.blueprint;
        let request = ChatRequest {
            model: blueprint.llm_config.primary_model.clone(),
            system: ctx.system.clone(),
            messages: conv.messages.clone(),
            tools: ctx.tools.clone(),
            temperature: blueprint.llm_config.temperature,
            max_tokens: blueprint.llm_config.max_tokens_per_turn,
        };
        let permit = match acquire_slot(engine, rt, &ctx, args).await {
            Some(p) => p,
            None => return cancelled(args),
        };
        let mut scope = open_turn(engine, rt, &ctx, &request.model).await;
        set_state(
            engine,
            rt,
            &ctx.agent.id,
            AgentState::Thinking,
            ctx.bubble(),
        )
        .await;
        engine
            .active_streams
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut extractor = CodeExtractor::default();
        let mut thought = rt_redactor(rt, &ctx.agent.id, StreamType::Thought, engine);
        let mut code = rt_redactor(rt, &ctx.agent.id, StreamType::Code, engine);
        let notices: Arc<Mutex<Vec<RouterNotice>>> = Arc::default();
        let result = {
            let (engine2, pid, agent_id, task_id) = (
                engine.clone(),
                rt.id.clone(),
                ctx.agent.id.clone(),
                ctx.task.id.clone(),
            );
            let emit = |stream: StreamType, text: String, path: Option<String>| {
                if !text.is_empty() {
                    engine2.emit(
                        Some(&pid),
                        &agent_id,
                        ServerEvent::TokenStreamChunk {
                            agent_id: agent_id.clone(),
                            task_id: Some(task_id.clone()),
                            stream_type: stream,
                            delta_text: text,
                            path,
                        },
                    );
                }
            };
            let mut on_event = |event: &StreamEvent| match event {
                StreamEvent::TextDelta(t) | StreamEvent::ReasoningDelta(t) => {
                    emit(StreamType::Thought, thought.push(t), None)
                }
                StreamEvent::ToolCallStart { index, name, .. } => extractor.start(*index, name),
                StreamEvent::ToolCallDelta {
                    index,
                    arguments_delta,
                } => {
                    if let Some(text) = extractor.feed(*index, arguments_delta) {
                        let path = extractor.path(*index);
                        emit(StreamType::Code, code.push(&text), path);
                    }
                }
                _ => {}
            };
            let notices2 = notices.clone();
            let mut on_notice = move |n: RouterNotice| {
                if let Ok(mut v) = notices2.lock() {
                    v.push(n);
                }
            };
            let r = engine
                .llm
                .complete(
                    &request,
                    blueprint.llm_config.fallback_model.as_deref(),
                    blueprint.llm_config.cache_prompts,
                    &args.cancel,
                    &mut on_event,
                    &mut on_notice,
                )
                .await;
            emit(StreamType::Thought, thought.finish(), None);
            emit(StreamType::Code, code.finish(), None);
            r
        };
        engine
            .active_streams
            .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        drop(permit);
        let completion = match result {
            Ok(c) => c,
            Err(LlmError::Cancelled) => {
                args.stopped.notify_one();
                close_turn(engine, rt, scope, TurnOutcome::Interrupted).await;
                return Exit::Cancelled;
            }
            Err(e) => {
                close_turn(engine, rt, scope, TurnOutcome::Failed).await;
                provider_failed(engine, rt, &ctx, &e).await;
                return Exit::Parked;
            }
        };
        // Money first: the call happened.
        {
            let mut state = rt.state.lock().await;
            let cost = engine
                .record_completion(
                    rt,
                    &mut state,
                    &ctx.agent.id,
                    Some(&ctx.task.id),
                    Some(&scope.turn.id),
                    LedgerPurpose::Turn,
                    &completion,
                )
                .await;
            scope.turn.cost_usd += cost;
            scope.turn.model_id = completion.model.clone();
        }
        report_router_notices(engine, rt, &ctx, &completion, &notices).await;
        conv.turns += 1;
        let mut calls = completion.tool_calls.clone();
        conv.messages.push(Message::Assistant {
            text: completion.text.clone(),
            tool_calls: calls.clone(),
        });
        rt.publish_memory(&args.agent_id, &conv.messages);
        if calls.is_empty() {
            if let Some(args_json) = footer_handoff(&completion.text) {
                let call = ToolCall {
                    id: "footer_handoff".into(),
                    name: names::SUBMIT_HANDOFF.into(),
                    arguments: args_json,
                };
                // Keep the transcript consistent: the footer becomes a real call.
                if let Some(Message::Assistant { tool_calls, .. }) = conv.messages.last_mut() {
                    tool_calls.push(call.clone());
                }
                calls.push(call);
            } else {
                conv.nudges += 1;
                close_turn(engine, rt, scope, TurnOutcome::Completed).await;
                if conv.nudges > 2 {
                    stuck(engine, rt, &ctx, "stopped without handing off").await;
                    return Exit::Parked;
                }
                conv.messages.push(Message::user(
                    "Keep going with your tools. When the task is done, call submit_handoff (exactly once).",
                ));
                continue;
            }
        }
        conv.nudges = 0;
        let outcome = execute_calls(engine, rt, &ctx, args, conv, &calls, &mut scope).await;
        rt.publish_memory(&args.agent_id, &conv.messages);
        if let Some(exit) = finish_calls(engine, rt, &ctx, args, conv, scope, outcome).await {
            return exit;
        }
    }
}

fn cancelled(args: &WorkerArgs) -> Exit {
    args.stopped.notify_one();
    Exit::Cancelled
}

/// What happened to a batch of tool calls.
enum CallsOutcome {
    Continue,
    Paused,
    Handoff {
        packet: Box<HandoffPacket>,
        routes: Vec<HandsOffTo>,
    },
    Cancelled,
}

async fn finish_calls(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    ctx: &Ctx,
    args: &WorkerArgs,
    conv: &mut Conversation,
    scope: TurnScope,
    outcome: CallsOutcome,
) -> Option<Exit> {
    match outcome {
        CallsOutcome::Continue => {
            close_turn(engine, rt, scope, TurnOutcome::Completed).await;
            None
        }
        CallsOutcome::Paused => {
            close_turn(engine, rt, scope, TurnOutcome::Completed).await;
            park(engine, rt, ctx, "Waiting for you").await;
            Some(Exit::Parked)
        }
        CallsOutcome::Cancelled => {
            args.stopped.notify_one();
            close_turn(engine, rt, scope, TurnOutcome::Interrupted).await;
            Some(Exit::Cancelled)
        }
        CallsOutcome::Handoff { packet, routes } => {
            close_turn(engine, rt, scope, TurnOutcome::Handoff).await;
            let files = task_files(engine, &ctx.task.id).await;
            let mut state = rt.state.lock().await;
            match engine
                .route_handoff(
                    rt,
                    &mut state,
                    &ctx.agent.id,
                    &ctx.task.id,
                    *packet,
                    routes,
                    files,
                )
                .await
            {
                Ok(()) => {
                    conv.messages.clear();
                    Some(Exit::Finished)
                }
                Err(e) => {
                    drop(state);
                    tracing::warn!("handoff routing failed: {e}");
                    conv.messages.push(Message::user(format!(
                        "The office could not route your handoff: {}. Fix it and submit again.",
                        e.message
                    )));
                    None
                }
            }
        }
    }
}

/// Files the task's turns touched (for the task-branch commit).
async fn task_files(engine: &Engine, task_id: &str) -> Vec<String> {
    let t = task_id.to_owned();
    let turns = engine
        .db
        .read(move |c| db_work::turns_for_task(c, &t))
        .await
        .unwrap_or_default();
    let mut files: Vec<String> = turns
        .iter()
        .filter(|t| t.outcome != Some(TurnOutcome::Undone))
        .flat_map(|t| t.files.iter().map(|f| f.path.clone()))
        .collect();
    files.sort();
    files.dedup();
    files
}

/// Checks the step boundary and builds the turn context, or says why the worker stops.
async fn boundary(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    args: &WorkerArgs,
    conv: &Conversation,
) -> Result<Ctx, Exit> {
    if args.cancel.is_cancelled() {
        args.stopped.notify_one();
        return Err(Exit::Cancelled);
    }
    let mut state = rt.state.lock().await;
    let Some(agent) = state.agents.get(&args.agent_id).cloned() else {
        return Err(Exit::Gone);
    };
    let Some(task) = state.tasks.get(&args.task_id).cloned() else {
        return Err(Exit::Gone);
    };
    if task.assigned_agent_id.as_deref() != Some(agent.id.as_str())
        || matches!(
            task.status,
            TaskStatus::Done | TaskStatus::Blocked | TaskStatus::Backlog
        )
        || agent.frozen_reason == Some(FrozenReason::Benched)
    {
        return Err(Exit::Gone);
    }
    let reviewing = task.holder_role != task.assigned_role && task.holder_role == agent.role;
    // Office-wide stops, at a step boundary.
    if !state.running {
        if task.status == TaskStatus::Executing {
            let _ = engine
                .move_task(
                    rt,
                    &mut state,
                    &task.id,
                    TaskStatus::Assigned,
                    Some("office paused".into()),
                )
                .await;
        }
        let _ = engine
            .set_agent_state(
                rt,
                &mut state,
                &agent.id,
                AgentState::Frozen,
                Some(FrozenReason::Paused),
                Some(Some(task.id.clone())),
                Some("Paused".into()),
            )
            .await;
        return Err(Exit::Parked);
    }
    if state.disk_low {
        if task.status != TaskStatus::PausedHitl {
            let _ = engine
                .move_task(
                    rt,
                    &mut state,
                    &task.id,
                    TaskStatus::PausedHitl,
                    Some("low disk space".into()),
                )
                .await;
        }
        let _ = engine
            .set_agent_state(
                rt,
                &mut state,
                &agent.id,
                AgentState::Frozen,
                Some(FrozenReason::DiskLow),
                Some(Some(task.id.clone())),
                Some("Paused · low disk".into()),
            )
            .await;
        return Err(Exit::Parked);
    }
    if state.frozen.is_some() {
        if task.status != TaskStatus::PausedHitl {
            let _ = engine
                .move_task(
                    rt,
                    &mut state,
                    &task.id,
                    TaskStatus::PausedHitl,
                    Some("budget cap".into()),
                )
                .await;
        }
        let _ = engine
            .set_agent_state(
                rt,
                &mut state,
                &agent.id,
                AgentState::Frozen,
                Some(FrozenReason::BudgetCap),
                Some(Some(task.id.clone())),
                Some("Paused · budget cap".into()),
            )
            .await;
        return Err(Exit::Parked);
    }
    let Some(blueprint) = state.blueprints.get(&agent.id).cloned() else {
        return Err(Exit::Gone);
    };
    // Per-task spend cap: pause and ask (plan P1.7 "per-task caps").
    let cap = task
        .spend_cap_usd
        .or(blueprint.llm_config.task_spend_cap_usd);
    if conv.pending.is_none()
        && let Some(cap) = cap
        && task.spent_usd >= cap
    {
        drop(state);
        let approval = engine
            .create_approval(
                rt,
                ApprovalKind::SpendCap,
                Some(&task.id),
                Some(&agent.id),
                json!({ "cap_usd": cap, "spent_usd": task.spent_usd, "task_key": task.key }),
            )
            .await;
        if let Ok(approval) = approval {
            let mut spec = AlertSpec::new(
                AlertSeverity::NeedsYou,
                "SPEND_CAP",
                format!("SPEND_CAP:{}", task.id),
            )
            .titled(
                format!("{} reached its {} cap", task.key, office_scrum::money(cap)),
                format!(
                    "{} spent {} on it. Allow another {} or stop here.",
                    agent.name,
                    office_scrum::money(task.spent_usd),
                    office_scrum::money(cap)
                ),
            )
            .task(task.id.clone())
            .agent(agent.id.clone())
            .action(
                "APPROVE",
                "Allow more",
                Some(json!({ "approval_id": approval.id })),
            )
            .action("DENY", "Stop", Some(json!({ "approval_id": approval.id })));
            spec.approval_id = Some(approval.id.clone());
            engine.raise_alert(rt, spec).await;
            rt.with_conversation(&conversation_key(&task.id, &agent.id), |c| {
                c.pending = Some(PendingCall {
                    call: ToolCall {
                        id: "spend_cap".into(),
                        name: "spend_cap".into(),
                        arguments: String::new(),
                    },
                    approval_id: approval.id,
                    kind: PendingKind::SpendCap,
                })
            });
        }
        let mut state = rt.state.lock().await;
        let _ = engine
            .move_task(
                rt,
                &mut state,
                &task.id,
                TaskStatus::PausedHitl,
                Some("spend cap".into()),
            )
            .await;
        let _ = engine
            .set_agent_state(
                rt,
                &mut state,
                &agent.id,
                AgentState::PausedHitl,
                None,
                Some(Some(task.id.clone())),
                Some("Waiting for you".into()),
            )
            .await;
        return Err(Exit::Parked);
    }
    if conv.turns >= engine.config.max_turns_per_task {
        drop(state);
        let ctx_agent = agent.clone();
        stuck_raw(
            engine,
            rt,
            &ctx_agent,
            &task,
            &format!("used {} model turns without finishing", conv.turns),
        )
        .await;
        return Err(Exit::Parked);
    }
    // Move the task into its working status.
    let want = if reviewing {
        TaskStatus::InReview
    } else {
        TaskStatus::Executing
    };
    if task.status != want && conv.pending.is_none() {
        let _ = engine
            .move_task(
                rt,
                &mut state,
                &task.id,
                want,
                Some(format!("{} is working", agent.name)),
            )
            .await;
    }
    let team = state.team();
    let previous = task
        .previous_sender_id
        .as_deref()
        .and_then(|id| state.agents.get(id))
        .cloned();
    let deps: Vec<Task> = task
        .depends_on
        .iter()
        .filter_map(|d| state.tasks.get(d).cloned())
        .collect();
    let project = state.project.clone();
    let policy = engine
        .path_policy(rt, &agent, &blueprint)
        .map_err(|_| Exit::Gone)?;
    let task = state.tasks[&task.id].clone();
    drop(state);

    let discovery = task.phase == Phase::Discovery && !reviewing;
    let peer_roles: Vec<String> = blueprint
        .collaboration_topology
        .collaborates_with
        .iter()
        .map(|c| c.target_role.clone())
        .collect();
    let tools = prompt::tool_specs(
        &blueprint.capabilities_and_sandbox,
        !peer_roles.is_empty(),
        &blueprint.collaboration_topology.hands_off_to,
        discovery,
        &peer_roles,
    );
    let pid = rt.id.clone();
    let docs = engine
        .db
        .read(move |c| db_wiki::pinned_docs(c, &pid))
        .await
        .unwrap_or_default();
    let doc_texts: Vec<(String, String)> = docs
        .iter()
        .filter_map(|d| {
            std::fs::read_to_string(rt.workdir.join(&d.path))
                .ok()
                .map(|t| (d.path.clone(), t))
        })
        .collect();
    let first_message = if conv.messages.is_empty() {
        let (tid, aid) = (task.id.clone(), agent.id.clone());
        let (mut inbox, directives) = engine
            .db
            .read(move |c| {
                Ok((
                    db_work::inbox(c, &tid)?,
                    db_work::task_directives(c, &aid, &tid)?,
                ))
            })
            .await
            .unwrap_or_default();
        let people: Vec<Agent> = team.iter().map(|(a, _)| a.clone()).collect();
        prompt::name_senders(&mut inbox, &people);
        let dep_refs: Vec<&Task> = deps.iter().collect();
        let directive_texts: Vec<String> = directives.into_iter().map(|d| d.text).collect();
        for doc in &docs {
            let (doc_id, aid, reason) = (
                doc.id.clone(),
                agent.id.clone(),
                format!("Task start · {}", task.key),
            );
            let at = now_ms();
            let r2 = reason.clone();
            let _ = engine
                .db
                .write(move |tx| db_wiki::record_read(tx, &doc_id, &aid, &r2, at))
                .await;
            engine.emit(
                Some(&rt.id),
                &agent.id,
                ServerEvent::DocRead {
                    doc_id: doc.id.clone(),
                    agent_id: agent.id.clone(),
                    reason,
                    at,
                },
            );
        }
        Some(prompt::layer5(
            &project,
            &task,
            &dep_refs,
            &inbox,
            &directive_texts,
            &[],
            reviewing,
        ))
    } else {
        None
    };
    let system = prompt::system_blocks(
        prompt::ENVELOPE,
        &prompt::layer2(&blueprint),
        &prompt::layer3(&blueprint, &team, previous.as_ref()),
        &prompt::layer4(&doc_texts),
    );
    Ok(Ctx {
        agent,
        blueprint,
        task,
        reviewing,
        discovery,
        policy,
        tools,
        system,
        first_message,
    })
}

async fn set_state(
    engine: &Engine,
    rt: &ProjectRuntime,
    agent_id: &str,
    s: AgentState,
    bubble: String,
) {
    let mut state = rt.state.lock().await;
    let _ = engine
        .set_agent_state(rt, &mut state, agent_id, s, None, None, Some(bubble))
        .await;
}

/// Parks the agent and its task waiting for the CEO.
async fn park(engine: &Engine, rt: &ProjectRuntime, ctx: &Ctx, bubble: &str) {
    let mut state = rt.state.lock().await;
    if state
        .tasks
        .get(&ctx.task.id)
        .is_some_and(|t| t.status != TaskStatus::PausedHitl)
    {
        let _ = engine
            .move_task(
                rt,
                &mut state,
                &ctx.task.id,
                TaskStatus::PausedHitl,
                Some("waiting for you".into()),
            )
            .await;
    }
    let _ = engine
        .set_agent_state(
            rt,
            &mut state,
            &ctx.agent.id,
            AgentState::PausedHitl,
            None,
            Some(Some(ctx.task.id.clone())),
            Some(bubble.to_owned()),
        )
        .await;
}

async fn stuck(engine: &Engine, rt: &ProjectRuntime, ctx: &Ctx, why: &str) {
    stuck_raw(engine, rt, &ctx.agent, &ctx.task, why).await;
}

async fn stuck_raw(engine: &Engine, rt: &ProjectRuntime, agent: &Agent, task: &Task, why: &str) {
    let spec = AlertSpec::new(
        AlertSeverity::NeedsYou,
        "AGENT_STUCK",
        format!("AGENT_STUCK:{}", task.id),
    )
    .titled(
        format!("{} {} on {}", agent.name, why, task.key),
        "Tap them on the shoulder with a directive, or reassign the task.",
    )
    .task(task.id.clone())
    .agent(agent.id.clone())
    .action(
        "TAP",
        format!("Tap {} on the shoulder", agent.name),
        Some(json!({ "agent_id": agent.id })),
    )
    .action("REASSIGN", "Reassign", Some(json!({ "task_id": task.id })));
    engine.raise_alert(rt, spec).await;
    let mut state = rt.state.lock().await;
    if state
        .tasks
        .get(&task.id)
        .is_some_and(|t| t.status != TaskStatus::PausedHitl)
    {
        let _ = engine
            .move_task(
                rt,
                &mut state,
                &task.id,
                TaskStatus::PausedHitl,
                Some(why.to_owned()),
            )
            .await;
    }
    let _ = engine
        .set_agent_state(
            rt,
            &mut state,
            &agent.id,
            AgentState::PausedHitl,
            None,
            Some(Some(task.id.clone())),
            Some("Needs you".into()),
        )
        .await;
}

async fn provider_failed(engine: &Engine, rt: &ProjectRuntime, ctx: &Ctx, error: &LlmError) {
    let spec = AlertSpec::new(
        AlertSeverity::Critical,
        "PROVIDER_UNAVAILABLE",
        format!("PROVIDER_UNAVAILABLE:{}", ctx.agent.id),
    )
    .titled(
        format!("{} cannot reach a model", ctx.agent.name),
        format!("{error}. The task waits; check Settings → Providers, then resume."),
    )
    .agent(ctx.agent.id.clone())
    .task(ctx.task.id.clone())
    .action(
        "RESUME",
        "Try again",
        Some(json!({ "agent_id": ctx.agent.id })),
    );
    engine.raise_alert(rt, spec).await;
    park(engine, rt, ctx, "No model available").await;
}

async fn report_router_notices(
    engine: &Engine,
    rt: &ProjectRuntime,
    ctx: &Ctx,
    completion: &office_llm::Completion,
    notices: &Mutex<Vec<RouterNotice>>,
) {
    if !completion.is_fallback {
        return;
    }
    let retries: Vec<String> = notices
        .lock()
        .map(|n| {
            n.iter()
                .filter_map(|n| match n {
                    RouterNotice::Retrying { delay_ms, .. } => {
                        Some(format!("{:.0} s", *delay_ms as f64 / 1000.0))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let spec = AlertSpec::new(
        AlertSeverity::Info,
        "MODEL_FALLBACK",
        format!("MODEL_FALLBACK:{}:{}", ctx.agent.id, now_ms() / 600_000),
    )
    .titled(
        format!("{} used the fallback model", ctx.agent.name),
        format!(
            "{} failed{}. The turn ran on {}.",
            ctx.blueprint.llm_config.primary_model,
            if retries.is_empty() {
                String::new()
            } else {
                format!(" after retries at {}", retries.join(", "))
            },
            completion.model
        ),
    )
    .agent(ctx.agent.id.clone())
    .task(ctx.task.id.clone());
    engine.raise_alert(rt, spec).await;
}

/// Waits for a stream slot (`max_active_streams`), showing `WAITING_SLOT` meanwhile.
async fn acquire_slot(
    engine: &Engine,
    rt: &ProjectRuntime,
    ctx: &Ctx,
    args: &WorkerArgs,
) -> Option<tokio::sync::OwnedSemaphorePermit> {
    if let Ok(p) = engine.streams.clone().try_acquire_owned() {
        return Some(p);
    }
    set_state(
        engine,
        rt,
        &ctx.agent.id,
        AgentState::WaitingSlot,
        "Waiting for a free stream".into(),
    )
    .await;
    tokio::select! {
        biased;
        _ = args.cancel.cancelled() => None,
        p = engine.streams.clone().acquire_owned() => p.ok(),
    }
}

fn rt_redactor(
    rt: &ProjectRuntime,
    agent_id: &str,
    stream: StreamType,
    engine: &Engine,
) -> StreamRedactor {
    let _ = rt;
    let _ = agent_id;
    let redactor = engine
        .redactor
        .read()
        .map(|r| r.clone())
        .unwrap_or_default();
    let _ = stream;
    StreamRedactor::new(redactor)
}

async fn open_turn(engine: &Engine, rt: &ProjectRuntime, ctx: &Ctx, model: &str) -> TurnScope {
    let snapshot = match (&rt.repo, rt.state.lock().await.settings.snapshot_each_turn) {
        (Some(repo), true) => {
            let repo = repo.clone();
            tokio::task::spawn_blocking(move || repo.snapshot())
                .await
                .ok()
                .and_then(Result::ok)
        }
        _ => None,
    };
    let turn = Turn {
        id: new_id("trn"),
        task_id: ctx.task.id.clone(),
        agent_id: ctx.agent.id.clone(),
        model_id: model.to_owned(),
        started_at: now_ms(),
        ended_at: None,
        snapshot_tree: snapshot,
        files: Vec::new(),
        outcome: None,
        cost_usd: 0.0,
    };
    let t2 = turn.clone();
    if let Err(e) = engine
        .db
        .write(move |tx| db_work::insert_turn(tx, &t2))
        .await
    {
        tracing::warn!("cannot store turn: {e}");
    }
    engine.emit(
        Some(&rt.id),
        &ctx.agent.id,
        ServerEvent::TurnStarted { turn: turn.clone() },
    );
    TurnScope {
        turn,
        files: BTreeMap::new(),
        leases: HashMap::new(),
        ran_shell: false,
    }
}

async fn close_turn(
    engine: &Engine,
    rt: &ProjectRuntime,
    mut scope: TurnScope,
    outcome: TurnOutcome,
) {
    // After shell commands the touched paths are unknown: diff the snapshots (ADR-0010).
    if scope.ran_shell
        && let (Some(repo), Some(before)) = (rt.repo.clone(), scope.turn.snapshot_tree.clone())
    {
        let changed = tokio::task::spawn_blocking(move || {
            let after = repo.snapshot()?;
            let paths = repo.changed_between(&before, &after)?;
            let mut out = Vec::new();
            for p in paths {
                let existed = repo.read_at(&before, &p)?.is_some();
                let exists = repo.read_at(&after, &p)?.is_some();
                out.push((p, existed, exists));
            }
            Ok::<_, SandboxError>(out)
        })
        .await;
        if let Ok(Ok(changed)) = changed {
            for (path, existed, exists) in changed {
                if !scope.files.contains_key(&path) {
                    let action = match (existed, exists) {
                        (false, true) => FileAction::Created,
                        (true, false) => FileAction::Deleted,
                        _ => FileAction::Modified,
                    };
                    scope.note_file(&path, action, 0, 0);
                }
            }
        }
    }
    scope.leases.clear(); // releases every lease of the turn
    scope.turn.ended_at = Some(now_ms());
    scope.turn.outcome = Some(outcome);
    scope.turn.files = scope.files.into_values().collect();
    let t2 = scope.turn.clone();
    if let Err(e) = engine
        .db
        .write(move |tx| db_work::update_turn(tx, &t2))
        .await
    {
        tracing::warn!("cannot close turn: {e}");
    }
    engine.emit(
        Some(&rt.id),
        &scope.turn.agent_id.clone(),
        ServerEvent::TurnFinished { turn: scope.turn },
    );
}

async fn execute_calls(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    ctx: &Ctx,
    args: &WorkerArgs,
    conv: &mut Conversation,
    calls: &[ToolCall],
    scope: &mut TurnScope,
) -> CallsOutcome {
    for (i, call) in calls.iter().enumerate() {
        if args.cancel.is_cancelled() {
            answer_skipped(conv, &calls[i..]);
            return CallsOutcome::Cancelled;
        }
        match execute_tool(engine, rt, ctx, args, conv, call, scope).await {
            CallResult::Text { content, is_error } => conv.messages.push(Message::Tool {
                tool_call_id: call.id.clone(),
                name: call.name.clone(),
                content: clip(&content),
                is_error,
            }),
            CallResult::Pause(pending) => {
                conv.pending = Some(pending);
                conv.remaining = calls[i + 1..].to_vec();
                return CallsOutcome::Paused;
            }
            CallResult::Handoff { packet, routes } => {
                return CallsOutcome::Handoff { packet, routes };
            }
            CallResult::Cancelled => {
                answer_skipped(conv, &calls[i..]);
                return CallsOutcome::Cancelled;
            }
        }
    }
    CallsOutcome::Continue
}

fn answer_skipped(conv: &mut Conversation, calls: &[ToolCall]) {
    for call in calls {
        conv.messages.push(Message::Tool {
            tool_call_id: call.id.clone(),
            name: call.name.clone(),
            content: "Not executed: the CEO paused you (tap on the shoulder). Read their directive and continue.".into(),
            is_error: true,
        });
    }
}

fn clip(text: &str) -> String {
    if text.len() <= RESULT_LIMIT {
        return text.to_owned();
    }
    let mut cut = RESULT_LIMIT;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\n…[{} more bytes cut]", &text[..cut], text.len() - cut)
}

fn ok(content: impl Into<String>) -> CallResult {
    CallResult::Text {
        content: content.into(),
        is_error: false,
    }
}

fn err(content: impl Into<String>) -> CallResult {
    CallResult::Text {
        content: content.into(),
        is_error: true,
    }
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

/// Runs one tool call.
async fn execute_tool(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    ctx: &Ctx,
    worker: &WorkerArgs,
    conv: &mut Conversation,
    call: &ToolCall,
    scope: &mut TurnScope,
) -> CallResult {
    if !ctx.tools.iter().any(|t| t.name == call.name) {
        return err(format!("`{}` is not one of your tools.", call.name));
    }
    let args = match call.parse_arguments() {
        Ok(v) => v,
        Err(e) => {
            return err(format!(
                "The arguments are not valid JSON ({e}). Send the call again."
            ));
        }
    };
    match call.name.as_str() {
        names::FS_READ => {
            let Some(path) = arg_str(&args, "path") else {
                return err("`path` is required.");
            };
            let start = args.get("start_line").and_then(Value::as_u64);
            let max = args.get("max_lines").and_then(Value::as_u64);
            match file_op(engine, ctx, rt, path, move |tools, policy, p| {
                tools.read(policy, &p, start, max)
            })
            .await
            {
                Ok(r) => ok(format!(
                    "{} ({} lines{})\n{}",
                    r.path,
                    r.lines,
                    if r.truncated { ", truncated" } else { "" },
                    r.content
                )),
                Err(e) => sandbox_error(engine, rt, ctx, path, e).await,
            }
        }
        names::FS_LIST => {
            let path = arg_str(&args, "path").unwrap_or("/").to_owned();
            let recursive = args
                .get("recursive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match file_op(engine, ctx, rt, &path, move |tools, policy, p| {
                tools.list(policy, &p, recursive)
            })
            .await
            {
                Ok(entries) => ok(entries
                    .iter()
                    .map(|e| {
                        format!(
                            "{}{}{}",
                            e.path,
                            if e.kind == "dir" { "/" } else { "" },
                            if e.kind == "file" {
                                format!(" ({} B)", e.size)
                            } else {
                                String::new()
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")),
                Err(e) => sandbox_error(engine, rt, ctx, &path, e).await,
            }
        }
        names::FS_WRITE | names::FS_PATCH | names::FS_DELETE | names::WIKI_WRITE => {
            write_tool(engine, rt, ctx, worker, conv, call, &args, scope).await
        }
        names::AST_SYMBOLS => {
            let Some(path) = arg_str(&args, "path") else {
                return err("`path` is required.");
            };
            match file_op(engine, ctx, rt, path, |tools, policy, p| {
                tools.ast_symbols(policy, &p)
            })
            .await
            {
                Ok(v) => ok(serde_json::to_string_pretty(&v["symbols"]).unwrap_or_default()),
                Err(e) => sandbox_error(engine, rt, ctx, path, e).await,
            }
        }
        names::AST_SEARCH => {
            let paths: Vec<String> = args
                .get("paths")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let Some(query) = arg_str(&args, "query").map(str::to_owned) else {
                return err("`query` is required.");
            };
            let Some(tools) = engine.tools.clone() else {
                return err(no_tools());
            };
            let policy = ctx.policy.clone();
            match tokio::task::spawn_blocking(move || tools.ast_search(&policy, &paths, &query))
                .await
            {
                Ok(Ok(v)) => ok(serde_json::to_string_pretty(&v["matches"]).unwrap_or_default()),
                Ok(Err(e)) => sandbox_error(engine, rt, ctx, "ast_search", e).await,
                Err(e) => err(e.to_string()),
            }
        }
        names::GIT_DIFF | names::GIT_STATUS => git_tool(engine, rt, ctx, call, &args).await,
        names::SANDBOX_EXEC => {
            let Some(line) = arg_str(&args, "command").map(str::to_owned) else {
                return err("`command` is required.");
            };
            exec_tool(engine, rt, ctx, worker, call, &line, scope).await
        }
        names::WIKI_READ => {
            let Some(path) = arg_str(&args, "path") else {
                return err("`path` is required.");
            };
            match file_op(engine, ctx, rt, path, |tools, policy, p| {
                tools.read(policy, &p, None, None)
            })
            .await
            {
                Ok(r) => {
                    let (pid, p) = (rt.id.clone(), r.path.clone());
                    if let Ok(Some(doc)) = engine
                        .db
                        .read(move |c| db_wiki::doc_by_path(c, &pid, &p))
                        .await
                    {
                        let (did, aid, reason, at) = (
                            doc.id.clone(),
                            ctx.agent.id.clone(),
                            format!("{} · {}", ctx.task.key, ctx.task.title),
                            now_ms(),
                        );
                        let r2 = reason.clone();
                        let _ = engine
                            .db
                            .write(move |tx| db_wiki::record_read(tx, &did, &aid, &r2, at))
                            .await;
                        engine.emit(
                            Some(&rt.id),
                            &ctx.agent.id,
                            ServerEvent::DocRead {
                                doc_id: doc.id,
                                agent_id: ctx.agent.id.clone(),
                                reason,
                                at,
                            },
                        );
                    }
                    ok(format!("{} (rev {})\n{}", r.path, "current", r.content))
                }
                Err(e) => sandbox_error(engine, rt, ctx, path, e).await,
            }
        }
        names::CODE_SEARCH => {
            let Some(query) = arg_str(&args, "query").map(str::to_owned) else {
                return err("`query` is required.");
            };
            let max = args
                .get("max_results")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .clamp(1, 30) as usize;
            let policy = ctx.policy.clone();
            let root = rt.workdir.clone();
            match tokio::task::spawn_blocking(move || code_search(&root, &policy, &query, max))
                .await
            {
                Ok(hits) if hits.is_empty() => ok("No matches."),
                Ok(hits) => ok(hits.join("\n")),
                Err(e) => err(e.to_string()),
            }
        }
        names::CONSULT => {
            let (Some(role), Some(question)) =
                (arg_str(&args, "target_role"), arg_str(&args, "question"))
            else {
                return err("`target_role` and `question` are required.");
            };
            consult(engine, rt, ctx, worker, role, question).await
        }
        names::REPORT_PROGRESS => progress_tool(engine, rt, ctx, &args).await,
        names::ASK_CEO => {
            let Some(question) = arg_str(&args, "question") else {
                return err("`question` is required.");
            };
            let options = args.get("options").cloned().unwrap_or(Value::Null);
            match engine
                .create_approval(
                    rt,
                    ApprovalKind::Question,
                    Some(&ctx.task.id),
                    Some(&ctx.agent.id),
                    json!({ "question": question, "options": options, "task_key": ctx.task.key }),
                )
                .await
            {
                Ok(approval) => {
                    let mut spec = AlertSpec::new(
                        AlertSeverity::NeedsYou,
                        "QUESTION",
                        format!("QUESTION:{}", approval.id),
                    )
                    .titled(
                        format!("{} asks you a question", ctx.agent.name),
                        question.to_owned(),
                    )
                    .agent(ctx.agent.id.clone())
                    .task(ctx.task.id.clone())
                    .action(
                        "ANSWER",
                        "Answer",
                        Some(json!({ "approval_id": approval.id })),
                    );
                    spec.approval_id = Some(approval.id.clone());
                    engine.raise_alert(rt, spec).await;
                    engine.activity(
                        rt,
                        &ctx.agent.id,
                        format!("asked you: {question}"),
                        Some(&ctx.task.id),
                        Some(&ctx.agent.id),
                    );
                    CallResult::Pause(PendingCall {
                        call: call.clone(),
                        approval_id: approval.id,
                        kind: PendingKind::Question,
                    })
                }
                Err(e) => err(e.message),
            }
        }
        names::SUBMIT_HANDOFF => {
            let mut packet: HandoffPacket = match serde_json::from_value(args.clone()) {
                Ok(p) => p,
                Err(e) => {
                    conv.handoff_attempts += 1;
                    return handoff_error(
                        engine,
                        rt,
                        ctx,
                        conv,
                        format!("The handoff does not match the schema: {e}."),
                    )
                    .await;
                }
            };
            let state = rt.state.lock().await;
            let validated = Engine::validate_handoff(
                &state,
                &ctx.agent,
                &state.tasks[&ctx.task.id].clone(),
                &mut packet,
                ctx.discovery,
            );
            drop(state);
            match validated {
                Ok(routes) => CallResult::Handoff {
                    packet: Box::new(packet),
                    routes,
                },
                Err(message) => {
                    conv.handoff_attempts += 1;
                    handoff_error(engine, rt, ctx, conv, message).await
                }
            }
        }
        other => err(format!("`{other}` is not available in this office yet.")),
    }
}

async fn handoff_error(
    engine: &Engine,
    rt: &ProjectRuntime,
    ctx: &Ctx,
    conv: &Conversation,
    message: String,
) -> CallResult {
    if conv.handoff_attempts > engine.config.max_handoff_attempts {
        stuck(engine, rt, ctx, "could not produce a valid handoff").await;
    }
    err(format!(
        "Handoff rejected (attempt {} of {}): {message} Fix it and call submit_handoff again.",
        conv.handoff_attempts, engine.config.max_handoff_attempts
    ))
}

fn no_tools() -> &'static str {
    "The file tools are not available: the office was started without its WASI tools (`cargo xtask build-wasm`)."
}

/// Runs a blocking file tool with the agent's policy.
async fn file_op<T: Send + 'static>(
    engine: &Engine,
    ctx: &Ctx,
    _rt: &ProjectRuntime,
    path: &str,
    f: impl FnOnce(
        &office_sandbox::tools::FileTools,
        &PathPolicy,
        String,
    ) -> office_sandbox::SandboxResult<T>
    + Send
    + 'static,
) -> Result<T, SandboxError> {
    let Some(tools) = engine.tools.clone() else {
        return Err(SandboxError::Unavailable(no_tools().into()));
    };
    let policy = ctx.policy.clone();
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || f(&tools, &policy, path))
        .await
        .map_err(|e| SandboxError::Io(e.to_string()))?
}

async fn sandbox_error(
    engine: &Engine,
    rt: &ProjectRuntime,
    ctx: &Ctx,
    what: &str,
    e: SandboxError,
) -> CallResult {
    if e.is_security() {
        engine
            .security_alert(rt, &ctx.agent, Some(&ctx.task.id), what, &e.to_string())
            .await;
        return err(format!("ERR_SANDBOX_VIOLATION: {e}"));
    }
    if e.is_violation() {
        return err(format!("ERR_SANDBOX_VIOLATION: {e}"));
    }
    err(e.to_string())
}

#[allow(clippy::too_many_arguments)]
async fn write_tool(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    ctx: &Ctx,
    worker: &WorkerArgs,
    _conv: &mut Conversation,
    call: &ToolCall,
    args: &Value,
    scope: &mut TurnScope,
) -> CallResult {
    let Some(raw_path) = arg_str(args, "path") else {
        return err("`path` is required.");
    };
    // Normalise first so the lease and the policy agree on the name.
    let path = match ctx.policy.resolve(raw_path, office_sandbox::Access::Write) {
        Ok(r) => r.rel,
        Err(e) => return sandbox_error(engine, rt, ctx, raw_path, e).await,
    };
    if !scope.leases.contains_key(&path) {
        let acquire = rt.leases.acquire(
            &path,
            &ctx.agent.id,
            Some(&ctx.task.id),
            engine.config.lease_timeout,
        );
        let guard = tokio::select! {
            biased;
            _ = worker.cancel.cancelled() => return CallResult::Cancelled,
            g = acquire => g,
        };
        match guard {
            Ok(g) => {
                scope.leases.insert(path.clone(), g);
            }
            Err(timeout) => {
                return err(format!("ERR_LEASE_TIMEOUT: {timeout}"));
            }
        }
    }
    set_state(
        engine,
        rt,
        &ctx.agent.id,
        AgentState::Coding,
        format!("Editing {path}"),
    )
    .await;
    let emit_code = |text: &str| {
        engine.emit(
            Some(&rt.id),
            &ctx.agent.id,
            ServerEvent::TokenStreamChunk {
                agent_id: ctx.agent.id.clone(),
                task_id: Some(ctx.task.id.clone()),
                stream_type: StreamType::Code,
                delta_text: engine
                    .redactor
                    .read()
                    .map(|r| r.redact(text))
                    .unwrap_or_default(),
                path: Some(path.clone()),
            },
        )
    };
    let result = match call.name.as_str() {
        names::FS_DELETE => {
            match file_op(engine, ctx, rt, &path, |tools, policy, p| {
                tools.delete(policy, &p)
            })
            .await
            {
                Ok(rel) => {
                    scope.note_file(&rel, FileAction::Deleted, 0, 0);
                    ok(format!("Deleted {rel}."))
                }
                Err(e) => sandbox_error(engine, rt, ctx, &path, e).await,
            }
        }
        names::FS_PATCH => {
            let Some(diff) = arg_str(args, "diff").map(str::to_owned) else {
                return err("`diff` is required.");
            };
            emit_code(&diff);
            match file_op(engine, ctx, rt, &path, move |tools, policy, p| {
                tools.patch(policy, &p, &diff)
            })
            .await
            {
                Ok(w) => {
                    scope.note_file(
                        &w.path,
                        if w.created {
                            FileAction::Created
                        } else {
                            FileAction::Modified
                        },
                        w.added,
                        w.removed,
                    );
                    ok(format!("Patched {} (+{} −{}).", w.path, w.added, w.removed))
                }
                Err(e) => sandbox_error(engine, rt, ctx, &path, e).await,
            }
        }
        _ => {
            let Some(content) = arg_str(args, "content").map(str::to_owned) else {
                return err("`content` is required.");
            };
            let text = content.clone();
            match file_op(engine, ctx, rt, &path, move |tools, policy, p| {
                tools.write(policy, &p, &text)
            })
            .await
            {
                Ok(w) => {
                    scope.note_file(
                        &w.path,
                        if w.created {
                            FileAction::Created
                        } else {
                            FileAction::Modified
                        },
                        w.added,
                        w.removed,
                    );
                    if call.name == names::WIKI_WRITE {
                        let note = arg_str(args, "note").unwrap_or("").to_owned();
                        wiki_revision(engine, rt, ctx, &w.path, &note, &content).await;
                    }
                    ok(format!(
                        "Wrote {} ({} bytes, +{} −{}).",
                        w.path, w.bytes, w.added, w.removed
                    ))
                }
                Err(e) => sandbox_error(engine, rt, ctx, &path, e).await,
            }
        }
    };
    persist_files(engine, scope).await;
    notify_coworkers(rt, ctx, &path).await;
    set_state(
        engine,
        rt,
        &ctx.agent.id,
        AgentState::Thinking,
        ctx.bubble(),
    )
    .await;
    result
}

/// Keeps the open turn's file list current in SQLite, so crash recovery knows exactly which
/// files a turn that never finished had touched (and can roll back only those).
async fn persist_files(engine: &Engine, scope: &TurnScope) {
    let mut turn = scope.turn.clone();
    turn.files = scope.files.values().cloned().collect();
    if let Err(e) = engine
        .db
        .write(move |tx| db_work::update_turn(tx, &turn))
        .await
    {
        tracing::warn!("cannot record the turn's files: {e}");
    }
}

/// Records a library revision for a `wiki_write`.
async fn wiki_revision(
    engine: &Engine,
    rt: &ProjectRuntime,
    ctx: &Ctx,
    path: &str,
    note: &str,
    content: &str,
) {
    let (pid, p) = (rt.id.clone(), path.to_owned());
    let existing = engine
        .db
        .read(move |c| db_wiki::doc_by_path(c, &pid, &p))
        .await
        .ok()
        .flatten();
    let count = match &existing {
        Some(d) => {
            let id = d.id.clone();
            engine
                .db
                .read(move |c| db_wiki::revisions(c, &id))
                .await
                .map(|r| r.len())
                .unwrap_or(0)
        }
        None => 0,
    };
    let upper = path.to_ascii_uppercase();
    let pinned = [
        "PRD.MD",
        "ARCHITECTURE.MD",
        "API_CONTRACTS.MD",
        "SECURITY_POLICY.MD",
    ]
    .iter()
    .any(|n| upper.ends_with(n));
    let group = if pinned {
        WikiGroup::Pinned
    } else if upper.contains("DESIGN") || upper.ends_with(".CSS") {
        WikiGroup::Design
    } else if upper.contains("DECISION") {
        WikiGroup::Decisions
    } else {
        WikiGroup::Other
    };
    let title = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .trim_end_matches(".md")
        .replace(['_', '-'], " ");
    let rev = format!("v{}", count + 1);
    engine
        .upsert_doc(
            rt,
            path,
            &title,
            group,
            pinned,
            Some(ctx.agent.id.clone()),
            &rev,
            note,
            content,
        )
        .await;
    engine.activity(
        rt,
        &ctx.agent.id,
        format!("wrote {path} {rev}."),
        Some(&ctx.task.id),
        Some(&ctx.agent.id),
    );
}

/// Co-working (`CO_WORK_SYNC`): colleagues who share the path hear about it next turn.
async fn notify_coworkers(rt: &ProjectRuntime, ctx: &Ctx, path: &str) {
    let targets: Vec<(AgentId, TaskId)> = {
        let state = rt.state.lock().await;
        state
            .blueprints
            .iter()
            .filter(|(id, _)| **id != ctx.agent.id)
            .filter(|(_, bp)| {
                bp.collaboration_topology.collaborates_with.iter().any(|c| {
                    c.target_role == ctx.agent.role
                        && c.shared_files.iter().any(|g| {
                            globset::Glob::new(g)
                                .map(|g| g.compile_matcher().is_match(path))
                                .unwrap_or(false)
                        })
                })
            })
            .filter_map(|(id, _)| {
                state
                    .agents
                    .get(id)
                    .and_then(|a| a.current_task_id.clone())
                    .map(|t| (id.clone(), t))
            })
            .collect()
    };
    for (agent_id, task_id) in targets {
        rt.notify_if_started(
            &task_id,
            &agent_id,
            format!(
                "{} updated {path}, which you share. Re-read it before relying on it.",
                ctx.agent.name
            ),
        );
    }
}

async fn git_tool(
    engine: &Engine,
    rt: &ProjectRuntime,
    ctx: &Ctx,
    call: &ToolCall,
    args: &Value,
) -> CallResult {
    let Some(repo) = rt.repo.clone() else {
        return err("This workspace is not a git repository, so there is nothing to diff.");
    };
    let wanted: Vec<String> = args
        .get("paths")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let policy = ctx.policy.clone();
    let status_only = call.name == names::GIT_STATUS;
    let collected = tokio::task::spawn_blocking(move || {
        let base = repo.integration_tree()?;
        let now = repo.snapshot()?;
        let mut changes = Vec::new();
        for path in repo.changed_between(&base, &now)? {
            if (!wanted.is_empty()
                && !wanted
                    .iter()
                    .any(|w| path.starts_with(w.trim_start_matches('/'))))
                || policy.resolve(&path, office_sandbox::Access::Read).is_err()
            {
                continue;
            }
            let old = repo
                .read_at(&base, &path)?
                .map(|b| String::from_utf8_lossy(&b).into_owned());
            let new = repo
                .read_at(&now, &path)?
                .map(|b| String::from_utf8_lossy(&b).into_owned());
            changes.push(FileChange { path, old, new });
        }
        Ok::<_, SandboxError>(changes)
    })
    .await;
    let changes = match collected {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => return err(e.to_string()),
        Err(e) => return err(e.to_string()),
    };
    if changes.is_empty() {
        return ok("No changes against the integration branch.");
    }
    if status_only {
        return ok(changes
            .iter()
            .map(|c| {
                format!(
                    "{} {}",
                    match (&c.old, &c.new) {
                        (None, _) => "A",
                        (_, None) => "D",
                        _ => "M",
                    },
                    c.path
                )
            })
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let Some(tools) = engine.tools.clone() else {
        return err(no_tools());
    };
    match tokio::task::spawn_blocking(move || tools.diff(&changes)).await {
        Ok(Ok(d)) => ok(d.diff),
        Ok(Err(e)) => err(e.to_string()),
        Err(e) => err(e.to_string()),
    }
}

async fn exec_tool(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    ctx: &Ctx,
    worker: &WorkerArgs,
    call: &ToolCall,
    line: &str,
    scope: &mut TurnScope,
) -> CallResult {
    let (pid, role) = (rt.id.clone(), ctx.agent.role.clone());
    let standing: Vec<Standing> = engine
        .db
        .read(move |c| db_decisions::standing_permissions(c, &pid))
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s.role_key == role)
        .map(|s| Standing {
            kind: s.kind,
            pattern: s.pattern,
        })
        .collect();
    let classification = {
        let policy = engine.policy.read().expect("policy");
        policy.classify(
            line,
            &PolicyContext {
                paths: Some(&ctx.policy),
                standing: &standing,
            },
        )
    };
    match classification.verdict {
        Verdict::Deny {
            reason, security, ..
        } => {
            if security {
                engine
                    .security_alert(rt, &ctx.agent, Some(&ctx.task.id), line, &reason)
                    .await;
            }
            err(format!("ERR_SANDBOX_VIOLATION: {reason}"))
        }
        Verdict::Ask {
            kind,
            reason,
            pattern,
        } => {
            let approval = match engine
                .create_approval(rt, kind, Some(&ctx.task.id), Some(&ctx.agent.id), json!({ "command": line, "reason": reason, "pattern": pattern, "role": ctx.agent.role }))
                .await
            {
                Ok(a) => a,
                Err(e) => return err(e.message),
            };
            let title = match kind {
                ApprovalKind::PackageInstall => {
                    format!("{} wants to install a package", ctx.agent.name)
                }
                ApprovalKind::DeleteDir => format!("{} wants to delete a folder", ctx.agent.name),
                _ => format!("{} wants to run a command", ctx.agent.name),
            };
            let mut spec = AlertSpec::new(
                AlertSeverity::NeedsYou,
                kind.as_str(),
                format!("APPROVAL:{}", approval.id),
            )
            .titled(title, line.to_owned())
            .agent(ctx.agent.id.clone())
            .task(ctx.task.id.clone())
            .details(json!({ "command": line, "pattern": pattern, "role": ctx.agent.role }))
            .action(
                "APPROVE",
                "Approve once",
                Some(json!({ "approval_id": approval.id })),
            )
            .action("DENY", "Deny", Some(json!({ "approval_id": approval.id })));
            spec.approval_id = Some(approval.id.clone());
            engine.raise_alert(rt, spec).await;
            CallResult::Pause(PendingCall {
                call: call.clone(),
                approval_id: approval.id,
                kind: PendingKind::Command {
                    line: line.to_owned(),
                    pattern,
                },
            })
        }
        Verdict::Allow => match classification.script {
            Some(script) => run_command(engine, rt, ctx, worker, line, script, scope).await,
            None => err("ERR_SANDBOX_VIOLATION: the command cannot run without a shell."),
        },
    }
}

async fn run_command(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    ctx: &Ctx,
    worker: &WorkerArgs,
    line: &str,
    script: office_sandbox::shell::Script,
    scope: &mut TurnScope,
) -> CallResult {
    set_state(
        engine,
        rt,
        &ctx.agent.id,
        AgentState::Testing,
        format!("Running `{}`", short(line)),
    )
    .await;
    let base = engine.config.home.join("sandbox").join(&rt.id);
    let (home, tmp) = match sandbox_dirs(&base) {
        Ok(d) => d,
        Err(e) => return err(format!("cannot prepare the sandbox: {e}")),
    };
    let real_home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from);
    let env = scrubbed_env(std::env::vars(), &home, &tmp, real_home.as_deref());
    let spec = RunSpec {
        script,
        cwd: rt.workdir.clone(),
        env,
        timeout: None,
    };
    scope.ran_shell = true;
    let result = engine.runner.run(spec, worker.cancel.clone()).await;
    set_state(
        engine,
        rt,
        &ctx.agent.id,
        AgentState::Thinking,
        ctx.bubble(),
    )
    .await;
    let out = match result {
        Ok(o) => o,
        Err(SandboxError::Cancelled) => return CallResult::Cancelled,
        Err(e) => return err(e.to_string()),
    };
    let (tid, tool, so, se, code, now) = (
        scope.turn.id.clone(),
        names::SANDBOX_EXEC.to_owned(),
        out.stdout.clone(),
        out.stderr.clone(),
        out.exit_code,
        now_ms(),
    );
    let _ = engine
        .db
        .write(move |tx| db_work::insert_tool_log(tx, &tid, &tool, &so, &se, code, now))
        .await;
    let mut text = format!(
        "$ {line}\nexit code: {}{}\n",
        out.exit_code
            .map_or("none (killed)".to_owned(), |c| c.to_string()),
        out.killed
            .as_deref()
            .map(|k| format!(" · {k}"))
            .unwrap_or_default()
    );
    if !out.stdout.trim().is_empty() {
        text.push_str(&format!("--- stdout ---\n{}\n", out.stdout.trim_end()));
    }
    if !out.stderr.trim().is_empty() {
        text.push_str(&format!("--- stderr ---\n{}\n", out.stderr.trim_end()));
    }
    CallResult::Text {
        content: text,
        is_error: !out.success(),
    }
}

fn short(line: &str) -> String {
    if line.chars().count() <= 40 {
        line.to_owned()
    } else {
        format!("{}…", line.chars().take(39).collect::<String>())
    }
}

async fn progress_tool(
    engine: &Engine,
    rt: &ProjectRuntime,
    ctx: &Ctx,
    args: &Value,
) -> CallResult {
    let steps: Vec<String> = args
        .get("steps")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if steps.is_empty() {
        return err("`steps` must list your plan.");
    }
    let current = args
        .get("current")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(steps.len() as u64 - 1) as u32;
    let label = arg_str(args, "label")
        .map(str::to_owned)
        .or_else(|| steps.get(current as usize).cloned());
    let thought = arg_str(args, "thought").map(str::to_owned);
    let mut state = rt.state.lock().await;
    let Some(task) = state.tasks.get_mut(&ctx.task.id) else {
        return err("the task is gone");
    };
    task.progress = Some(TaskProgress {
        steps: steps.clone(),
        current,
        label: label.clone(),
        thought,
        updated_at: now_ms(),
    });
    if let Some(criteria) = args.get("criteria").and_then(Value::as_array) {
        for c in criteria {
            let (Some(text), Some(status)) = (
                arg_str(c, "text"),
                arg_str(c, "status").and_then(CriterionStatus::parse),
            ) else {
                continue;
            };
            let needle = text.trim().to_ascii_lowercase();
            if let Some(existing) = task.acceptance_criteria.iter_mut().find(|k| {
                k.id == text
                    || k.text.to_ascii_lowercase().starts_with(&needle)
                    || needle.starts_with(&k.text.to_ascii_lowercase())
            }) {
                existing.status = status;
            } else if task.acceptance_criteria.len() < 12 {
                let id = format!("c{}", task.acceptance_criteria.len() + 1);
                task.acceptance_criteria.push(Criterion {
                    id,
                    text: text.to_owned(),
                    status,
                });
            }
        }
    }
    let (progress, criteria) = (task.progress.clone(), task.acceptance_criteria.clone());
    let done = criteria
        .iter()
        .filter(|c| c.status == CriterionStatus::Done)
        .count();
    let _ = engine.save_task(rt, &mut state, &ctx.task.id).await;
    engine.emit(
        Some(&rt.id),
        &ctx.agent.id,
        ServerEvent::ProgressUpdated {
            task_id: ctx.task.id.clone(),
            progress,
            acceptance_criteria: criteria.clone(),
        },
    );
    let bubble = format!(
        "Step {} of {} · {}",
        current + 1,
        steps.len(),
        label.unwrap_or_default()
    );
    let state_now = state
        .agents
        .get(&ctx.agent.id)
        .map(|a| a.state)
        .unwrap_or(AgentState::Thinking);
    let _ = engine
        .set_agent_state(
            rt,
            &mut state,
            &ctx.agent.id,
            state_now,
            None,
            None,
            Some(bubble),
        )
        .await;
    ok(format!(
        "Progress noted: step {} of {}; {} of {} criteria met.",
        current + 1,
        steps.len(),
        done,
        criteria.len()
    ))
}

/// `consult_colleague`: the peer answers from its own prompt and context; its own work
/// continues untouched (TC-PEER-01).
async fn consult(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    ctx: &Ctx,
    worker: &WorkerArgs,
    role: &str,
    question: &str,
) -> CallResult {
    let role = role.trim().to_ascii_uppercase();
    if !ctx
        .blueprint
        .collaboration_topology
        .collaborates_with
        .iter()
        .any(|c| c.target_role == role)
    {
        return err(format!("{role} is not one of your listed colleagues."));
    }
    let (peer, peer_bp, team) = {
        let state = rt.state.lock().await;
        let peer = state
            .agents
            .values()
            .filter(|a| {
                a.role == role
                    && a.id != ctx.agent.id
                    && a.frozen_reason != Some(FrozenReason::Benched)
            })
            .min_by_key(|a| (a.state != AgentState::Idle, a.created_at))
            .cloned();
        let Some(peer) = peer else {
            return err(format!(
                "Nobody holds the {role} role right now. Ask the CEO (ask_ceo) or decide and note it in your handoff."
            ));
        };
        let bp = state.blueprints.get(&peer.id).cloned();
        (peer, bp, state.team())
    };
    let Some(peer_bp) = peer_bp else {
        return err("the colleague has no blueprint");
    };
    let mut record = Consult {
        id: new_id("cns"),
        project_id: rt.id.clone(),
        from_agent_id: ctx.agent.id.clone(),
        to_agent_id: peer.id.clone(),
        task_id: Some(ctx.task.id.clone()),
        question: question.to_owned(),
        answer: None,
        asked_at: now_ms(),
        answered_at: None,
        cost_usd: 0.0,
    };
    let r2 = record.clone();
    let _ = engine
        .db
        .write(move |tx| db_work::upsert_consult(tx, &r2))
        .await;
    engine.emit(
        Some(&rt.id),
        &ctx.agent.id,
        ServerEvent::ConsultStarted {
            consult: record.clone(),
        },
    );
    engine.activity(
        rt,
        &ctx.agent.id,
        format!("asked {}: {}", peer.name, question),
        Some(&ctx.task.id),
        Some(&ctx.agent.id),
    );
    set_state(
        engine,
        rt,
        &ctx.agent.id,
        AgentState::WaitingForPeer,
        format!("Asking {}", peer.name),
    )
    .await;

    // The peer's own working memory: its current task conversation, summarised.
    // A working peer published its recent messages; a parked one left its conversation.
    let mut remembered = rt.memory_of(&peer.id);
    if remembered.is_empty()
        && let Some(t) = &peer.current_task_id
    {
        remembered = rt
            .conversations
            .lock()
            .ok()
            .and_then(|c| {
                c.get(&conversation_key(t, &peer.id))
                    .map(|c| c.messages.clone())
            })
            .unwrap_or_default();
    }
    let peer_context = remembered
        .iter()
        .rev()
        .take(6)
        .rev()
        .map(|m| match m {
            Message::User { text } => format!("Task note: {}", truncate(text, 1500)),
            Message::Assistant { text, tool_calls } => {
                let calls: Vec<&str> = tool_calls.iter().map(|c| c.name.as_str()).collect();
                if calls.is_empty() {
                    format!("You said: {}", truncate(text, 800))
                } else {
                    format!(
                        "You said: {} (and called {})",
                        truncate(text, 800),
                        calls.join(", ")
                    )
                }
            }
            Message::Tool { name, content, .. } => {
                format!("Your {name} result: {}", truncate(content, 600))
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let system = vec![
        office_llm::SystemBlock {
            text: prompt::layer2(&peer_bp),
            cache: true,
        },
        office_llm::SystemBlock {
            text: prompt::layer3(&peer_bp, &team, None),
            cache: false,
        },
    ];
    let mut text = format!(
        "{} ({}) asks you a quick question while working on {} {}:\n\n{}\n\nAnswer briefly and precisely from what you know and your own work. You cannot use tools for this answer.",
        ctx.agent.name, ctx.agent.role, ctx.task.key, ctx.task.title, question
    );
    if !peer_context.is_empty() {
        text = format!("Your current work, for context:\n\n{peer_context}\n\n---\n\n{text}");
    }
    let request = ChatRequest {
        model: peer_bp.llm_config.primary_model.clone(),
        system,
        messages: vec![Message::user(text)],
        tools: Vec::new(),
        temperature: peer_bp.llm_config.temperature,
        max_tokens: 1024,
    };
    let permit = tokio::select! {
        biased;
        _ = worker.cancel.cancelled() => return CallResult::Cancelled,
        p = engine.streams.clone().acquire_owned() => p.ok(),
    };
    engine
        .active_streams
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let result = engine
        .llm
        .complete(
            &request,
            peer_bp.llm_config.fallback_model.as_deref(),
            peer_bp.llm_config.cache_prompts,
            &worker.cancel,
            &mut |_| {},
            &mut |_| {},
        )
        .await;
    engine
        .active_streams
        .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    drop(permit);
    let completion = match result {
        Ok(c) => c,
        Err(LlmError::Cancelled) => return CallResult::Cancelled,
        Err(e) => {
            set_state(
                engine,
                rt,
                &ctx.agent.id,
                AgentState::Thinking,
                ctx.bubble(),
            )
            .await;
            return err(format!("{} could not answer: {e}", peer.name));
        }
    };
    let answer = engine
        .redactor
        .read()
        .map(|r| r.redact(completion.text.trim()))
        .unwrap_or_default();
    {
        let mut state = rt.state.lock().await;
        record.cost_usd = engine
            .record_completion(
                rt,
                &mut state,
                &peer.id,
                Some(&ctx.task.id),
                None,
                LedgerPurpose::Consult,
                &completion,
            )
            .await;
    }
    record.answer = Some(answer.clone());
    record.answered_at = Some(now_ms());
    let r2 = record.clone();
    let _ = engine
        .db
        .write(move |tx| db_work::upsert_consult(tx, &r2))
        .await;
    engine.emit(
        Some(&rt.id),
        &peer.id,
        ServerEvent::ConsultAnswered { consult: record },
    );
    set_state(
        engine,
        rt,
        &ctx.agent.id,
        AgentState::Thinking,
        ctx.bubble(),
    )
    .await;
    ok(format!(
        "{} ({}) answered: {}",
        peer.name, peer.role, answer
    ))
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        format!("{}…", text.chars().take(max).collect::<String>())
    }
}

/// Fills in the result of a parked call once its approval is resolved, or `None` while pending.
async fn resolve_pending(
    engine: &Engine,
    rt: &Arc<ProjectRuntime>,
    ctx: &Ctx,
    worker: &WorkerArgs,
    pending: &PendingCall,
) -> Option<(String, bool)> {
    let id = pending.approval_id.clone();
    let approval = engine
        .db
        .read(move |c| db_decisions::get_approval(c, &id))
        .await
        .ok()?;
    if approval.status == ApprovalStatus::Pending {
        return None;
    }
    let text = approval
        .resolution
        .as_ref()
        .and_then(|r| r.get("text"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(match (&pending.kind, approval.status) {
        (PendingKind::Question, _) => (
            format!(
                "The CEO answered: {}",
                text.unwrap_or_else(|| "(no answer)".into())
            ),
            false,
        ),
        (PendingKind::SpendCap, ApprovalStatus::Denied) => (
            "The CEO kept the spend cap. Wrap up with what you have and hand off.".into(),
            false,
        ),
        (PendingKind::SpendCap, _) => (
            "The CEO allowed more spend on this task. Continue.".into(),
            false,
        ),
        (
            PendingKind::Command { line, .. },
            ApprovalStatus::ApprovedOnce | ApprovalStatus::ApprovedAlways,
        ) => {
            let parsed = office_sandbox::shell::parse(line, !cfg!(windows)).ok();
            match parsed {
                Some(script) => {
                    let mut scope = TurnScope {
                        turn: Turn {
                            id: new_id("trn"),
                            task_id: ctx.task.id.clone(),
                            agent_id: ctx.agent.id.clone(),
                            model_id: "-".into(),
                            started_at: now_ms(),
                            ended_at: None,
                            snapshot_tree: None,
                            files: vec![],
                            outcome: None,
                            cost_usd: 0.0,
                        },
                        files: BTreeMap::new(),
                        leases: HashMap::new(),
                        ran_shell: false,
                    };
                    let t2 = scope.turn.clone();
                    let _ = engine
                        .db
                        .write(move |tx| db_work::insert_turn(tx, &t2))
                        .await;
                    let r = run_command(engine, rt, ctx, worker, line, script, &mut scope).await;
                    close_turn(engine, rt, scope, TurnOutcome::Completed).await;
                    match r {
                        CallResult::Text { content, is_error } => {
                            (format!("Approved by the CEO.\n{content}"), is_error)
                        }
                        _ => ("The command was interrupted.".into(), true),
                    }
                }
                None => ("The approved command could not be parsed.".into(), true),
            }
        }
        (PendingKind::Command { .. }, _) => (
            format!(
                "ERR_SANDBOX_VIOLATION: the CEO denied this command{}. Find another way or explain in your handoff.",
                text.map(|t| format!(" ({t})")).unwrap_or_default()
            ),
            true,
        ),
    })
}

/// Host-side code search (Phase 1: text and identifiers; vectors join in P4.1, ADR-0024).
fn code_search(
    root: &std::path::Path,
    policy: &PathPolicy,
    query: &str,
    max: usize,
) -> Vec<String> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| t.len() > 1)
        .collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(usize, String)> = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let mut files = 0;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if ![
                    ".git",
                    ".virtual-office",
                    "node_modules",
                    "target",
                    "dist",
                    "build",
                    ".venv",
                    "__pycache__",
                ]
                .contains(&name.as_str())
                {
                    stack.push(path);
                }
                continue;
            }
            files += 1;
            if files > 5_000 {
                break;
            }
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if policy.resolve(&rel, office_sandbox::Access::Read).is_err() {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.len() > 512 * 1024 {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for (n, line) in text.lines().enumerate() {
                let lower = line.to_ascii_lowercase();
                let score = terms.iter().filter(|t| lower.contains(t.as_str())).count();
                if score > 0 {
                    hits.push((
                        score,
                        format!(
                            "{rel}:{}: {}",
                            n + 1,
                            line.trim().chars().take(160).collect::<String>()
                        ),
                    ));
                }
            }
        }
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    hits.into_iter().take(max).map(|(_, h)| h).collect()
}

/// A ```json footer holding `submit_handoff` (models without tool calling).
fn footer_handoff(text: &str) -> Option<String> {
    let start = text.rfind("```json")?;
    let body = &text[start + 7..];
    let end = body.find("```")?;
    let value: Value = serde_json::from_str(body[..end].trim()).ok()?;
    let packet = value.get("submit_handoff").cloned().unwrap_or(value);
    packet.get("route_condition")?;
    Some(packet.to_string())
}

/// Pulls the `content` / `diff` string out of streaming `fs_write` / `fs_patch` arguments, so
/// the CODE stream shows the file being written live.
#[derive(Default)]
struct CodeExtractor {
    calls: HashMap<usize, JsonScan>,
}

#[derive(Default)]
struct JsonScan {
    live: bool,
    depth: i32,
    in_string: bool,
    escape: bool,
    unicode: Option<String>,
    key: String,
    reading_key: bool,
    after_colon: bool,
    current_key: String,
    value_target: bool,
    path_capture: Option<String>,
    path: Option<String>,
}

impl CodeExtractor {
    fn start(&mut self, index: usize, name: &str) {
        let live = matches!(name, names::FS_WRITE | names::FS_PATCH | names::WIKI_WRITE);
        self.calls.insert(
            index,
            JsonScan {
                live,
                ..JsonScan::default()
            },
        );
    }

    fn path(&self, index: usize) -> Option<String> {
        self.calls.get(&index).and_then(|s| s.path.clone())
    }

    fn feed(&mut self, index: usize, delta: &str) -> Option<String> {
        let scan = self.calls.get_mut(&index)?;
        if !scan.live {
            return None;
        }
        let mut out = String::new();
        for c in delta.chars() {
            if scan.in_string {
                let produced: Option<char> = if let Some(hex) = &mut scan.unicode {
                    hex.push(c);
                    if hex.len() == 4 {
                        let ch = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
                        scan.unicode = None;
                        ch
                    } else {
                        None
                    }
                } else if scan.escape {
                    scan.escape = false;
                    match c {
                        'n' => Some('\n'),
                        't' => Some('\t'),
                        'r' => None,
                        'u' => {
                            scan.unicode = Some(String::new());
                            None
                        }
                        other => Some(other),
                    }
                } else if c == '\\' {
                    scan.escape = true;
                    None
                } else if c == '"' {
                    scan.in_string = false;
                    if scan.reading_key {
                        scan.current_key = std::mem::take(&mut scan.key);
                        scan.reading_key = false;
                    } else if let Some(p) = scan.path_capture.take() {
                        scan.path = Some(p);
                    }
                    scan.value_target = false;
                    None
                } else {
                    Some(c)
                };
                if let Some(ch) = produced {
                    if scan.reading_key {
                        scan.key.push(ch);
                    } else if scan.value_target {
                        out.push(ch);
                    } else if let Some(p) = &mut scan.path_capture {
                        p.push(ch);
                    }
                }
                continue;
            }
            match c {
                '{' | '[' => scan.depth += 1,
                '}' | ']' => scan.depth -= 1,
                ':' => scan.after_colon = true,
                ',' => scan.after_colon = false,
                '"' => {
                    scan.in_string = true;
                    if scan.depth == 1 && !scan.after_colon {
                        scan.reading_key = true;
                    } else if scan.depth == 1 && scan.after_colon {
                        scan.after_colon = false;
                        match scan.current_key.as_str() {
                            "content" | "diff" => scan.value_target = true,
                            "path" => scan.path_capture = Some(String::new()),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_extractor_streams_file_content() {
        let mut x = CodeExtractor::default();
        x.start(0, "fs_write");
        let args = r#"{"path":"src/a.ts","content":"line 1\nconst s = \"q\";\nénd"}"#;
        let mut out = String::new();
        for chunk in args.as_bytes().chunks(5) {
            if let Some(t) = x.feed(0, std::str::from_utf8(chunk).unwrap()) {
                out.push_str(&t);
            }
        }
        assert_eq!(out, "line 1\nconst s = \"q\";\nénd");
        assert_eq!(x.path(0).as_deref(), Some("src/a.ts"));
        x.start(1, "fs_read");
        assert!(x.feed(1, r#"{"path":"x","content":"y"}"#).is_none());
    }

    #[test]
    fn footer_fallback() {
        let text = "Done.\n```json\n{\"submit_handoff\": {\"route_condition\": \"COMPLETED\", \"executive_summary\": \"Built it.\"}}\n```";
        let args: Value = serde_json::from_str(&footer_handoff(text).unwrap()).unwrap();
        assert_eq!(args["route_condition"], "COMPLETED");
        assert!(footer_handoff("no footer").is_none());
    }
}
