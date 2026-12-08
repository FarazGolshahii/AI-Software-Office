// Costs and budget figures (plan P2.17, Budget and Budget-Frozen artboards), as pure functions
// over the live office state and the ledger so the page, the dialogs and the tests agree.

import type { OfficeData } from '../../data/state';
import { clock, count, listJoin, modelLabel, money, moneyRange, percent, plural } from '../../lib/format';
import type { Agent, Approval, BudgetSnapshot, LedgerEntry, LedgerPurpose, Projection, Task, TaskStatus, Turn } from '../../protocol';
import { compareTasks, shortRole, taskOwner } from '../../stores/selectors';

// ---- Spend over time -------------------------------------------------------------------------

export interface SpendPoint {
  t: number;
  v: number;
}

/**
 * Cumulative spend from the ledger, oldest first, from `start` to `end`. Busy projects are
 * bucketed to at most `maxPoints` steps, keeping each bucket's last total.
 */
export function spendSeries(entries: readonly LedgerEntry[], start: number, end: number, maxPoints = 240): SpendPoint[] {
  const sorted = [...entries].sort((a, b) => a.timestamp - b.timestamp || a.id - b.id);
  const from = Math.min(start, sorted[0]?.timestamp ?? start);
  const to = Math.max(end, sorted[sorted.length - 1]?.timestamp ?? end, from + 1);
  const raw: SpendPoint[] = [{ t: from, v: 0 }];
  let total = 0;
  for (const e of sorted) {
    total += e.cost_usd;
    raw.push({ t: e.timestamp, v: total });
  }
  let points = raw;
  if (raw.length > maxPoints) {
    const span = to - from;
    const buckets = new Map<number, SpendPoint>();
    for (const p of raw) buckets.set(Math.min(maxPoints - 1, Math.floor(((p.t - from) / span) * maxPoints)), p);
    points = [raw[0], ...[...buckets.values()].filter((p) => p !== raw[0])];
  }
  const last = points[points.length - 1];
  if (last.t < to) points = [...points, { t: to, v: last.v }];
  return points;
}

export interface GateSpan {
  from: number;
  to: number;
  title: string;
  open: boolean;
}

/** When phase gates held the project, so the chart can shade the flat stretches. */
export function gateSpans(tasks: readonly Task[], approvals: readonly Approval[], now: number): GateSpan[] {
  const out: GateSpan[] = [];
  for (const t of tasks) {
    if (t.kind !== 'GATE') continue;
    const asked = approvals.filter((a) => a.kind === 'GATE' && a.task_id === t.id).sort((a, b) => a.created_at - b.created_at)[0];
    const from = asked?.created_at ?? t.started_at;
    if (!from) continue;
    const to = t.completed_at ?? asked?.resolved_at ?? now;
    if (to <= from) continue;
    out.push({ from, to, title: t.title, open: t.status !== 'DONE' });
  }
  return out.sort((a, b) => a.from - b.from);
}

/** Whole-dollar (or nicer) grid steps so the axis reads `$0 $1 $2 …`. */
export function moneyAxis(top: number): { max: number; step: number } {
  const steps = [0.05, 0.1, 0.2, 0.25, 0.5, 1, 2, 2.5, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 5000];
  const want = Math.max(top, 0.05);
  const step = steps.find((s) => want / s <= 6) ?? Math.ceil(want / 6 / 1000) * 1000;
  return { max: Math.ceil(want / step - 1e-9) * step, step };
}

/** Five evenly spaced clock labels under the chart. */
export function timeTicks(start: number, end: number, n = 5): { t: number; label: string }[] {
  const out: { t: number; label: string }[] = [];
  for (let i = 0; i < n; i++) {
    const t = start + ((end - start) * i) / (n - 1);
    out.push({ t, label: clock(t) });
  }
  return out;
}

// ---- Tiles -----------------------------------------------------------------------------------

export type Tone = 'default' | 'success' | 'warning' | 'error';

/** "Inside the cap", "May pass the cap", "Over the cap at this rate". */
export function projectionLine(p: Projection | null, limit: number): { figure: string; context: string; tone: Tone } {
  if (!p) return { figure: '—', context: 'Sam projects once work is planned', tone: 'default' };
  const figure = moneyRange(p.finish_low_usd, p.finish_high_usd);
  if (p.finish_high_usd <= limit) return { figure, context: 'Inside the cap', tone: 'success' };
  if (p.finish_low_usd <= limit) return { figure, context: 'May pass the cap', tone: 'warning' };
  return { figure, context: 'Over the cap at this rate', tone: 'error' };
}

