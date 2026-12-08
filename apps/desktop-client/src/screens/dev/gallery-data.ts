// Sample office for the dev-only component gallery (`/__ds`). The people, tasks and money are the
// ones the DS-Product and DS-States artboards draw, built as real protocol objects so the gallery
// renders the product components through the same selectors the screens use.

import { emptyData, type OfficeData } from '../../data/state';
import type {
  Agent,
  AgentState,
  Alert,
  Approval,
  BudgetSnapshot,
  BudgetState,
  DefectReport,
  FrozenReason,
  Handoff,
  Project,
  ProjectSettings,
  Task,
  TaskStatus,
} from '../../protocol';

const PROJECT_ID = 'prj_gallery';

/** Times are relative to page load, so the ticking labels read like the artboards. */
const T = Date.now();
const MIN = 60_000;

function agent(id: string, name: string, role: string, title: string, tint: string, state: AgentState, extra: Partial<Agent> = {}): Agent {
  return {
    id,
    project_id: PROJECT_ID,
    name,
    title,
    role,
    category_tag: null,
    avatar_sprite: 'char_short_01',
    avatar_tint: tint,
    desk_slot: 'A1',
    desk_x: 0,
    desk_y: 0,
    state,
    frozen_reason: null,
    is_fixed: false,
    current_task_id: null,
    current_rev: 1,
    primary_model: 'deepseek/deepseek-v4',
    fallback_model: null,
    allowed_tools: ['fs_read', 'fs_write', 'sandbox_exec'],
    status_bubble: null,
    created_at: T - 60 * MIN,
    dismissed_at: null,
    ...extra,
  };
}

function task(seq: number, title: string, role: string, status: TaskStatus, extra: Partial<Task> = {}): Task {
  return {
    id: `tsk_${seq}`,
    project_id: PROJECT_ID,
    seq,
    key: `TSK-${seq}`,
    kind: 'WORK',
    phase: 'BUILD',
    title,
    description: '',
    assigned_role: role,
    holder_role: role,
    assigned_agent_id: null,
    previous_sender_id: null,
    status,
    priority: 2,
    board_rank: `a${seq}`,
    rework_count: 0,
    git_branch: null,
    acceptance_criteria: [],
    progress: null,
    spend_cap_usd: null,
    spent_usd: 0,
    depends_on: [],
    created_at: T - 50 * MIN,
    updated_at: T - MIN,
    started_at: null,
    completed_at: null,
    ...extra,
  };
}

export const AGENTS = {
  kai: agent('agt_kai', 'Kai', 'FRONTEND_DEV', 'Frontend Developer', '#D8EEF1', 'CODING', { current_task_id: 'tsk_111' }),
  ravi: agent('agt_ravi', 'Ravi', 'BACKEND_DEV', 'Backend Developer', '#E3EAD6', 'BLOCKED', { current_task_id: 'tsk_108' }),
  lena: agent('agt_lena', 'Lena', 'UI_DESIGNER', 'UI/UX Designer', '#FADFEA', 'IDLE'),
  mia: agent('agt_mia', 'Mia', 'QA_TESTER', 'QA Engineer', '#F6E7C8', 'TESTING', { current_task_id: 'tsk_112' }),
  omar: agent('agt_omar', 'Omar', 'ARCHITECT', 'Software Architect', '#E6E0FA', 'WAITING_FOR_PEER', { current_task_id: 'tsk_113' }),
  theo: agent('agt_theo', 'Theo', 'TECH_WRITER', 'Technical Writer', '#E9E4DC', 'FROZEN', { frozen_reason: 'BENCHED' }),
  sam: agent('agt_sam', 'Sam', 'SCRUM_MASTER', 'Scrum Master', '#E9EEFD', 'IDLE', { is_fixed: true }),
} satisfies Record<string, Agent>;

