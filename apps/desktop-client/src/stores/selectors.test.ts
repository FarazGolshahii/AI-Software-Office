// Derived views of the office (plan P2.3), on the gallery's sample office: Kai coding TSK-111,
// Ravi blocked on TSK-108 after three rounds, Omar waiting on it, Lena free, Theo benched,
// Sam the Scrum Master, one alert of each severity.

import { describe, expect, it } from 'vitest';
import type { OfficeData } from '../data/state';
import { moneyPerHour } from '../lib/format';
import { AGENTS, agentIn, budget, officeAtGate, sampleOffice, TASKS } from '../screens/dev/gallery-data';
import {
  agentActivity,
  agentName,
  agentNeedsYou,
  agentsInOrder,
  agentSpend,
  alertsInOrder,
  budgetGauge,
  canAssignByDrop,
  compareTasks,
  costLine,
  engineDetail,
  floorStatusLine,
  gateApprovalFor,
  idleSince,
  legalTargets,
  needsYouCount,
  officeFrozen,
  openBlockers,
  openGates,
  pipeline,
  priorityLabel,
  projectSub,
  scrumMaster,
  shortRole,
  stateLabel,
  taskCounts,
  taskOwner,
  tintInk,
  topAlert,
  uiSeverity,
  visibleState,
} from './selectors';

const MIN = 60_000;

/** "Now", this many minutes after the sample project started. */
function minutesIn(d: OfficeData, minutes: number): number {
  return (d.project?.started_at ?? 0) + minutes * MIN;
}

describe('agents', () => {
  it('names states the way the floor and the design system do', () => {
    expect(visibleState(AGENTS.kai)).toBe('working');
    expect(stateLabel('error')).toBe('Needs you');
    expect(stateLabel('error', false)).toBe('Error');
    expect(stateLabel('paused')).toBe('Paused');
    expect(engineDetail(AGENTS.kai)).toBe('coding');
    expect(engineDetail(AGENTS.theo)).toBe('benched');
    expect(engineDetail(agentIn('FROZEN', 'BUDGET_CAP'))).toBe('budget cap');
    expect(engineDetail(agentIn('WAITING_FOR_PEER'))).toBe('on a colleague');
    expect(engineDetail(agentIn('IDLE'))).toBe('free');
  });

  it('lists the team in desk order with the Scrum Master last', () => {
    const d = sampleOffice();
    const order = agentsInOrder(d).map((a) => a.name);
    expect(order[order.length - 1]).toBe('Sam');
    expect(order).toHaveLength(7);
    expect(scrumMaster(d)?.id).toBe('agt_sam');
  });

  it('uses short role words, names and ink colours', () => {
    const d = sampleOffice();
    expect(shortRole(AGENTS.kai)).toBe('Frontend');
    expect(shortRole({ role: 'DATA_WRANGLER', title: 'Data Wrangler' })).toBe('Data Wrangler');
    expect(agentName(d, 'agt_ravi')).toBe('Ravi');
    expect(agentName(d, 'user')).toBe('You');
    expect(agentName(d, 'agt_gone')).toBe('Someone');
    expect(agentName(d, null, 'Nobody')).toBe('Nobody');
    expect(tintInk('#26304d')).toBe('#FFFFFF');
    expect(tintInk('#D8EEF1')).toBe('#17181C');
    expect(agentSpend(d, 'agt_ravi')).toBe(0.38);
    expect(agentSpend(d, 'agt_omar')).toBe(0);
  });

  it('says in a few words what each agent is doing', () => {
    const d = sampleOffice();
    const now = minutesIn(d, 20);
    expect(agentActivity(d, AGENTS.kai, now)).toBe('TSK-111 · Task board UI with drag and drop');
    expect(agentActivity(d, AGENTS.mia, now)).toBe('TSK-112 · Card detail drawer');
    expect(agentActivity(d, AGENTS.ravi, now)).toBe('TSK-108 · failed QA 3×');
    expect(agentActivity(d, AGENTS.omar, now)).toBe('Waiting on TSK-108');
    expect(agentActivity(d, AGENTS.theo, now)).toBe('Benched by you');
    expect(agentActivity(d, agentIn('PAUSED_HITL'), now)).toBe('Paused · waiting for you');
    // Seven tasks are not done yet.
    expect(agentActivity(d, AGENTS.sam, now)).toBe('Watching 7 tasks');
  });

  it('counts an idle agent as free since the last task they finished', () => {
    const d = sampleOffice();
    const finished = TASKS.t104.completed_at!;
    expect(idleSince(d, AGENTS.lena)).toBe(finished);
    expect(agentActivity(d, AGENTS.lena, finished + 30_000)).toBe('Free');
    expect(agentActivity(d, AGENTS.lena, finished + 30 * MIN)).toBe('Free · idle 30 min');
  });

  it('flags the agents that need the CEO', () => {
    expect(agentNeedsYou(AGENTS.ravi)).toBe(true);
    expect(agentNeedsYou(agentIn('PAUSED_HITL'))).toBe(true);
    expect(agentNeedsYou(AGENTS.kai)).toBe(false);
    expect(agentNeedsYou(AGENTS.theo)).toBe(false);
  });
});

