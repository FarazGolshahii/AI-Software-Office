import { describe, expect, it } from 'vitest';
import type { Agent, Approval, BudgetSnapshot, LedgerEntry, Task, Turn } from '../../protocol';
import {
  agentRows,
  capLabel,
  capOptions,
  gateSpans,
  heldTasks,
  ledgerCsv,
  ledgerModel,
  ledgerTokens,
  mergeLedger,
  modelRows,
  moneyAxis,
  niceCap,
  parsePrice,
  priceText,
  projectionLine,
  softWarningLine,
  spendSeries,
  spendSummary,
  stoppedWhere,
  streamingCount,
  taskRows,
  taskStatusPill,
  timeTicks,
} from './model';

const T0 = Date.UTC(2026, 11, 6, 14, 0, 0);
const MIN = 60_000;

let seq = 0;
function agent(name: string, role: string, extra: Partial<Agent> = {}): Agent {
  seq += 1;
  return {
    id: `agt_${name.toLowerCase()}`,
    project_id: 'prj_1',
    name,
    title: role,
    role,
    category_tag: null,
    avatar_sprite: 'char_01',
    avatar_tint: '#D8EEF1',
    desk_slot: `A${seq}`,
    desk_x: 0,
    desk_y: 0,
    state: 'IDLE',
    frozen_reason: null,
    is_fixed: false,
    current_task_id: null,
    current_rev: 1,
    primary_model: 'openai/gpt-5',
    fallback_model: null,
    allowed_tools: [],
    status_bubble: null,
    created_at: seq,
    dismissed_at: null,
    ...extra,
  };
}

function task(n: number, extra: Partial<Task> = {}): Task {
  return {
    id: `tsk_${n}`,
    project_id: 'prj_1',
    seq: n,
    key: `TSK-${100 + n}`,
    kind: 'WORK',
    phase: 'BUILD',
    title: `Task ${n}`,
    description: '',
    assigned_role: 'BACKEND_DEV',
    holder_role: 'BACKEND_DEV',
    assigned_agent_id: null,
    previous_sender_id: null,
    status: 'READY',
    priority: 2,
    board_rank: `a${n}`,
    rework_count: 0,
    git_branch: null,
    acceptance_criteria: [],
    progress: null,
    spend_cap_usd: null,
    spent_usd: 0,
    depends_on: [],
    created_at: T0,
    updated_at: T0,
    started_at: null,
    completed_at: null,
    ...extra,
  } as Task;
}

let ledgerId = 0;
function call(t: number, cost: number, extra: Partial<LedgerEntry> = {}): LedgerEntry {
  ledgerId += 1;
  return {
    id: ledgerId,
    project_id: 'prj_1',
    agent_id: 'agt_kai',
    task_id: null,
    turn_id: null,
    purpose: 'TURN',
    model_id: 'openai/gpt-5',
    is_fallback: false,
    prompt_tokens: 1000,
    cached_tokens: 0,
    completion_tokens: 200,
    cost_usd: cost,
    timestamp: t,
    ...extra,
  };
}

function budget(extra: Partial<BudgetSnapshot> = {}): BudgetSnapshot {
  return {
    project_id: 'prj_1',
    limit_usd: 5,
    spent_usd: 2,
    daily_cap_usd: null,
    spent_today_usd: 2,
    warn_fraction: 0.8,
    state: 'LIVE',
    burn_per_hour_usd: 1.2,
    agent_breakdown: [],
    model_breakdown: [],
    projection: null,
    ...extra,
  };
}

