// Derived views of the office state (plan P2.3): visible state, board column, "needs you"
// counts, budget gauge, pipeline, status lines. Pure functions of `OfficeData`, so they are
// tested without Solid and stay reactive when called inside components.

import type { OfficeData } from '../data/state';
import { deskOrder } from '../data/state';
import {
  AGENT_STATE_TO_VISIBLE,
  TASK_STATUS_TO_COLUMN,
  type AlertSeverity as UiSeverity,
  type BoardColumn,
  type VisibleState,
} from '../design/status';
import { ROLE_GLYPHS, type RoleKey } from '../design/icons';
import { duration, money, moneyPerHour, percent } from '../lib/format';
import type { Agent, Alert, AlertSeverity, BudgetState, Phase, Task } from '../protocol';

export const PHASES: readonly Phase[] = ['DISCOVERY', 'BLUEPRINT', 'BUILD', 'VERIFY', 'DELIVER'];
export const PHASE_LABEL: Record<Phase, string> = {
  DISCOVERY: 'Discovery',
  BLUEPRINT: 'Blueprint',
  BUILD: 'Build',
  VERIFY: 'Verify',
  DELIVER: 'Deliver',
};

// ---------------------------------------------------------------------------- Agents

export function visibleState(a: Pick<Agent, 'state'>): VisibleState {
  return AGENT_STATE_TO_VISIBLE[a.state];
}

/** The floor legend and the Team list say "Needs you" for errors; DS-States says "Error". */
export function stateLabel(v: VisibleState, floor = true): string {
  if (v === 'error') return floor ? 'Needs you' : 'Error';
  return { idle: 'Idle', working: 'Working', waiting: 'Waiting', paused: 'Paused' }[v];
}

/** Engine detail next to the pill: "Working · coding". */
export function engineDetail(a: Pick<Agent, 'state' | 'frozen_reason'>): string {
  switch (a.state) {
    case 'MOVING':
      return 'walking';
    case 'THINKING':
      return 'thinking';
    case 'CODING':
      return 'coding';
    case 'TESTING':
      return 'testing';
    case 'WAITING_FOR_PEER':
      return 'on a colleague';
    case 'WAITING_SLOT':
      return 'for a free slot';
    case 'PAUSED_HITL':
      return 'for you';
    case 'BLOCKED':
      return 'blocked';
    case 'FROZEN':
      return frozenWord(a.frozen_reason);
    default:
      return 'free';
  }
}

function frozenWord(r: Agent['frozen_reason']): string {
  switch (r) {
    case 'BENCHED':
      return 'benched';
    case 'BUDGET_CAP':
      return 'budget cap';
    case 'DISK_LOW':
      return 'low disk';
    default:
      return 'paused';
  }
}

export function isScrumMaster(a: Pick<Agent, 'role' | 'is_fixed'>): boolean {
  return a.is_fixed || a.role === 'SCRUM_MASTER';
}

/** Agents in desk order, the Scrum Master last (as on Main's team list). */
export function agentsInOrder(d: OfficeData): Agent[] {
  return Object.values(d.agents).sort((a, b) => {
    const sa = isScrumMaster(a) ? 1 : 0;
    const sb = isScrumMaster(b) ? 1 : 0;
    if (sa !== sb) return sa - sb;
    return deskOrder(a.desk_slot) - deskOrder(b.desk_slot) || a.created_at - b.created_at;
  });
}

export function scrumMaster(d: OfficeData): Agent | undefined {
  return Object.values(d.agents).find(isScrumMaster);
}

export function roleKey(role: string): RoleKey {
  return (role in ROLE_GLYPHS ? role : 'CUSTOM') as RoleKey;
}

/** "Frontend", "Backend", "QA Tester" — the short role words of Main's team list. */
export function shortRole(a: Pick<Agent, 'role' | 'title'>): string {
  const map: Record<string, string> = {
    PM_ANALYST: 'Analyst',
    ARCHITECT: 'Architect',
    UI_DESIGNER: 'UI/UX',
    FRONTEND_DEV: 'Frontend',
    BACKEND_DEV: 'Backend',
    QA_TESTER: 'QA Tester',
    SCRUM_MASTER: 'Scrum Master',
    SECURITY_AUDITOR: 'Security',
    TECH_WRITER: 'Docs',
    DEVOPS: 'DevOps',
    PERF_OPTIMIZER: 'Performance',
  };
  return map[a.role] ?? a.title ?? a.role;
}

export function agentName(d: OfficeData, id: string | null | undefined, fallback = 'Someone'): string {
  if (!id) return fallback;
  if (id === 'user' || id === 'ceo') return 'You';
  return d.agents[id]?.name ?? fallback;
}

