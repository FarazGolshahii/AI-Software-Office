// Your desk (Kickoff artboard, plan P2.6): the projects list, the plan preview built from the
// team that will work on it, and the brief form's checks. Pure functions only.

import { parseMoney } from '../../components/ui/Field';
import { listJoin, money } from '../../lib/format';
import type { GateSettings, ProjectStatus, ProjectSummary } from '../../protocol';

export const CAP_PRESETS: readonly number[] = [2, 5, 10, 25];

/** Kickoff's defaults: only the blueprint gate is on. */
export const DEFAULT_GATES: Readonly<GateSettings> = { after_requirements: false, after_blueprint: true, before_delivery: false };

export const GATE_KEYS = ['after_requirements', 'after_blueprint', 'before_delivery'] as const;
export type GateKey = (typeof GATE_KEYS)[number];

// ---- Who does what -----------------------------------------------------------------------------

/** The first person seated in each of the roles the plan talks about. */
export interface Cast {
  pm: string | null;
  architect: string | null;
  designer: string | null;
  frontend: string | null;
  backend: string | null;
  qa: string | null;
  sm: string | null;
}

const CAST_ROLES: Record<keyof Cast, string> = {
  pm: 'PM_ANALYST',
  architect: 'ARCHITECT',
  designer: 'UI_DESIGNER',
  frontend: 'FRONTEND_DEV',
  backend: 'BACKEND_DEV',
  qa: 'QA_TESTER',
  sm: 'SCRUM_MASTER',
};

export function castOf(crew: readonly { name: string; role: string }[]): Cast {
  const pick = (role: string) => crew.find((m) => m.role === role)?.name ?? null;
  return Object.fromEntries(Object.entries(CAST_ROLES).map(([k, role]) => [k, pick(role)])) as unknown as Cast;
}

export interface PlanStep {
  n: number;
  text: string;
  /** A gate stops here for your approval. */
  gate: boolean;
}

/** "What happens next", in the team's own names; gate steps end with "Then you approve." */
export function planSteps(c: Cast, gates: GateSettings): PlanStep[] {
  const design = [c.architect, c.designer].filter((n): n is string => !!n);
  const build = [c.frontend, c.backend].filter((n): n is string => !!n);
  const designText =
    design.length === 2
      ? `${design[0]} and ${design[1]} design the architecture and UI side by side.`
      : design.length === 1
        ? `${design[0]} designs the architecture and UI.`
        : 'The team settles the architecture and UI.';
  const buildHead = build.length >= 2 ? `${listJoin(build)} build in parallel` : build.length === 1 ? `${build[0]} builds it` : 'The team builds it';
  const steps: [string, boolean][] = [
    [`${c.pm ?? 'The analyst'} drafts the PRD and user stories.`, gates.after_requirements],
    [designText, gates.after_blueprint],
    [c.qa ? `${buildHead}; ${c.qa} tests every handoff.` : `${buildHead} and tests every handoff.`, false],
    ['Bugs go straight back to whoever wrote them.', gates.before_delivery],
    [c.sm ? `${c.sm} reports the result, the cost and what is left.` : 'You get the result, the cost and what is left.', false],
  ];
  return steps.map(([text, gate], i) => ({ n: i + 1, text: gate ? `${text} Then you approve.` : text, gate }));
}

export function briefHint(c: Cast): string {
  return `${c.pm ?? 'The analyst'} turns this into a PRD and asks you questions if anything is unclear.`;
}

export function warnLine(c: Cast, warnFraction = 0.8): string {
  const pct = Math.round(warnFraction * 100);
  return `${c.sm ?? 'The Scrum Master'} warns you at ${pct}%. At 100% every agent pauses at its next step until you raise the cap.`;
}

/** The line under the gates, from the two "ask me" policy switches. */
export function askNote(ask: { install: boolean; del: boolean } | null): string {
  if (!ask || (ask.install && ask.del)) return 'Package installs and deleting folders always wait for you.';
  if (ask.install) return 'Package installs always wait for you; deleting folders does not.';
  if (ask.del) return 'Deleting folders always waits for you; package installs do not.';
  return 'Package installs and deleting folders run without asking you.';
}

