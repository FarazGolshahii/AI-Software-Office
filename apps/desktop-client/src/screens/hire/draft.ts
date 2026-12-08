// Hire wizard model (plan P2.14): the blueprint being drafted and the pure rules around it —
// tiers, tools, folder access, routing helpers, the summary and the local draft.

import type { Agent, AgentBlueprint, Capabilities, HandsOffTo, ModelPrice, Provider, RoleTemplate } from '../../protocol';

export const STEP_LABELS = ['Identity & desk', 'Prompt & duties', 'Collaboration & routing', 'Model & cost', 'Tools & permissions'] as const;

/** The eight identity tints (DS); navy is the Scrum Master's alone. */
export const TINTS: readonly { name: string; hex: string }[] = [
  { name: 'Rose', hex: '#F6DADF' },
  { name: 'Sky', hex: '#DDE7FB' },
  { name: 'Teal', hex: '#D8EEF1' },
  { name: 'Sage', hex: '#E3EAD6' },
  { name: 'Sand', hex: '#F6E4CF' },
  { name: 'Lavender', hex: '#E6E0FA' },
  { name: 'Pink', hex: '#FADFEA' },
  { name: 'Stone', hex: '#E9E4D8' },
];
export const SCRUM_TINT = '#26304D';

export const GROUPS = [
  'Engineering / Security',
  'Engineering / Frontend',
  'Engineering / Backend',
  'Product',
  'Design',
  'Quality',
  'Operations',
  'Docs',
] as const;

/** Names offered for new hires, in order (the first one nobody uses wins). */
export const NAME_POOL = ['Sara', 'Lena', 'Theo', 'Nina', 'Arun', 'Iris', 'Jonas', 'Maya', 'Felix', 'Zoe', 'Leo', 'Ines', 'Hugo', 'Ada'];

/** Capitals, digits and `_`, starting with a capital, at most 40 (blueprint.rs `valid_role_key`). */
export function validRoleKey(key: string): boolean {
  return /^[A-Z][A-Z0-9_]{0,39}$/.test(key);
}

