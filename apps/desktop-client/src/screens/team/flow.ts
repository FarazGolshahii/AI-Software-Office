// Workflow graph model (plan P2.16, Workflow artboard). Built from each employee's current
// routing rules the way the engine reads them (routing.rs): a handoff route reaches every holder
// of its target role, `$PREVIOUS_SENDER` goes back to whoever submitted the work, `DONE` ends the
// task, a CEO target or an "Ask me first" route stops at your approval, and the Kickoff phase
// gates sit between pipeline phases. Declared upstream rules (`receives_from`) add the routes the
// senders' own rules leave out, so the graph matches what every prompt's colleague list says.

import { humanize, listJoin } from '../../lib/format';
import type { Agent, AgentBlueprint, CollaborationTopology, GateSettings, HandsOffTo, Phase, Task } from '../../protocol';
import { isScrumMaster, shortRole } from '../../stores/selectors';
import { isCeoTarget, PREVIOUS_SENDER, TRIGGERS } from '../hire/draft';

export const BRIEF = 'brief';
export const DONE = 'done';
const ROUTE_DONE = 'DONE';

export type GateKind = 'requirements' | 'blueprint' | 'delivery' | 'route';
export type FlowNodeKind = 'brief' | 'agent' | 'gate' | 'done';

export interface FlowNode {
  id: string;
  kind: FlowNodeKind;
  /** First line: "Your brief", a name, "Your approval" or "Done". */
  title: string;
  /** Second line: the project, a short role, the gate or "Delivered to you". */
  sub: string;
  agent?: Agent;
  gate?: GateKind;
  benched?: boolean;
}

export type FlowEdgeKind = 'handoff' | 'rework' | 'consult';

export interface FlowEdge {
  id: string;
  kind: FlowEdgeKind;
  from: string;
  to: string;
  /** Accessible name, e.g. "From Ravi to Sara when code is submitted". */
  label: string;
  /** Caption drawn on rework and consult lines ("rework → sender", "consult"). */
  caption?: string;
}

export interface FlowModel {
  nodes: FlowNode[];
  edges: FlowEdge[];
  /** Scrum Masters: the lane under the graph, never a node. */
  scrum: Agent[];
  /** People no route reaches: they only get work you assign. */
  manualOnly: Agent[];
  /** People with no route in or out at all, left off the canvas. */
  offCanvas: Agent[];
  /** Route targets nobody holds yet, with the people who send to them. */
  unfilled: { role: string; senders: Agent[] }[];
  /** People who send work back to its sender, with who those senders can be. */
  rework: { agent: Agent; senders: Agent[] }[];
  /** Someone picks up your brief when the project starts. */
  briefReached: boolean;
}

export interface FlowInput {
  /** Employees in display order; dismissed people already left out. */
  agents: readonly Agent[];
  /** Current blueprint per agent id. */
  blueprints: Readonly<Record<string, AgentBlueprint | undefined>>;
  projectName: string;
  gates: GateSettings | null;
  /** The project's tasks, to place roles the starter phases do not know. */
  tasks?: readonly Pick<Task, 'assigned_role' | 'phase' | 'kind'>[];
}

export const PHASES: readonly Phase[] = ['DISCOVERY', 'BLUEPRINT', 'BUILD', 'VERIFY', 'DELIVER'];

/** The pipeline phase the planner usually gives each starter role's work. */
export const ROLE_PHASE: Readonly<Record<string, Phase>> = {
  PM_ANALYST: 'DISCOVERY',
  ARCHITECT: 'BLUEPRINT',
  UI_DESIGNER: 'BLUEPRINT',
  FRONTEND_DEV: 'BUILD',
  BACKEND_DEV: 'BUILD',
  DEVOPS: 'BUILD',
  QA_TESTER: 'VERIFY',
  SECURITY_AUDITOR: 'VERIFY',
  PERF_OPTIMIZER: 'VERIFY',
  TECH_WRITER: 'DELIVER',
};

/** What each violet gate is called in labels and captions. */
export const GATE_NAMES: Readonly<Record<GateKind, string>> = {
  requirements: 'requirements sign-off',
  blueprint: 'blueprint approval',
  delivery: 'delivery sign-off',
  route: 'route approval',
};

const GATE_PHASE: Readonly<Record<Exclude<GateKind, 'route'>, number>> = { requirements: 0, blueprint: 1, delivery: 4 };

