// Approval gate (Approval-Gate artboard, plan P2.7): which gate this is, what it says, who the
// approval unlocks and the labels around the decision. Pure functions only.

import { clock, humanize, listJoin } from '../../lib/format';
import type { Agent, GateDocument, Task } from '../../protocol';

export type GateStage = 'requirements' | 'blueprint' | 'delivery' | 'route' | 'other';

/** The engine titles its gates "Requirements sign-off", "Blueprint approval gate", "Delivery sign-off" and "Approve TSK-n → ROLE". */
export function gateStage(task: Pick<Task, 'title' | 'phase'>): GateStage {
  const t = task.title.toLowerCase();
  if (/^approve\s+\S+\s+→/.test(t)) return 'route';
  if (t.includes('requirement')) return 'requirements';
  if (t.includes('blueprint')) return 'blueprint';
  if (t.includes('deliver')) return 'delivery';
  switch (task.phase) {
    case 'DISCOVERY':
      return 'requirements';
    case 'BLUEPRINT':
      return 'blueprint';
    case 'VERIFY':
    case 'DELIVER':
      return 'delivery';
    default:
      return 'other';
  }
}

export const STAGE_LABEL: Record<GateStage, string> = {
  requirements: 'Requirements',
  blueprint: 'Blueprint',
  delivery: 'Delivery',
  route: 'Handoff',
  other: 'Sign-off',
};

/** "the blueprint", for sentences and toasts. */
export const STAGE_NOUN: Record<GateStage, string> = {
  requirements: 'the requirements',
  blueprint: 'the blueprint',
  delivery: 'the delivery',
  route: 'the handoff',
  other: 'the gate',
};

export function gateHeadline(stage: GateStage, task: Pick<Task, 'title'>, deliverables: readonly Pick<Task, 'title'>[]): string {
  switch (stage) {
    case 'requirements':
      return 'The PRD is ready for your sign-off';
    case 'blueprint':
      return 'Architecture and UI are ready for your sign-off';
    case 'delivery':
      return 'The QA-approved build is ready for your sign-off';
    case 'route':
      return `${deliverables[0]?.title ?? 'A handoff'} is ready for your sign-off`;
    case 'other':
      return `${task.title} is waiting for you`;
  }
}

/** Why the pipeline stopped here, in the Scrum Master's name. */
export function gateWhy(stage: GateStage, sm: string): string {
  const hold = `so ${sm} is holding the pipeline here. Nothing is spent while it waits.`;
  switch (stage) {
    case 'requirements':
      return `You asked to review the requirements before anyone designs, ${hold}`;
    case 'blueprint':
      return `You asked to approve the blueprint before code is written, ${hold}`;
    case 'delivery':
      return `You asked to look at the build before it is marked done, ${hold}`;
    case 'route':
      return `Your workflow asks for a sign-off on this handoff, ${hold}`;
    case 'other':
      return `This step waits for your sign-off, ${hold}`;
  }
}

export function approveLabel(stage: GateStage): string {
  switch (stage) {
    case 'requirements':
      return 'Approve and start the design';
    case 'blueprint':
      return 'Approve and start the build';
    case 'delivery':
      return 'Approve and deliver';
    case 'route':
      return 'Approve the handoff';
    case 'other':
      return 'Approve';
  }
}

export type GateState = 'waiting' | 'approved' | 'pending';

export function gateState(task: Pick<Task, 'status'>): GateState {
  if (task.status === 'PAUSED_HITL') return 'waiting';
  if (task.status === 'DONE') return 'approved';
  return 'pending';
}

// ---- Documents ---------------------------------------------------------------------------------

export function docFileName(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

type AgentNames = Readonly<Record<string, Pick<Agent, 'name'>>>;

export function authorName(id: string | null, agents: AgentNames): string {
  if (!id) return 'The office';
  if (id === 'user') return 'You';
  return agents[id]?.name ?? 'A former employee';
}

/** "Omar · v1 · 13:58" under each tab. */
export function docBy(d: Pick<GateDocument, 'author_agent_id' | 'rev_label' | 'updated_at'>, agents: AgentNames): string {
  return `${authorName(d.author_agent_id, agents)} · ${d.rev_label} · ${clock(d.updated_at)}`;
}

/** Where "Add the note to …" writes: the first Markdown document, preferring the stage's own. */
export function noteTarget(stage: GateStage, docs: readonly Pick<GateDocument, 'path' | 'kind'>[]): string | null {
  const md = docs.filter((d) => d.kind === 'MARKDOWN');
  const want = stage === 'requirements' ? /PRD/i : stage === 'blueprint' ? /ARCHITECTURE/i : null;
  return (want ? md.find((d) => want.test(docFileName(d.path))) : undefined)?.path ?? md[0]?.path ?? null;
}

/** The authors whose work a send-back returns to, by name. */
export function authorNames(deliverables: readonly Pick<Task, 'assigned_agent_id'>[], agents: AgentNames): string[] {
  const out: string[] = [];
  for (const d of deliverables) {
    if (!d.assigned_agent_id) continue;
    const n = authorName(d.assigned_agent_id, agents);
    if (!out.includes(n)) out.push(n);
  }
  return out;
}

export function sendBackLine(authors: readonly string[]): string {
  const who = authors.length ? listJoin(authors) : 'the authors';
  return `Sending back routes the note to ${who} as a rework. Your decision is written to DECISION_LOG.md.`;
}

// ---- What the approval unlocks -----------------------------------------------------------------

export interface UnlockGroup {
  key: string;
  name: string;
  tint: string | null;
  tasks: Pick<Task, 'key' | 'seq' | 'title'>[];
}

/** Downstream work grouped by who does it (the hired agent, else the role); later gates apart. */
export function unlockGroups(
  unlocks: readonly Pick<Task, 'kind' | 'key' | 'seq' | 'title' | 'assigned_agent_id' | 'assigned_role'>[],
  agents: Readonly<Record<string, Pick<Agent, 'id' | 'name' | 'role' | 'avatar_tint'>>>,
): { groups: UnlockGroup[]; gates: string[] } {
  const groups: UnlockGroup[] = [];
  const gates: string[] = [];
  const list = Object.values(agents);
  for (const t of unlocks) {
    if (t.kind === 'GATE') {
      gates.push(t.title);
      continue;
    }
    const agent = (t.assigned_agent_id ? agents[t.assigned_agent_id] : undefined) ?? list.find((a) => a.role === t.assigned_role);
    const key = agent?.id ?? `role:${t.assigned_role}`;
    let g = groups.find((x) => x.key === key);
    if (!g) {
      g = { key, name: agent?.name ?? humanize(t.assigned_role), tint: agent?.avatar_tint ?? null, tasks: [] };
      groups.push(g);
    }
    g.tasks.push(t);
  }
  return { groups, gates };
}

/** "TSK-106 Schema · 108 Auth · 109 Workspaces". */
export function unlockTaskLine(tasks: readonly Pick<Task, 'key' | 'seq' | 'title'>[]): string {
  return tasks.map((t, i) => `${i === 0 ? t.key : t.seq} ${t.title}`).join(' · ');
}
