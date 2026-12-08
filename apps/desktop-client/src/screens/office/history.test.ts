import { describe, expect, it } from 'vitest';
import { historyActor, historyLabel } from './history';

const names: Record<string, string> = { agt_omar: 'Omar' };
const nameOf = (id: string) => names[id] ?? 'Someone';

describe('task history lines', () => {
  it('labels events with a word, never the raw event name', () => {
    expect(historyLabel('HandoffDelivered')).toBe('Handoff');
    expect(historyLabel('ApprovalResolved')).toBe('Approval');
    expect(historyLabel('TaskTransitioned')).toBe('Moved');
    expect(historyLabel('ProjectPhaseChanged')).toBe('Project phase changed');
  });

  it('says who acted the way the design does', () => {
    expect(historyActor('agt_omar', 'agt_ravi', nameOf)).toBe('from Omar');
    expect(historyActor('user', 'agt_ravi', nameOf)).toBe('by you');
    expect(historyActor('sam', 'agt_ravi', nameOf)).toBe('from Sam');
    // The inspected agent and the office itself go unsaid.
    expect(historyActor('agt_ravi', 'agt_ravi', nameOf)).toBe('');
    expect(historyActor('system', 'agt_ravi', nameOf)).toBe('');
    expect(historyActor(null, 'agt_ravi', nameOf)).toBe('');
  });
});