/** Sources that are not people: you, your brief and the Scrum Master's event feed. */
function specialSource(role: string): boolean {
  return role === 'USER_PROMPT' || role === 'EVENT_STREAM' || role === 'GLOBAL_OBSERVER' || role.startsWith('USER_');
}

/** Each team role's phase: the starter phase, else the earliest phase of its work on the board. */
export function rolePhases(team: readonly Agent[], tasks: readonly Pick<Task, 'assigned_role' | 'phase' | 'kind'>[] = []): Map<string, Phase> {
  const out = new Map<string, Phase>();
  for (const a of team) {
    if (out.has(a.role)) continue;
    const known = ROLE_PHASE[a.role];
    if (known) {
      out.set(a.role, known);
      continue;
    }
    let best = -1;
    for (const t of tasks) {
      if (t.kind !== 'WORK' || t.assigned_role !== a.role) continue;
      const i = PHASES.indexOf(t.phase);
      if (i >= 0 && (best < 0 || i < best)) best = i;
    }
    if (best >= 0) out.set(a.role, PHASES[best]);
  }
  return out;
}

const TYPE_PHRASES: Readonly<Record<string, string>> = {
  CODE_SUBMIT: 'when code is submitted',
  SPEC_DELIVERY: 'when the spec is delivered',
  SPEC_READY: 'when the spec is ready',
  DESIGN_READY: 'when the designs are ready',
  DOCS_READY: 'when the docs are ready',
  QA_PASS: 'when QA approves',
  QA_REJECT: 'when QA rejects the work',
  SECURITY_SIGNED_OFF: 'when the security audit passes',
};

/** Conditions whose outcome says more than the packet type does. */
const OUTCOME_PHRASES: Readonly<Record<string, string>> = {
  VULNERABILITY_FOUND: 'when a vulnerability is found',
  PASSED: 'when the tests pass',
  FAILED: 'when the tests fail',
  BLOCKED: 'when the work is blocked',
};

function roleNoun(a: Pick<Agent, 'role' | 'title'>): string {
  return a.role === 'QA_TESTER' ? 'QA' : shortRole(a);
}

/** "when code is submitted": how a route reads in an edge's accessible name. */
export function routePhrase(route: Pick<HandsOffTo, 'condition' | 'handoff_type'>, from: Pick<Agent, 'role' | 'title'>): string {
  const cond = route.condition.trim().toUpperCase();
  const outcome = OUTCOME_PHRASES[cond];
  if (outcome) return outcome;
  const typed = TYPE_PHRASES[route.handoff_type.trim().toUpperCase()];
  if (typed) return typed;
  if (cond === 'COMPLETED') return 'when the work is done';
  if (cond === 'APPROVED') return `when ${roleNoun(from)} approves`;
  if (cond === 'REJECTED') return `when ${roleNoun(from)} rejects the work`;
  return `on “${humanize(route.condition).toLowerCase()}”`;
}

/** "when a spec is ready": a declared upstream rule's trigger. */
export function triggerPhrase(trigger: string): string {
  const known = TRIGGERS.find((t) => t.value === trigger.trim().toUpperCase());
  if (known) return `when ${known.label.charAt(0).toLowerCase()}${known.label.slice(1)}`;
  return `on “${humanize(trigger).toLowerCase()}”`;
}

/** The caption on a rework line. */
export function reworkCaption(condition: string): string {
  const c = condition.trim().toUpperCase();
  if (c === 'VULNERABILITY_FOUND') return 'vulnerability → sender';
  if (c === 'FAILED') return 'failing tests → sender';
  return 'rework → sender';
}

const EMPTY_TOPOLOGY: CollaborationTopology = { receives_from: [], collaborates_with: [], hands_off_to: [] };

interface Route {
  from: string;
  to: string;
  phrase: string;
  gated: boolean;
}