describe('spend over time', () => {
  it('accumulates the ledger oldest first, from zero to the end of the window', () => {
    const pts = spendSeries([call(T0 + 2 * MIN, 0.5), call(T0 + MIN, 0.25)], T0, T0 + 5 * MIN);
    expect(pts.map((p) => [p.t - T0, p.v])).toEqual([
      [0, 0],
      [MIN, 0.25],
      [2 * MIN, 0.75],
      [5 * MIN, 0.75],
    ]);
  });

  it('buckets busy projects and keeps the running total', () => {
    const calls = Array.from({ length: 1000 }, (_, i) => call(T0 + i * 1000, 0.01));
    const pts = spendSeries(calls, T0, T0 + 1000 * 1000, 50);
    expect(pts.length).toBeLessThanOrEqual(52);
    expect(pts[0].v).toBe(0);
    expect(pts[pts.length - 1].v).toBeCloseTo(10, 6);
    for (let i = 1; i < pts.length; i++) expect(pts[i].v).toBeGreaterThanOrEqual(pts[i - 1].v);
  });

  it('shades gate waits from the ask to the answer, and open gates up to now', () => {
    const gate = task(1, { kind: 'GATE', title: 'Blueprint approval', status: 'DONE', completed_at: T0 + 30 * MIN });
    const open = task(2, { kind: 'GATE', title: 'Delivery sign-off', status: 'PAUSED_HITL', started_at: T0 + 40 * MIN });
    const approvals = [{ id: 'apr_1', kind: 'GATE', task_id: 'tsk_1', created_at: T0 + 20 * MIN, resolved_at: T0 + 30 * MIN } as unknown as Approval];
    const spans = gateSpans([task(3), gate, open], approvals, T0 + 50 * MIN);
    expect(spans).toEqual([
      { from: T0 + 20 * MIN, to: T0 + 30 * MIN, title: 'Blueprint approval', open: false },
      { from: T0 + 40 * MIN, to: T0 + 50 * MIN, title: 'Delivery sign-off', open: true },
    ]);
  });

  it('picks whole-dollar grid steps', () => {
    expect(moneyAxis(5)).toEqual({ max: 5, step: 1 });
    expect(moneyAxis(7.2)).toEqual({ max: 8, step: 2 });
    expect(moneyAxis(0.3).step).toBe(0.05);
    expect(moneyAxis(0.3).max).toBeCloseTo(0.3, 9);
    expect(moneyAxis(0).max).toBeCloseTo(0.05, 9);
  });

  it('spaces five clock labels across the window', () => {
    const ticks = timeTicks(T0, T0 + 40 * MIN);
    expect(ticks).toHaveLength(5);
    expect(ticks[0].t).toBe(T0);
    expect(ticks[4].t).toBe(T0 + 40 * MIN);
    expect(ticks[2].t).toBe(T0 + 20 * MIN);
  });
});

describe('tiles', () => {
  it('reads the projection against the cap', () => {
    expect(projectionLine(null, 5).context).toBe('Sam projects once work is planned');
    const p = (low: number, high: number) => ({ finish_low_usd: low, finish_high_usd: high, soft_warning_eta_ms: null, remaining_tasks: 3 });
    expect(projectionLine(p(3, 4.5), 5)).toEqual({ figure: '$3.00–4.50', context: 'Inside the cap', tone: 'success' });
    expect(projectionLine(p(4.5, 6), 5).tone).toBe('warning');
    expect(projectionLine(p(5.6, 6.2), 5)).toEqual({ figure: '$5.60–6.20', context: 'Over the cap at this rate', tone: 'error' });
  });

  it('says how far away the soft warning is', () => {
    const eta = (ms: number | null) => ({ finish_low_usd: 1, finish_high_usd: 2, soft_warning_eta_ms: ms, remaining_tasks: 1 });
    expect(softWarningLine(null).figure).toBe('—');
    expect(softWarningLine(budget({ state: 'FROZEN' }))).toEqual({ figure: 'Cap', unit: 'reached', context: 'Everyone paused at $5.00' });
    expect(softWarningLine(budget({ spent_usd: 4.2 })).figure).toBe('Passed');
    expect(softWarningLine(budget({ projection: eta(12 * MIN) }))).toEqual({ figure: '~12 min', unit: 'away', context: 'Sam warns at $4.00 if this rate holds' });
    expect(softWarningLine(budget({ projection: eta(3 * 60 * MIN) })).figure).toBe('~3 h');
    expect(softWarningLine(budget({ burn_per_hour_usd: 0, projection: eta(null) })).figure).toBe('Not soon');
  });

  it('counts agents streaming a model turn', () => {
    expect(streamingCount([{ state: 'THINKING' }, { state: 'CODING' }, { state: 'IDLE' }, { state: 'TESTING' }, { state: 'BLOCKED' }] as Agent[])).toBe(3);
  });
});