export function gateText(key: GateKey, c: Cast): { title: string; desc: string } {
  switch (key) {
    case 'after_requirements':
      return { title: 'After requirements', desc: `Review ${c.pm ? `${c.pm}’s` : 'the'} PRD before anyone designs.` };
    case 'after_blueprint':
      return { title: 'After the blueprint', desc: 'Approve architecture and UI before any code is written.' };
    case 'before_delivery':
      return { title: 'Before delivery', desc: 'Look at the QA-approved build before it is marked done.' };
  }
}

// ---- Projects list -----------------------------------------------------------------------------

export type ProjectGlyph = 'new' | 'building' | 'paused' | 'delivered' | 'archived';

export function projectGlyph(status: ProjectStatus): ProjectGlyph {
  switch (status) {
    case 'DRAFT':
      return 'new';
    case 'ACTIVE':
      return 'building';
    case 'PAUSED':
      return 'paused';
    case 'COMPLETED':
      return 'delivered';
    case 'ARCHIVED':
      return 'archived';
  }
}

/** "Building · $1.42 of $5.00", "Delivered · $2.85", "Draft", "Archived". */
export function projectSub(p: Pick<ProjectSummary, 'status' | 'spent_usd' | 'budget_limit_usd'>): string {
  switch (p.status) {
    case 'DRAFT':
      return 'Draft';
    case 'ACTIVE':
      return `Building · ${money(p.spent_usd)} of ${money(p.budget_limit_usd)}`;
    case 'PAUSED':
      return `Paused · ${money(p.spent_usd)} of ${money(p.budget_limit_usd)}`;
    case 'COMPLETED':
      return `Delivered · ${money(p.spent_usd)}`;
    case 'ARCHIVED':
      return 'Archived';
  }
}

/** Where opening a project lands; null for archived projects (not openable here). */
export function projectTarget(p: Pick<ProjectSummary, 'id' | 'status'>): string | null {
  switch (p.status) {
    case 'DRAFT':
      return '/desk';
    case 'ACTIVE':
    case 'PAUSED':
      return '/office';
    case 'COMPLETED':
      return `/projects/${encodeURIComponent(p.id)}/delivered`;
    case 'ARCHIVED':
      return null;
  }
}

const RANK: Record<ProjectStatus, number> = { DRAFT: 0, ACTIVE: 1, PAUSED: 1, COMPLETED: 2, ARCHIVED: 3 };

/** Drafts, then running work, then delivered, then archived; newest first within each. */
export function sortProjects<T extends Pick<ProjectSummary, 'status' | 'updated_at'>>(list: readonly T[]): T[] {
  return [...list].sort((a, b) => RANK[a.status] - RANK[b.status] || b.updated_at - a.updated_at);
}

// ---- The brief form ----------------------------------------------------------------------------

export function nameError(name: string): string | null {
  return name.trim() ? null : 'Give the project a name.';
}

export function briefError(brief: string): string | null {
  return brief.trim() ? null : 'Write a brief so the office knows what to build.';
}

export function capError(text: string): string | null {
  if (!text.trim()) return 'Enter a budget cap.';
  const v = parseMoney(text);
  if (Number.isNaN(v)) return 'Use dollars and cents, like 5.00.';
  if (v <= 0) return 'The cap must be more than $0.';
  return null;
}

export function dailyError(text: string): string | null {
  if (!text.trim()) return 'Enter a daily cap, or turn it off.';
  const v = parseMoney(text);
  if (Number.isNaN(v)) return 'Use dollars and cents, like 2.00.';
  if (v <= 0) return 'The daily cap must be more than $0.';
  return null;
}

/** A daily cap to suggest when the box is ticked: half the project cap, whole dollars. */
export function defaultDaily(cap: number): number {
  return Number.isFinite(cap) && cap > 0 ? Math.max(1, Math.round(cap / 2)) : 1;
}

export function capText(v: number): string {
  return Number.isFinite(v) ? v.toFixed(2) : '';
}

/** Reference files the engine can read as text (it skips anything else). */
export const REFERENCE_EXTENSIONS: readonly string[] = ['md', 'markdown', 'txt', 'json', 'yaml', 'yml', 'csv', 'html', 'css', 'sql', 'ts', 'tsx', 'js', 'jsx', 'py', 'rs', 'go', 'java', 'toml', 'xml'];

export function isReferenceFile(name: string): boolean {
  const ext = name.includes('.') ? name.slice(name.lastIndexOf('.') + 1).toLowerCase() : '';
  return REFERENCE_EXTENSIONS.includes(ext);
}

export function fileName(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}
