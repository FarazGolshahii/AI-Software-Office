// The office reducer (plan P2.2 / P2.3): the worker and every page run `applyEnvelope` on the
// same state, so what it keeps, drops and skips decides what every screen shows.

import { describe, expect, it } from 'vitest';
import type { LeaseChange, ServerEvent, Task } from '../protocol';
import { applyEnvelope, deskOrder, fromSnapshot, LIMITS, pruneWalks, WALK_MS_PER_TILE } from './state';
import {
  activity,
  envelope,
  goldenEvent,
  goldenEvents,
  goldenSnapshot,
  INSTALL_APPROVAL,
  KAI,
  LOOP_ALERT,
  PROJECT,
  T0,
  TASK_108,
  TASK_111,
  taskLike,
} from './testing';

describe('fromSnapshot', () => {
  it('keeps what is live and lists the feed newest first', () => {
    const base = goldenSnapshot();
    const act = base.activity[0];
    const d = fromSnapshot(
      goldenSnapshot({
        agents: [...base.agents, { ...base.agents[0], id: 'agt_gone', dismissed_at: T0 }],
        alerts: [...base.alerts, { ...base.alerts[0], id: 'alr_done', status: 'RESOLVED' }],
        approvals: [...base.approvals, { ...base.approvals[0], id: 'apr_done', status: 'DENIED' }],
        activity: [act, { ...act, id: 'act_later', ts: act.ts + 1000 }],
      }),
    );
    expect(d.lastSeq).toBe(120);
    expect(d.project?.id).toBe(PROJECT);
    expect(d.running).toBe(true);
    expect(Object.keys(d.agents)).toEqual([KAI]);
    expect(Object.keys(d.alerts)).toEqual([LOOP_ALERT]);
    expect(Object.keys(d.approvals)).toEqual([INSTALL_APPROVAL]);
    expect(d.activity.map((a) => a.id)).toEqual(['act_later', act.id]);
  });

  it('caps the activity feed', () => {
    const act = goldenSnapshot().activity[0];
    const many = Array.from({ length: LIMITS.activity + 50 }, (_, i) => ({ ...act, id: `act_${i}`, ts: T0 + i }));
    const d = fromSnapshot(goldenSnapshot({ activity: many }));
    expect(d.activity).toHaveLength(LIMITS.activity);
    expect(d.activity[0].id).toBe(`act_${LIMITS.activity + 49}`);
  });

  it('lists who read each document from before the page opened, newest first', () => {
    const [kai, ravi] = goldenSnapshot().doc_readers;
    const d = fromSnapshot(goldenSnapshot());
    expect(d.docReads).toEqual([
      { docId: kai.doc_id, agentId: KAI, reason: 'Consult: is task.status an enum?', at: kai.at },
      { docId: ravi.doc_id, agentId: ravi.agent_id, reason: 'Task start · TSK-109', at: ravi.at },
    ]);

    // A newer read by the same agent takes the place of the older one.
    applyEnvelope(d, envelope(121, goldenEvent('DocRead')));
    expect(d.docReads.map((r) => [r.agentId, r.reason])).toEqual([
      [KAI, 'Task start · TSK-111'],
      [ravi.agent_id, 'Task start · TSK-109'],
    ]);
    // Reads of another document stay apart.
    applyEnvelope(d, envelope(122, { ...goldenEvent('DocRead'), doc_id: 'doc_other' }));
    expect(d.docReads.map((r) => [r.docId, r.agentId])).toEqual([
      ['doc_other', KAI],
      [kai.doc_id, KAI],
      [ravi.doc_id, ravi.agent_id],
    ]);
  });

  it('keeps what a snapshot does not carry, for the same project only', () => {
    const d = fromSnapshot(goldenSnapshot());
    applyEnvelope(d, envelope(121, goldenEvent('HandoffDelivered')));
    applyEnvelope(d, envelope(122, goldenEvent('LedgerEntry')));
    applyEnvelope(d, envelope(0, goldenEvent('DaemonStatus')));

    const same = fromSnapshot(goldenSnapshot({ last_seq: 130 }), d);
    expect(same.lastSeq).toBe(130);
    expect(same.handoffs).toHaveLength(1);
    expect(same.ledger).toHaveLength(1);

    const project = { ...goldenSnapshot().project!, id: 'prj_other' };
    const other = fromSnapshot(goldenSnapshot({ project }), d);
    expect(other.handoffs).toEqual([]);
    expect(other.ledger).toEqual([]);
    // The daemon's own status is not per project.
    expect(other.daemon?.pid).toBe(4242);
  });
});

