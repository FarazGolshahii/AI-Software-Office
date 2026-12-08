//! In-memory state of a running project and of its agents' work.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use office_llm::{Message, ToolCall};
use office_protocol::*;
use office_sandbox::git::OfficeRepo;
use office_sandbox::{PathPolicy, StreamRedactor};
use office_scrum::DecisionLog;
use tokio_util::sync::CancellationToken;

use crate::leases::LeaseManager;

/// The authoritative copy of a project's live state (mirrored to SQLite on every change).
pub struct ProjectState {
    pub project: Project,
    pub settings: ProjectSettings,
    /// Current (not dismissed) agents.
    pub agents: BTreeMap<AgentId, Agent>,
    /// Each agent's current revision.
    pub blueprints: HashMap<AgentId, AgentBlueprint>,
    pub tasks: BTreeMap<TaskId, Task>,
    /// Budget freeze reason (cap or daily cap), when frozen.
    pub frozen: Option<String>,
    /// "Pause all" turns this off.
    pub running: bool,
    /// When each agent last became idle (Sam's starvation rule).
    pub idle_since: HashMap<AgentId, i64>,
    /// Free disk space fell under the threshold: everyone pauses until it is back.
    pub disk_low: bool,
}

impl ProjectState {
    pub fn agent(&self, id: &str) -> Result<&Agent, ErrorInfo> {
        self.agents
            .get(id)
            .ok_or_else(|| ErrorInfo::not_found(format!("agent {id}")))
    }

    pub fn task(&self, id: &str) -> Result<&Task, ErrorInfo> {
        self.tasks
            .get(id)
            .ok_or_else(|| ErrorInfo::not_found(format!("task {id}")))
    }

    pub fn blueprint(&self, id: &str) -> Result<&AgentBlueprint, ErrorInfo> {
        self.blueprints
            .get(id)
            .ok_or_else(|| ErrorInfo::not_found(format!("blueprint of agent {id}")))
    }

    pub fn agent_by_name(&self, name: &str) -> Option<&Agent> {
        self.agents
            .values()
            .find(|a| a.name.eq_ignore_ascii_case(name))
    }

    /// Who Sam's own lines in Activity come from: the Scrum Master's agent id (an `Activity`
    /// actor is an agent id, `user`, `budget` or `system`), or the office's without one.
    pub fn sam_actor(&self) -> String {
        self.agents
            .values()
            .find(|a| a.role == SCRUM_MASTER && a.dismissed_at.is_none())
            .map_or_else(|| "system".to_owned(), |a| a.id.clone())
    }

    pub fn agents_vec(&self) -> Vec<Agent> {
        self.agents.values().cloned().collect()
    }

    pub fn tasks_vec(&self) -> Vec<Task> {
        let mut v: Vec<Task> = self.tasks.values().cloned().collect();
        v.sort_by_key(|t| t.seq);
        v
    }

    /// Next free `TSK-<seq>`.
    pub fn next_seq(&self) -> u32 {
        self.tasks
            .values()
            .map(|t| t.seq)
            .max()
            .map_or(101, |m| m + 1)
    }

    /// Team with blueprints, for layer 3 and topology checks.
    pub fn team(&self) -> Vec<(Agent, AgentBlueprint)> {
        self.agents
            .values()
            .filter_map(|a| self.blueprints.get(&a.id).map(|b| (a.clone(), b.clone())))
            .collect()
    }

    /// A gate is waiting for the CEO.
    pub fn gate_pending(&self) -> bool {
        self.tasks
            .values()
            .any(|t| t.kind == TaskKind::Gate && t.status == TaskStatus::PausedHitl)
    }
}

/// A tool call waiting for the CEO (install approval, question, spend cap).
#[derive(Debug, Clone)]
pub struct PendingCall {
    pub call: ToolCall,
    pub approval_id: ApprovalId,
    pub kind: PendingKind,
}

#[derive(Debug, Clone)]
pub enum PendingKind {
    /// A gated `sandbox_exec`; the line runs once approved.
    Command { line: String, pattern: String },
    /// `ask_ceo`.
    Question,
    /// The task reached its spend cap before the next model call.
    SpendCap,
}

/// What an agent remembers about a task between workers (budget pauses, approvals, taps).
#[derive(Debug, Clone, Default)]
pub struct Conversation {
    pub messages: Vec<Message>,
    /// The call waiting for an approval.
    pub pending: Option<PendingCall>,
    /// Calls of the last assistant message not executed yet (after the pending one).
    pub remaining: Vec<ToolCall>,
    pub handoff_attempts: u32,
    pub turns: u32,
    pub nudges: u32,
    /// Notices for the next turn (co-working updates).
    pub notices: Vec<String>,
}

/// Why a worker was told to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopCause {
    Interrupt,
    Bench,
    Fire,
    Reassign,
    Shutdown,
}