/** White initials on the navy Scrum Master tint, dark everywhere else. */
export function tintInk(tint: string): string {
  return tint.toUpperCase() === '#26304D' ? '#FFFFFF' : '#17181C';
}

/** When an idle agent became free: their last finished task, else when they joined. */
export function idleSince(d: OfficeData, a: Agent): number {
  let t = a.created_at;
  for (const task of Object.values(d.tasks)) {
    if (task.assigned_agent_id === a.id && task.completed_at && task.completed_at > t) t = task.completed_at;
  }
  const turn = d.turns[a.id];
  if (turn?.ended_at && turn.ended_at > t) t = turn.ended_at;
  return t;
}

export function agentSpend(d: OfficeData, agentId: string): number {
  return d.budget?.agent_breakdown.find((s) => s.agent_id === agentId)?.spent_usd ?? 0;
}

/** Tasks blocking `t` that are not done. */
export function openBlockers(d: OfficeData, t: Task): Task[] {
  return t.depends_on.map((id) => d.tasks[id]).filter((x): x is Task => !!x && x.status !== 'DONE');
}

/** Second line of a team row: what the agent is doing in a few words. */
export function agentActivity(d: OfficeData, a: Agent, now: number): string {
  const task = a.current_task_id ? d.tasks[a.current_task_id] : undefined;
  if (isScrumMaster(a)) {
    const open = Object.values(d.tasks).filter((t) => t.status !== 'DONE').length;
    return a.state === 'FROZEN' ? `Paused · ${frozenWord(a.frozen_reason)}` : `Watching ${open} task${open === 1 ? '' : 's'}`;
  }
  switch (visibleState(a)) {
    case 'working':
      if (a.state === 'MOVING' && a.status_bubble) return a.status_bubble;
      return task ? `${task.key} · ${task.title}` : (a.status_bubble ?? 'Working');
    case 'error':
      if (task) return task.rework_count > 0 ? `${task.key} · failed QA ${task.rework_count}×` : `${task.key} · blocked`;
      return a.status_bubble ?? 'Stuck';
    case 'waiting': {
      if (a.state === 'PAUSED_HITL') return 'Paused · waiting for you';
      if (a.state === 'WAITING_SLOT') return 'Waiting for a free model slot';
      if (task) {
        const b = openBlockers(d, task)[0];
        if (b) return `Waiting on ${b.key}`;
      }
      return a.status_bubble ?? 'Waiting on a colleague';
    }
    case 'paused':
      switch (a.frozen_reason) {
        case 'BENCHED':
          return 'Benched by you';
        case 'BUDGET_CAP':
          return 'Paused at the budget cap';
        case 'DISK_LOW':
          return 'Paused · the disk is almost full';
        default:
          return 'Paused';
      }
    default: {
      const free = now - idleSince(d, a);
      return free >= 60_000 ? `Free · idle ${Math.floor(free / 60_000)} min` : 'Free';
    }
  }
}

/** Agents the CEO must act on: errors and agents paused for a directive. */
export function agentNeedsYou(a: Agent): boolean {
  return visibleState(a) === 'error' || a.state === 'PAUSED_HITL';
}

// ---------------------------------------------------------------------------- Tasks

export function boardColumn(t: Pick<Task, 'status'>): BoardColumn {
  return TASK_STATUS_TO_COLUMN[t.status];
}

export function workTasks(d: OfficeData): Task[] {
  return Object.values(d.tasks).filter((t) => t.kind === 'WORK');
}

export function taskCounts(d: OfficeData): { total: number; done: number; blocked: number } {
  let total = 0;
  let done = 0;
  let blocked = 0;
  for (const t of Object.values(d.tasks)) {
    if (t.kind !== 'WORK') continue;
    total++;
    if (t.status === 'DONE') done++;
    if (t.status === 'BLOCKED') blocked++;
  }
  return { total, done, blocked };
}

/** Fractional-index order inside a column, then priority, then sequence. */
/** Whose task it is: the assignee, or while QA reviews it the author who sent it there, since
 *  the reviewer only holds it for the review ("Ravi → Mia", Kanban artboard). */
export function taskOwner(d: Pick<OfficeData, 'agents'>, t: Task): Agent | null {
  const assignee = t.assigned_agent_id ? (d.agents[t.assigned_agent_id] ?? null) : null;
  if (t.status !== 'IN_REVIEW' || t.holder_role === t.assigned_role) return assignee;
  const sender = t.previous_sender_id ? (d.agents[t.previous_sender_id] ?? null) : null;
  return sender ?? (assignee?.role === t.assigned_role ? assignee : null);
}