/** The soft-warning tile: how far away Sam's 80 % warning is. */
export function softWarningLine(b: BudgetSnapshot | null): { figure: string; unit: string; context: string } {
  const limit = b?.limit_usd ?? 0;
  const warnAt = limit * (b?.warn_fraction ?? 0.8);
  const at = money(warnAt);
  if (!b) return { figure: '—', unit: '', context: 'No budget yet' };
  if (b.state === 'FROZEN') return { figure: 'Cap', unit: 'reached', context: `Everyone paused at ${money(limit)}` };
  if (b.state === 'WARNING' || b.spent_usd >= warnAt) return { figure: 'Passed', unit: '', context: `Sam warned at ${at}` };
  const eta = b.projection?.soft_warning_eta_ms ?? null;
  if (eta === null || !Number.isFinite(eta) || b.burn_per_hour_usd <= 0) return { figure: 'Not soon', unit: '', context: `No spend in the last 10 minutes · warns at ${at}` };
  const min = Math.max(1, Math.round(eta / 60_000));
  if (min >= 120) return { figure: `~${Math.round(min / 60)} h`, unit: 'away', context: `Sam warns at ${at} if this rate holds` };
  return { figure: `~${min} min`, unit: 'away', context: `Sam warns at ${at} if this rate holds` };
}

/** Agents streaming a model turn right now (the burn-rate tile's second line). */
export function streamingCount(agents: readonly Pick<Agent, 'state'>[]): number {
  return agents.filter((a) => a.state === 'THINKING' || a.state === 'CODING' || a.state === 'TESTING').length;
}

// ---- Breakdowns ------------------------------------------------------------------------------

export interface BarRow {
  id: string;
  name: string;
  role: string;
  cost: number;
  /** Bar length relative to the largest row, 0–1. */
  share: number;
}

/** By employee: every current employee, biggest spender first. */
export function agentRows(b: BudgetSnapshot | null, agents: readonly Agent[]): BarRow[] {
  const spend = new Map((b?.agent_breakdown ?? []).map((s) => [s.agent_id, s.spent_usd]));
  const rows = agents.map((a) => ({ id: a.id, name: a.name, role: shortRole(a), cost: spend.get(a.id) ?? 0, share: 0 }));
  rows.sort((x, y) => y.cost - x.cost);
  const top = rows[0]?.cost ?? 0;
  for (const r of rows) r.share = top > 0 ? r.cost / top : 0;
  return rows;
}

const PURPOSE_WORDS: Record<LedgerPurpose, string> = {
  TURN: 'work turns',
  CONSULT: 'consults',
  STANDUP: 'stand-ups',
  PRECHECK: 'gate pre-checks',
  EMBEDDING: 'embeddings',
};

export interface ModelRow {
  id: string;
  name: string;
  who: string;
  cost: number;
  share: number;
  note: string;
}

/** By model, with who used it and one fact from the ledger (fallbacks, caching, what it paid for). */
export function modelRows(b: BudgetSnapshot | null, entries: readonly LedgerEntry[], agents: Readonly<Record<string, Agent>>): ModelRow[] {
  const rows = [...(b?.model_breakdown ?? [])].filter((m) => m.spent_usd > 0).sort((x, y) => y.spent_usd - x.spent_usd);
  const top = rows[0]?.spent_usd ?? 0;
  return rows.map((m) => {
    const mine = entries.filter((e) => e.model_id === m.model_id);
    const people = [...new Set(mine.map((e) => agents[e.agent_id]?.name).filter((x): x is string => !!x))];
    const fallbacks = mine.filter((e) => e.is_fallback).length;
    const prompt = mine.reduce((n, e) => n + e.prompt_tokens, 0);
    const cached = mine.reduce((n, e) => n + e.cached_tokens, 0);
    const purposes = [...new Set(mine.map((e) => e.purpose))];
    let note: string;
    if (fallbacks) note = `${plural(fallbacks, 'call')} ran on it as a fallback.`;
    else if (prompt > 0 && cached / prompt >= 0.5) note = `${percent(cached / prompt)} of prompt tokens served from cache.`;
    else if (purposes.length) {
      const words = listJoin(purposes.map((p) => PURPOSE_WORDS[p]));
      note = `${words.charAt(0).toUpperCase()}${words.slice(1)}.`;
    } else note = 'No calls in the loaded ledger yet.';
    return { id: m.model_id, name: modelLabel(m.model_id), who: people.join(', '), cost: m.spent_usd, share: top > 0 ? m.spent_usd / top : 0, note };
  });
}

export type StatusTone = 'done' | 'working' | 'review' | 'blocked' | 'waiting' | 'queued';

