import { describe, expect, it } from 'vitest';
import type { Agent, AgentBlueprint, CollaborationTopology, GateSettings } from '../../protocol';
import { BRIEF, buildFlow, DONE, flowNotes, nodeSummary, pluralTitle, reworkCaption, routePhrase, triggerPhrase, type FlowModel } from './flow';
import { layoutFlow, modelOrder, pathOf, type Box } from './flowLayout';

let n = 0;
function agent(name: string, role: string, title: string, extra: Partial<Agent> = {}): Agent {
  n += 1;
  return {
    id: `agt_${name.toLowerCase()}`,
    project_id: 'prj_1',
    name,
    title,
    role,
    category_tag: null,
    avatar_sprite: 'char_01',
    avatar_tint: '#D8EEF1',
    desk_slot: `A${n}`,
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
    created_at: n,
    dismissed_at: null,
    ...extra,
  };
}

type Topo = Partial<CollaborationTopology>;
const route = (condition: string, target_role: string, handoff_type: string, require_human_gate = false) => ({
  condition,
  target_role,
  handoff_type,
  require_human_gate,
});
const recv = (source_role: string, trigger: string) => ({ source_role, trigger });
const consult = (target_role: string, interaction_mode = 'ASK_AND_ADVISE') => ({ target_role, interaction_mode, shared_files: [] });

function bp(t: Topo): AgentBlueprint {
  return { collaboration_topology: { receives_from: [], collaborates_with: [], hands_off_to: [], ...t } } as unknown as AgentBlueprint;
}

/** The starter team's routing (crates/office-engine/templates/roles). */
const SEED: Record<string, Topo> = {
  PM_ANALYST: {
    receives_from: [recv('USER_PROMPT', 'PROJECT_START')],
    hands_off_to: [route('COMPLETED', 'ARCHITECT', 'SPEC_DELIVERY')],
    collaborates_with: [consult('ARCHITECT')],
  },
  ARCHITECT: {
    receives_from: [recv('PM_ANALYST', 'ON_SPEC_DELIVERY')],
    hands_off_to: [route('COMPLETED', 'FRONTEND_DEV', 'SPEC_READY'), route('COMPLETED', 'BACKEND_DEV', 'SPEC_READY')],
    collaborates_with: [consult('PM_ANALYST'), consult('FRONTEND_DEV'), consult('BACKEND_DEV', 'CO_WORK_SYNC')],
  },
  UI_DESIGNER: {
    receives_from: [recv('PM_ANALYST', 'ON_SPEC_DELIVERY'), recv('ARCHITECT', 'ON_SPEC_READY')],
    hands_off_to: [route('COMPLETED', 'FRONTEND_DEV', 'DESIGN_READY')],
    collaborates_with: [consult('FRONTEND_DEV', 'CO_WORK_SYNC')],
  },
  FRONTEND_DEV: {
    receives_from: [recv('ARCHITECT', 'ON_SPEC_READY'), recv('UI_DESIGNER', 'ON_DESIGN_READY'), recv('USER_DIRECT', 'MANUAL_ASSIGN')],
    hands_off_to: [route('COMPLETED', 'QA_TESTER', 'CODE_SUBMIT')],
    collaborates_with: [consult('ARCHITECT'), consult('BACKEND_DEV'), consult('UI_DESIGNER', 'CO_WORK_SYNC')],
  },
  BACKEND_DEV: {
    receives_from: [recv('ARCHITECT', 'ON_SPEC_READY'), recv('USER_DIRECT', 'MANUAL_ASSIGN')],
    hands_off_to: [route('COMPLETED', 'QA_TESTER', 'CODE_SUBMIT')],
    collaborates_with: [consult('ARCHITECT', 'CO_WORK_SYNC'), consult('FRONTEND_DEV')],
  },
  QA_TESTER: {
    receives_from: [recv('FRONTEND_DEV', 'ON_CODE_SUBMIT'), recv('BACKEND_DEV', 'ON_CODE_SUBMIT')],
    hands_off_to: [route('APPROVED', 'DONE', 'QA_PASS'), route('REJECTED', '$PREVIOUS_SENDER', 'QA_REJECT')],
    collaborates_with: [consult('FRONTEND_DEV'), consult('BACKEND_DEV')],
  },
  SECURITY_AUDITOR: {
    receives_from: [recv('BACKEND_DEV', 'ON_CODE_SUBMIT'), recv('ARCHITECT', 'ON_SPEC_READY'), recv('USER_DIRECT', 'MANUAL_ASSIGN')],
    hands_off_to: [route('APPROVED', 'QA_TESTER', 'SECURITY_SIGNED_OFF'), route('VULNERABILITY_FOUND', '$PREVIOUS_SENDER', 'REWORK_REQUESTED')],
    collaborates_with: [consult('BACKEND_DEV'), consult('ARCHITECT', 'READ_ONLY_CONSULT')],
  },
  TECH_WRITER: {
    receives_from: [recv('ARCHITECT', 'ON_SPEC_READY')],
    hands_off_to: [route('COMPLETED', 'DONE', 'DOCS_READY')],
    collaborates_with: [consult('ARCHITECT', 'READ_ONLY_CONSULT')],
  },
  SCRUM_MASTER: { receives_from: [recv('EVENT_STREAM', 'GLOBAL_OBSERVER')] },
};

