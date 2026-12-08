// The task card's model (Kanban artboard rules): whose card a task in review is.

import { describe, expect, it } from 'vitest';
import { AGENTS, sampleOffice, TASKS } from '../../screens/dev/gallery-data';
import { taskCardModel } from './Task';

describe('a task card in review', () => {
  // As the engine hands work to QA: the author becomes the previous sender, and the assignee is
  // the reviewer once one picks the task up (nobody while it waits).
  const sent = { ...TASKS.t112, assigned_agent_id: null, previous_sender_id: 'agt_kai' };

  it("stays the author's while QA has it", () => {
    const m = taskCardModel(sampleOffice(), { ...sent, assigned_agent_id: 'agt_mia' }, 3);
    expect(m.owner?.name).toBe('Kai');
    expect(m.who).toBe('Kai → Mia');
    expect(m.tag).toEqual({ label: 'In QA', tone: 'info' });
    expect(m.since).toBe(sent.updated_at);
  });

  it('names the author while it waits for a reviewer', () => {
    const d = sampleOffice();
    const free = sampleOffice({ agents: { ...d.agents, agt_mia: { ...AGENTS.mia, current_task_id: null } } });
    const m = taskCardModel(free, sent, 3);
    expect(m.owner?.name).toBe('Kai');
    expect(m.who).toBe('Kai → Mia');
    expect(m.tag).toEqual({ label: 'Queued for QA', tone: 'neutral' });
    expect(m.since, 'no clock until a reviewer has it').toBeNull();
  });
});