export function taskStatusPill(s: TaskStatus): { label: string; tone: StatusTone } {
  switch (s) {
    case 'DONE':
      return { label: 'Done', tone: 'done' };
    case 'ASSIGNED':
    case 'EXECUTING':
    case 'REJECTED_REWORK':
      return { label: s === 'REJECTED_REWORK' ? 'Rework' : 'In progress', tone: 'working' };
    case 'IN_REVIEW':
      return { label: 'In review', tone: 'review' };
    case 'BLOCKED':
      return { label: 'Blocked', tone: 'blocked' };
    case 'PAUSED_HITL':
      return { label: 'Needs you', tone: 'waiting' };
    default:
      return { label: s === 'READY' ? 'Ready' : 'Backlog', tone: 'queued' };
  }
}

export interface TaskRow {
  id: string;
  key: string;
  title: string;
  owner: string;
  status: { label: string; tone: StatusTone };
  rework: number;
  cost: number;
}

/** By task: work that has cost something, most expensive first. */
export function taskRows(d: Pick<OfficeData, 'tasks' | 'agents'>): TaskRow[] {
  return Object.values(d.tasks)
    .filter((t) => t.kind === 'WORK' && t.spent_usd > 0)
    .sort((a, b) => b.spent_usd - a.spent_usd || compareTasks(a, b))
    .map((t) => ({
      id: t.id,
      key: t.key,
      title: t.title,
      owner: taskOwner(d, t)?.name ?? '—',
      status: taskStatusPill(t.status),
      rework: t.rework_count,
      cost: t.spent_usd,
    }));
}

// ---- The budget-cap dialog -------------------------------------------------------------------

/** A cap that reads well: whole dollars up to $20, then fives, tens, fifties. */
export function niceCap(x: number): number {
  const step = x <= 20 ? 1 : x <= 100 ? 5 : x <= 500 ? 10 : 50;
  return Math.ceil((x - 1e-9) / step) * step;
}

export interface CapOption {
  id: 'fit' | 'room' | 'custom';
  cap: number;
  label: string;
  desc: string;
}

/** Raise options: enough for Sam's projection, and room to spare. */
export function capOptions(spent: number, limit: number, p: Projection | null): CapOption[] {
  const floor = Math.max(spent, limit);
  const fit = Math.max(niceCap(Math.max(p?.finish_high_usd ?? 0, floor + Math.max(1, floor * 0.2))), niceCap(floor + 0.01));
  const room = Math.max(niceCap(floor * 2), fit + (fit < 20 ? 3 : niceCap(fit * 0.5)));
  const plus = (cap: number) => `+${money(cap - limit)} → ${money(cap)}`;
  return [
    {
      id: 'fit',
      cap: fit,
      label: plus(fit),
      desc: p && p.finish_high_usd > 0 ? `Sam projects ${moneyRange(p.finish_low_usd, p.finish_high_usd)} to finish.` : 'Enough to keep the current work going.',
    },
    { id: 'room', cap: room, label: plus(room), desc: 'Room for rework and anything not planned yet.' },
    { id: 'custom', cap: 0, label: 'Custom', desc: 'Set your own ceiling.' },
  ];
}

export interface HeldTask {
  task: Task;
  agent: Agent | null;
  where: string;
}

/** Where a paused task stopped, from its latest turn (Budget-Frozen artboard). */
export function stoppedWhere(d: Pick<OfficeData, 'tasks' | 'turns'>, t: Task, agent: Agent | null): string {
  const turn: Turn | undefined = agent ? d.turns[agent.id] : undefined;
  const mine = turn && turn.task_id === t.id ? turn : undefined;
  const waiting = t.depends_on.map((id) => d.tasks[id]).filter((x) => x && x.status !== 'DONE').length;
  if (mine && mine.ended_at === null) {
    const edits = mine.files.filter((f) => f.action !== 'DELETED').length;
    return edits ? `Stopped mid-turn · ${plural(edits, 'uncommitted edit')} kept on the task branch` : 'Stopped mid-turn · nothing written yet';
  }
  switch (t.status) {
    case 'IN_REVIEW':
      return 'Waiting for review · no work lost';
    case 'PAUSED_HITL':
      // The cap parks work at a step boundary (`settle_freeze`); otherwise it waits on you (a tap).
      return agent?.frozen_reason === 'BUDGET_CAP' ? 'Stopped at a step boundary · no work lost' : 'Waiting for your answer · no work lost';
    case 'BLOCKED':
      return 'Blocked · needs you before it can go on';
    case 'BACKLOG':
    case 'READY':
      return waiting ? `Waiting on ${plural(waiting, 'task')} · no work lost` : 'Queued · starts when work resumes';
    default:
      if (mine && mine.outcome) return 'Stopped between turns · picks up at the next step';
      return 'Stopped before its first turn · nothing written yet';
  }
}

