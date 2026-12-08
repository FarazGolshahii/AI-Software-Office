import { describe, expect, it } from 'vitest';
import { costRows, deliveryKpis, heroLine, mergeCommand, outputGroups, outputKey, timelineRows } from './model';

const START = Date.UTC(2026, 11, 6, 13, 52);

function report(extra: Partial<Parameters<typeof deliveryKpis>[0]> = {}) {
  return {
    total_cost_usd: 2.85,
    first_build_ms: 31 * 60_000,
    tasks_done: 17,
    tasks_total: 17,
    tasks_without_you: 15,
    stepped_in: ['TSK-108', 'TSK-111'],
    user_stories: 4,
    project: { budget_limit_usd: 5, started_at: START, created_at: START - 60_000 },
    ...extra,
  };
}

describe('delivery KPIs', () => {
  it('matches the artboard tiles', () => {
    const [cost, build, alone, story] = deliveryKpis(report());
    expect([cost.value, cost.unit, cost.note]).toEqual(['$2.85', 'of $5.00', '$2.15 left unspent']);
    expect(cost.meter).toBeCloseTo(0.57);
    expect([build.value, build.unit]).toEqual(['31 min', 'from your brief']);
    expect(build.note).toMatch(/^QA approved the first build at \d\d:\d\d$/);
    expect([alone.value, alone.unit, alone.note]).toEqual(['15', 'of 17 tasks', 'You stepped in on TSK-108 and TSK-111']);
    expect([story.value, story.unit, story.note]).toEqual(['$0.71', 'average', '4 stories in the PRD']);
  });

  it('handles the edges', () => {
    const [cost, build, alone, story] = deliveryKpis(report({ total_cost_usd: 5.4, first_build_ms: null, tasks_without_you: 17, stepped_in: [], user_stories: 0 }));
    expect(cost.note).toBe('$0.40 over the cap');
    expect(cost.meter).toBe(1);
    expect(build.value).toBe('—');
    expect(alone.note).toBe('You never had to step in');
    const many = ['TSK-101', 'TSK-102', 'TSK-103', 'TSK-104', 'TSK-105'];
    expect(deliveryKpis(report({ tasks_without_you: 12, stepped_in: many }))[2].note).toBe('You stepped in on TSK-101, TSK-102 and 3 more tasks');
    // A report without the keys still says how many.
    expect(deliveryKpis(report({ stepped_in: [] }))[2].note).toBe('You stepped in on 2 tasks');
    expect(story.value).toBe('—');
    expect(deliveryKpis(report({ total_cost_usd: 5 }))[0].note).toBe('The whole budget, to the cent');
  });

  it('says how much is done', () => {
    expect(heroLine({ tasks_done: 17, tasks_total: 17 }, 'Mia')).toBe('All 17 tasks are done and Mia’s final run passed.');
    expect(heroLine({ tasks_done: 15, tasks_total: 17 }, null)).toBe('15 of 17 tasks are done.');
    expect(heroLine({ tasks_done: 1, tasks_total: 1 }, null)).toBe('The one task is done.');
    expect(mergeCommand('ai-office/task-saas')).toBe('git merge --no-ff ai-office/task-saas');
  });
});

describe('what you got', () => {
  it('groups files by folder', () => {
    expect(outputKey('src/web/App.tsx')).toBe('src/web');
    expect(outputKey('src/main.ts')).toBe('src');
    expect(outputKey('tests/api/tasks.test.ts')).toBe('tests');
    expect(outputKey('README.md')).toBe('README.md');
    expect(outputKey('docs/DECISION_LOG.md')).toBe('docs/DECISION_LOG.md');
    expect(outputKey('package.json')).toBe('package.json');
  });

  it('sums each group and keeps the known files last', () => {
    const groups = outputGroups([
      { path: 'src/web/App.tsx', action: 'CREATED', added: 120, removed: 0 },
      { path: 'src/web/Board.tsx', action: 'CREATED', added: 200, removed: 0 },
      { path: 'src/api/server.ts', action: 'MODIFIED', added: 40, removed: 5 },
      { path: 'README.md', action: 'MODIFIED', added: 30, removed: 2 },
      { path: 'docs/DECISION_LOG.md', action: 'CREATED', added: 12, removed: 0 },
      { path: 'package.json', action: 'MODIFIED', added: 3, removed: 1 },
    ]);
    expect(groups.map((g) => g.path)).toEqual(['src/web', 'src/api', 'package.json', 'README.md', 'docs/DECISION_LOG.md']);
    expect(groups[0]).toMatchObject({ files: 2, added: 320, removed: 0, desc: '2 new files · +320 −0' });
    expect(groups[1].desc).toBe('Changed · +40 −5');
    expect(groups[3].desc).toBe('How to set up and run it · +30 −2');
  });
});

describe('cost and timeline', () => {
  it('draws cost bars relative to the biggest spender', () => {
    const rows = costRows(
      [
        { agent_id: 'a', spent_usd: 0.52 },
        { agent_id: 'b', spent_usd: 0.71 },
        { agent_id: 'c', spent_usd: 0 },
        { agent_id: 'gone', spent_usd: 0.1 },
      ],
      { a: { name: 'Omar' }, b: { name: 'Ravi' } },
    );
    expect(rows.map((r) => [r.name, r.cost, r.width])).toEqual([
      ['Ravi', '$0.71', 100],
      ['Omar', '$0.52', 73.2],
      ['Former employee', '$0.10', 14.1],
    ]);
  });

  it('turns engine labels into the timeline', () => {
    const rows = timelineRows(
      [
        { at: START, label: 'Project started', kind: 'START', detail: '' },
        { at: START + 60_000, label: 'Blueprint approval gate approved', kind: 'GATE', detail: '' },
        { at: START + 90_000, label: 'Blueprint done', kind: 'PHASE', detail: '' },
        { at: START + 120_000, label: 'Build done', kind: 'PHASE', detail: 'Ravi and Kai, 3 tasks; you stepped in on TSK-108.' },
        { at: START + 180_000, label: 'TSK-108 passed after 3 rework rounds', kind: 'REWORK', detail: '' },
        { at: START + 240_000, label: 'Delivered', kind: 'DELIVERED', detail: '' },
      ],
      5,
    );
    expect(rows.map((r) => [r.title, r.desc, r.tone])).toEqual([
      ['Brief', 'You started the project with a $5.00 cap.', 'step'],
      ['Your gate', 'Blueprint approval gate: approved by you.', 'gate'],
      ['Blueprint', 'Every task in this phase is done.', 'step'],
      ['Build', 'Ravi and Kai, 3 tasks; you stepped in on TSK-108.', 'step'],
      ['Rework', 'TSK-108 passed after 3 rework rounds.', 'rework'],
      ['Delivered', 'The last task passed and the project closed.', 'done'],
    ]);
  });
});