export const TASKS = {
  t104: task(104, 'Design tokens and UI kit', 'UI_DESIGNER', 'DONE', {
    phase: 'BLUEPRINT',
    assigned_agent_id: 'agt_lena',
    spent_usd: 0.09,
    started_at: T - 40 * MIN,
    completed_at: T - 30 * MIN,
  }),
  t105: task(105, 'Blueprint approval gate', 'CEO', 'DONE', { kind: 'GATE', phase: 'BLUEPRINT', priority: 1 }),
  t107: task(107, 'Board API: columns and cards', 'BACKEND_DEV', 'DONE', {
    assigned_agent_id: 'agt_ravi',
    spent_usd: 0.17,
    started_at: T - 30 * MIN,
    completed_at: T - 12 * MIN,
  }),
  t108: task(108, 'Auth API: login and refresh-token rotation', 'BACKEND_DEV', 'BLOCKED', {
    assigned_agent_id: 'agt_ravi',
    priority: 1,
    rework_count: 3,
    spent_usd: 0.19,
    started_at: T - 25 * MIN,
  }),
  t111: task(111, 'Task board UI with drag and drop', 'FRONTEND_DEV', 'EXECUTING', {
    assigned_agent_id: 'agt_kai',
    priority: 1,
    spent_usd: 0.21,
    started_at: T - 6 * MIN - 12_000,
    depends_on: ['tsk_107'],
    git_branch: 'ai-office/task-111',
  }),
  t112: task(112, 'Card detail drawer', 'FRONTEND_DEV', 'IN_REVIEW', {
    assigned_agent_id: 'agt_kai',
    holder_role: 'QA_TESTER',
    spent_usd: 0.11,
    started_at: T - 20 * MIN,
    updated_at: T - 3 * MIN,
  }),
  t113: task(113, 'Session list in settings', 'ARCHITECT', 'BACKLOG', {
    assigned_agent_id: 'agt_omar',
    priority: 3,
    depends_on: ['tsk_108'],
  }),
  t114: task(114, 'Invite teammates by email', 'BACKEND_DEV', 'PAUSED_HITL', {
    assigned_agent_id: 'agt_ravi',
    spent_usd: 0.04,
    started_at: T - 4 * MIN,
  }),
  t117: task(117, 'User guide: boards and cards', 'TECH_WRITER', 'READY', { assigned_agent_id: 'agt_theo', priority: 3 }),
  t120: task(120, 'Delivery sign-off', 'CEO', 'BACKLOG', { kind: 'GATE', phase: 'VERIFY', priority: 1 }),
} satisfies Record<string, Task>;

const PROJECT: Project = {
  id: PROJECT_ID,
  name: 'Task Management SaaS MVP',
  slug: 'task-saas-mvp',
  workspace_path: 'C:\\Projects\\task-saas',
  brief: 'A task and time tracker for small teams.',
  status: 'ACTIVE',
  phase: 'BUILD',
  budget_limit_usd: 5,
  spent_usd: 1.42,
  created_at: T - 60 * MIN,
  updated_at: T - MIN,
  started_at: T - 58 * MIN,
  completed_at: null,
};

const SETTINGS: ProjectSettings = {
  project_id: PROJECT_ID,
  gates: { after_requirements: false, after_blueprint: true, before_delivery: true },
  budget_daily_usd: null,
  warn_fraction: 0.8,
  max_rework_cycles: 3,
  merge_after_qa: true,
  snapshot_each_turn: true,
};

export function budget(state: BudgetState, spent: number, extra: Partial<BudgetSnapshot> = {}): BudgetSnapshot {
  return {
    project_id: PROJECT_ID,
    limit_usd: 5,
    spent_usd: spent,
    daily_cap_usd: null,
    spent_today_usd: spent,
    warn_fraction: 0.8,
    state,
    burn_per_hour_usd: 4.56,
    agent_breakdown: [
      { agent_id: 'agt_ravi', spent_usd: 0.38 },
      { agent_id: 'agt_kai', spent_usd: 0.21 },
      { agent_id: 'agt_lena', spent_usd: 0.14 },
    ],
    model_breakdown: [],
    projection: null,
    ...extra,
  };
}

export const DEFECT: DefectReport = {
  severity: 'HIGH',
  blocking_issues: [
    {
      file: 'src/api/auth/refresh.ts',
      line_range: '41–58',
      issue: 'Lookup and invalidation are not atomic, so two concurrent refreshes can both succeed.',
      expected_fix: 'Wrap lookup and rotation in one transaction.',
    },
  ],
  reproduction_command: 'npm test -- auth.refresh.race',
};

