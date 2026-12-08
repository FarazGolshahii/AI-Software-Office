// The normalized office state shared by the SharedWorker and every page (plan P2.2, P2.3).
//
// `applyEnvelope` is written in mutation style on purpose: the worker runs it on a plain object,
// and pages run the very same function inside Solid's `produce`, so both sides stay identical
// and the page store updates fine-grained (one card, one counter) instead of being replaced.

import type {
  Activity,
  Agent,
  Alert,
  Approval,
  Briefing,
  BudgetSnapshot,
  Consult,
  DaemonInfo,
  Directive,
  Envelope,
  FloorLayout,
  FloorPoint,
  Handoff,
  Lease,
  LedgerEntry,
  OfficeSnapshot,
  Project,
  ProjectSettings,
  ProjectSummary,
  Provider,
  SandboxInfo,
  Task,
  Turn,
  WikiDoc,
} from '../protocol';

/** An avatar walk in flight (`AgentWalkTriggered`), kept until it has surely arrived. */
export interface WalkInfo {
  agentId: string;
  toAgentId: string | null;
  from: FloorPoint;
  to: FloorPoint;
  label: string;
  handoffType: string | null;
  escalation: boolean;
  startedAt: number;
  /** When the walk (there and back) is over, at 280 ms per tile. */
  until: number;
}

/** "Read into context" (Library aside): an agent's latest read of a document. */
export interface DocReadInfo {
  docId: string;
  agentId: string;
  reason: string;
  at: number;
}

/** A lease another agent is waiting for (`LeaseChanged` WAITING). */
export interface LeaseWait {
  path: string;
  agent_id: string;
  task_id: string | null;
  since: number;
}

export interface OfficeData {
  /** Highest event sequence applied; sent back in `Hello` for replay (TC-WIRE-01). */
  lastSeq: number;
  projects: ProjectSummary[];
  project: Project | null;
  settings: ProjectSettings | null;
  agents: Record<string, Agent>;
  tasks: Record<string, Task>;
  budget: BudgetSnapshot | null;
  alerts: Record<string, Alert>;
  approvals: Record<string, Approval>;
  leases: Lease[];
  leaseWaits: LeaseWait[];
  docs: Record<string, WikiDoc>;
  /** Newest first. */
  activity: Activity[];
  layout: FloorLayout;
  sandbox: SandboxInfo;
  providers: Record<string, Provider>;
  /** Office running, or paused by "Pause all" / the cap. */
  running: boolean;
  daemon: DaemonInfo | null;
  consults: Record<string, Consult>;
  /** Latest turn per agent id. */
  turns: Record<string, Turn>;
  /** Newest first. */
  handoffs: Handoff[];
  walks: WalkInfo[];
  /** Newest first. */
  directives: Directive[];
  briefing: Briefing | null;
  /** Newest first, one per agent and document. */
  docReads: DocReadInfo[];
  /** Live ledger, newest first. */
  ledger: LedgerEntry[];
}

export const LIMITS = {
  activity: 200,
  handoffs: 60,
  directives: 60,
  docReads: 400,
  ledger: 400,
  consults: 60,
} as const;

/** Walk speed from DS-Layout: one tile every 280 ms. */
export const WALK_MS_PER_TILE = 280;

export function emptyLayout(): FloorLayout {
  return {
    tiles_w: 18,
    tiles_h: 13,
    wing_capacity: 8,
    wings: 0,
    zones: [],
    furniture: [],
    walkable: [],
    desk_slots: [],
    hotspots: [],
    board_station: { x: 1.35, y: 3.85 },
    ceo_desk: { x: 15.5, y: 1.6 },
  };
}

export function emptySandbox(): SandboxInfo {
  return { runners_busy: 0, runners_max: 2, command_tier: 'PROCESS', docker_available: false, wasm_tools_loaded: false };
}