describe('breakdowns', () => {
  const kai = agent('Kai', 'BACKEND_DEV');
  const mia = agent('Mia', 'QA_TESTER');
  const omar = agent('Omar', 'ARCHITECT');

  it('ranks employees by spend, bars relative to the biggest', () => {
    const rows = agentRows(
      budget({
        agent_breakdown: [
          { agent_id: kai.id, spent_usd: 2 },
          { agent_id: mia.id, spent_usd: 0.5 },
        ],
      } as Partial<BudgetSnapshot>),
      [omar, kai, mia],
    );
    expect(rows.map((r) => [r.name, r.cost, r.share])).toEqual([
      ['Kai', 2, 1],
      ['Mia', 0.5, 0.25],
      ['Omar', 0, 0],
    ]);
  });

  it('adds one fact per model: fallbacks, caching or what it paid for', () => {
    const agents = { [kai.id]: kai, [mia.id]: mia };
    const entries = [
      call(T0, 0.2, { model_id: 'a/fast', agent_id: kai.id, is_fallback: true }),
      call(T0, 0.3, { model_id: 'b/cached', agent_id: mia.id, prompt_tokens: 1000, cached_tokens: 800 }),
      call(T0, 0.1, { model_id: 'c/plain', agent_id: kai.id, purpose: 'STANDUP' }),
      call(T0, 0.1, { model_id: 'c/plain', agent_id: mia.id, purpose: 'CONSULT' }),
    ];
    const rows = modelRows(
      budget({
        model_breakdown: [
          { model_id: 'a/fast', spent_usd: 0.2 },
          { model_id: 'b/cached', spent_usd: 0.3 },
          { model_id: 'c/plain', spent_usd: 0.2 },
          { model_id: 'd/unused', spent_usd: 0 },
        ],
      }),
      entries,
      agents,
    );
    expect(rows.map((r) => r.id)).toEqual(['b/cached', 'a/fast', 'c/plain']);
    expect(rows[0].note).toBe('80% of prompt tokens served from cache.');
    expect(rows[1].note).toBe('1 call ran on it as a fallback.');
    expect(rows[2].note).toBe('Stand-ups and consults.');
    expect(rows[2].who).toBe('Kai, Mia');
  });

  it('lists work that cost something, most expensive first', () => {
    const tasks = {
      tsk_1: task(1, { spent_usd: 0.4, assigned_agent_id: kai.id, status: 'EXECUTING' }),
      tsk_2: task(2, { spent_usd: 1.1, assigned_agent_id: mia.id, status: 'IN_REVIEW', rework_count: 3 }),
      tsk_3: task(3, { spent_usd: 0 }),
      tsk_4: task(4, { kind: 'GATE', spent_usd: 0.05 }),
    };
    const rows = taskRows({ tasks, agents: { [kai.id]: kai, [mia.id]: mia } });
    expect(rows.map((r) => [r.key, r.owner, r.status.label, r.rework])).toEqual([
      ['TSK-102', 'Mia', 'In review', 3],
      ['TSK-101', 'Kai', 'In progress', 0],
    ]);
  });

  it('names every task status with one of six tones', () => {
    expect(taskStatusPill('DONE')).toEqual({ label: 'Done', tone: 'done' });
    expect(taskStatusPill('REJECTED_REWORK')).toEqual({ label: 'Rework', tone: 'working' });
    expect(taskStatusPill('PAUSED_HITL')).toEqual({ label: 'Needs you', tone: 'waiting' });
    expect(taskStatusPill('BLOCKED').tone).toBe('blocked');
    expect(taskStatusPill('READY')).toEqual({ label: 'Ready', tone: 'queued' });
    expect(taskStatusPill('BACKLOG').label).toBe('Backlog');
  });
});