export function buildFlow(input: FlowInput): FlowModel {
  const scrum = input.agents.filter(isScrumMaster);
  const team = input.agents.filter((a) => !isScrumMaster(a));
  const byId = new Map(team.map((a) => [a.id, a]));
  const rank = new Map(team.map((a, i) => [a.id, i]));
  const topo = (a: Agent): CollaborationTopology => input.blueprints[a.id]?.collaboration_topology ?? EMPTY_TOPOLOGY;
  const holders = (role: string) => team.filter((a) => a.role === role);

  // 1. Routes between people (and to Done), before any gate. The first rule that joins two
  //    desks names the route.
  const routes: Route[] = [];
  const routeKeys = new Set<string>();
  const addRoute = (r: Route) => {
    const k = `${r.from}>${r.to}`;
    if (routeKeys.has(k)) return;
    routeKeys.add(k);
    routes.push(r);
  };
  const reworkRules: { agent: Agent; route: HandsOffTo }[] = [];
  const unfilled = new Map<string, Agent[]>();
  for (const a of team) {
    for (const r of topo(a).hands_off_to) {
      const target = r.target_role.trim();
      if (target === PREVIOUS_SENDER) {
        reworkRules.push({ agent: a, route: r });
        continue;
      }
      const phrase = routePhrase(r, a);
      if (target.toUpperCase() === ROUTE_DONE) {
        addRoute({ from: a.id, to: DONE, phrase, gated: r.require_human_gate });
        continue;
      }
      // After you approve a route to you, the task is done (routing.rs, `approve_gate`).
      if (isCeoTarget(target)) {
        addRoute({ from: a.id, to: DONE, phrase, gated: true });
        continue;
      }
      const people = holders(target);
      if (!people.length) {
        const senders = unfilled.get(target) ?? [];
        if (!senders.includes(a)) senders.push(a);
        unfilled.set(target, senders);
        continue;
      }
      for (const h of people) if (h.id !== a.id) addRoute({ from: a.id, to: h.id, phrase, gated: r.require_human_gate });
    }
  }
  for (const b of team) {
    for (const s of topo(b).receives_from) {
      const source = s.source_role.trim();
      if (source === 'USER_PROMPT' || s.trigger.trim().toUpperCase() === 'PROJECT_START') {
        addRoute({ from: BRIEF, to: b.id, phrase: '', gated: false });
        continue;
      }
      if (specialSource(source)) continue;
      for (const a of holders(source)) if (a.id !== b.id) addRoute({ from: a.id, to: b.id, phrase: triggerPhrase(s.trigger), gated: false });
    }
  }

  // 2. Gates. An "Ask me first" route stops at a gate before its target; the Kickoff gates sit
  //    between phases, the way `apply_plan` wires the gate tasks.
  const phases = rolePhases(team, input.tasks ?? []);
  const gatePhase = new Map<string, number>();
  const gateNode = (kind: GateKind, target?: string): string => {
    const id = kind === 'route' ? `gate:route:${target}` : `gate:${kind}`;
    if (kind !== 'route') gatePhase.set(id, GATE_PHASE[kind]);
    return id;
  };
  const phaseOf = (id: string): number | null => {
    if (id === BRIEF) return null;
    if (id === DONE) return PHASES.length;
    if (id.startsWith('gate:')) return gatePhase.get(id) ?? null;
    const a = byId.get(id);
    const p = a ? phases.get(a.role) : undefined;
    return p ? PHASES.indexOf(p) : null;
  };
  const isPerson = (id: string) => byId.has(id);
  const paths = routes.map((r) => ({ hops: r.gated ? [r.from, gateNode('route', r.to), r.to] : [r.from, r.to], phrase: r.phrase }));
  const gates = input.gates;
  const hasDeliverRole = team.some((a) => phases.get(a.role) === 'DELIVER');
  const insertGate = (kind: Exclude<GateKind, 'route'>, applies: (u: string, v: string) => boolean) => {
    const id = gateNode(kind);
    for (const p of paths) {
      if (p.hops.includes(id)) continue;
      for (let i = 0; i < p.hops.length - 1; i++) {
        if (applies(p.hops[i], p.hops[i + 1])) {
          p.hops.splice(i + 1, 0, id);
          break;
        }
      }
    }
  };
  if (gates?.after_requirements) {
    insertGate('requirements', (u, v) => isPerson(u) && phaseOf(u) === 0 && (phaseOf(v) ?? 0) > 0 && v !== DONE);
  }
  if (gates?.after_blueprint) {
    insertGate('blueprint', (u, v) => {
      const pu = phaseOf(u);
      const pv = phaseOf(v);
      return u !== BRIEF && pu !== null && pu <= 1 && pv !== null && pv > 1 && v !== DONE && !u.startsWith('gate:route:');
    });
  }
  if (gates?.before_delivery) {
    insertGate('delivery', (u, v) => isPerson(u) && phaseOf(u) !== 4 && (hasDeliverRole ? phaseOf(v) === 4 && isPerson(v) : v === DONE));
  }

  // 3. Edges, one per hop.
  const edges: FlowEdge[] = [];
  const edgeIds = new Set<string>();
  const name = (id: string): string => (id === BRIEF ? 'your brief' : id === DONE ? 'Done' : (byId.get(id)?.name ?? id));
  const gateRef = (id: string): string => {
    if (id.startsWith('gate:route:')) return 'your approval gate';
    const kind = id.slice('gate:'.length) as GateKind;
    return `your approval gate (${GATE_NAMES[kind]})`;
  };
  const hopLabel = (u: string, v: string, phrase: string): string => {
    const tail = phrase ? ` ${phrase}` : '';
    const ug = u.startsWith('gate:');
    const vg = v.startsWith('gate:');
    if (ug && vg) return `From ${gateRef(u)} to ${gateRef(v)}, once you approve`;
    if (ug) return `From ${gateRef(u)} to ${name(v)}, once you approve`;
    if (u === BRIEF) return vg ? `From your brief to ${gateRef(v)}` : `From your brief to ${name(v)}`;
    if (vg) return `From ${name(u)} to ${gateRef(v)}${v.startsWith('gate:route:') ? tail : ''}`;
    return `From ${name(u)} to ${name(v)}${tail}`;
  };
  for (const p of paths) {
    for (let i = 0; i < p.hops.length - 1; i++) {
      const u = p.hops[i];
      const v = p.hops[i + 1];
      const id = `h:${u}>${v}`;
      if (edgeIds.has(id)) continue;
      edgeIds.add(id);
      edges.push({ id, kind: 'handoff', from: u, to: v, label: hopLabel(u, v, p.phrase) });
    }
  }

  // 4. Rework goes back to whoever sent the work: the people whose routes reach this desk.
  const sendersOf = (s: Agent): Agent[] => {
    const ids = new Set(routes.filter((r) => r.to === s.id && isPerson(r.from)).map((r) => r.from));
    if (!ids.size) {
      for (const rf of topo(s).receives_from) for (const h of holders(rf.source_role.trim())) if (h.id !== s.id) ids.add(h.id);
    }
    return team.filter((a) => ids.has(a.id));
  };
  const rework: FlowModel['rework'] = [];
  for (const { agent, route } of reworkRules) {
    const back = sendersOf(agent);
    for (const t of back) {
      const id = `r:${agent.id}>${t.id}`;
      if (edgeIds.has(id)) continue;
      edgeIds.add(id);
      const gate = route.require_human_gate ? ', once you approve' : '';
      edges.push({
        id,
        kind: 'rework',
        from: agent.id,
        to: t.id,
        label: `From ${agent.name} back to ${t.name} ${routePhrase(route, agent)}${gate}`,
        caption: reworkCaption(route.condition),
      });
    }
    if (!rework.some((r) => r.agent.id === agent.id)) rework.push({ agent, senders: back });
  }

  // 5. Consults, drawn only between desks no handoff or rework already joins.
  const pair = (a: string, b: string) => ((rank.get(a) ?? 0) <= (rank.get(b) ?? 0) ? `${a}|${b}` : `${b}|${a}`);
  const joined = new Set<string>();
  for (const r of routes) if (isPerson(r.from) && isPerson(r.to)) joined.add(pair(r.from, r.to));
  for (const e of edges) if (e.kind === 'rework') joined.add(pair(e.from, e.to));
  const consults = new Map<string, Set<string>>();
  for (const a of team) {
    for (const c of topo(a).collaborates_with) {
      for (const b of holders(c.target_role.trim())) {
        if (b.id === a.id) continue;
        const k = pair(a.id, b.id);
        if (joined.has(k)) continue;
        const dirs = consults.get(k) ?? new Set<string>();
        dirs.add(a.id);
        consults.set(k, dirs);
      }
    }
  }
  for (const [k, dirs] of consults) {
    const [x, y] = k.split('|');
    const from = dirs.size === 2 || dirs.has(x) ? x : y;
    const to = from === x ? y : x;
    edges.push({
      id: `c:${k}`,
      kind: 'consult',
      from,
      to,
      label: dirs.size === 2 ? `${name(from)} and ${name(to)} consult each other` : `${name(from)} consults ${name(to)}`,
      caption: 'consult',
    });
  }

  // 6. Nodes in a stable order: brief, people, gates by phase, Done.
  const used = new Set<string>();
  for (const e of edges) {
    used.add(e.from);
    used.add(e.to);
  }
  const nodes: FlowNode[] = [];
  if (used.has(BRIEF)) nodes.push({ id: BRIEF, kind: 'brief', title: 'Your brief', sub: input.projectName });
  for (const a of team) {
    if (!used.has(a.id)) continue;
    const benched = a.state === 'FROZEN' && a.frozen_reason === 'BENCHED';
    nodes.push({ id: a.id, kind: 'agent', title: a.name, sub: shortRole(a), agent: a, benched });
  }
  const gateIds = [...used].filter((id) => id.startsWith('gate:'));
  const gateOrder = (id: string) => (id.startsWith('gate:route:') ? 10 + (rank.get(id.slice('gate:route:'.length)) ?? 99) : (gatePhase.get(id) ?? 0));
  gateIds.sort((a, b) => gateOrder(a) - gateOrder(b));
  for (const id of gateIds) {
    const route = id.startsWith('gate:route:');
    const kind: GateKind = route ? 'route' : (id.slice('gate:'.length) as GateKind);
    const target = id.slice('gate:route:'.length);
    const sub = route ? `Before ${target === DONE ? 'Done' : name(target)}` : `${GATE_NAMES[kind].charAt(0).toUpperCase()}${GATE_NAMES[kind].slice(1)}`;
    nodes.push({ id, kind: 'gate', title: 'Your approval', sub, gate: kind });
  }
  if (used.has(DONE)) nodes.push({ id: DONE, kind: 'done', title: 'Done', sub: 'Delivered to you' });

  const reached = new Set(edges.filter((e) => e.kind === 'handoff').map((e) => e.to));
  return {
    nodes,
    edges,
    scrum,
    manualOnly: team.filter((a) => !reached.has(a.id)),
    offCanvas: team.filter((a) => !used.has(a.id)),
    unfilled: [...unfilled].map(([role, senders]) => ({ role, senders })),
    rework,
    briefReached: edges.some((e) => e.from === BRIEF),
  };
}