export function emptyData(): OfficeData {
  return {
    lastSeq: 0,
    projects: [],
    project: null,
    settings: null,
    agents: {},
    tasks: {},
    budget: null,
    alerts: {},
    approvals: {},
    leases: [],
    leaseWaits: [],
    docs: {},
    activity: [],
    layout: emptyLayout(),
    sandbox: emptySandbox(),
    providers: {},
    running: false,
    daemon: null,
    consults: {},
    turns: {},
    handoffs: [],
    walks: [],
    directives: [],
    briefing: null,
    docReads: [],
    ledger: [],
  };
}

function byId<T extends { id: string }>(items: readonly T[]): Record<string, T> {
  const out: Record<string, T> = {};
  for (const item of items) out[item.id] = item;
  return out;
}

/**
 * State from a full snapshot. Caches the snapshot does not carry (consults, turns, the live
 * ledger, …) survive when the snapshot is for the same project, and are dropped otherwise.
 * Who read each document comes with it, so the Library lists readers from before the page opened.
 */
export function fromSnapshot(s: OfficeSnapshot, previous?: OfficeData): OfficeData {
  const sameProject = previous?.project != null && previous.project.id === s.project?.id;
  const keep = sameProject ? previous : undefined;
  return {
    lastSeq: s.last_seq,
    projects: s.projects,
    project: s.project,
    settings: s.settings,
    agents: byId(s.agents.filter((a) => a.dismissed_at == null)),
    tasks: byId(s.tasks),
    budget: s.budget,
    alerts: byId(s.alerts.filter((a) => a.status === 'OPEN')),
    approvals: byId(s.approvals.filter((a) => a.status === 'PENDING')),
    leases: s.leases,
    leaseWaits: [],
    docs: byId(s.docs),
    // The snapshot lists activity oldest first; the feed shows newest first.
    activity: [...s.activity].sort((a, b) => b.ts - a.ts).slice(0, LIMITS.activity),
    layout: s.layout,
    sandbox: s.sandbox,
    providers: byId(s.providers),
    running: s.running,
    daemon: previous?.daemon ?? null,
    consults: keep?.consults ?? {},
    turns: keep?.turns ?? {},
    handoffs: keep?.handoffs ?? [],
    walks: [],
    directives: keep?.directives ?? [],
    briefing: keep?.briefing ?? null,
    docReads: s.doc_readers.map((r) => ({ docId: r.doc_id, agentId: r.agent_id, reason: r.reason, at: r.at })),
    ledger: keep?.ledger ?? [],
  };
}

function prepend<T>(list: T[], item: T, cap: number): void {
  list.unshift(item);
  if (list.length > cap) list.length = cap;
}

function walkDuration(from: FloorPoint, to: FloorPoint): number {
  // Manhattan distance on the grid, there and back, plus the pause at the desk.
  const tiles = Math.abs(from.x - to.x) + Math.abs(from.y - to.y);
  return Math.max(2, tiles) * WALK_MS_PER_TILE * 2 + 1200;
}

function syncSummary(d: OfficeData, project: Project): void {
  const row = d.projects.find((p) => p.id === project.id);
  if (row) {
    row.name = project.name;
    row.status = project.status;
    row.phase = project.phase;
    row.spent_usd = project.spent_usd;
    row.budget_limit_usd = project.budget_limit_usd;
    row.updated_at = project.updated_at;
  }
}

function syncTaskCounts(d: OfficeData): void {
  if (!d.project) return;
  const row = d.projects.find((p) => p.id === d.project!.id);
  if (!row) return;
  let total = 0;
  let done = 0;
  for (const t of Object.values(d.tasks)) {
    if (t.kind !== 'WORK') continue;
    total++;
    if (t.status === 'DONE') done++;
  }
  row.tasks_total = total;
  row.tasks_done = done;
}

/** Drops finished walks; returns true when something was removed. */
export function pruneWalks(d: OfficeData, now: number): boolean {
  const before = d.walks.length;
  if (before === 0) return false;
  const keep = d.walks.filter((w) => w.until > now);
  if (keep.length === before) return false;
  d.walks.splice(0, d.walks.length, ...keep);
  return true;
}

/**
 * Applies one envelope. Returns false for events the state ignores (token chunks and acks are
 * routed elsewhere, and replays of already-applied sequence numbers are skipped).
 */