describe('the budget-cap dialog', () => {
  it('rounds caps to amounts that read well', () => {
    expect(niceCap(0.5)).toBe(1);
    expect(niceCap(5)).toBe(5);
    expect(niceCap(5.01)).toBe(6);
    expect(niceCap(23)).toBe(25);
    expect(niceCap(101)).toBe(110);
    expect(niceCap(612)).toBe(650);
  });

  it('offers enough for the projection, room to spare, and a custom amount', () => {
    const p = { finish_low_usd: 5.6, finish_high_usd: 6.2, soft_warning_eta_ms: null, remaining_tasks: 4 };
    const [fit, room, custom] = capOptions(5, 5, p);
    expect(fit).toEqual({ id: 'fit', cap: 7, label: '+$2.00 → $7.00', desc: 'Sam projects $5.60–6.20 to finish.' });
    expect(room).toEqual({ id: 'room', cap: 10, label: '+$5.00 → $10.00', desc: 'Room for rework and anything not planned yet.' });
    expect(custom.id).toBe('custom');
    // Without a projection the first option still clears what is spent.
    const [bare] = capOptions(5.2, 5, null);
    expect(bare.cap).toBeGreaterThan(5.2);
    expect(bare.desc).toBe('Enough to keep the current work going.');
  });

  it('says where each paused task stopped', () => {
    const kai = agent('Kai', 'BACKEND_DEV');
    const t = task(1, { assigned_agent_id: kai.id, status: 'EXECUTING' });
    const turn = (files: number, ended: number | null, outcome: Turn['outcome'] = null): Turn =>
      ({
        id: 'trn_1',
        task_id: t.id,
        agent_id: kai.id,
        model_id: 'openai/gpt-5',
        started_at: T0,
        ended_at: ended,
        snapshot_tree: null,
        files: Array.from({ length: files }, (_, i) => ({ path: `src/${i}.ts`, action: 'MODIFIED' })),
        outcome,
        cost_usd: 0.1,
      }) as unknown as Turn;
    const d = (tr: Turn | null, tasks: Record<string, Task> = { [t.id]: t }) => ({ tasks, turns: tr ? { [kai.id]: tr } : {} });
    expect(stoppedWhere(d(turn(2, null)), t, kai)).toBe('Stopped mid-turn · 2 uncommitted edits kept on the task branch');
    expect(stoppedWhere(d(turn(0, null)), t, kai)).toBe('Stopped mid-turn · nothing written yet');
    expect(stoppedWhere(d(null), { ...t, status: 'IN_REVIEW' }, kai)).toBe('Waiting for review · no work lost');
    const paused = { ...t, status: 'PAUSED_HITL' as const };
    expect(stoppedWhere(d(null), paused, kai)).toBe('Waiting for your answer · no work lost');
    expect(stoppedWhere(d(null), paused, { ...kai, state: 'FROZEN', frozen_reason: 'BUDGET_CAP' })).toBe('Stopped at a step boundary · no work lost');
    const dep = task(2, { status: 'EXECUTING' });
    expect(stoppedWhere(d(null, { [t.id]: t, [dep.id]: dep }), { ...t, status: 'READY', depends_on: [dep.id] }, kai)).toBe(
      'Waiting on 1 task · no work lost',
    );
    expect(stoppedWhere(d(turn(1, T0 + MIN, 'SUBMITTED' as Turn['outcome'])), t, kai)).toBe('Stopped between turns · picks up at the next step');
    expect(stoppedWhere(d(null), t, kai)).toBe('Stopped before its first turn · nothing written yet');
  });

  it('holds every unfinished task someone was given', () => {
    const kai = agent('Kai', 'BACKEND_DEV');
    const tasks = {
      tsk_1: task(1, { assigned_agent_id: kai.id, status: 'EXECUTING' }),
      tsk_2: task(2, { assigned_agent_id: kai.id, status: 'DONE' }),
      tsk_3: task(3, { status: 'READY' }),
      tsk_4: task(4, { kind: 'GATE', assigned_agent_id: kai.id }),
    };
    const held = heldTasks({ tasks, turns: {}, agents: { [kai.id]: kai } });
    expect(held.map((h) => [h.task.key, h.agent?.name])).toEqual([['TSK-101', 'Kai']]);
  });

  it('sums everyone past the top four into one row', () => {
    const rows = ['A', 'B', 'C', 'D', 'E', 'F'].map((name, i) => ({ id: name, name, role: 'Dev', cost: 6 - i, share: 0 }));
    const out = spendSummary([...rows, { id: 'Z', name: 'Z', role: 'Dev', cost: 0, share: 0 }]);
    expect(out.map((r) => [r.name, r.cost])).toEqual([
      ['A', 6],
      ['B', 5],
      ['C', 4],
      ['D', 3],
      ['2 others', 3],
    ]);
    expect(out[0].share).toBe(1);
    expect(out[4].id).toBe('others');
  });

  it('labels the cap line', () => {
    expect(capLabel(5)).toBe('Cap · $5.00 — everyone pauses');
  });
});