/** Who a desk works with, read through the gates: what the selection strip and labels say. */
export interface NodeLinks {
  from: { name: string; gated: boolean }[];
  to: { name: string; gated: boolean }[];
  reworkTo: string[];
  reworkFrom: string[];
  consults: string[];
}

export function nodeLinks(model: FlowModel, id: string): NodeLinks {
  const nodeName = (nid: string): string => {
    const n = model.nodes.find((x) => x.id === nid);
    if (!n) return nid;
    return n.kind === 'brief' ? 'your brief' : n.title;
  };
  const isGate = (nid: string) => nid.startsWith('gate:');
  const handoffs = model.edges.filter((e) => e.kind === 'handoff');
  const back = (nid: string, gated: boolean, seen: Set<string>, out: NodeLinks['from']) => {
    for (const e of handoffs) {
      if (e.to !== nid || seen.has(e.from)) continue;
      seen.add(e.from);
      if (isGate(e.from)) back(e.from, true, seen, out);
      else if (!out.some((x) => x.name === nodeName(e.from))) out.push({ name: nodeName(e.from), gated });
    }
  };
  const ahead = (nid: string, gated: boolean, seen: Set<string>, out: NodeLinks['to']) => {
    for (const e of handoffs) {
      if (e.from !== nid || seen.has(e.to)) continue;
      seen.add(e.to);
      if (isGate(e.to)) ahead(e.to, true, seen, out);
      else if (!out.some((x) => x.name === nodeName(e.to))) out.push({ name: nodeName(e.to), gated });
    }
  };
  const from: NodeLinks['from'] = [];
  const to: NodeLinks['to'] = [];
  back(id, false, new Set([id]), from);
  ahead(id, false, new Set([id]), to);
  const names = (list: FlowEdge[], pick: (e: FlowEdge) => string) => [...new Set(list.map((e) => nodeName(pick(e))))];
  return {
    from,
    to,
    reworkTo: names(model.edges.filter((e) => e.kind === 'rework' && e.from === id), (e) => e.to),
    reworkFrom: names(model.edges.filter((e) => e.kind === 'rework' && e.to === id), (e) => e.from),
    consults: names(model.edges.filter((e) => e.kind === 'consult' && (e.from === id || e.to === id)), (e) => (e.from === id ? e.to : e.from)),
  };
}