function team(roster: [string, string, string, Partial<Agent>?][], topo: Record<string, Topo> = SEED) {
  const agents = roster.map(([name, role, title, extra]) => agent(name, role, title, extra));
  const blueprints = Object.fromEntries(agents.map((a) => [a.id, bp(topo[a.role] ?? {})]));
  return { agents, blueprints };
}

const GOLDEN: [string, string, string, Partial<Agent>?][] = [
  ['Nora', 'PM_ANALYST', 'Product Analyst'],
  ['Omar', 'ARCHITECT', 'Software Architect'],
  ['Lena', 'UI_DESIGNER', 'UI/UX Designer'],
  ['Kai', 'FRONTEND_DEV', 'Frontend Developer'],
  ['Ravi', 'BACKEND_DEV', 'Backend Developer'],
  ['Mia', 'QA_TESTER', 'QA Tester'],
  ['Sam', 'SCRUM_MASTER', 'Scrum Master', { is_fixed: true }],
];

const NO_GATES: GateSettings = { after_requirements: false, after_blueprint: false, before_delivery: false };
const BLUEPRINT_GATE: GateSettings = { after_requirements: false, after_blueprint: true, before_delivery: false };

function golden(gates: GateSettings = NO_GATES, roster = GOLDEN, topo?: Record<string, Topo>): FlowModel {
  return buildFlow({ ...team(roster, topo), projectName: 'Task SaaS MVP', gates });
}

const labels = (m: FlowModel, kind?: string) => m.edges.filter((e) => !kind || e.kind === kind).map((e) => e.label);

describe('route phrases', () => {
  it('reads packet types and outcomes the way the artboard does', () => {
    const qa = { role: 'QA_TESTER', title: 'QA Tester' };
    const dev = { role: 'BACKEND_DEV', title: 'Backend Developer' };
    expect(routePhrase({ condition: 'COMPLETED', handoff_type: 'CODE_SUBMIT' }, dev)).toBe('when code is submitted');
    expect(routePhrase({ condition: 'APPROVED', handoff_type: 'QA_PASS' }, qa)).toBe('when QA approves');
    expect(routePhrase({ condition: 'REJECTED', handoff_type: 'QA_REJECT' }, qa)).toBe('when QA rejects the work');
    expect(routePhrase({ condition: 'VULNERABILITY_FOUND', handoff_type: 'REWORK_REQUESTED' }, dev)).toBe('when a vulnerability is found');
    expect(routePhrase({ condition: 'APPROVED', handoff_type: 'SECURITY_SIGNED_OFF' }, dev)).toBe('when the security audit passes');
    expect(routePhrase({ condition: 'APPROVED', handoff_type: 'CUSTOM' }, { role: 'SECURITY_AUDITOR', title: 'Security Auditor' })).toBe(
      'when Security approves',
    );
    expect(routePhrase({ condition: 'PERF_REGRESSED', handoff_type: 'X' }, dev)).toBe('on “perf regressed”');
  });

  it('reads triggers and rework captions', () => {
    expect(triggerPhrase('ON_SPEC_READY')).toBe('when a spec is ready');
    expect(triggerPhrase('ON_LAUNCH')).toBe('on “on launch”');
    expect(reworkCaption('REJECTED')).toBe('rework → sender');
    expect(reworkCaption('VULNERABILITY_FOUND')).toBe('vulnerability → sender');
  });
});