describe('applyEnvelope', () => {
  it('skips sequence numbers it already applied and always applies ephemeral events', () => {
    const d = fromSnapshot(goldenSnapshot());
    expect(applyEnvelope(d, envelope(120, activity(1)))).toBe(false);
    expect(applyEnvelope(d, envelope(119, activity(2)))).toBe(false);
    expect(d.activity.some((a) => a.text === 'event 1' || a.text === 'event 2')).toBe(false);

    expect(applyEnvelope(d, envelope(121, activity(3)))).toBe(true);
    expect(d.lastSeq).toBe(121);
    expect(d.activity[0].text).toBe('event 3');

    // Status ticks are not persisted: seq 0, never replayed, applied every time.
    expect(applyEnvelope(d, envelope(0, goldenEvent('SandboxStatus')))).toBe(true);
    expect(applyEnvelope(d, envelope(0, goldenEvent('SandboxStatus')))).toBe(true);
    expect(d.lastSeq).toBe(121);
  });

  it('understands every event the daemon sends', () => {
    const events = goldenEvents();
    const tasks: Task[] = [...goldenSnapshot().tasks];
    for (const e of events) {
      if ((e.type === 'TaskTransitioned' || e.type === 'ProgressUpdated') && !tasks.some((t) => t.id === e.task_id)) {
        tasks.push(taskLike(e.task_id));
      }
    }
    const d = fromSnapshot(goldenSnapshot({ tasks }));
    let seq = d.lastSeq;
    const ignored: string[] = [];
    for (const e of events) if (!applyEnvelope(d, envelope(++seq, e))) ignored.push(e.type);

    // Token chunks go to the stream buffers, acks to the command that asked.
    expect(ignored.sort()).toEqual(['CommandAck', 'CommandAck', 'TokenStreamChunk']);
    expect(d.lastSeq).toBe(seq);
    expect(d.agents[KAI].status_bubble).toBe('Writing the drag handler');
    expect(d.tasks[TASK_108]).toMatchObject({ status: 'BLOCKED', rework_count: 3 });
    expect(d.alerts).toEqual({});
    expect(d.approvals).toEqual({});
    expect(d.leases.map((l) => l.path).sort()).toEqual(['src/web/board/TaskBoard.tsx', 'src/web/styles/tokens.css']);
    expect(d.turns[KAI].ended_at).toBe(1764511860000);
    expect(d.consults.cns_01jdconsult000000000000000.answer).toBe('Yes: todo | doing | review | done.');
    expect(d.handoffs.map((h) => h.id)).toEqual(['hof_01jdhandoff00000000000000']);
    expect(d.walks).toHaveLength(1);
    expect(d.docs.doc_01jdapi000000000000000000.current_rev).toBe('v3 draft');
    expect(d.docReads[0]).toMatchObject({ docId: 'doc_01jdapi000000000000000000', agentId: KAI });
    expect(d.ledger[0].id).toBe(42);
    expect(d.directives[0].text).toBe('Use Zustand for board state instead of Redux.');
    expect(d.sandbox.runners_busy).toBe(1);
    expect(d.providers.openrouter.status).toBe('CONNECTED');
    expect(d.daemon?.pid).toBe(4242);
    expect(d.briefing?.blockers).toHaveLength(1);
    expect(d.layout.ceo_desk.y).toBe(1.5);
    expect(d.running).toBe(false);
  });

  it('stamps task times and recounts the project row', () => {
    const d = fromSnapshot(goldenSnapshot({ tasks: [...goldenSnapshot().tasks, taskLike('tsk_new', { status: 'READY', started_at: null })] }));
    const move = (taskId: string, from: Task['status'], to: Task['status']): ServerEvent => ({
      type: 'TaskTransitioned',
      task_id: taskId,
      from_status: from,
      to_status: to,
      assigned_agent_id: KAI,
      rework_count: 0,
      reason: '',
    });
    applyEnvelope(d, envelope(121, move('tsk_new', 'READY', 'ASSIGNED'), T0 + 1));
    expect(d.tasks.tsk_new.started_at).toBe(T0 + 1);
    applyEnvelope(d, envelope(122, move(TASK_111, 'EXECUTING', 'DONE'), T0 + 2));
    expect(d.tasks[TASK_111]).toMatchObject({ status: 'DONE', completed_at: T0 + 2, updated_at: T0 + 2 });
    // The golden summary row says 17 / 6; the reducer counts the work tasks it holds.
    expect(d.projects[0]).toMatchObject({ tasks_total: 2, tasks_done: 1 });
    // A task the page does not hold is not invented.
    expect(applyEnvelope(d, envelope(123, move('tsk_unknown', 'READY', 'DONE')))).toBe(false);
  });

  it('keeps open alerts and drops the ones that are dealt with', () => {
    const d = fromSnapshot(goldenSnapshot());
    const e = goldenEvent('ScrumAlert');
    applyEnvelope(d, envelope(121, { ...e, alert: { ...e.alert, id: 'alr_new' } }));
    expect(Object.keys(d.alerts).sort()).toEqual([LOOP_ALERT, 'alr_new']);
    applyEnvelope(d, envelope(122, { ...e, alert: { ...e.alert, id: 'alr_new', status: 'DISMISSED' } }));
    applyEnvelope(d, envelope(123, { type: 'AlertResolved', alert_id: LOOP_ALERT, status: 'RESOLVED' }));
    expect(d.alerts).toEqual({});
  });

  it('takes budget updates for its own project only', () => {
    const d = fromSnapshot(goldenSnapshot());
    const e = goldenEvent('BudgetUpdated');
    expect(applyEnvelope(d, envelope(121, { ...e, budget: { ...e.budget, project_id: 'prj_other', spent_usd: 9 } }))).toBe(false);
    expect(d.budget?.spent_usd).not.toBe(9);
    applyEnvelope(d, envelope(122, { ...e, budget: { ...e.budget, spent_usd: 2.5, limit_usd: 8 } }));
    expect(d.project).toMatchObject({ spent_usd: 2.5, budget_limit_usd: 8 });
    expect(d.projects[0]).toMatchObject({ spent_usd: 2.5, budget_limit_usd: 8 });
  });

  it('lists a new project without leaving the current one', () => {
    const d = fromSnapshot(goldenSnapshot());
    const e = goldenEvent('ProjectUpdated');
    applyEnvelope(d, envelope(121, { ...e, project: { ...e.project, id: 'prj_new', name: 'Second office' } }));
    expect(d.projects.map((p) => p.id)).toEqual(['prj_new', PROJECT]);
    expect(d.project?.id).toBe(PROJECT);
    applyEnvelope(d, envelope(122, { ...e, project: { ...e.project, name: 'Renamed' } }));
    expect(d.project?.name).toBe('Renamed');
    expect(d.projects[1].name).toBe('Renamed');
  });

  it('tracks a lease from waiting to held to released', () => {
    const d = fromSnapshot(goldenSnapshot({ leases: [] }));
    let seq = 120;
    const lease = (change: LeaseChange) => {
      seq++;
      return envelope(seq, { type: 'LeaseChanged', agent_id: KAI, change, kind: 'WRITE', path: 'src/a.ts', task_id: TASK_111 }, T0 + seq);
    };
    applyEnvelope(d, lease('WAITING'));
    applyEnvelope(d, lease('WAITING'));
    expect(d.leaseWaits).toEqual([{ path: 'src/a.ts', agent_id: KAI, task_id: TASK_111, since: T0 + 121 }]);
    applyEnvelope(d, lease('ACQUIRED'));
    applyEnvelope(d, lease('ACQUIRED'));
    expect(d.leaseWaits).toEqual([]);
    expect(d.leases).toEqual([{ path: 'src/a.ts', agent_id: KAI, task_id: TASK_111, kind: 'WRITE', since: T0 + 124 }]);
    applyEnvelope(d, lease('RELEASED'));
    expect(d.leases).toEqual([]);
  });

  it('drops dismissed agents and ignores news about agents it does not hold', () => {
    const d = fromSnapshot(goldenSnapshot());
    const e = goldenEvent('AgentUpdated');
    applyEnvelope(d, envelope(121, { ...e, agent: { ...e.agent, dismissed_at: T0 } }));
    expect(d.agents[KAI]).toBeUndefined();
    expect(applyEnvelope(d, envelope(122, goldenEvent('AgentStateChanged')))).toBe(false);
  });

  it('keeps the newest consults and feed lines', () => {
    const d = fromSnapshot(goldenSnapshot({ activity: [] }));
    const c = goldenEvent('ConsultStarted');
    for (let i = 0; i < LIMITS.consults + 5; i++) {
      applyEnvelope(d, envelope(0, { ...c, consult: { ...c.consult, id: `cns_${i}`, asked_at: T0 + i } }));
    }
    const ids = Object.keys(d.consults);
    expect(ids).toHaveLength(LIMITS.consults);
    expect(ids).not.toContain('cns_4');
    expect(ids).toContain('cns_5');
    expect(ids).toContain(`cns_${LIMITS.consults + 4}`);

    for (let n = 1; n <= LIMITS.activity + 10; n++) applyEnvelope(d, envelope(120 + n, activity(n)));
    expect(d.activity).toHaveLength(LIMITS.activity);
    expect(d.activity[0].text).toBe(`event ${LIMITS.activity + 10}`);
    expect(d.activity[d.activity.length - 1]?.text).toBe('event 11');
  });

  it('times walks by distance and prunes them once they are over', () => {
    const d = fromSnapshot(goldenSnapshot());
    const w = goldenEvent('AgentWalkTriggered');
    // Seven tiles away: there and back at 280 ms a tile, plus the pause at the desk.
    applyEnvelope(d, envelope(121, { ...w, from_desk: { x: 1, y: 1 }, to_desk: { x: 4, y: 5 } }, T0));
    const long = T0 + 7 * WALK_MS_PER_TILE * 2 + 1200;
    expect(d.walks[0]).toMatchObject({ agentId: w.agent_id, toAgentId: w.to_agent_id, startedAt: T0, until: long });
    // A short hop still takes two tiles' time.
    applyEnvelope(d, envelope(122, { ...w, from_desk: { x: 1, y: 1 }, to_desk: { x: 1, y: 1.5 } }, T0));
    const short = T0 + 2 * WALK_MS_PER_TILE * 2 + 1200;
    expect(d.walks[1].until).toBe(short);

    expect(pruneWalks(d, short)).toBe(true);
    expect(d.walks.map((x) => x.until)).toEqual([long]);
    expect(pruneWalks(d, T0)).toBe(false);

    for (let i = 0; i < 30; i++) applyEnvelope(d, envelope(200 + i, w, T0));
    expect(d.walks).toHaveLength(24);
  });

  it('ignores events a newer daemon may send, without asking for them again', () => {
    const d = fromSnapshot(goldenSnapshot());
    const future = { type: 'SomethingNew', detail: 1 } as unknown as ServerEvent;
    expect(applyEnvelope(d, envelope(121, future))).toBe(false);
    expect(d.lastSeq).toBe(121);
  });
});

describe('deskOrder', () => {
  it('puts the board first, then the base rows, then the wings', () => {
    const slots = ['E2', 'B1', 'A10', 'A2', 'BOARD1', 'lounge'];
    expect(slots.sort((a, b) => deskOrder(a) - deskOrder(b))).toEqual(['BOARD1', 'A2', 'A10', 'B1', 'E2', 'lounge']);
  });
});