function gatedList(items: { name: string; gated: boolean }[]): string {
  const plain = items.filter((x) => !x.gated).map((x) => x.name);
  const gated = items.filter((x) => x.gated).map((x) => x.name);
  if (!gated.length) return listJoin(plain);
  if (!plain.length) return `${listJoin(gated)}, after your approval`;
  return `${listJoin(plain)}, and ${listJoin(gated)} after your approval`;
}

/** "Gets work from Omar and Lena, after your approval. Sends work to Mia." */
export function nodeSummary(model: FlowModel, id: string): string {
  const l = nodeLinks(model, id);
  const parts: string[] = [];
  parts.push(l.from.length ? `Gets work from ${gatedList(l.from)}` : 'Gets work only when you assign it');
  if (l.to.length) parts.push(`Sends work to ${gatedList(l.to)}`);
  if (l.reworkTo.length) parts.push(`Sends rework back to ${listJoin(l.reworkTo)}`);
  if (l.reworkFrom.length) parts.push(`Gets rework from ${listJoin(l.reworkFrom)}`);
  if (l.consults.length) parts.push(`Consults ${listJoin(l.consults)}`);
  return `${parts.join('. ')}.`;
}

/** Plain-language notes under the graph (Workflow artboard). */
export interface FlowNote {
  key: string;
  lead: string;
  text: string;
}