describe('buildFlow', () => {
  it('draws the golden team: brief, handoffs, Done, rework to each sender and one consult', () => {
    const m = golden();
    expect(m.nodes.map((x) => x.title)).toEqual(['Your brief', 'Nora', 'Omar', 'Lena', 'Kai', 'Ravi', 'Mia', 'Done']);
    expect(m.scrum.map((a) => a.name)).toEqual(['Sam']);
    expect(labels(m, 'handoff')).toEqual(
      expect.arrayContaining([
        'From your brief to Nora',
        'From Nora to Omar when the spec is delivered',
        'From Omar to Kai when the spec is ready',
        'From Lena to Kai when the designs are ready',
        'From Kai to Mia when code is submitted',
        'From Mia to Done when QA approves',
        // Declared upstream only (Lena receives from Nora and Omar).
        'From Nora to Lena when specs are delivered',
        'From Omar to Lena when a spec is ready',
      ]),
    );
    expect(labels(m, 'rework').sort()).toEqual(['From Mia back to Kai when QA rejects the work', 'From Mia back to Ravi when QA rejects the work']);
    // Every consult pair but Kai and Ravi is already joined by a handoff.
    expect(labels(m, 'consult')).toEqual(['Kai and Ravi consult each other']);
    expect(m.manualOnly).toEqual([]);
    expect(m.briefReached).toBe(true);
  });

  it('routes work between phases through the blueprint gate', () => {
    const m = golden(BLUEPRINT_GATE);
    const gate = m.nodes.find((x) => x.kind === 'gate');
    expect(gate).toMatchObject({ id: 'gate:blueprint', title: 'Your approval', gate: 'blueprint' });
    const ids = m.edges.filter((e) => e.kind === 'handoff').map((e) => `${e.from}>${e.to}`);
    expect(ids).toContain('agt_omar>gate:blueprint');
    expect(ids).toContain('agt_lena>gate:blueprint');
    expect(ids).toContain('gate:blueprint>agt_kai');
    expect(ids).toContain('gate:blueprint>agt_ravi');
    expect(ids).not.toContain('agt_omar>agt_kai');
    // Within the blueprint phase nothing waits for you.
    expect(ids).toContain('agt_omar>agt_lena');
    expect(labels(m)).toContain('From your approval gate (blueprint approval) to Kai, once you approve');
    // Rework still names the people who actually sent the work.
    expect(labels(m, 'rework').sort()).toEqual(['From Mia back to Kai when QA rejects the work', 'From Mia back to Ravi when QA rejects the work']);
  });

  it('chains the requirements, blueprint and delivery gates', () => {
    const m = golden({ after_requirements: true, after_blueprint: true, before_delivery: true });
    const ids = m.edges.filter((e) => e.kind === 'handoff').map((e) => `${e.from}>${e.to}`);
    expect(ids).toContain('agt_nora>gate:requirements');
    expect(ids).toContain('gate:requirements>agt_omar');
    expect(ids).toContain('agt_mia>gate:delivery');
    expect(ids).toContain('gate:delivery>done');
    expect(m.nodes.filter((x) => x.kind === 'gate').map((x) => x.sub)).toEqual(['Requirements sign-off', 'Blueprint approval', 'Delivery sign-off']);
  });

  it('puts "Ask me first" and CEO routes through your approval', () => {
    const topo = {
      ...SEED,
      BACKEND_DEV: { ...SEED.BACKEND_DEV, hands_off_to: [route('COMPLETED', 'QA_TESTER', 'CODE_SUBMIT', true)] },
      FRONTEND_DEV: { ...SEED.FRONTEND_DEV, hands_off_to: [route('COMPLETED', 'CEO', 'DEMO')] },
    };
    const m = golden(NO_GATES, GOLDEN, topo);
    const ids = m.edges.filter((e) => e.kind === 'handoff').map((e) => `${e.from}>${e.to}`);
    expect(ids).toContain('agt_ravi>gate:route:agt_mia');
    expect(ids).toContain('gate:route:agt_mia>agt_mia');
    expect(ids).toContain('agt_kai>gate:route:done');
    expect(labels(m)).toContain('From Ravi to your approval gate when code is submitted');
    expect(m.nodes.find((x) => x.id === 'gate:route:agt_mia')?.sub).toBe('Before Mia');
  });

  it('sends rework back to every sender of a reviewer, and to the right desk for security', () => {
    const m = golden(NO_GATES, [...GOLDEN, ['Sara', 'SECURITY_AUDITOR', 'Security Auditor']]);
    expect(labels(m, 'rework')).toEqual(
      expect.arrayContaining([
        'From Mia back to Sara when QA rejects the work',
        'From Sara back to Ravi when a vulnerability is found',
        'From Sara back to Omar when a vulnerability is found',
      ]),
    );
    expect(m.edges.find((e) => e.id === 'r:agt_sara>agt_ravi')?.caption).toBe('vulnerability → sender');
  });

  it('notes manual-only desks, unfilled targets and benched people', () => {
    const topo = { ...SEED, TECH_WRITER: { hands_off_to: [route('COMPLETED', 'DONE', 'DOCS_READY')], receives_from: [recv('USER_DIRECT', 'MANUAL_ASSIGN')] } };
    const roster: typeof GOLDEN = [
      ['Nora', 'PM_ANALYST', 'Product Analyst'],
      ['Omar', 'ARCHITECT', 'Software Architect'],
      ['Ravi', 'BACKEND_DEV', 'Backend Developer', { state: 'FROZEN', frozen_reason: 'BENCHED' }],
      ['Theo', 'TECH_WRITER', 'Docs Writer'],
    ];
    const m = golden(NO_GATES, roster, topo);
    expect(m.manualOnly.map((a) => a.name)).toEqual(['Theo']);
    expect(m.unfilled).toEqual([
      { role: 'FRONTEND_DEV', senders: [expect.objectContaining({ name: 'Omar' })] },
      { role: 'QA_TESTER', senders: [expect.objectContaining({ name: 'Ravi' })] },
    ]);
    const notes = flowNotes(m, 3);
    expect(notes.map((x) => x.lead)).toEqual([
      'Theo takes manual assignments only.',
      'Nobody holds FRONTEND_DEV yet.',
      'Nobody holds QA_TESTER yet.',
      'Ravi is benched.',
    ]);
    expect(notes[2].text).toBe('Ravi routes work there, and it waits until you hire for the role.');
    expect(notes[0].text).toBe('No route leads to Docs Writer, so nothing reaches that desk unless you assign it.');
  });

  it('explains rework with two people of one role', () => {
    const m = golden(NO_GATES, [...GOLDEN, ['Arun', 'BACKEND_DEV', 'Backend Developer']]);
    const note = flowNotes(m, 3).find((x) => x.key === 'rework');
    expect(note?.text).toBe('With two Backend Developers, work Mia sends back still returns to whoever submitted it, and each loop stops after 3 cycles and comes to you.');
  });

  it('leaves people with no route at all off the canvas', () => {
    const m = golden(NO_GATES, [...GOLDEN, ['Iris', 'DATA_SCIENTIST', 'Data Scientist']]);
    expect(m.offCanvas.map((a) => a.name)).toEqual(['Iris']);
    expect(m.nodes.some((x) => x.title === 'Iris')).toBe(false);
  });
});

