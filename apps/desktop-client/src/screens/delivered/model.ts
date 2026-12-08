// Project delivered (Complete artboard, plan P2.20): the four business KPIs, what was delivered
// grouped by folder, cost by employee and "How it went". Pure functions only.

import { clock, duration, listJoin, money, plural } from '../../lib/format';
import type { AgentSpend, DeliveredFile, DeliveryReport, TimelineEntry } from '../../protocol';

export interface Kpi {
  label: string;
  value: string;
  unit: string;
  note: string;
  /** 0–1 for the budget meter, when the tile has one. */
  meter: number | null;
}

type ReportKpiInput = Pick<DeliveryReport, 'total_cost_usd' | 'first_build_ms' | 'tasks_done' | 'tasks_total' | 'tasks_without_you' | 'stepped_in' | 'user_stories'> & {
  project: Pick<DeliveryReport['project'], 'budget_limit_usd' | 'started_at' | 'created_at'>;
};

export function deliveryKpis(r: ReportKpiInput): Kpi[] {
  const cap = r.project.budget_limit_usd;
  const left = cap - r.total_cost_usd;
  const started = r.project.started_at ?? r.project.created_at;
  const stepped = Math.max(0, r.tasks_done - r.tasks_without_you);
  return [
    {
      label: 'Total cost',
      value: money(r.total_cost_usd),
      unit: `of ${money(cap)}`,
      note: left > 0.005 ? `${money(left)} left unspent` : left < -0.005 ? `${money(-left)} over the cap` : 'The whole budget, to the cent',
      meter: cap > 0 ? Math.min(1, Math.max(0, r.total_cost_usd / cap)) : null,
    },
    r.first_build_ms === null
      ? { label: 'First working build', value: '—', unit: '', note: 'No build task passed QA.', meter: null }
      : {
          label: 'First working build',
          value: duration(r.first_build_ms),
          unit: 'from your brief',
          note: `QA approved the first build at ${clock(started + r.first_build_ms)}`,
          meter: null,
        },
    {
      label: 'Done without your help',
      value: String(r.tasks_without_you),
      unit: `of ${plural(r.tasks_done, 'task')}`,
      note: stepped === 0 ? 'You never had to step in' : `You stepped in on ${steppedIn(r.stepped_in, stepped)}`,
      meter: null,
    },
    {
      label: 'Cost per user story',
      value: r.user_stories > 0 ? money(r.total_cost_usd / r.user_stories) : '—',
      unit: r.user_stories > 0 ? 'average' : '',
      note: r.user_stories > 0 ? `${plural(r.user_stories, 'story', 'stories')} in the PRD` : 'The PRD named no user stories.',
      meter: null,
    },
  ];
}

/** "TSK-108 and TSK-111", as the artboard names them; a count once the list gets long. */
function steppedIn(keys: readonly string[], count: number): string {
  if (keys.length === 0) return plural(count, 'task');
  if (keys.length <= 3) return listJoin(keys);
  return `${keys.slice(0, 2).join(', ')} and ${plural(keys.length - 2, 'more task')}`;
}

// ---- What you got ------------------------------------------------------------------------------

export interface OutputGroup {
  path: string;
  files: number;
  added: number;
  removed: number;
  /** One line under the path. */
  desc: string;
}

const KNOWN: Record<string, string> = {
  'README.md': 'How to set up and run it',
  'docs/DECISION_LOG.md': 'Every decision you made, with times',
};

/** `src/web`, `tests`, `README.md`: the folder a file belongs to on the "What you got" grid. */
export function outputKey(path: string): string {
  if (KNOWN[path]) return path;
  const parts = path.split('/');
  if (parts.length === 1) return path;
  if ((parts[0] === 'src' || parts[0] === 'apps' || parts[0] === 'packages') && parts.length > 2) return `${parts[0]}/${parts[1]}`;
  return parts[0];
}