describe('tasks and the board', () => {
  it('counts work tasks only', () => {
    expect(taskCounts(sampleOffice())).toEqual({ total: 8, done: 2, blocked: 1 });
  });

  it('offers only the moves the engine can carry out', () => {
    const d = sampleOffice();
    expect(openBlockers(d, TASKS.t113).map((t) => t.key)).toEqual(['TSK-108']);
    expect(legalTargets(d, TASKS.t113)).toEqual([]);
    expect(legalTargets(d, { ...TASKS.t113, depends_on: ['tsk_107'] })).toEqual(['ready', 'in_progress']);
    expect(legalTargets(d, TASKS.t117)).toEqual(['in_progress']);
    expect(legalTargets(d, TASKS.t108)).toEqual(['in_progress']);
    expect(legalTargets(d, TASKS.t111)).toEqual([]);
    expect(legalTargets(d, TASKS.t120)).toEqual([]);
    expect(canAssignByDrop(TASKS.t117)).toBe(true);
    expect(canAssignByDrop(TASKS.t112)).toBe(false);
    expect(canAssignByDrop(TASKS.t104)).toBe(false);
    expect(canAssignByDrop(TASKS.t120)).toBe(false);
  });

  it('orders cards by rank, then priority, then number', () => {
    expect(compareTasks(TASKS.t104, TASKS.t111)).toBeLessThan(0);
    const a = { ...TASKS.t111, board_rank: 'm' };
    const b = { ...TASKS.t117, board_rank: 'm' };
    expect(compareTasks(a, b)).toBeLessThan(0);
    expect(compareTasks({ ...b, priority: 1 }, a)).toBeGreaterThan(0);
    expect([priorityLabel(0), priorityLabel(1), priorityLabel(2), priorityLabel(5)]).toEqual(['P1', 'P1', 'P2', 'P3']);
  });
});

describe('alerts and gates', () => {
  it('puts critical first and counts what needs the CEO', () => {
    const d = sampleOffice();
    // DS-States and the Alerts artboard: warnings before security notes.
    expect(alertsInOrder(d).map((a) => a.severity)).toEqual(['CRITICAL', 'NEEDS_YOU', 'WARNING', 'SECURITY', 'INFO']);
    expect(needsYouCount(d)).toBe(3);
    expect(topAlert(d)?.id).toBe('alr_loop');
    expect(uiSeverity('NEEDS_YOU')).toBe('needs_you');
    expect(uiSeverity('CRITICAL')).toBe('critical');
  });

  it('finds gates waiting for the CEO', () => {
    expect(openGates(sampleOffice())).toEqual([]);
    const d = officeAtGate();
    expect(openGates(d).map((t) => t.key)).toEqual(['TSK-105']);
    expect(gateApprovalFor(d, 'tsk_105')?.id).toBe('apr_gate');
  });
});

describe('money', () => {
  it('reads the gauge for every budget state', () => {
    const live = budgetGauge(sampleOffice());
    expect(live).toMatchObject({ state: 'LIVE', spent: 1.42, limit: 5, note: moneyPerHour(4.56), noteTone: 'muted', meter: 'running' });
    expect(live.pct).toBeCloseTo(0.284);
    expect(live.hint).toBe('28% of the budget spent. Open costs');

    const gauge = (state: Parameters<typeof budget>[0], spent = 1) => budgetGauge(sampleOffice({ budget: budget(state, spent) }));
    expect(budgetGauge(officeAtGate())).toMatchObject({ note: 'On hold', noteTone: 'decision' });
    expect(gauge('WARNING', 4.1)).toMatchObject({ note: 'Soft cap 80%', noteTone: 'warning', meter: 'soft_cap' });
    expect(gauge('FROZEN', 5)).toMatchObject({ note: 'Paused', noteTone: 'error', meter: 'frozen', pct: 1 });
    expect(gauge('DONE', 3)).toMatchObject({ note: 'Complete', noteTone: 'done' });
    expect(gauge('FROZEN', 7).pct).toBe(1);
    expect(budgetGauge(sampleOffice({ budget: null, project: { ...sampleOffice().project!, status: 'DRAFT' } }))).toMatchObject({
      state: 'DRAFT',
      note: 'Not started',
    });
    expect(costLine(sampleOffice())).toBe('$1.42 of $5.00');
  });
});

