import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CommandPolicyRule, RoleTemplate, WorkspaceCheck } from '../../protocol';
import {
  askChanges,
  askState,
  canUseWorkspace,
  DEFAULT_SETUP,
  folderLabel,
  homeTarget,
  isOnboarded,
  loadSetup,
  markOnboarded,
  presetSeats,
  presetWithoutScrumMaster,
  saveSetup,
  SETUP_KEY,
  seatCount,
  shortRoleKey,
  slugOf,
  teamBlurb,
  teamSeats,
  workspaceChecks,
} from './setup';

class MemoryStorage {
  private m = new Map<string, string>();
  get length() {
    return this.m.size;
  }
  key(i: number) {
    return [...this.m.keys()][i] ?? null;
  }
  getItem(k: string) {
    return this.m.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.m.set(k, String(v));
  }
  removeItem(k: string) {
    this.m.delete(k);
  }
  clear() {
    this.m.clear();
  }
}

describe('setup choices', () => {
  let store: MemoryStorage;
  beforeEach(() => {
    store = new MemoryStorage();
    vi.stubGlobal('localStorage', store);
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('starts from the defaults', () => {
    expect(loadSetup()).toEqual(DEFAULT_SETUP);
    expect(isOnboarded()).toBe(false);
  });

  it('keeps what onboarding chose for the desk', () => {
    const preset = { name: 'Agency', path: null, json: '{"members":[]}' };
    saveSetup({ workspace: 'C:/Projects/task-saas', team: 'import', preset, budget: 25 });
    expect(loadSetup()).toEqual({ workspace: 'C:/Projects/task-saas', team: 'import', preset, budget: 25 });
    markOnboarded();
    expect(isOnboarded()).toBe(true);
  });

  it('repairs a damaged record instead of failing', () => {
    store.setItem(SETUP_KEY, '{"workspace":"","team":7,"budget":-3,"preset":{"x":1}}');
    expect(loadSetup()).toEqual(DEFAULT_SETUP);
    store.setItem(SETUP_KEY, 'not json');
    expect(loadSetup()).toEqual(DEFAULT_SETUP);
  });

  it('works without storage at all', () => {
    vi.stubGlobal('localStorage', undefined);
    expect(loadSetup()).toEqual(DEFAULT_SETUP);
    expect(() => saveSetup(DEFAULT_SETUP)).not.toThrow();
    expect(isOnboarded()).toBe(false);
  });
});

describe('where the app opens', () => {
  const connected = { prv_1: { status: 'CONNECTED' as const } };
  const project = (status: 'DRAFT' | 'ACTIVE' | 'PAUSED' | 'COMPLETED' | 'ARCHIVED') => ({ id: 'prj_1', status });

  it('sends a first run to setup', () => {
    expect(homeTarget({ providers: {}, projects: [], project: null }, false)).toBe('/onboarding');
    expect(homeTarget({ providers: connected, projects: [], project: null }, false)).toBe('/onboarding');
    expect(homeTarget({ providers: { p: { status: 'ERROR' } }, projects: [{ id: 'prj_1' }], project: project('ACTIVE') }, false)).toBe('/onboarding');
  });

  it('skips setup once there is a provider and a project', () => {
    expect(homeTarget({ providers: { p: { status: 'FOUND' } }, projects: [{ id: 'prj_1' }], project: project('ACTIVE') }, false)).toBe('/office');
  });

  it('opens the desk without a running project', () => {
    expect(homeTarget({ providers: {}, projects: [], project: null }, true)).toBe('/desk');
    expect(homeTarget({ providers: connected, projects: [{ id: 'prj_1' }], project: project('DRAFT') }, true)).toBe('/desk');
    expect(homeTarget({ providers: connected, projects: [{ id: 'prj_1' }], project: project('ARCHIVED') }, true)).toBe('/desk');
  });

  it('opens the floor or the delivery report', () => {
    expect(homeTarget({ providers: connected, projects: [{ id: 'prj_1' }], project: project('PAUSED') }, true)).toBe('/office');
    expect(homeTarget({ providers: connected, projects: [{ id: 'prj_1' }], project: project('COMPLETED') }, true)).toBe('/projects/prj_1/delivered');
    expect(homeTarget({ providers: connected, projects: [], project: { id: 'a b', status: 'COMPLETED' } }, true)).toBe('/projects/a%20b/delivered');
  });
});

function role(key: string, name: string, tint: string, model: string): RoleTemplate {
  return {
    key,
    summary: '',
    blueprint: { name, role_key: key, title: key, avatar_config: { badge_color: tint }, llm_config: { primary_model: model } },
  } as unknown as RoleTemplate;
}

describe('team seats', () => {
  const roles = [role('PM_ANALYST', 'Nora', '#2E7D6B', 'anthropic/claude-sonnet-5'), role('SCRUM_MASTER', 'Sam', '#1F2A44', 'openai/gpt-5-mini')];

  it('seats each role from its template', () => {
    const seats = teamSeats({ roles: ['PM_ANALYST', 'SCRUM_MASTER', 'DATA_SCIENTIST'] }, roles);
    expect(seats.map((s) => [s.name, s.short, s.tint, s.model])).toEqual([
      ['Nora', 'Analyst', '#2E7D6B', 'anthropic/claude-sonnet-5'],
      ['Sam', 'Scrum Master', '#1F2A44', 'openai/gpt-5-mini'],
      ['Data scientist', 'Data scientist', '#E6E2DA', ''],
    ]);
    expect(teamSeats(null, roles)).toEqual([]);
  });

  it('names roles briefly', () => {
    expect(shortRoleKey('UI_DESIGNER')).toBe('UI/UX Designer');
    expect(shortRoleKey('SECURITY_LEAD', 'Security & Auth Lead')).toBe('Security & Auth Lead');
    expect(shortRoleKey('DATA_SCIENTIST')).toBe('Data scientist');
  });

  it('describes a template in one line', () => {
    expect(teamBlurb({ roles: ['PM_ANALYST', 'ARCHITECT', 'FRONTEND_DEV', 'BACKEND_DEV', 'QA_TESTER', 'SCRUM_MASTER'] })).toBe(
      'Analyst, Architect, Frontend, Backend and QA Tester, run by the Scrum Master.',
    );
    expect(teamBlurb({ roles: ['SCRUM_MASTER'] })).toBe('Hire every role yourself, with your own prompts.');
    expect(teamBlurb({ roles: ['PM_ANALYST'] })).toBe('Analyst.');
    expect(teamBlurb({ roles: [] })).toBe('An empty office.');
    expect(seatCount(1)).toBe('1 seat');
    expect(seatCount(6)).toBe('6 seats');
  });
});

describe('imported team presets', () => {
  const member = (name: string, role_key: string) => ({ name, role_key, title: role_key, avatar_config: { badge_color: '#7A5AF8' }, llm_config: { primary_model: 'ollama/qwen3' } });
  const json = JSON.stringify({ name: 'Agency crew', version: 1, members: [member('Ada', 'PM_ANALYST'), member('Sam', 'SCRUM_MASTER'), { name: 'broken' }] });

  it('reads the seats of a preset file', () => {
    const p = presetSeats(json);
    expect(p?.name).toBe('Agency crew');
    expect(p?.seats.map((s) => s.name)).toEqual(['Ada', 'Sam']);
    expect(presetSeats(JSON.stringify({ members: [member('Ada', 'PM_ANALYST')] }))?.name).toBe('Imported team');
  });

  it('refuses files that are not presets', () => {
    expect(presetSeats('not json')).toBeNull();
    expect(presetSeats('{"name":"x"}')).toBeNull();
    expect(presetSeats('{"members":[{"name":"broken"}]}')).toBeNull();
  });

  it('drops the Scrum Master before importing into a staffed project', () => {
    const v = JSON.parse(presetWithoutScrumMaster(json)) as { name: string; version: number; members: { role_key?: string }[] };
    expect(v.name).toBe('Agency crew');
    expect(v.version).toBe(1);
    expect(v.members.map((m) => m.role_key)).toEqual(['PM_ANALYST', undefined]);
  });
});

function check(extra: Partial<WorkspaceCheck> = {}): WorkspaceCheck {
  return { path: 'C:/Projects/task-saas', exists: true, is_dir: true, writable: true, is_repo: true, has_commits: true, branch: 'main', free_mb: 5120, entries: 12, used_by: null, ...extra };
}

describe('workspace checks', () => {
  it('passes a healthy repository', () => {
    const lines = workspaceChecks(check(), 'task-saas');
    expect(lines.map((l) => [l.id, l.tone])).toEqual([
      ['git', 'ok'],
      ['main', 'ok'],
      ['secrets', 'ok'],
      ['disk', 'ok'],
    ]);
    expect(lines[1].title).toBe('Agents never touch main');
    expect(lines[1].desc).toContain('ai-office/task-saas');
    expect(lines[3].desc).toMatch(/^5\.0 GB free/);
    expect(canUseWorkspace(check())).toBe(true);
  });

  it('blocks folders the office cannot use', () => {
    expect(workspaceChecks(check({ exists: false }))).toHaveLength(1);
    expect(workspaceChecks(check({ is_dir: false }))[0].tone).toBe('error');
    expect(canUseWorkspace(check({ used_by: 'Task SaaS' }))).toBe(false);
    expect(workspaceChecks(check({ used_by: 'Task SaaS' }))[0].desc).toMatch(/^Task SaaS already uses this folder/);
    expect(canUseWorkspace(check({ writable: false }))).toBe(false);
    expect(canUseWorkspace(check({ has_commits: false }))).toBe(false);
    expect(canUseWorkspace(check({ free_mb: 300 }))).toBe(false);
    expect(canUseWorkspace(null)).toBe(false);
  });

  it('warns without blocking', () => {
    const plain = workspaceChecks(check({ is_repo: false, has_commits: false, branch: null, entries: 0 }));
    expect(plain.find((l) => l.id === 'git')).toMatchObject({ tone: 'warn', title: 'Not a Git repository yet' });
    expect(plain.find((l) => l.id === 'main')?.title).toBe('Agents never touch your branches');
    expect(plain.find((l) => l.id === 'empty')?.tone).toBe('ok');
    expect(canUseWorkspace(check({ is_repo: false, has_commits: false }))).toBe(true);
    expect(workspaceChecks(check({ free_mb: 1000 })).find((l) => l.id === 'disk')?.tone).toBe('warn');
    expect(workspaceChecks(check({ free_mb: null })).some((l) => l.id === 'disk')).toBe(false);
  });

  it('labels and slugs folders', () => {
    expect(folderLabel('C:\\Users\\me\\Projects\\task-saas\\')).toBe('…/Projects/task-saas');
    expect(folderLabel('/srv/app')).toBe('…/srv/app');
    expect(folderLabel('task-saas')).toBe('task-saas');
    expect(slugOf('Task SaaS — MVP!')).toBe('task-saas-mvp');
    expect(slugOf('***')).toBe('project');
  });
});

describe('the two ask switches', () => {
  let id = 0;
  const rule = (tier: CommandPolicyRule['tier'], pattern: string, locked = false): CommandPolicyRule => ({ id: ++id, tier, pattern, locked, source: 'SEED' });

  it('reads the switches from the policy', () => {
    expect(askState([rule('ASK', 'npm install <pkg>'), rule('ALLOW', 'rm -rf node_modules')])).toEqual({ install: true, del: false });
    expect(askState([rule('ASK', 'rm -rf <dir>'), rule('DENY', 'sudo', true)])).toEqual({ install: false, del: true });
    expect(askState([])).toEqual({ install: false, del: false });
  });

  it('changes nothing when the policy already matches', () => {
    const rules = [rule('ASK', 'cargo add <crate>'), rule('ASK', 'rm -rf <dir>')];
    expect(askChanges(rules, true, true)).toEqual({ add: [], remove: [] });
  });

  it('adds the default ask rules, replacing matching allow rules', () => {
    const allowNpm = rule('ALLOW', 'npm install <pkg>');
    const out = askChanges([allowNpm], true, true);
    expect(out.remove).toEqual([allowNpm.id]);
    expect(out.add).toEqual([
      { tier: 'ASK', pattern: 'npm install <pkg>' },
      { tier: 'ASK', pattern: 'cargo add <crate>' },
      { tier: 'ASK', pattern: 'pip install <pkg>' },
      { tier: 'ASK', pattern: 'rm -rf <dir>' },
    ]);
  });

  it('turns ask rules into allow rules, leaving locked ones', () => {
    const askNpm = rule('ASK', 'npm install <pkg>');
    const askPip = rule('ASK', 'pip install <pkg>');
    const lockedRm = rule('ASK', 'rm -rf <dir>', true);
    const out = askChanges([askNpm, askPip, rule('ALLOW', 'pip install <pkg>'), lockedRm], false, false);
    expect(out.remove).toEqual([askNpm.id, askPip.id]);
    expect(out.add).toEqual([{ tier: 'ALLOW', pattern: 'npm install <pkg>' }]);
  });
});