describe('nodeSummary', () => {
  it("reads a desk's routes through the gates", () => {
    const m = golden(BLUEPRINT_GATE);
    expect(nodeSummary(m, 'agt_kai')).toBe(
      'Gets work from Omar and Lena, after your approval. Sends work to Mia. Gets rework from Mia. Consults Ravi.',
    );
    expect(nodeSummary(m, 'agt_mia')).toBe('Gets work from Kai and Ravi. Sends work to Done. Sends rework back to Kai and Ravi.');
    expect(nodeSummary(m, 'agt_nora')).toBe('Gets work from your brief. Sends work to Omar and Lena.');
  });

  it('pluralizes job titles', () => {
    expect(pluralTitle('Backend Developer')).toBe('Backend Developers');
    expect(pluralTitle('QA Tester')).toBe('QA Testers');
    expect(pluralTitle('Security Analysis')).toBe('Security Analysis');
    expect(pluralTitle('Data Deputy')).toBe('Data Deputies');
  });
});

describe('layoutFlow', () => {
  const meet = (a: Box, b: Box) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

  it('orders the brief first and Done last', () => {
    const m = golden(BLUEPRINT_GATE);
    const order = modelOrder(m.nodes, m.edges);
    expect(order[0]).toBe(BRIEF);
    expect(order[order.length - 1]).toBe(DONE);
    expect(order.indexOf('agt_omar')).toBeLessThan(order.indexOf('gate:blueprint'));
    expect(order.indexOf('gate:blueprint')).toBeLessThan(order.indexOf('agt_kai'));
  });

  it('places every desk left to right without overlaps, with the Scrum lane underneath', async () => {
    const m = golden(BLUEPRINT_GATE, [...GOLDEN, ['Sara', 'SECURITY_AUDITOR', 'Security Auditor'], ['Theo', 'TECH_WRITER', 'Docs Writer']]);
    const l = await layoutFlow(m);
    const box = (id: string) => l.nodes.find((x) => x.node.id === id)!.box;
    expect(l.nodes).toHaveLength(m.nodes.length);
    for (const a of l.nodes) for (const b of l.nodes) if (a !== b) expect(meet(a.box, b.box), `${a.node.id} overlaps ${b.node.id}`).toBe(false);
    expect(box(BRIEF).x).toBeLessThan(box('agt_nora').x);
    expect(box('agt_omar').x).toBeLessThan(box('gate:blueprint').x);
    expect(box('gate:blueprint').x).toBeLessThan(box('agt_kai').x);
    expect(box('agt_mia').x).toBeLessThan(box(DONE).x);
    expect(box('gate:blueprint').h).toBe(96);
    // Inside the canvas, and the lane under everything.
    for (const x of l.nodes) {
      expect(x.box.x).toBeGreaterThanOrEqual(48);
      expect(x.box.x + x.box.w).toBeLessThanOrEqual(l.width - 48);
      expect(x.box.y + x.box.h).toBeLessThan(l.lane!.y);
    }
    expect(l.lane!.y + l.lane!.h).toBeLessThanOrEqual(l.height);
  });

  it('routes rework and consult lines around desks, never through them', async () => {
    const m = golden(BLUEPRINT_GATE, [...GOLDEN, ['Sara', 'SECURITY_AUDITOR', 'Security Auditor']]);
    const l = await layoutFlow(m);
    const boxes = new Map(l.nodes.map((x) => [x.node.id, x.box]));
    for (const e of l.edges) {
      expect(e.points.length).toBeGreaterThanOrEqual(2);
      if (e.edge.kind === 'handoff') continue;
      for (let i = 0; i < e.points.length - 1; i++) {
        const a = e.points[i];
        const b = e.points[i + 1];
        expect(a.x === b.x || a.y === b.y, 'orthogonal').toBe(true);
        for (const [id, bx] of boxes) {
          if (id === e.edge.from || id === e.edge.to) continue;
          const seg = { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x) || 0.1, h: Math.abs(a.y - b.y) || 0.1 };
          expect(meet(seg, bx), `${e.edge.id} crosses ${id}`).toBe(false);
        }
      }
      // Starts on the sender's top or bottom edge and ends at the other desk.
      const s = boxes.get(e.edge.from)!;
      const first = e.points[0];
      expect(first.y === s.y || first.y === s.y + s.h).toBe(true);
    }
    const captions = l.edges.flatMap((e) => (e.caption ? [e.caption.text] : []));
    expect(captions).toEqual(expect.arrayContaining(['rework → sender', 'vulnerability → sender', 'consult']));
  });

  it('draws nothing for an empty team', async () => {
    const l = await layoutFlow(buildFlow({ agents: [], blueprints: {}, projectName: 'P', gates: null }));
    expect(l.nodes).toEqual([]);
    expect(l.edges).toEqual([]);
    expect(l.lane).toBeNull();
  });
});

describe('pathOf', () => {
  it('draws straight segments and optional rounded corners', () => {
    expect(
      pathOf([
        { x: 0, y: 0 },
        { x: 10, y: 0 },
      ]),
    ).toBe('M 0 0 L 10 0');
    expect(
      pathOf(
        [
          { x: 0, y: 0 },
          { x: 20, y: 0 },
          { x: 20, y: 20 },
        ],
        4,
      ),
    ).toBe('M 0 0 L 16 0 Q 20 0 20 4 L 20 20');
  });
});