export function outputGroups(files: readonly DeliveredFile[]): OutputGroup[] {
  const map = new Map<string, { files: number; added: number; removed: number; created: number; deleted: number }>();
  for (const f of files) {
    const k = outputKey(f.path);
    const g = map.get(k) ?? { files: 0, added: 0, removed: 0, created: 0, deleted: 0 };
    g.files += 1;
    g.added += f.added;
    g.removed += f.removed;
    if (f.action === 'CREATED') g.created += 1;
    if (f.action === 'DELETED') g.deleted += 1;
    map.set(k, g);
  }
  const out = [...map.entries()].map(([path, g]) => {
    const what =
      KNOWN[path] ??
      (g.files === 1
        ? g.created
          ? 'New file'
          : g.deleted
            ? 'Deleted'
            : 'Changed'
        : g.created === g.files
          ? `${g.files} new files`
          : `${plural(g.files, 'file')}, ${g.created} new`);
    return { path, files: g.files, added: g.added, removed: g.removed, desc: `${what} · +${g.added} −${g.removed}` };
  });
  // Folders by size, then single files; the known files last, as on the artboard.
  const rank = (g: OutputGroup) => (KNOWN[g.path] ? 2 : g.files > 1 || !g.path.includes('.') ? 0 : 1);
  return out.sort((a, b) => rank(a) - rank(b) || b.added + b.removed - (a.added + a.removed) || a.path.localeCompare(b.path));
}

// ---- Cost and timeline -------------------------------------------------------------------------

export interface CostRow {
  agentId: string;
  name: string;
  cost: string;
  /** Bar width, 0–100, relative to the biggest spender. */
  width: number;
}

export function costRows(byAgent: readonly AgentSpend[], names: Readonly<Record<string, { name: string }>>): CostRow[] {
  const rows = [...byAgent].filter((a) => a.spent_usd > 0).sort((a, b) => b.spent_usd - a.spent_usd);
  const max = rows[0]?.spent_usd ?? 0;
  return rows.map((a) => ({
    agentId: a.agent_id,
    name: names[a.agent_id]?.name ?? 'Former employee',
    cost: money(a.spent_usd),
    width: max > 0 ? Math.max(2, Math.round((a.spent_usd / max) * 1000) / 10) : 0,
  }));
}

export type TimelineTone = 'step' | 'gate' | 'rework' | 'done';

export interface TimelineRow {
  time: string;
  title: string;
  desc: string;
  tone: TimelineTone;
}

/** "How it went": the engine's labels as a title and a sentence. */
export function timelineRows(entries: readonly TimelineEntry[], cap: number): TimelineRow[] {
  return entries.map((e) => {
    const time = clock(e.at);
    switch (e.kind) {
      case 'START':
        return { time, title: 'Brief', desc: `You started the project with a ${money(cap)} cap.`, tone: 'step' };
      case 'GATE':
        return { time, title: 'Your gate', desc: `${e.label.replace(/ approved$/, '')}: approved by you.`, tone: 'gate' };
      case 'PHASE':
        return { time, title: e.label.replace(/ done$/, ''), desc: e.detail || 'Every task in this phase is done.', tone: 'step' };
      case 'REWORK':
        return { time, title: 'Rework', desc: `${e.label}.`, tone: 'rework' };
      case 'DELIVERED':
        return { time, title: 'Delivered', desc: 'The last task passed and the project closed.', tone: 'done' };
      default:
        return { time, title: e.label, desc: '', tone: 'step' };
    }
  });
}

export function heroLine(r: Pick<DeliveryReport, 'tasks_done' | 'tasks_total'>, qa: string | null): string {
  const tasks =
    r.tasks_total === 1 && r.tasks_done === 1
      ? 'The one task is done'
      : r.tasks_done === r.tasks_total
        ? `All ${plural(r.tasks_total, 'task')} are done`
        : `${r.tasks_done} of ${plural(r.tasks_total, 'task')} are done`;
  return qa ? `${tasks} and ${qa}’s final run passed.` : `${tasks}.`;
}

export function mergeCommand(branch: string): string {
  return `git merge --no-ff ${branch}`;
}
