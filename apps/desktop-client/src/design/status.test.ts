import { describe, expect, it } from 'vitest';
import {
  AGENT_STATE_TO_VISIBLE,
  BOARD_COLUMNS,
  STATUS,
  TASK_STATUS_TO_COLUMN,
  VISIBLE_STATES,
  budgetMeterState,
} from './status';

describe('status model (DS-States)', () => {
  it('maps the four working engine states to Working', () => {
    for (const s of ['MOVING', 'THINKING', 'CODING', 'TESTING'] as const) {
      expect(AGENT_STATE_TO_VISIBLE[s]).toBe('working');
    }
  });

  it('maps every waiting engine state to Waiting, BLOCKED to Error and FROZEN to Paused', () => {
    expect(AGENT_STATE_TO_VISIBLE.WAITING_FOR_PEER).toBe('waiting');
    expect(AGENT_STATE_TO_VISIBLE.WAITING_SLOT).toBe('waiting');
    expect(AGENT_STATE_TO_VISIBLE.PAUSED_HITL).toBe('waiting');
    expect(AGENT_STATE_TO_VISIBLE.BLOCKED).toBe('error');
    expect(AGENT_STATE_TO_VISIBLE.FROZEN).toBe('paused');
  });

  it('keeps tasks that wait on you or rework in the In progress column', () => {
    expect(TASK_STATUS_TO_COLUMN.PAUSED_HITL).toBe('in_progress');
    expect(TASK_STATUS_TO_COLUMN.REJECTED_REWORK).toBe('in_progress');
    expect(TASK_STATUS_TO_COLUMN.BLOCKED).toBe('blocked');
  });

  it('has six board columns, in board order (plan decision D1)', () => {
    expect(BOARD_COLUMNS.map((c) => c.label)).toEqual([
      'Backlog',
      'Ready',
      'In progress',
      'In review / QA',
      'Blocked',
      'Done',
    ]);
  });

  it('gives every visible state a word and a glyph', () => {
    expect(VISIBLE_STATES).toHaveLength(5);
    for (const s of VISIBLE_STATES) {
      expect(STATUS[s].label.length).toBeGreaterThan(0);
      expect(STATUS[s].glyph.startsWith('M')).toBe(true);
    }
  });
});

describe('budgetMeterState (TC-BUDGET-01 thresholds)', () => {
  it('is running below 80% of the cap', () => {
    expect(budgetMeterState(1.42, 5)).toBe('running');
    expect(budgetMeterState(3.99, 5)).toBe('running');
  });

  it('turns amber at 80%', () => {
    expect(budgetMeterState(4, 5)).toBe('soft_cap');
    expect(budgetMeterState(4.12, 5)).toBe('soft_cap');
  });

  it('freezes at 100%', () => {
    expect(budgetMeterState(5, 5)).toBe('frozen');
    expect(budgetMeterState(0, 0)).toBe('frozen');
  });
});