describe('pipeline and status lines', () => {
  it('lays the phases out with each gate after the phase it closes', () => {
    const steps = pipeline(sampleOffice()).map((s) => `${s.kind}:${s.label}:${s.status}`);
    expect(steps).toEqual([
      'phase:Discovery:done',
      'phase:Blueprint:done',
      'gate:Blueprint approval gate:done',
      'phase:Build:current',
      'phase:Verify:todo',
      'gate:Delivery sign-off:todo',
      'phase:Deliver:todo',
    ]);
    const atGate = pipeline(officeAtGate());
    expect(atGate.find((s) => s.kind === 'gate' && s.phase === 'BLUEPRINT')).toMatchObject({ status: 'current', waiting: true });
    expect(atGate.find((s) => s.phase === 'BUILD')?.status).toBe('todo');
  });

  it('knows when the whole office is paused', () => {
    expect(officeFrozen(sampleOffice())).toBe(false);
    expect(officeFrozen(sampleOffice({ budget: budget('FROZEN', 5) }))).toBe(true);
    expect(officeFrozen(sampleOffice({ running: false, project: { ...sampleOffice().project!, status: 'PAUSED' } }))).toBe(true);
  });

  it('writes the TopBar sub line', () => {
    const d = sampleOffice();
    expect(projectSub(d, minutesIn(d, 18))).toBe('Build · 18 min elapsed');
    expect(projectSub(officeAtGate(), minutesIn(d, 18))).toBe('Blueprint · waiting for you');
    expect(projectSub(sampleOffice({ running: false }), 0)).toBe('Paused by you');
    expect(projectSub(sampleOffice({ budget: budget('FROZEN', 5) }), 0)).toBe('Paused · budget cap');
    expect(projectSub(sampleOffice({ project: { ...d.project!, status: 'DRAFT' } }), 0)).toBe('Draft · not started');
    expect(projectSub(sampleOffice({ project: null }), 0)).toBe('No project yet');
    const delivered = { ...d.project!, status: 'COMPLETED' as const, completed_at: d.project!.started_at! + 72 * MIN };
    expect(projectSub(sampleOffice({ project: delivered }), 0)).toBe('Delivered · 1 h 12 min');
  });

  it('writes the line under "Office floor"', () => {
    const d = sampleOffice();
    expect(floorStatusLine(d, minutesIn(d, 18))).toBe('Build phase · 18 minutes in · 2 of 8 tasks done');
    expect(floorStatusLine(d, minutesIn(d, 1))).toBe('Build phase · 1 minute in · 2 of 8 tasks done');
    // Half a minute over rounds up, as the top bar does: both say 20 at 19 min 30 s.
    expect(floorStatusLine(d, minutesIn(d, 19.5))).toBe('Build phase · 20 minutes in · 2 of 8 tasks done');
    expect(projectSub(d, minutesIn(d, 19.5))).toBe('Build · 20 min elapsed');
    expect(floorStatusLine(officeAtGate(), 0)).toBe('Blueprint approval gate waits for you · 2 of 8 tasks done');
    const tapped = sampleOffice({ agents: { ...d.agents, agt_kai: { ...AGENTS.kai, state: 'PAUSED_HITL' } } });
    expect(floorStatusLine(tapped, 0)).toBe('Kai is paused for your directive · 2 of 8 tasks done');
    expect(floorStatusLine(sampleOffice({ running: false }), 0)).toBe('Paused by you · 2 of 8 tasks done');
    expect(floorStatusLine(sampleOffice({ project: null }), 0)).toBe('No project open');
  });
});

describe('taskOwner', () => {
  const d = sampleOffice();

  it('is the assignee while the author holds the task', () => {
    expect(taskOwner(d, TASKS.t108)?.name).toBe('Ravi');
    expect(taskOwner(d, { ...TASKS.t108, assigned_agent_id: null })).toBeNull();
  });

  it('stays the author while QA reviews it, with or without a reviewer', () => {
    const sent = { ...TASKS.t112, previous_sender_id: 'agt_kai' };
    expect(taskOwner(d, { ...sent, assigned_agent_id: 'agt_mia' })?.name).toBe('Kai');
    expect(taskOwner(d, { ...sent, assigned_agent_id: null })?.name).toBe('Kai');
  });
});