export function compareTasks(a: Task, b: Task): number {
  if (a.board_rank !== b.board_rank) return a.board_rank < b.board_rank ? -1 : 1;
  return a.priority - b.priority || a.seq - b.seq;
}

export function priorityLabel(p: number): 'P1' | 'P2' | 'P3' {
  return p <= 1 ? 'P1' : p === 2 ? 'P2' : 'P3';
}

/**
 * Board moves the engine can carry out (plan P2.12). Every cross-column move is an assignment
 * (`AssignTaskManually`): Backlog → Ready once nothing blocks the card, Ready → In progress, and
 * Blocked → In progress after rework. Done is never a target; review and blocking belong to the
 * agents and Sam.
 */
export function legalTargets(d: OfficeData, t: Task): BoardColumn[] {
  if (t.kind !== 'WORK') return [];
  switch (t.status) {
    case 'BACKLOG':
      return openBlockers(d, t).length ? [] : ['ready', 'in_progress'];
    case 'READY':
      return ['in_progress'];
    case 'BLOCKED':
      return ['in_progress'];
    default:
      return [];
  }
}

/** Cards that can be dropped on an idle agent (assign or reassign). */
export function canAssignByDrop(t: Task): boolean {
  return t.kind === 'WORK' && t.status !== 'DONE' && t.status !== 'IN_REVIEW';
}

// ---------------------------------------------------------------------------- Alerts

export function uiSeverity(s: AlertSeverity): UiSeverity {
  return s === 'NEEDS_YOU' ? 'needs_you' : (s.toLowerCase() as UiSeverity);
}

// The DS-States order (and the Alerts artboard's list): critical, needs you, warning, security, info.
const SEVERITY_RANK: Record<AlertSeverity, number> = { CRITICAL: 0, NEEDS_YOU: 1, WARNING: 2, SECURITY: 3, INFO: 4 };

export function alertsInOrder(d: OfficeData): Alert[] {
  return Object.values(d.alerts).sort(
    (a, b) => SEVERITY_RANK[a.severity] - SEVERITY_RANK[b.severity] || b.created_at - a.created_at,
  );
}

/** Critical, needs-you and warning alerts: the bell badge and the "Needs you" tab. */
export function alertNeedsYou(a: Alert): boolean {
  return a.severity === 'CRITICAL' || a.severity === 'NEEDS_YOU' || a.severity === 'WARNING';
}

export function needsYouCount(d: OfficeData): number {
  return Object.values(d.alerts).filter(alertNeedsYou).length;
}

/** The floor's critical toast: the top open critical or needs-you alert. */
export function topAlert(d: OfficeData): Alert | undefined {
  return alertsInOrder(d).find((a) => a.severity === 'CRITICAL' || a.severity === 'NEEDS_YOU');
}

export function gateApprovalFor(d: OfficeData, taskId: string) {
  return Object.values(d.approvals).find((a) => a.task_id === taskId && (a.kind === 'GATE' || a.kind === 'ROUTE_GATE'));
}

/** Gate tasks waiting for the CEO. */
export function openGates(d: OfficeData): Task[] {
  return Object.values(d.tasks).filter((t) => t.kind === 'GATE' && t.status !== 'DONE' && !!gateApprovalFor(d, t.id));
}

// ---------------------------------------------------------------------------- Money

export interface GaugeView {
  state: BudgetState;
  spent: number;
  limit: number;
  pct: number;
  note: string;
  noteTone: 'muted' | 'decision' | 'warning' | 'error' | 'done';
  meter: 'running' | 'soft_cap' | 'frozen';
  /** Read after the gauge's own text: what the meter shows, and where the link goes. */
  hint: string;
}

export function budgetGauge(d: OfficeData): GaugeView {
  const b = d.budget;
  const spent = b?.spent_usd ?? d.project?.spent_usd ?? 0;
  const limit = b?.limit_usd ?? d.project?.budget_limit_usd ?? 0;
  const state: BudgetState = b?.state ?? (d.project?.status === 'DRAFT' || !d.project ? 'DRAFT' : 'LIVE');
  const pct = limit > 0 ? Math.min(1, spent / limit) : 0;
  let note = '';
  let noteTone: GaugeView['noteTone'] = 'muted';
  let meter: GaugeView['meter'] = 'running';
  switch (state) {
    case 'DRAFT':
      note = 'Not started';
      break;
    case 'GATE':
      note = 'On hold';
      noteTone = 'decision';
      break;
    case 'WARNING':
      note = `Soft cap ${Math.round((b?.warn_fraction ?? 0.8) * 100)}%`;
      noteTone = 'warning';
      meter = 'soft_cap';
      break;
    case 'FROZEN':
      note = 'Paused';
      noteTone = 'error';
      meter = 'frozen';
      break;
    case 'DONE':
      note = 'Complete';
      noteTone = 'done';
      break;
    default:
      note = moneyPerHour(b?.burn_per_hour_usd ?? 0);
  }
  return {
    state,
    spent,
    limit,
    pct,
    note,
    noteTone,
    meter,
    hint: `${percent(pct)} of the budget spent. Open costs`,
  };
}