/** Work that is on hold while the office is paused: every unfinished task someone holds. */
export function heldTasks(d: Pick<OfficeData, 'tasks' | 'turns' | 'agents'>): HeldTask[] {
  return Object.values(d.tasks)
    .filter((t) => t.kind === 'WORK' && t.status !== 'DONE' && t.assigned_agent_id)
    .sort(compareTasks)
    .map((t) => {
      const agent = d.agents[t.assigned_agent_id!] ?? null;
      return { task: t, agent, where: stoppedWhere(d, t, agent) };
    });
}

/** "Where the $5.00 went": the top spenders and everyone else together. */
export function spendSummary(rows: readonly BarRow[], top = 4): BarRow[] {
  const paid = rows.filter((r) => r.cost > 0);
  const head = paid.slice(0, top);
  const rest = paid.slice(top);
  const out = head.map((r) => ({ ...r }));
  if (rest.length) out.push({ id: 'others', name: `${rest.length} ${rest.length === 1 ? 'other' : 'others'}`, role: '', cost: rest.reduce((n, r) => n + r.cost, 0), share: 0 });
  const max = Math.max(0, ...out.map((r) => r.cost));
  for (const r of out) r.share = max > 0 ? r.cost / max : 0;
  return out;
}

// ---- Ledger ----------------------------------------------------------------------------------

/** "14:11:02 · Kai · DeepSeek V4 · fallback". */
export function ledgerModel(e: Pick<LedgerEntry, 'model_id' | 'is_fallback'>): string {
  return `${modelLabel(e.model_id)}${e.is_fallback ? ' · fallback' : ''}`;
}

export function ledgerTokens(e: Pick<LedgerEntry, 'prompt_tokens' | 'cached_tokens' | 'completion_tokens'>): string {
  return `${count(e.prompt_tokens)} in · ${count(e.cached_tokens)} cached · ${count(e.completion_tokens)} out`;
}

function csvCell(v: string | number | boolean): string {
  const s = String(v);
  return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
}

/** The whole ledger as CSV, oldest first, with names and task keys resolved. */
export function ledgerCsv(entries: readonly LedgerEntry[], d: Pick<OfficeData, 'agents' | 'tasks'>): string {
  const head = ['id', 'time', 'agent', 'role', 'task', 'purpose', 'model', 'fallback', 'prompt_tokens', 'cached_tokens', 'completion_tokens', 'cost_usd'];
  const rows = [...entries]
    .sort((a, b) => a.timestamp - b.timestamp || a.id - b.id)
    .map((e) => {
      const a = d.agents[e.agent_id];
      const t = e.task_id ? d.tasks[e.task_id] : undefined;
      return [
        e.id,
        new Date(e.timestamp).toISOString(),
        a?.name ?? e.agent_id,
        a?.role ?? '',
        t?.key ?? e.task_id ?? '',
        e.purpose,
        e.model_id,
        e.is_fallback,
        e.prompt_tokens,
        e.cached_tokens,
        e.completion_tokens,
        e.cost_usd.toFixed(6),
      ]
        .map(csvCell)
        .join(',');
    });
  return `${[head.join(','), ...rows].join('\r\n')}\r\n`;
}

/** Ledger rows from the live feed and loaded pages, newest first, each id once. */
export function mergeLedger(...lists: readonly (readonly LedgerEntry[])[]): LedgerEntry[] {
  const byId = new Map<number, LedgerEntry>();
  for (const list of lists) for (const e of list) byId.set(e.id, e);
  return [...byId.values()].sort((a, b) => b.timestamp - a.timestamp || b.id - a.id);
}

/** The cap the chart and dialog describe as the ceiling ("Cap · $5.00 — everyone pauses"). */
export function capLabel(limit: number): string {
  return `Cap · ${money(limit)} — everyone pauses`;
}

// ---- Pricing table ---------------------------------------------------------------------------

/** A price per million tokens: up to four decimals, never negative. NaN when invalid. */
export function parsePrice(text: string): number {
  const cleaned = text.replace(/[$,\s]/g, '');
  if (!/^(\d+(\.\d{0,4})?|\.\d{1,4})$/.test(cleaned)) return NaN;
  return Number(cleaned);
}

/** `3.00`, `0.30`, `0.075`: two decimals at least, four at most. */
export function priceText(n: number): string {
  if (!Number.isFinite(n)) return '';
  return n.toFixed(4).replace(/(\.\d{2}\d*?)0+$/, '$1');
}
