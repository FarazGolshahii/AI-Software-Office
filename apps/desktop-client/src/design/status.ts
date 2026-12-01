// Status model shared by every screen (design/DS-States, DS-Color; docs/implementation_plan.md §1.3).
// The engine tracks many precise states; people see five, each as a colour, a glyph and a word.

export type VisibleState = 'idle' | 'working' | 'waiting' | 'error' | 'paused';

export type EngineAgentState =
  | 'IDLE'
  | 'MOVING'
  | 'THINKING'
  | 'CODING'
  | 'TESTING'
  | 'WAITING_FOR_PEER'
  | 'WAITING_SLOT'
  | 'PAUSED_HITL'
  | 'BLOCKED'
  | 'FROZEN';

export type TaskStatus =
  | 'BACKLOG'
  | 'READY'
  | 'ASSIGNED'
  | 'EXECUTING'
  | 'PAUSED_HITL'
  | 'IN_REVIEW'
  | 'REJECTED_REWORK'
  | 'BLOCKED'
  | 'DONE';

export type BoardColumn = 'backlog' | 'ready' | 'in_progress' | 'in_review' | 'blocked' | 'done';

export const AGENT_STATE_TO_VISIBLE: Readonly<Record<EngineAgentState, VisibleState>> = {
  IDLE: 'idle',
  MOVING: 'working',
  THINKING: 'working',
  CODING: 'working',
  TESTING: 'working',
  WAITING_FOR_PEER: 'waiting',
  WAITING_SLOT: 'waiting',
  PAUSED_HITL: 'waiting',
  BLOCKED: 'error',
  FROZEN: 'paused',
};

export const TASK_STATUS_TO_COLUMN: Readonly<Record<TaskStatus, BoardColumn>> = {
  BACKLOG: 'backlog',
  READY: 'ready',
  ASSIGNED: 'in_progress',
  EXECUTING: 'in_progress',
  PAUSED_HITL: 'in_progress', // keeps its column and gains a violet "Needs you" tag
  REJECTED_REWORK: 'in_progress', // back with the sender, red "Rework n/3" tag
  IN_REVIEW: 'in_review',
  BLOCKED: 'blocked',
  DONE: 'done',
};

export interface StatusStyle {
  /** The one word shown on the floor, in lists and on cards. */
  readonly label: string;
  /** What it means (DS-Overview). */
  readonly meaning: string;
  /** Glyph path on a 12 x 12 grid, drawn over a filled circle in the state colour. */
  readonly glyph: string;
}

// Main's floor legend and Team list show Error as "Needs you"; DS-States and Team say "Error".
export const STATUS: Readonly<Record<VisibleState, StatusStyle>> = {
  idle: { label: 'Idle', meaning: 'Free for a task', glyph: 'M3.2 6.3 5.2 8.3 8.8 4.4' },
  working: { label: 'Working', meaning: 'Thinking, coding or testing', glyph: 'M3.4 6h.01M6 6h.01M8.6 6h.01' },
  waiting: { label: 'Waiting', meaning: 'On a colleague or on you', glyph: 'M6 3.4V6.2L7.9 7.4' },
  error: { label: 'Error', meaning: 'Stuck, needs you', glyph: 'M6 3.3V6.6M6 8.7h.01' },
  paused: { label: 'Paused', meaning: 'Benched or capped, costs nothing', glyph: 'M4.6 3.8V8.2M7.4 3.8V8.2' },
};

export const VISIBLE_STATES: readonly VisibleState[] = ['idle', 'working', 'waiting', 'error', 'paused'];

/** `var(--idle)`, `var(--idle-tint)`, … as defined in tokens.css. */
export function statusVar(state: VisibleState, part?: 'tint' | 'ink' | 'glyph' | 'screen'): string {
  return part ? `var(--${state}-${part})` : `var(--${state})`;
}

export const BOARD_COLUMNS: readonly { readonly key: BoardColumn; readonly label: string; readonly dot: string }[] = [
  { key: 'backlog', label: 'Backlog', dot: 'var(--col-backlog)' },
  { key: 'ready', label: 'Ready', dot: 'var(--col-ready)' },
  { key: 'in_progress', label: 'In progress', dot: 'var(--col-progress)' },
  { key: 'in_review', label: 'In review / QA', dot: 'var(--col-review)' },
  { key: 'blocked', label: 'Blocked', dot: 'var(--col-blocked)' },
  { key: 'done', label: 'Done', dot: 'var(--col-done)' },
];

export type AlertSeverity = 'critical' | 'needs_you' | 'warning' | 'security' | 'info';

export const ALERT_SEVERITY: Readonly<
  Record<AlertSeverity, { readonly label: string; readonly bg: string; readonly fg: string }>
> = {
  critical: { label: 'Critical', bg: 'var(--error-tint)', fg: 'var(--error-ink)' },
  needs_you: { label: 'Needs you', bg: 'var(--decision-subtle)', fg: 'var(--decision-ink)' },
  warning: { label: 'Warning', bg: 'var(--working-tint)', fg: 'var(--working-ink)' },
  security: { label: 'Security', bg: 'var(--strong)', fg: 'var(--strong-ink)' },
  info: { label: 'Info', bg: 'var(--action-subtle)', fg: 'var(--action-ink)' },
};

/** Money states of the budget meter: blue while running, amber from the soft cap, red at the cap. */
export type BudgetMeterState = 'running' | 'soft_cap' | 'frozen';

export function budgetMeterState(spentUsd: number, limitUsd: number, warnFraction = 0.8): BudgetMeterState {
  if (limitUsd <= 0 || spentUsd >= limitUsd) return 'frozen';
  if (spentUsd >= limitUsd * warnFraction) return 'soft_cap';
  return 'running';
}
