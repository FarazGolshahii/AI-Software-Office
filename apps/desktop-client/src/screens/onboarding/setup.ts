// First-run setup (plan P2.5) shared by Onboarding, Your desk (Kickoff) and the home redirect:
// the choices kept between them, the team seat previews, the workspace check list and the two
// "ask me" policy switches. Pure functions plus a small localStorage record.

import { formatMb, humanize, listJoin, plural } from '../../lib/format';
import type { AgentBlueprint, CommandPolicyRule, PolicyRuleInput, Project, ProjectSummary, Provider, RoleTemplate, TeamTemplate, WorkspaceCheck } from '../../protocol';

// ---- What onboarding hands to the desk -------------------------------------------------------

export interface ImportedPreset {
  name: string;
  /** A file path the daemon can read (desktop app). */
  path: string | null;
  /** The file's text (dev browser, where there is no path). */
  json: string | null;
}

export interface SetupChoices {
  workspace: string | null;
  /** A team template key (`full-stack`, `core-five`, `scrum-only`, …) or `import`. */
  team: string;
  preset: ImportedPreset | null;
  budget: number;
}

export const SETUP_KEY = 'office.setup';
export const ONBOARDED_KEY = 'office.onboarded';
export const DEFAULT_SETUP: SetupChoices = { workspace: null, team: 'full-stack', preset: null, budget: 10 };

function storage(): Storage | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
}

export function loadSetup(): SetupChoices {
  try {
    const raw = storage()?.getItem(SETUP_KEY);
    if (!raw) return { ...DEFAULT_SETUP };
    const v = JSON.parse(raw) as Partial<SetupChoices>;
    return {
      workspace: typeof v.workspace === 'string' && v.workspace ? v.workspace : null,
      team: typeof v.team === 'string' && v.team ? v.team : DEFAULT_SETUP.team,
      preset: v.preset && typeof v.preset.name === 'string' ? v.preset : null,
      budget: typeof v.budget === 'number' && v.budget > 0 ? v.budget : DEFAULT_SETUP.budget,
    };
  } catch {
    return { ...DEFAULT_SETUP };
  }
}

export function saveSetup(s: SetupChoices): void {
  try {
    storage()?.setItem(SETUP_KEY, JSON.stringify(s));
  } catch {
    /* storage full or blocked: the desk falls back to defaults */
  }
}

export function isOnboarded(): boolean {
  return storage()?.getItem(ONBOARDED_KEY) === '1';
}

export function markOnboarded(): void {
  try {
    storage()?.setItem(ONBOARDED_KEY, '1');
  } catch {
    /* ignore */
  }
}

/** Where `/` goes: setup on first run, the desk without a live project, else the floor. */
export function homeTarget(
  d: { providers: Readonly<Record<string, Pick<Provider, 'status'>>>; projects: readonly Pick<ProjectSummary, 'id'>[]; project: Pick<Project, 'id' | 'status'> | null },
  onboarded: boolean,
): string {
  const reachable = Object.values(d.providers).some((p) => p.status === 'CONNECTED' || p.status === 'FOUND');
  if (!onboarded && (!reachable || !d.projects.length)) return '/onboarding';
  const p = d.project;
  if (!p || p.status === 'DRAFT' || p.status === 'ARCHIVED') return '/desk';
  if (p.status === 'COMPLETED') return `/projects/${encodeURIComponent(p.id)}/delivered`;
  return '/office';
}

// ---- Teams -------------------------------------------------------------------------------------

export interface Seat {
  role: string;
  name: string;
  title: string;
  short: string;
  tint: string;
  model: string;
}

const SHORT: Record<string, string> = {
  PM_ANALYST: 'Analyst',
  ARCHITECT: 'Architect',
  UI_DESIGNER: 'UI/UX Designer',
  FRONTEND_DEV: 'Frontend',
  BACKEND_DEV: 'Backend',
  QA_TESTER: 'QA Tester',
  SCRUM_MASTER: 'Scrum Master',
  SECURITY_AUDITOR: 'Security',
  TECH_WRITER: 'Tech Writer',
  DEVOPS: 'DevOps',
  PERF_OPTIMIZER: 'Performance',
};

export function shortRoleKey(role: string, title = ''): string {
  return SHORT[role] ?? (title || humanize(role));
}