// ---------------------------------------------------------------------------- Pipeline

export interface PipelineStep {
  kind: 'phase' | 'gate';
  phase: Phase;
  label: string;
  status: 'done' | 'current' | 'todo';
  /** Gates: the gate task. */
  task?: Task;
  /** Gates: waiting for the CEO now. */
  waiting?: boolean;
}

/** Phases with the gate diamonds after the phase each gate closes. */
export function pipeline(d: OfficeData): PipelineStep[] {
  const project = d.project;
  const completed = project?.status === 'COMPLETED';
  const current = project?.phase ?? 'DISCOVERY';
  const ci = PHASES.indexOf(current);
  const gates = Object.values(d.tasks)
    .filter((t) => t.kind === 'GATE')
    .sort((a, b) => a.seq - b.seq);
  const steps: PipelineStep[] = [];
  PHASES.forEach((phase, i) => {
    const status: PipelineStep['status'] = completed || i < ci ? 'done' : i === ci && project?.status !== 'DRAFT' ? 'current' : 'todo';
    steps.push({ kind: 'phase', phase, label: PHASE_LABEL[phase], status });
    for (const g of gates.filter((x) => x.phase === phase)) {
      const waiting = g.status !== 'DONE' && !!gateApprovalFor(d, g.id);
      steps.push({
        kind: 'gate',
        phase,
        label: g.title,
        status: g.status === 'DONE' ? 'done' : waiting ? 'current' : 'todo',
        task: g,
        waiting,
      });
    }
  });
  return steps;
}

/** Paused for any reason the whole office shares (Pause all, the cap, low disk). */
export function officeFrozen(d: OfficeData): boolean {
  return d.budget?.state === 'FROZEN' || (d.project?.status === 'PAUSED' && !d.running);
}

// ---------------------------------------------------------------------------- Status lines

/** The TopBar's project sub line: "Build · 18 min elapsed". */
export function projectSub(d: OfficeData, now: number): string {
  const p = d.project;
  if (!p) return 'No project yet';
  switch (p.status) {
    case 'DRAFT':
      return 'Draft · not started';
    case 'COMPLETED':
      return p.completed_at ? `Delivered · ${duration((p.completed_at ?? now) - (p.started_at ?? p.created_at))}` : 'Delivered';
    case 'ARCHIVED':
      return 'Archived';
    default:
      break;
  }
  if (d.budget?.state === 'FROZEN') return 'Paused · budget cap';
  if (!d.running || p.status === 'PAUSED') return 'Paused by you';
  if (openGates(d).length) return `${PHASE_LABEL[p.phase]} · waiting for you`;
  return `${PHASE_LABEL[p.phase]} · ${duration(now - (p.started_at ?? p.created_at))} elapsed`;
}

/** The line under "Office floor". */
export function floorStatusLine(d: OfficeData, now: number): string {
  const p = d.project;
  if (!p) return 'No project open';
  const c = taskCounts(d);
  const tally = `${c.done} of ${c.total} tasks done`;
  if (p.status === 'DRAFT') return `Draft · ${c.total ? tally : 'nothing planned yet'}`;
  if (p.status === 'COMPLETED') return `Delivered · ${tally}`;
  if (d.budget?.state === 'FROZEN') return `Paused at the budget cap · ${tally}`;
  if (!d.running) return `Paused by you · ${tally}`;
  const tapped = Object.values(d.agents).find((a) => a.state === 'PAUSED_HITL');
  if (tapped) return `${tapped.name} is paused for your directive · ${tally}`;
  const gate = openGates(d)[0];
  if (gate) return `${gate.title} waits for you · ${tally}`;
  // Rounded like the top bar's "18 min elapsed" and Sam's briefing, so the three agree.
  const mins = Math.max(0, Math.round((now - (p.started_at ?? p.created_at)) / 60_000));
  return `${PHASE_LABEL[p.phase]} phase · ${mins} minute${mins === 1 ? '' : 's'} in · ${tally}`;
}

export function costLine(d: OfficeData): string {
  const g = budgetGauge(d);
  return `${money(g.spent)} of ${money(g.limit)}`;
}