/** `Security & Auth Lead` → `SECURITY_AUTH_LEAD`. */
export function roleKeyFrom(text: string): string {
  const k = text
    .normalize('NFKD')
    .replace(/[^A-Za-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .toUpperCase()
    .slice(0, 40);
  return /^[A-Z]/.test(k) ? k : k ? `R_${k}`.slice(0, 40) : '';
}

export function freeName(taken: readonly string[], preferred?: string): string {
  const used = new Set(taken.map((n) => n.toLowerCase()));
  if (preferred && !used.has(preferred.toLowerCase())) return preferred;
  const pick = NAME_POOL.find((n) => !used.has(n.toLowerCase()));
  if (pick) return pick;
  const base = preferred || 'Agent';
  let i = 2;
  while (used.has(`${base} ${i}`.toLowerCase())) i++;
  return `${base} ${i}`;
}

export function blankBlueprint(): AgentBlueprint {
  return {
    name: '',
    role_key: '',
    title: '',
    category_tag: null,
    avatar_config: { sprite_id: 'char_short_01', badge_color: '#DDE7FB', desk_slot: null, look: null },
    llm_config: {
      primary_model: 'deepseek/deepseek-v4-pro',
      fallback_model: 'google/gemini-flash-lite',
      temperature: 0.3,
      max_tokens_per_turn: 8192,
      task_spend_cap_usd: null,
      cache_prompts: true,
    },
    user_authored_prompt: { mission_and_persona: '', step_by_step_duties: '', constraints_and_rules: '' },
    collaboration_topology: {
      receives_from: [{ source_role: 'USER_DIRECT', trigger: 'MANUAL_ASSIGN' }],
      collaborates_with: [],
      hands_off_to: [],
    },
    capabilities_and_sandbox: {
      allowed_tools: ['fs_read'],
      writable_paths: [],
      read_only_paths: ['**'],
      can_spawn_subtasks: false,
      auto_accept_from_queue: true,
      allow_package_network: false,
    },
  };
}

export function cloneBlueprint(b: AgentBlueprint): AgentBlueprint {
  return JSON.parse(JSON.stringify(b)) as AgentBlueprint;
}

/** A template's blueprint for a new desk: a free name, no fixed seat, never navy. */
export function fromTemplate(t: RoleTemplate, takenNames: readonly string[]): AgentBlueprint {
  const b = cloneBlueprint(t.blueprint);
  b.name = freeName(takenNames, b.name);
  b.avatar_config.desk_slot = null;
  if (b.avatar_config.badge_color.toUpperCase() === SCRUM_TINT) b.avatar_config.badge_color = TINTS[1].hex;
  return b;
}

// ---------------------------------------------------------------------------- tiers (step 4)

export interface Tier {
  id: 'high' | 'balanced' | 'fast' | 'local';
  name: string;
  cost: string;
  desc: string;
  primary: string;
  fallback: string | null;
}

export const TIERS: readonly Tier[] = [
  {
    id: 'high',
    name: 'High reasoning',
    cost: '$$$',
    desc: 'For roles that judge work: architects, analysts, auditors.',
    primary: 'anthropic/claude-sonnet-5',
    fallback: 'deepseek/deepseek-v4-pro',
  },
  {
    id: 'balanced',
    name: 'Balanced',
    cost: '$$',
    desc: 'Strong code for a fraction of the cost.',
    primary: 'deepseek/deepseek-v4-pro',
    fallback: 'google/gemini-flash-lite',
  },
  {
    id: 'fast',
    name: 'Fast',
    cost: '$',
    desc: 'Routine tests, summaries and triage.',
    primary: 'google/gemini-flash-lite',
    fallback: 'deepseek/deepseek-v4-pro',
  },
  {
    id: 'local',
    name: 'Local',
    cost: 'Free',
    desc: 'Private and offline; slower, with a smaller context.',
    primary: 'ollama/',
    fallback: null,
  },
];

/** Models on this machine (Ollama tags), as `ollama/<tag>`. */
export function localModels(providers: readonly Provider[]): string[] {
  return providers
    .filter((p) => p.kind === 'OLLAMA' && (p.status === 'CONNECTED' || p.status === 'FOUND'))
    .flatMap((p) => p.models.map((m) => (m.startsWith('ollama/') ? m : `ollama/${m}`)));
}

/** The tier whose primary model the blueprint uses, if any. */
export function tierOf(primary: string): Tier['id'] | null {
  if (primary.startsWith('ollama/')) return 'local';
  return TIERS.find((t) => t.primary === primary)?.id ?? null;
}

/** Every model the selects offer: priced models, models providers reported, and the current ones. */
export function modelOptions(prices: readonly ModelPrice[], providers: readonly Provider[], current: readonly (string | null)[]): string[] {
  const out: string[] = [];
  const add = (m: string | null | undefined) => {
    if (m && !out.includes(m)) out.push(m);
  };
  prices.forEach((p) => add(p.model_id));
  TIERS.forEach((t) => t.id !== 'local' && add(t.primary));
  localModels(providers).forEach(add);
  providers
    .filter((p) => p.kind !== 'OLLAMA')
    .forEach((p) => p.models.forEach((m) => add(m.includes('/') ? m : `${p.kind.toLowerCase()}/${m}`)));
  current.forEach(add);
  return out;
}

export function temperatureWord(t: number): 'focused' | 'balanced' | 'creative' {
  return t <= 0.3 ? 'focused' : t <= 0.7 ? 'balanced' : 'creative';
}

// ---------------------------------------------------------------------------- tools (step 5)

export interface ToolInfo {
  id: string;
  name: string;
  desc: string;
  /** Not wired in the engine yet (Phase 4). */
  later?: boolean;
}

export const TOOLS: readonly ToolInfo[] = [
  { id: 'fs_read', name: 'Read files', desc: 'Inside the workspace only.' },
  { id: 'fs_write', name: 'Write files', desc: 'Only where the table below allows.' },
  { id: 'ast_search', name: 'Code search', desc: 'Functions, classes and symbols.' },
  { id: 'git_diff', name: 'Git diff', desc: 'See what changed on the task branch.' },
  { id: 'terminal_test', name: 'Run tests', desc: 'In the sandbox, under the command policy.' },
  { id: 'browser_preview', name: 'Browser preview', desc: 'Open the running app and take screenshots.', later: true },
  { id: 'wiki_write', name: 'Write to the library', desc: 'Add or update shared docs.' },
];

/** The tool cards that are on (`fs_rw` shows as read and write). */
export function toolsOn(caps: Capabilities): Set<string> {
  const on = new Set(caps.allowed_tools);
  if (on.has('fs_rw')) {
    on.add('fs_read');
    on.add('fs_write');
  }
  if (on.has('read_only_all')) on.add('fs_read');
  return on;
}

/** Flips a tool card, keeping capability names the engine knows. */
export function setTool(caps: Capabilities, id: string, value: boolean): string[] {
  const on = toolsOn(caps);
  if (value) on.add(id);
  else on.delete(id);
  // Writing implies reading.
  if (id === 'fs_write' && value) on.add('fs_read');
  if (id === 'fs_read' && !value) on.delete('fs_write');
  const hadRw = caps.allowed_tools.includes('fs_rw');
  const out: string[] = [];
  for (const t of caps.allowed_tools) {
    if (t === 'fs_rw' || t === 'fs_read' || t === 'fs_write' || t === 'read_only_all') continue;
    if (on.has(t)) out.push(t);
    on.delete(t);
  }
  if (on.has('fs_read') && on.has('fs_write') && hadRw) out.unshift('fs_rw');
  else {
    if (on.has('fs_write')) out.unshift('fs_write');
    if (on.has('fs_read')) out.unshift('fs_read');
  }
  on.delete('fs_read');
  on.delete('fs_write');
  for (const t of on) out.push(t);
  return out;
}

export type Access = 'none' | 'read' | 'rw';
export interface AccessRow {
  path: string;
  access: Access;
}

/** Paths an agent never sees (security spec §4), shown locked in step 5. */
export const ALWAYS_HIDDEN = ['.env*', '*.pem', '*.key', '.git/config', '.virtual-office/**'];

/** The folder-access table from the capabilities; `**` is the "Everything else" row. */
export function accessRows(caps: Capabilities): AccessRow[] {
  const rows: AccessRow[] = [];
  for (const p of caps.writable_paths) if (p !== '**') rows.push({ path: p, access: 'rw' });
  for (const p of caps.read_only_paths) if (p !== '**' && !rows.some((r) => r.path === p)) rows.push({ path: p, access: 'read' });
  const rest: Access = caps.writable_paths.includes('**') ? 'rw' : caps.read_only_paths.includes('**') ? 'read' : 'none';
  rows.push({ path: '**', access: rest });
  return rows;
}

/** Back to `writable_paths` / `read_only_paths`. Rows set to None are dropped. */
export function applyAccess(rows: readonly AccessRow[]): Pick<Capabilities, 'writable_paths' | 'read_only_paths'> {
  const writable: string[] = [];
  const readOnly: string[] = [];
  for (const r of rows) {
    const p = r.path.trim();
    if (!p) continue;
    if (r.access === 'rw' && !writable.includes(p)) writable.push(p);
    if (r.access === 'read' && !readOnly.includes(p)) readOnly.push(p);
  }
  return { writable_paths: writable, read_only_paths: readOnly };
}

/** A glob the engine accepts (no `..`, not absolute). */
export function validGlob(p: string): boolean {
  const t = p.trim();
  return !!t && !t.includes('..') && !/^([a-zA-Z]:)?[\\/]/.test(t);
}

// ---------------------------------------------------------------------------- routing (step 3)

export const TRIGGERS: readonly { value: string; label: string }[] = [
  { value: 'ON_CODE_SUBMIT', label: 'Code is submitted' },
  { value: 'ON_SPEC_READY', label: 'A spec is ready' },
  { value: 'ON_SPEC_DELIVERY', label: 'Specs are delivered' },
  { value: 'ON_DESIGN_READY', label: 'Designs are ready' },
  { value: 'ON_APPROVED', label: 'Work is approved' },
  { value: 'ON_REJECTED', label: 'Work is sent back' },
  { value: 'MANUAL_ASSIGN', label: 'You assign it' },
  { value: 'PROJECT_START', label: 'The project starts' },
];

export const SOURCES_SPECIAL: readonly { value: string; label: string }[] = [
  { value: 'USER_DIRECT', label: 'You' },
  { value: 'USER_PROMPT', label: 'Your brief' },
];

export const MODES: readonly { value: string; label: string }[] = [
  { value: 'ASK_AND_ADVISE', label: 'Ask and advise' },
  { value: 'READ_ONLY_CONSULT', label: 'Read-only consult' },
  { value: 'CO_WORK_SYNC', label: 'Co-work in sync' },
];

export const CONDITIONS: readonly { value: string; label: string }[] = [
  { value: 'COMPLETED', label: 'Completed' },
  { value: 'APPROVED', label: 'Approved' },
  { value: 'REJECTED', label: 'Problem found' },
  { value: 'PASSED', label: 'Tests pass' },
  { value: 'FAILED', label: 'Tests fail' },
  { value: 'BLOCKED', label: 'Blocked' },
];

export const PREVIOUS_SENDER = '$PREVIOUS_SENDER';
export const TARGETS_SPECIAL: readonly { value: string; label: string }[] = [
  { value: PREVIOUS_SENDER, label: 'Back to the sender' },
  { value: 'DONE', label: 'Done (the task ends)' },
  { value: 'CEO', label: 'You, for approval' },
];

/** `blueprint.rs` `ROUTE_CEO`: targets that mean "the CEO approves". */
const ROUTE_CEO = ['USER', 'CEO', 'HUMAN_APPROVAL', 'USER_HUD_ALERTS'];
export function isCeoTarget(target: string): boolean {
  return ROUTE_CEO.includes(target.toUpperCase());
}

/** A sensible handoff type for a new route. */
export function defaultHandoffType(condition: string, target: string): string {
  if (target === PREVIOUS_SENDER || condition === 'REJECTED' || condition === 'FAILED') return 'REWORK_REQUESTED';
  if (condition === 'APPROVED' || condition === 'PASSED') return 'APPROVED_FOR_NEXT';
  return 'WORK_SUBMIT';
}

/** "Backend Dev · Ravi" for a role key, from the team; the key itself when nobody fills it. */
export function roleLabel(team: readonly Agent[], role: string, shortRole: (a: Agent) => string): string {
  const special = [...SOURCES_SPECIAL, ...TARGETS_SPECIAL].find((s) => s.value === role);
  if (special) return special.label;
  const people = team.filter((a) => a.role === role);
  if (!people.length) return role;
  return `${shortRole(people[0])} · ${people.map((p) => p.name).join(', ')}`;
}

/**
 * "Put Sara between Backend and QA": an upstream agent whose route already reaches one of the
 * new hire's targets. Accepting rewires that upstream route to the new hire.
 */
export interface Insertion {
  upstream: Agent;
  routeIndex: number;
  route: HandsOffTo;
  /** The role the upstream route reaches today. */
  downstreamRole: string;
}

export function insertionCandidates(draft: AgentBlueprint, team: readonly Agent[], blueprints: Record<string, AgentBlueprint>): Insertion[] {
  const targets = new Set(
    draft.collaboration_topology.hands_off_to.map((r) => r.target_role).filter((t) => t !== PREVIOUS_SENDER && t !== 'DONE' && !isCeoTarget(t)),
  );
  const out: Insertion[] = [];
  for (const src of draft.collaboration_topology.receives_from) {
    for (const up of team.filter((a) => a.role === src.source_role)) {
      const bp = blueprints[up.id];
      if (!bp) continue;
      bp.collaboration_topology.hands_off_to.forEach((route, routeIndex) => {
        if (targets.has(route.target_role) && route.target_role !== draft.role_key) {
          out.push({ upstream: up, routeIndex, route, downstreamRole: route.target_role });
        }
      });
    }
  }
  return out;
}

/** The upstream blueprint with its route sent to the new hire instead. */
export function rewire(bp: AgentBlueprint, routeIndex: number, newRole: string): AgentBlueprint {
  const next = cloneBlueprint(bp);
  const r = next.collaboration_topology.hands_off_to[routeIndex];
  if (r) r.target_role = newRole;
  return next;
}

// ---------------------------------------------------------------------------- validation

export type StepErrors = Partial<Record<string, string>>;

/** `scrumMaster`: the blueprint being edited is the Scrum Master's (navy and the role key are theirs). */
export function stepErrors(step: number, b: AgentBlueprint, takenNames: readonly string[], opts: { scrumMaster?: boolean } = {}): StepErrors {
  const e: StepErrors = {};
  if (step === 1) {
    const name = b.name.trim();
    if (!name) e.name = 'Give them a name.';
    else if (name.length > 40) e.name = 'Keep the name under 40 characters.';
    else if (takenNames.some((n) => n.toLowerCase() === name.toLowerCase())) e.name = `${name} already works here; pick another name.`;
    if (!b.title.trim()) e.title = 'Add a job title.';
    if (!validRoleKey(b.role_key)) e.role_key = 'Use capitals, digits and _ (for example SECURITY_AUDITOR).';
    if (!opts.scrumMaster && b.role_key === 'SCRUM_MASTER') e.role_key = 'The office already has a Scrum Master.';
    if (opts.scrumMaster && b.role_key !== 'SCRUM_MASTER') e.role_key = "The Scrum Master's role key cannot change.";
    if (!opts.scrumMaster && b.avatar_config.badge_color.toUpperCase() === SCRUM_TINT) e.tint = 'Navy is reserved for the Scrum Master.';
  }
  if (step === 2) {
    if (!b.user_authored_prompt.mission_and_persona.trim()) e.mission = 'Say who they are and how they work.';
  }
  if (step === 3) {
    b.collaboration_topology.hands_off_to.forEach((r, i) => {
      if (!r.condition.trim() || !r.target_role.trim()) e[`route${i}`] = 'Every route needs a condition and a target.';
    });
  }
  if (step === 4) {
    const l = b.llm_config;
    if (!l.primary_model.trim() || l.primary_model === 'ollama/') e.primary = 'Choose a primary model.';
    if (!(l.max_tokens_per_turn >= 256)) e.max_tokens = 'Allow at least 256 tokens per turn.';
    if (l.task_spend_cap_usd != null && !(l.task_spend_cap_usd > 0)) e.cap = 'The per-task cap must be more than $0.';
  }
  if (step === 5) {
    const c = b.capabilities_and_sandbox;
    for (const p of [...c.writable_paths, ...c.read_only_paths]) if (!validGlob(p)) e.paths = `\`${p}\` is not a valid path pattern.`;
  }
  return e;
}

/** The first step with an error, for the final submit. */
export function firstInvalidStep(b: AgentBlueprint, takenNames: readonly string[], opts: { scrumMaster?: boolean } = {}): number | null {
  for (let s = 1; s <= 5; s++) if (Object.keys(stepErrors(s, b, takenNames, opts)).length) return s;
  return null;
}

// ---------------------------------------------------------------------------- summary

export function readyList(
  b: AgentBlueprint,
  opts: { seat: string; version: string; modelLabel: (id: string) => string },
): { k: string; v: string }[] {
  const t = b.collaboration_topology;
  const c = b.capabilities_and_sandbox;
  const tools = [...toolsOn(c)].filter((x) => TOOLS.some((t) => t.id === x)).length;
  const writes = c.writable_paths.length;
  return [
    { k: 'Identity', v: `${b.name || 'Unnamed'} · ${b.role_key || 'NO_ROLE'} · ${opts.seat}` },
    {
      k: 'Prompt',
      v: `${opts.version}, ${
        [b.user_authored_prompt.mission_and_persona, b.user_authored_prompt.step_by_step_duties, b.user_authored_prompt.constraints_and_rules].filter((s) => s.trim()).length
      } of three sections`,
    },
    {
      k: 'Routes',
      v: `${t.receives_from.length} source${t.receives_from.length === 1 ? '' : 's'}, ${t.collaborates_with.length} consult${t.collaborates_with.length === 1 ? '' : 's'}, ${t.hands_off_to.length} handoff${t.hands_off_to.length === 1 ? '' : 's'}`,
    },
    {
      k: 'Model',
      v: `${opts.modelLabel(b.llm_config.primary_model)}${b.llm_config.fallback_model ? `, ${opts.modelLabel(b.llm_config.fallback_model)} fallback` : ', no fallback'}`,
    },
    {
      k: 'Access',
      v: `${tools} tool${tools === 1 ? '' : 's'} · ${writes ? `writes in ${writes} folder${writes === 1 ? '' : 's'}` : 'read only'}`,
    },
  ];
}

// ---------------------------------------------------------------------------- local draft

export interface StoredDraft {
  blueprint: AgentBlueprint;
  template: string | null;
  savedAt: number;
}

const draftKey = (projectId: string) => `office.hireDraft.${projectId}`;

export function loadDraft(projectId: string, storage: Pick<Storage, 'getItem'> | undefined = globalThis.localStorage): StoredDraft | null {
  try {
    const raw = storage?.getItem(draftKey(projectId));
    if (!raw) return null;
    const d = JSON.parse(raw) as StoredDraft;
    return d && d.blueprint && typeof d.savedAt === 'number' ? d : null;
  } catch {
    return null;
  }
}

export function saveDraft(projectId: string, d: StoredDraft, storage: Pick<Storage, 'setItem'> | undefined = globalThis.localStorage): void {
  try {
    storage?.setItem(draftKey(projectId), JSON.stringify(d));
  } catch {
    // Storage full or blocked: the draft only lives in memory.
  }
}

export function clearDraft(projectId: string, storage: Pick<Storage, 'removeItem'> | undefined = globalThis.localStorage): void {
  try {
    storage?.removeItem(draftKey(projectId));
  } catch {
    // Nothing to clear.
  }
}

/** Splits an imported `.md` into the three prompt sections (by heading), or all into the mission. */
export function parsePromptMarkdown(md: string): AgentBlueprint['user_authored_prompt'] {
  const out = { mission_and_persona: '', step_by_step_duties: '', constraints_and_rules: '' };
  const parts = md.split(/^#{1,3}\s+(.+)$/m);
  if (parts.length < 3) return { ...out, mission_and_persona: md.trim() };
  const intro = parts[0].trim();
  for (let i = 1; i < parts.length; i += 2) {
    const head = parts[i].toLowerCase();
    const body = (parts[i + 1] ?? '').trim();
    if (/dut|step|process|workflow/.test(head)) out.step_by_step_duties = body;
    else if (/rule|constraint|never|guard/.test(head)) out.constraints_and_rules = body;
    else out.mission_and_persona = [out.mission_and_persona, body].filter(Boolean).join('\n\n');
  }
  if (intro) out.mission_and_persona = [intro, out.mission_and_persona].filter(Boolean).join('\n\n');
  return out;
}

/** A role template file for "Save as template" (`~/.virtual-office/templates/roles/<KEY>.json`). */
export function templateFile(b: AgentBlueprint): { fileName: string; json: string } {
  const key = b.role_key || 'CUSTOM';
  const bp = cloneBlueprint(b);
  bp.avatar_config.desk_slot = null;
  const t: RoleTemplate = { key, summary: b.title || key, blueprint: bp };
  return { fileName: `${key}.json`, json: JSON.stringify(t, null, 2) + '\n' };
}

// ---------------------------------------------------------------------------- labels

/** Short chip labels for the seed templates (Hire step 1); other keys are humanized. */
export const TEMPLATE_LABELS: Readonly<Record<string, string>> = {
  PM_ANALYST: 'PM Analyst',
  ARCHITECT: 'Architect',
  UI_DESIGNER: 'UI Designer',
  FRONTEND_DEV: 'Frontend Dev',
  BACKEND_DEV: 'Backend Dev',
  QA_TESTER: 'QA Tester',
  SECURITY_AUDITOR: 'Security Auditor',
  DEVOPS: 'DevOps',
  TECH_WRITER: 'Technical Writer',
  PERF_OPTIMIZER: 'Performance',
};

export function templateLabel(key: string): string {
  return (
    TEMPLATE_LABELS[key] ??
    key
      .toLowerCase()
      .split('_')
      .filter(Boolean)
      .map((w) => w[0].toUpperCase() + w.slice(1))
      .join(' ')
  );
}

/** "Desk A3", or "Wing 1, seat 2" for the wings the office adds past twelve people. */
export function seatName(slot: { id: string; wing: number } | null | undefined, wingSlots: readonly { id: string; wing: number }[] = []): string {
  if (!slot) return 'Any open desk';
  if (slot.wing === 0) return `Desk ${slot.id}`;
  const same = wingSlots.filter((s) => s.wing === slot.wing).map((s) => s.id);
  const n = same.indexOf(slot.id) + 1;
  return `Wing ${slot.wing}, seat ${n > 0 ? n : slot.id}`;
}

/** `seatName` inside a sentence: "desk A3", "wing 1, seat 2" (the desk id keeps its case). */
export function seatPhrase(slot: { id: string; wing: number } | null | undefined, wingSlots: readonly { id: string; wing: number }[] = []): string {
  const name = seatName(slot, wingSlots);
  return name.charAt(0).toLowerCase() + name.slice(1);
}

// ---------------------------------------------------------------------------- prompt layers

/** The five layers of every turn (Hire step 2, prompts doc §4). */
export const PROMPT_LAYERS: readonly { n: number; name: string; desc: string; cached: boolean }[] = [
  { n: 1, name: 'Protocol envelope', desc: 'Tool syntax, handoff format and library rules. Added by the office.', cached: true },
  { n: 2, name: 'Your prompt', desc: 'This tab, exactly as you write it.', cached: true },
  { n: 3, name: 'Colleague roster', desc: 'Who sends work in and where it goes next. Built from routing.', cached: false },
  { n: 4, name: 'Shared memory', desc: 'Pinned docs and the closest code from the index.', cached: false },
  { n: 5, name: 'Task payload', desc: 'The handoff packet, your directives and tool output.', cached: false },
];

/** `UserAuthoredPrompt::render` (blueprint.rs): the non-empty sections under `##` headings. */
export function renderPrompt(p: AgentBlueprint['user_authored_prompt']): string {
  const parts: string[] = [];
  for (const [title, body] of [
    ['Mission and persona', p.mission_and_persona],
    ['Step-by-step duties', p.step_by_step_duties],
    ['Constraints and rules', p.constraints_and_rules],
  ] as const) {
    if (!body.trim()) continue;
    parts.push(`## ${title}\n\n${body.trimEnd()}`);
  }
  return parts.join('\n\n');
}

/** Layer 2 exactly as `prompt::layer2` builds it. */
export function draftLayer2(b: AgentBlueprint): string {
  return `# You\n\nYou are ${b.name}, ${b.title} (role key: ${b.role_key}).\n\n${renderPrompt(b.user_authored_prompt)}`;
}

/** A colleague for the layer-3 preview: an agent on the floor, or the draft itself. */
export interface RosterMember {
  name: string;
  title: string;
  role: string;
}

/**
 * Layer 3 as `prompt::layer3` builds it, for a blueprint `me` and a team that may include the
 * draft hire (the daemon cannot preview a colleague who is not hired yet).
 */
export function draftLayer3(me: AgentBlueprint, team: readonly RosterMember[]): string {
  const namesFor = (role: string) => team.filter((a) => a.role === role).map((a) => `${a.name} (${a.title})`);
  const topo = me.collaboration_topology;
  let out = '# Your colleagues right now\n';
  if (topo.receives_from.length) {
    out += '\nYou receive work from:\n';
    for (const r of topo.receives_from) {
      const who = namesFor(r.source_role);
      out += `- ${r.source_role}${who.length ? `: ${who.join(', ')}` : ''} (${r.trigger})\n`;
    }
  }
  if (topo.collaborates_with.length) {
    out += '\nYou may consult (`consult_colleague`):\n';
    for (const c of topo.collaborates_with) {
      const who = namesFor(c.target_role);
      out += `- ${c.target_role}: ${who.length ? who.join(', ') : 'nobody holds this role yet'} · ${c.interaction_mode}${
        c.shared_files.length ? ` · shared files: ${c.shared_files.join(', ')}` : ''
      }\n`;
    }
  }
  out += '\nWhen you finish, `submit_handoff` routes your work:\n';
  if (!topo.hands_off_to.length) out += '- COMPLETED → the task is done.\n';
  for (const r of topo.hands_off_to) {
    let target: string;
    if (r.target_role === PREVIOUS_SENDER) target = 'back to whoever sent you the work';
    else if (r.target_role.toUpperCase() === 'DONE') target = 'done';
    else if (isCeoTarget(r.target_role)) target = 'the CEO for approval';
    else {
      const who = namesFor(r.target_role);
      target = who.length
        ? `${r.target_role} (${who.join(', ')})`
        : `${r.target_role} (nobody holds this role yet; the work waits in their queue)`;
    }
    out += `- ${r.condition} → ${target}${r.require_human_gate ? ' · the CEO approves first' : ''} · sent as ${r.handoff_type}\n`;
  }
  const everyone = team.map((a) => `${a.name} (${a.role}, ${a.title})`).sort();
  out += `\nEveryone on the floor: ${everyone.join('; ')}.\n`;
  return out;
}

/** Rough tokens for a text (4 characters a token), for the prompt size hint. */
export function approxTokens(text: string): number {
  return Math.ceil(text.length / 4);
}

// ---------------------------------------------------------------------------- cost

/** One turn's cost from a pricing row (USD per million tokens); cached share as the engine assumes (70 %). */
export function turnCostUsd(price: ModelPrice | undefined, promptTokens: number, completionTokens: number, cache: boolean): number | null {
  if (!price) return null;
  const cached = cache ? Math.floor((promptTokens * 7) / 10) : 0;
  return ((promptTokens - cached) * price.input_per_mtok + cached * price.cached_input_per_mtok + completionTokens * price.output_per_mtok) / 1_000_000;
}

/** Average prompt and output tokens of this project's turns so far, else typical sizes. */
export function typicalTurn(ledger: readonly { purpose: string; prompt_tokens: number; completion_tokens: number }[]): {
  prompt: number;
  completion: number;
  fromProject: boolean;
} {
  const turns = ledger.filter((e) => e.purpose === 'TURN' && e.prompt_tokens > 0);
  if (turns.length < 3) return { prompt: 12_000, completion: 1_500, fromProject: false };
  const avg = (f: (e: (typeof turns)[number]) => number) => Math.round(turns.reduce((s, e) => s + f(e), 0) / turns.length);
  return { prompt: avg((e) => e.prompt_tokens), completion: avg((e) => e.completion_tokens), fromProject: true };
}

// ---------------------------------------------------------------------------- edit mode

/** The revision note for an edit: which parts changed. */
export function editNote(before: AgentBlueprint, after: AgentBlueprint): string {
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
  const parts: string[] = [];
  if (
    before.name !== after.name ||
    before.title !== after.title ||
    before.role_key !== after.role_key ||
    before.category_tag !== after.category_tag ||
    !same(before.avatar_config, after.avatar_config)
  )
    parts.push('identity');
  if (!same(before.user_authored_prompt, after.user_authored_prompt)) parts.push('prompt');
  if (!same(before.collaboration_topology, after.collaboration_topology)) parts.push('routing');
  if (!same(before.llm_config, after.llm_config)) parts.push('model');
  if (!same(before.capabilities_and_sandbox, after.capabilities_and_sandbox)) parts.push('tools and access');
  if (!parts.length) return 'Saved without changes';
  const list = parts.length === 1 ? parts[0] : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
  return `Edited ${list}`;
}

/** Steps whose part of the blueprint differs (the "done" ticks in edit mode). */
export function changedSteps(before: AgentBlueprint, after: AgentBlueprint): Set<number> {
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
  const out = new Set<number>();
  if (
    before.name !== after.name ||
    before.title !== after.title ||
    before.role_key !== after.role_key ||
    before.category_tag !== after.category_tag ||
    !same(before.avatar_config, after.avatar_config)
  )
    out.add(1);
  if (!same(before.user_authored_prompt, after.user_authored_prompt)) out.add(2);
  if (!same(before.collaboration_topology, after.collaboration_topology)) out.add(3);
  if (!same(before.llm_config, after.llm_config)) out.add(4);
  if (!same(before.capabilities_and_sandbox, after.capabilities_and_sandbox)) out.add(5);
  return out;
}