function seatOf(b: Pick<AgentBlueprint, 'role_key' | 'name' | 'title' | 'avatar_config' | 'llm_config'>): Seat {
  return {
    role: b.role_key,
    name: b.name,
    title: b.title,
    short: shortRoleKey(b.role_key, b.title),
    tint: b.avatar_config.badge_color,
    model: b.llm_config.primary_model,
  };
}

/** Who a template seats, from the role templates (name, tint, model). */
export function teamSeats(team: Pick<TeamTemplate, 'roles'> | null, roles: readonly RoleTemplate[]): Seat[] {
  if (!team) return [];
  return team.roles.map((key) => {
    const t = roles.find((r) => r.key === key);
    return t ? seatOf(t.blueprint) : { role: key, name: shortRoleKey(key), title: shortRoleKey(key), short: shortRoleKey(key), tint: '#E6E2DA', model: '' };
  });
}

/** Seats of an exported team preset (`.office-team.json`); null when the file is not one. */
export function presetSeats(json: string): { name: string; seats: Seat[] } | null {
  try {
    const v = JSON.parse(json) as { name?: unknown; members?: unknown };
    if (!Array.isArray(v.members)) return null;
    const seats = (v.members as AgentBlueprint[]).filter((m) => m && typeof m.name === 'string' && typeof m.role_key === 'string' && m.avatar_config && m.llm_config).map(seatOf);
    if (!seats.length) return null;
    return { name: typeof v.name === 'string' ? v.name : 'Imported team', seats };
  } catch {
    return null;
  }
}

/** A preset without its Scrum Master, for importing into a project that already has one. */
export function presetWithoutScrumMaster(json: string): string {
  const v = JSON.parse(json) as { members?: AgentBlueprint[] };
  return JSON.stringify({ ...v, members: (v.members ?? []).filter((m) => m.role_key !== 'SCRUM_MASTER') });
}

/** "Analyst, Architect, Frontend, Backend and QA Tester, run by the Scrum Master." */
export function teamBlurb(team: Pick<TeamTemplate, 'roles'>): string {
  const others = team.roles.filter((r) => r !== 'SCRUM_MASTER').map((r) => shortRoleKey(r));
  const sm = team.roles.includes('SCRUM_MASTER');
  if (!others.length) return sm ? 'Hire every role yourself, with your own prompts.' : 'An empty office.';
  return `${listJoin(others)}${sm ? ', run by the Scrum Master' : ''}.`;
}

export function seatCount(n: number): string {
  return plural(n, 'seat');
}

// ---- Workspace ---------------------------------------------------------------------------------

export type CheckTone = 'ok' | 'warn' | 'error';

export interface CheckLine {
  id: string;
  tone: CheckTone;
  title: string;
  desc: string;
}

export const LOW_DISK_MB = 500;
const COMFORT_MB = 2048;

/** The check list under the chosen folder (Onboarding step 2). Errors block, warnings inform. */
export function workspaceChecks(c: WorkspaceCheck, slug = 'your-project'): CheckLine[] {
  if (!c.exists || !c.is_dir) {
    return [{ id: 'exists', tone: 'error', title: 'That folder does not exist', desc: 'Choose a folder that is already on this computer.' }];
  }
  const out: CheckLine[] = [];
  if (c.used_by) out.push({ id: 'used', tone: 'error', title: 'Another project works here', desc: `${c.used_by} already uses this folder. Give each project its own.` });
  if (!c.writable) out.push({ id: 'write', tone: 'error', title: 'The office cannot write here', desc: 'Pick a folder your user account can change.' });
  if (c.is_repo && c.has_commits) {
    out.push({ id: 'git', tone: 'ok', title: 'Git repository found', desc: 'Your history stays intact. Every change can be rolled back in one click.' });
  } else if (c.is_repo) {
    out.push({ id: 'git', tone: 'error', title: 'The repository has no commits yet', desc: 'Commit once so the office has a starting point to branch from, then check again.' });
  } else {
    out.push({ id: 'git', tone: 'warn', title: 'Not a Git repository yet', desc: 'Initialize Git here now, or the office does it when the project starts.' });
  }
  out.push({
    id: 'main',
    tone: 'ok',
    title: c.branch ? `Agents never touch ${c.branch}` : 'Agents never touch your branches',
    desc: `They work on ai-office/${slug} and one short branch per task. You merge when you choose.`,
  });
  out.push({ id: 'secrets', tone: 'ok', title: 'Secrets are invisible', desc: '.env files, keys, certificates, .git/config and the office’s own database are hidden from every agent.' });
  if (c.free_mb !== null) {
    if (c.free_mb < LOW_DISK_MB) out.push({ id: 'disk', tone: 'error', title: 'Not enough free disk space', desc: `${formatMb(c.free_mb)} free. Agents need at least ${formatMb(LOW_DISK_MB)} to work safely.` });
    else if (c.free_mb < COMFORT_MB) out.push({ id: 'disk', tone: 'warn', title: 'Disk space is getting low', desc: `${formatMb(c.free_mb)} free. Agents pause on their own below ${formatMb(LOW_DISK_MB)}.` });
    else out.push({ id: 'disk', tone: 'ok', title: 'Enough free disk space', desc: `${formatMb(c.free_mb)} free. Agents pause on their own if space runs low, before anything can fail mid-write.` });
  }
  if (c.entries === 0) out.push({ id: 'empty', tone: 'ok', title: 'An empty folder', desc: 'The team starts from scratch here.' });
  return out;
}