function alert(id: string, extra: Partial<Alert> & Pick<Alert, 'severity' | 'alert_type' | 'title' | 'message'>): Alert {
  return {
    id,
    project_id: PROJECT_ID,
    actions: [],
    task_id: null,
    agent_id: null,
    approval_id: null,
    status: 'OPEN',
    dedupe_key: id,
    details: null,
    created_at: T - 4 * MIN,
    resolved_at: null,
    ...extra,
  };
}

/** One alert per severity, in the order the drawer shows them. */
export const ALERTS: Alert[] = [
  alert('alr_loop', {
    severity: 'CRITICAL',
    alert_type: 'FAILURE_LOOP',
    title: 'Failure loop on TSK-108',
    message: 'Ravi failed QA 3 times on refresh-token rotation. Auto-routing is halted until you step in.',
    task_id: 'tsk_108',
    agent_id: 'agt_ravi',
    details: { defect: DEFECT, from: 'agt_mia', rework: 3, max: 3, blocks: ['TSK-113', 'TSK-118'] },
    actions: [
      { kind: 'TAP', label: 'Tap Ravi on the shoulder', payload: { agent_id: 'agt_ravi' } },
      { kind: 'HIRE_HELP', label: 'Hire a Senior Debugger', payload: null },
    ],
  }),
  alert('alr_install', {
    severity: 'NEEDS_YOU',
    alert_type: 'PACKAGE_INSTALL',
    title: 'Kai wants to install a package',
    message: 'If approved, the network opens to registry.npmjs.org for this one command.',
    task_id: 'tsk_111',
    agent_id: 'agt_kai',
    approval_id: 'apr_install',
    details: { command: 'npm install @dnd-kit/sortable' },
    actions: [
      { kind: 'APPROVE', label: 'Approve once', payload: { approval_id: 'apr_install' } },
      { kind: 'DENY', label: 'Deny', payload: { approval_id: 'apr_install' } },
    ],
  }),
  alert('alr_soft', {
    severity: 'WARNING',
    alert_type: 'BUDGET_SOFT_CAP',
    title: '80% of the budget is spent',
    message: '$4.12 of $5.00. At this pace the cap is reached in about 12 minutes.',
    actions: [{ kind: 'RAISE_CAP', label: 'Raise the cap', payload: null }],
  }),
  alert('alr_sandbox', {
    severity: 'SECURITY',
    alert_type: 'SANDBOX_VIOLATION',
    title: 'The sandbox blocked a command',
    message: 'Omar tried to read a file outside the workspace. Nothing was read.',
    agent_id: 'agt_omar',
    details: { command: 'cat ../../.ssh/id_ed25519', code: 'PATH_ESCAPE' },
  }),
  alert('alr_fallback', {
    severity: 'INFO',
    alert_type: 'MODEL_FALLBACK',
    title: 'Mia switched to the fallback model',
    message: 'deepseek-v4 timed out twice, so Mia is on deepseek-v4-pro for this task.',
    agent_id: 'agt_mia',
  }),
];

const APPROVALS: Approval[] = [
  {
    id: 'apr_install',
    project_id: PROJECT_ID,
    task_id: 'tsk_111',
    agent_id: 'agt_kai',
    kind: 'PACKAGE_INSTALL',
    payload: { command: 'npm install @dnd-kit/sortable' },
    status: 'PENDING',
    resolution: null,
    created_at: T - 4 * MIN,
    resolved_at: null,
  },
];