export function applyEnvelope(d: OfficeData, env: Envelope): boolean {
  if (env.seq > 0) {
    if (env.seq <= d.lastSeq) return false;
    d.lastSeq = env.seq;
  }
  const e = env.event;
  switch (e.type) {
    case 'OfficeSnapshot': {
      const next = fromSnapshot(e.snapshot, d);
      Object.assign(d, next);
      return true;
    }
    case 'AgentStateChanged': {
      const a = d.agents[e.agent_id];
      if (!a) return false;
      a.state = e.new_state;
      a.frozen_reason = e.frozen_reason;
      a.current_task_id = e.task_id;
      a.status_bubble = e.status_bubble;
      return true;
    }
    case 'AgentWalkTriggered': {
      d.walks.push({
        agentId: e.agent_id,
        toAgentId: e.to_agent_id,
        from: e.from_desk,
        to: e.to_desk,
        label: e.label,
        handoffType: e.handoff_type,
        escalation: e.escalation,
        startedAt: env.ts,
        until: env.ts + walkDuration(e.from_desk, e.to_desk),
      });
      if (d.walks.length > 24) d.walks.splice(0, d.walks.length - 24);
      return true;
    }
    case 'TokenStreamChunk':
    case 'CommandAck':
      return false;
    case 'TaskTransitioned': {
      const t = d.tasks[e.task_id];
      if (!t) return false;
      t.status = e.to_status;
      t.assigned_agent_id = e.assigned_agent_id;
      t.rework_count = e.rework_count;
      t.updated_at = env.ts;
      if (e.to_status === 'DONE' && t.completed_at == null) t.completed_at = env.ts;
      if ((e.to_status === 'EXECUTING' || e.to_status === 'ASSIGNED') && t.started_at == null) t.started_at = env.ts;
      syncTaskCounts(d);
      return true;
    }
    case 'ScrumAlert': {
      if (e.alert.status === 'OPEN') d.alerts[e.alert.id] = e.alert;
      else delete d.alerts[e.alert.id];
      return true;
    }
    case 'AlertResolved': {
      delete d.alerts[e.alert_id];
      return true;
    }
    case 'BudgetUpdated': {
      if (d.project && e.budget.project_id !== d.project.id) return false;
      d.budget = e.budget;
      if (d.project) {
        d.project.spent_usd = e.budget.spent_usd;
        d.project.budget_limit_usd = e.budget.limit_usd;
        syncSummary(d, d.project);
      }
      return true;
    }
    case 'ProjectUpdated': {
      const p = e.project;
      const row = d.projects.find((x) => x.id === p.id);
      if (row) syncSummary(d, p);
      else
        d.projects.unshift({
          id: p.id,
          name: p.name,
          status: p.status,
          phase: p.phase,
          spent_usd: p.spent_usd,
          budget_limit_usd: p.budget_limit_usd,
          tasks_total: 0,
          tasks_done: 0,
          updated_at: p.updated_at,
        });
      if (!d.project || d.project.id === p.id) d.project = p;
      return true;
    }
    case 'ProjectPhaseChanged': {
      if (d.project?.id === e.project_id) d.project.phase = e.to_phase;
      const row = d.projects.find((x) => x.id === e.project_id);
      if (row) row.phase = e.to_phase;
      return true;
    }
    case 'ProjectSettingsUpdated': {
      if (d.project && e.settings.project_id !== d.project.id) return false;
      d.settings = e.settings;
      return true;
    }
    case 'TaskUpdated': {
      d.tasks[e.task.id] = e.task;
      syncTaskCounts(d);
      return true;
    }
    case 'AgentUpdated': {
      if (e.agent.dismissed_at != null) delete d.agents[e.agent.id];
      else d.agents[e.agent.id] = e.agent;
      return true;
    }
    case 'DeskLayoutChanged':
      d.layout = e.layout;
      return true;
    case 'HandoffDelivered':
      prepend(d.handoffs, e.handoff, LIMITS.handoffs);
      return true;
    case 'ConsultStarted':
    case 'ConsultAnswered': {
      d.consults[e.consult.id] = e.consult;
      const ids = Object.keys(d.consults);
      if (ids.length > LIMITS.consults) {
        const oldest = ids
          .map((id) => d.consults[id])
          .sort((a, b) => a.asked_at - b.asked_at)
          .slice(0, ids.length - LIMITS.consults);
        for (const c of oldest) delete d.consults[c.id];
      }
      return true;
    }
    case 'ApprovalRequested':
      if (e.approval.status === 'PENDING') d.approvals[e.approval.id] = e.approval;
      return true;
    case 'ApprovalResolved':
      delete d.approvals[e.approval.id];
      return true;
    case 'LeaseChanged': {
      const sameHolder = (l: { path: string; agent_id: string }) => l.path === e.path && l.agent_id === e.agent_id;
      if (e.change === 'ACQUIRED') {
        const i = d.leases.findIndex(sameHolder);
        const lease: Lease = { path: e.path, agent_id: e.agent_id, task_id: e.task_id, kind: e.kind, since: env.ts };
        if (i >= 0) d.leases[i] = lease;
        else d.leases.push(lease);
        const w = d.leaseWaits.findIndex(sameHolder);
        if (w >= 0) d.leaseWaits.splice(w, 1);
      } else if (e.change === 'RELEASED') {
        const i = d.leases.findIndex(sameHolder);
        if (i >= 0) d.leases.splice(i, 1);
        const w = d.leaseWaits.findIndex(sameHolder);
        if (w >= 0) d.leaseWaits.splice(w, 1);
      } else if (!d.leaseWaits.some(sameHolder)) {
        d.leaseWaits.push({ path: e.path, agent_id: e.agent_id, task_id: e.task_id, since: env.ts });
      }
      return true;
    }
    case 'TurnStarted':
    case 'TurnFinished':
      d.turns[e.turn.agent_id] = e.turn;
      return true;
    case 'ProgressUpdated': {
      const t = d.tasks[e.task_id];
      if (!t) return false;
      t.progress = e.progress;
      t.acceptance_criteria = e.acceptance_criteria;
      return true;
    }
    case 'WikiDocUpdated':
      d.docs[e.doc.id] = e.doc;
      return true;
    case 'DocRead': {
      // The latest read replaces the agent's earlier one of the same document.
      const earlier = d.docReads.findIndex((r) => r.docId === e.doc_id && r.agentId === e.agent_id);
      if (earlier >= 0) d.docReads.splice(earlier, 1);
      prepend(d.docReads, { docId: e.doc_id, agentId: e.agent_id, reason: e.reason, at: e.at }, LIMITS.docReads);
      return true;
    }
    case 'LedgerEntry':
      prepend(d.ledger, e.entry, LIMITS.ledger);
      return true;
    case 'DirectiveRecorded':
      prepend(d.directives, e.directive, LIMITS.directives);
      return true;
    case 'ActivityLogged':
      prepend(d.activity, e.activity, LIMITS.activity);
      return true;
    case 'SandboxStatus':
      d.sandbox = e.status;
      return true;
    case 'ProviderStatus':
      d.providers[e.provider.id] = e.provider;
      return true;
    case 'DaemonStatus':
      d.daemon = e.status;
      return true;
    case 'StandupReady':
      d.briefing = e.briefing;
      return true;
    case 'OfficeRunState':
      d.running = e.running;
      return true;
    default: {
      // A newer daemon may send events this client does not know yet.
      const unknown: { type?: string } = e;
      void unknown;
      return false;
    }
  }
}

/** Ids that matter for sorting agents: base-room rows first (A, B), then wings (E…). */
export function deskOrder(slot: string): number {
  const m = /^([A-Z]+)(\d+)$/.exec(slot);
  if (!m) return 9999;
  const row = m[1];
  const n = Number(m[2]);
  const rowRank = row === 'A' ? 0 : row === 'B' ? 1 : row === 'BOARD' ? -1 : 2 + (row.charCodeAt(0) - 65);
  return rowRank * 100 + n;
}