export function canUseWorkspace(c: WorkspaceCheck | null): boolean {
  return !!c && !workspaceChecks(c).some((l) => l.tone === 'error');
}

/** `~/Projects/task-saas` style: the folder's last two parts. */
export function folderLabel(path: string): string {
  const parts = path.replace(/[\\/]+$/, '').split(/[\\/]/);
  return parts.length > 2 ? `…/${parts.slice(-2).join('/')}` : path;
}

/** `task-saas` from a folder, for the integration branch preview. */
export function slugOf(text: string): string {
  return (
    text
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 40) || 'project'
  );
}

// ---- The two "ask me" switches -----------------------------------------------------------------

const INSTALL = [/^npm (install|i|add)\b/, /^pnpm add\b/, /^yarn add\b/, /^cargo (add|install)\b/, /^pip3? install\b/, /^gem install\b/, /^go get\b/];
const DELETE = [/^rm -(rf|fr|r)\b/, /^rmdir\b/, /^del \/s\b/i, /^Remove-Item\b/i];

export const DEFAULT_ASK_INSTALL: readonly string[] = ['npm install <pkg>', 'cargo add <crate>', 'pip install <pkg>'];
export const DEFAULT_ASK_DELETE: readonly string[] = ['rm -rf <dir>'];

const isInstall = (p: string) => INSTALL.some((r) => r.test(p.trim()));
const isDelete = (p: string) => DELETE.some((r) => r.test(p.trim()));

/** Whether the policy asks before installs and before deleting folders today. */
export function askState(rules: readonly CommandPolicyRule[]): { install: boolean; del: boolean } {
  const ask = rules.filter((r) => r.tier === 'ASK');
  return { install: ask.some((r) => isInstall(r.pattern)), del: ask.some((r) => isDelete(r.pattern)) };
}

/** The policy edits that make the rules match the two switches. */
export function askChanges(rules: readonly CommandPolicyRule[], install: boolean, del: boolean): { add: PolicyRuleInput[]; remove: number[] } {
  const add: PolicyRuleInput[] = [];
  const remove: number[] = [];
  const apply = (want: boolean, test: (p: string) => boolean, defaults: readonly string[]) => {
    const asking = rules.filter((r) => r.tier === 'ASK' && test(r.pattern));
    if (want && !asking.length) {
      for (const p of defaults) {
        const allowed = rules.find((r) => r.tier === 'ALLOW' && r.pattern === p && !r.locked);
        if (allowed) remove.push(allowed.id);
        add.push({ tier: 'ASK', pattern: p });
      }
    }
    if (!want) {
      for (const r of asking) {
        if (r.locked) continue;
        remove.push(r.id);
        if (!rules.some((x) => x.tier === 'ALLOW' && x.pattern === r.pattern)) add.push({ tier: 'ALLOW', pattern: r.pattern });
      }
    }
  };
  apply(install, isInstall, DEFAULT_ASK_INSTALL);
  apply(del, isDelete, DEFAULT_ASK_DELETE);
  return { add, remove };
}