const COUNT_WORDS = ['no', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight', 'nine', 'ten'];
function countWord(n: number): string {
  return COUNT_WORDS[n] ?? String(n);
}

/** "Backend Developers", "QA Testers": a plain English plural of a job title. */
export function pluralTitle(title: string): string {
  const t = title.trim();
  if (/s$/i.test(t)) return t;
  if (/[^aeiou]y$/i.test(t)) return `${t.slice(0, -1)}ies`;
  return `${t}s`;
}

export function flowNotes(model: FlowModel, maxRework: number): FlowNote[] {
  const notes: FlowNote[] = [];
  if (!model.briefReached && model.nodes.some((n) => n.kind === 'agent')) {
    notes.push({
      key: 'brief',
      lead: 'Nobody picks up your brief.',
      text: 'No one takes work from your brief, so a new project waits until you assign the first task.',
    });
  }
  if (model.rework.length) {
    const loops = `each loop stops after ${maxRework === 1 ? 'one cycle' : `${maxRework} cycles`} and comes to you`;
    // "With two Backend devs, Mia's rejection still returns to whoever submitted the work".
    let shared: string | null = null;
    for (const r of model.rework) {
      const counts = new Map<string, Agent[]>();
      for (const s of r.senders) counts.set(s.role, [...(counts.get(s.role) ?? []), s]);
      const many = [...counts.values()].find((people) => people.length > 1);
      if (many) {
        shared = `With ${countWord(many.length)} ${pluralTitle(many[0].title || shortRole(many[0]))}, work ${r.agent.name} sends back still returns to whoever submitted it, and ${loops}.`;
        break;
      }
    }
    const who = listJoin(model.rework.map((r) => r.agent.name));
    notes.push({
      key: 'rework',
      lead: 'Rework goes to the exact sender.',
      text: shared ?? `When ${who} ${model.rework.length === 1 ? 'sends' : 'send'} work back, it returns to whoever submitted it, and ${loops}.`,
    });
  }
  if (model.manualOnly.length) {
    const people = model.manualOnly;
    const titles = listJoin([...new Set(people.map((a) => a.title || shortRole(a)))], 'or');
    notes.push({
      key: 'manual',
      lead: `${listJoin(people.map((a) => a.name))} ${people.length === 1 ? 'takes' : 'take'} manual assignments only.`,
      text: `No route leads to ${titles}, so nothing reaches ${people.length === 1 ? 'that desk' : 'those desks'} unless you assign it.`,
    });
  }
  for (const u of model.unfilled) {
    notes.push({
      key: `unfilled:${u.role}`,
      lead: `Nobody holds ${u.role} yet.`,
      text: `${listJoin(u.senders.map((a) => a.name))} ${u.senders.length === 1 ? 'routes' : 'route'} work there, and it waits until you hire for the role.`,
    });
  }
  const benched = model.nodes.filter((n) => n.benched && n.agent);
  for (const n of benched) {
    const a = n.agent!;
    const cover = model.nodes.some((m) => m.agent && m.agent.id !== a.id && m.agent.role === a.role && !m.benched);
    if (cover) continue;
    notes.push({
      key: `benched:${a.id}`,
      lead: `${a.name} is benched.`,
      text: `Work routed to ${shortRole(a)} waits on the board until you resume ${a.name}.`,
    });
  }
  return notes;
}