export const HANDOFF: Handoff = {
  id: 'hof_submit',
  project_id: PROJECT_ID,
  task_id: 'tsk_108',
  from_agent_id: 'agt_ravi',
  to_agent_id: 'agt_sam',
  handoff_type: 'CODE_SUBMIT',
  route_condition: 'SUBMITTED',
  summary: 'Rotation now runs in one SQLite transaction; reuse revokes the session.',
  artifact_paths: ['src/api/auth/refresh.ts', 'docs/API_CONTRACTS.md', 'tests/auth.refresh.race.test.ts'],
  created_at: T - 2 * MIN,
  packet: {
    handoff_id: 'hof_submit',
    task_id: 'tsk_108',
    from_agent_id: 'agt_ravi',
    route_condition: 'SUBMITTED',
    target_role: 'QA_TESTER',
    handoff_type: 'CODE_SUBMIT',
    executive_summary: 'Rotation now runs in one SQLite transaction; reuse revokes the session.',
    artifacts_modified: [
      { path: 'src/api/auth/refresh.ts', action: 'MODIFIED', description: 'One transaction for lookup and rotation.' },
      { path: 'docs/API_CONTRACTS.md', action: 'MODIFIED', description: 'Reuse now returns 401.' },
      { path: 'tests/auth.refresh.race.test.ts', action: 'CREATED', description: 'Race reproduction.' },
    ],
    verification_evidence: { commands_executed: ['npm test -- auth'], exit_code: 0, summary: '14/14' },
    defect_report: null,
    open_questions_for_next_agent: ['Revoke the whole token family on reuse?'],
    plan: null,
  },
};

function byId<T extends { id: string }>(list: readonly T[]): Record<string, T> {
  return Object.fromEntries(list.map((x) => [x.id, x]));
}

/** The office as the gallery shows it: Build phase, $1.42 of $5.00, one install waiting. */
export function sampleOffice(over: Partial<OfficeData> = {}): OfficeData {
  return {
    ...emptyData(),
    project: PROJECT,
    projects: [
      {
        id: PROJECT_ID,
        name: PROJECT.name,
        status: 'ACTIVE',
        phase: 'BUILD',
        budget_limit_usd: 5,
        spent_usd: 1.42,
        tasks_done: 3,
        tasks_total: 10,
        updated_at: T - MIN,
      },
    ],
    settings: SETTINGS,
    agents: byId(Object.values(AGENTS)),
    tasks: byId(Object.values(TASKS)),
    budget: budget('LIVE', 1.42),
    alerts: byId(ALERTS),
    approvals: byId(APPROVALS),
    running: true,
    handoffs: [HANDOFF],
    ...over,
  };
}

/** The same office one phase earlier, held at the blueprint gate. */
export function officeAtGate(): OfficeData {
  const base = sampleOffice();
  const gate: Task = { ...TASKS.t105, status: 'PAUSED_HITL' };
  return {
    ...base,
    project: { ...PROJECT, phase: 'BLUEPRINT' },
    tasks: { ...base.tasks, [gate.id]: gate },
    approvals: {
      ...base.approvals,
      apr_gate: {
        id: 'apr_gate',
        project_id: PROJECT_ID,
        task_id: gate.id,
        agent_id: null,
        kind: 'GATE',
        payload: null,
        status: 'PENDING',
        resolution: null,
        created_at: T - 3 * MIN,
        resolved_at: null,
      },
    },
    budget: budget('GATE', 0.62),
  };
}

/** Every agent state, for the state table: one sample agent per engine state. */
export function agentIn(state: AgentState, frozen: FrozenReason | null = null): Agent {
  return { ...AGENTS.kai, id: `agt_state_${state}_${frozen ?? ''}`, state, frozen_reason: frozen, current_task_id: null };
}

/** A streamed edit, line by line, for the LiveStream sample. */
export const STREAM_SAMPLE = {
  path: 'src/web/board/useBoardStore.ts',
  lines: [
    '@@ -1,6 +1,9 @@',
    "- import { boardSlice } from './boardSlice'",
    "+ import { create } from 'zustand'",
    '+ export const useBoardStore = create((set) => ({',
    '+   tasks: [], moveTask: (id, status) => set((s) => ({',
    '+     tasks: s.tasks.map((t) => (t.id === id ? { ...t, status } : t)),',
    '+   })),',
    '+ }))',
  ],
  thoughts: [
    'The CEO asked for Zustand, so the Redux slice goes.',
    'moveTask must keep the order inside a column; board_rank is a fractional index.',
    'Next: wire useBoardStore into TaskBoard.tsx and drop the provider.',
  ],
} as const;