describe('ledger', () => {
  it('names the model and the tokens of a call', () => {
    expect(ledgerModel({ model_id: 'deepseek/deepseek-v4', is_fallback: true })).toMatch(/ · fallback$/);
    expect(ledgerTokens({ prompt_tokens: 24180, cached_tokens: 1200, completion_tokens: 512 })).toBe('24,180 in · 1,200 cached · 512 out');
  });

  it('exports CSV oldest first with names resolved and cells quoted', () => {
    const kai = agent('Kai, Jr.', 'BACKEND_DEV');
    const t = task(1);
    const csv = ledgerCsv([call(T0 + MIN, 0.002, { agent_id: kai.id, task_id: t.id }), call(T0, 0.5, { agent_id: 'agt_gone', purpose: 'STANDUP' })], {
      agents: { [kai.id]: kai },
      tasks: { [t.id]: t },
    });
    const lines = csv.split('\r\n');
    expect(lines[0]).toBe('id,time,agent,role,task,purpose,model,fallback,prompt_tokens,cached_tokens,completion_tokens,cost_usd');
    expect(lines[1]).toContain(',agt_gone,,,STANDUP,');
    expect(lines[2]).toContain(',"Kai, Jr.",BACKEND_DEV,TSK-101,TURN,');
    expect(lines[2].endsWith(',0.002000')).toBe(true);
    expect(lines[3]).toBe('');
    expect(lines).toHaveLength(4);
  });

  it('merges the live feed with loaded pages, newest first, each call once', () => {
    const a = call(T0, 0.1);
    const b = call(T0 + MIN, 0.2);
    const c = call(T0 + 2 * MIN, 0.3);
    expect(mergeLedger([c, b], [b, a]).map((e) => e.id)).toEqual([c.id, b.id, a.id]);
  });
});

describe('pricing table', () => {
  it('parses prices per million tokens', () => {
    expect(parsePrice('3')).toBe(3);
    expect(parsePrice('$0.075')).toBe(0.075);
    expect(parsePrice('.5')).toBe(0.5);
    expect(parsePrice('1,200.00')).toBe(1200);
    expect(parsePrice('-1')).toBeNaN();
    expect(parsePrice('0.12345')).toBeNaN();
    expect(parsePrice('')).toBeNaN();
    expect(parsePrice('abc')).toBeNaN();
  });

  it('shows two decimals at least and four at most', () => {
    expect(priceText(3)).toBe('3.00');
    expect(priceText(0.3)).toBe('0.30');
    expect(priceText(0.075)).toBe('0.075');
    expect(priceText(1.2345)).toBe('1.2345');
    expect(priceText(Number.NaN)).toBe('');
  });
});