/// A running agent worker.
pub struct WorkerHandle {
    /// Unique per worker, so a finished worker only removes its own entry.
    pub id: u64,
    pub task_id: TaskId,
    pub cancel: CancellationToken,
    pub cause: Arc<Mutex<Option<StopCause>>>,
    /// Signalled the moment the worker has aborted its stream or tool.
    pub stopped: Arc<tokio::sync::Notify>,
    pub join: tokio::task::JoinHandle<()>,
    pub started: Instant,
}

/// One live project.
pub struct ProjectRuntime {
    pub id: ProjectId,
    pub state: tokio::sync::Mutex<ProjectState>,
    /// The integration worktree, when the workspace is a git repository.
    pub repo: Option<OfficeRepo>,
    /// Where agents work: the integration worktree, or the workspace itself without git.
    pub workdir: PathBuf,
    pub leases: LeaseManager,
    pub workers: Mutex<HashMap<AgentId, WorkerHandle>>,
    /// Conversations keyed `"{task_id}:{agent_id}"`. A running worker checks its conversation
    /// out; notes left meanwhile wait in a stub entry that the worker drains at each step.
    pub conversations: Mutex<HashMap<String, Conversation>>,
    /// The last few messages of each working agent (what a consulted colleague remembers).
    pub memory: Mutex<HashMap<AgentId, Vec<Message>>>,
    /// Last time each alert key was raised (cooldowns).
    pub raised_at: Mutex<HashMap<String, i64>>,
    pub decisions: DecisionLog,
    pub redactors: Mutex<HashMap<String, StreamRedactor>>,
    pub policies: Mutex<HashMap<AgentId, (u32, Arc<PathPolicy>)>>,
    pub ticker: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Last free-disk check (epoch ms), so Sam's tick checks every 30 s, not every 2 s.
    pub disk_checked_at: std::sync::atomic::AtomicI64,
}

impl ProjectRuntime {
    pub fn has_worker(&self, agent_id: &str) -> bool {
        self.workers
            .lock()
            .map(|w| w.contains_key(agent_id))
            .unwrap_or(false)
    }

    /// Checks a conversation out for a worker.
    pub fn take_conversation(&self, key: &str) -> Conversation {
        self.conversations
            .lock()
            .ok()
            .and_then(|mut c| c.remove(key))
            .unwrap_or_default()
    }

    /// Returns a worker's conversation, keeping notes that arrived since its last step.
    pub fn put_conversation(&self, key: &str, mut conv: Conversation) {
        if let Ok(mut c) = self.conversations.lock() {
            if let Some(stub) = c.remove(key) {
                conv.notices.extend(stub.notices);
            }
            c.insert(key.to_owned(), conv);
        }
    }

    /// Moves notes left while the worker held its conversation into it.
    pub fn drain_notices(&self, key: &str, conv: &mut Conversation) {
        if let Ok(mut c) = self.conversations.lock()
            && let Some(stub) = c.remove(key)
        {
            conv.notices.extend(stub.notices);
        }
    }

    pub fn with_conversation<R>(&self, key: &str, f: impl FnOnce(&mut Conversation) -> R) -> R {
        let mut map = self.conversations.lock().expect("conversations");
        f(map.entry(key.to_owned()).or_default())
    }

    pub fn drop_conversation(&self, key: &str) {
        if let Ok(mut c) = self.conversations.lock() {
            c.remove(key);
        }
    }

    /// Leaves a note for an agent's next step on a task it has started (running or parked).
    /// Agents that have not started the task read the news from its inbox instead.
    pub fn notify_if_started(&self, task_id: &str, agent_id: &str, text: String) {
        let key = crate::worker::conversation_key(task_id, agent_id);
        let running = self
            .workers
            .lock()
            .map(|w| w.get(agent_id).is_some_and(|h| h.task_id == task_id))
            .unwrap_or(false);
        if let Ok(mut convs) = self.conversations.lock()
            && (running || convs.contains_key(&key))
        {
            convs.entry(key).or_default().notices.push(text);
        }
    }

    /// Publishes an agent's recent messages for colleagues who consult it.
    pub fn publish_memory(&self, agent_id: &str, messages: &[Message]) {
        if let Ok(mut m) = self.memory.lock() {
            let start = messages.len().saturating_sub(8);
            m.insert(agent_id.to_owned(), messages[start..].to_vec());
        }
    }

    pub fn forget_memory(&self, agent_id: &str) {
        if let Ok(mut m) = self.memory.lock() {
            m.remove(agent_id);
        }
    }

    /// What `agent_id` remembers of its current work.
    pub fn memory_of(&self, agent_id: &str) -> Vec<Message> {
        self.memory
            .lock()
            .ok()
            .and_then(|m| m.get(agent_id).cloned())
            .unwrap_or_default()
    }
}
