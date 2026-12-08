import { describe, expect, it } from 'vitest';
import {
  approveLabel,
  authorName,
  authorNames,
  docBy,
  docFileName,
  gateHeadline,
  gateStage,
  gateState,
  gateWhy,
  noteTarget,
  sendBackLine,
  unlockGroups,
  unlockTaskLine,
} from './model';

const agents = {
  agt_omar: { id: 'agt_omar', name: 'Omar', role: 'ARCHITECT', avatar_tint: '#E6E0FA' },
  agt_lena: { id: 'agt_lena', name: 'Lena', role: 'UI_DESIGNER', avatar_tint: '#FADFEA' },
  agt_kai: { id: 'agt_kai', name: 'Kai', role: 'FRONTEND_DEV', avatar_tint: '#D8EEF1' },
  agt_ravi: { id: 'agt_ravi', name: 'Ravi', role: 'BACKEND_DEV', avatar_tint: '#E3EAD6' },
};

describe('which gate this is', () => {
  it('reads the engine gate titles', () => {
    expect(gateStage({ title: 'Requirements sign-off', phase: 'DISCOVERY' })).toBe('requirements');
    expect(gateStage({ title: 'Blueprint approval gate', phase: 'BLUEPRINT' })).toBe('blueprint');
    expect(gateStage({ title: 'Delivery sign-off', phase: 'VERIFY' })).toBe('delivery');
    expect(gateStage({ title: 'Approve TSK-12 → QA_TESTER', phase: 'BUILD' })).toBe('route');
    expect(gateStage({ title: 'Something custom', phase: 'BLUEPRINT' })).toBe('blueprint');
    expect(gateStage({ title: 'Something custom', phase: 'BUILD' })).toBe('other');
  });

  it('words the header and the approve button per gate', () => {
    expect(gateHeadline('blueprint', { title: 'x' }, [])).toBe('Architecture and UI are ready for your sign-off');
    expect(gateHeadline('route', { title: 'x' }, [{ title: 'Task board UI' }])).toBe('Task board UI is ready for your sign-off');
    expect(gateHeadline('other', { title: 'Legal review' }, [])).toBe('Legal review is waiting for you');
    expect(gateWhy('blueprint', 'Sam')).toBe(
      'You asked to approve the blueprint before code is written, so Sam is holding the pipeline here. Nothing is spent while it waits.',
    );
    expect(approveLabel('blueprint')).toBe('Approve and start the build');
    expect(approveLabel('requirements')).toBe('Approve and start the design');
    expect(approveLabel('delivery')).toBe('Approve and deliver');
  });

  it('knows whether the gate waits', () => {
    expect(gateState({ status: 'PAUSED_HITL' })).toBe('waiting');
    expect(gateState({ status: 'DONE' })).toBe('approved');
    expect(gateState({ status: 'BACKLOG' })).toBe('pending');
  });
});

describe('documents and authors', () => {
  it('labels each tab', () => {
    expect(docFileName('docs/ARCHITECTURE.md')).toBe('ARCHITECTURE.md');
    expect(docBy({ author_agent_id: 'agt_omar', rev_label: 'v1', updated_at: Date.UTC(2026, 0, 1, 12, 0) }, agents)).toMatch(/^Omar · v1 · \d\d:\d\d$/);
    expect(authorName('user', agents)).toBe('You');
    expect(authorName(null, agents)).toBe('The office');
    expect(authorName('agt_gone', agents)).toBe('A former employee');
  });

  it('picks the document the note goes into', () => {
    const docs = [
      { path: 'src/web/styles/tokens.css', kind: 'CSS' },
      { path: 'docs/API_CONTRACTS.md', kind: 'MARKDOWN' },
      { path: 'docs/ARCHITECTURE.md', kind: 'MARKDOWN' },
    ];
    expect(noteTarget('blueprint', docs)).toBe('docs/ARCHITECTURE.md');
    expect(noteTarget('route', docs)).toBe('docs/API_CONTRACTS.md');
    expect(noteTarget('requirements', [{ path: 'docs/PRD.md', kind: 'MARKDOWN' }])).toBe('docs/PRD.md');
    expect(noteTarget('blueprint', [{ path: 'a.css', kind: 'CSS' }])).toBeNull();
  });

  it('names who a send-back returns to', () => {
    const names = authorNames([{ assigned_agent_id: 'agt_omar' }, { assigned_agent_id: 'agt_lena' }, { assigned_agent_id: 'agt_omar' }, { assigned_agent_id: null }], agents);
    expect(names).toEqual(['Omar', 'Lena']);
    expect(sendBackLine(names)).toBe('Sending back routes the note to Omar and Lena as a rework. Your decision is written to DECISION_LOG.md.');
    expect(sendBackLine([])).toMatch(/^Sending back routes the note to the authors/);
  });
});

describe('what the approval unlocks', () => {
  const task = (seq: number, title: string, extra: Partial<{ kind: 'WORK' | 'GATE'; assigned_agent_id: string | null; assigned_role: string }> = {}) => ({
    key: `TSK-${seq}`,
    seq,
    title,
    kind: 'WORK' as const,
    assigned_agent_id: null,
    assigned_role: 'BACKEND_DEV',
    ...extra,
  });

  it('groups work by agent, then by role, with later gates apart', () => {
    const out = unlockGroups(
      [
        task(106, 'Schema'),
        task(111, 'Task board UI', { assigned_role: 'FRONTEND_DEV', assigned_agent_id: 'agt_kai' }),
        task(108, 'Auth'),
        task(120, 'Docs', { assigned_role: 'TECH_WRITER' }),
        task(130, 'Delivery sign-off', { kind: 'GATE', assigned_role: 'CEO' }),
      ],
      agents,
    );
    expect(out.groups.map((g) => [g.name, g.tasks.map((t) => t.seq)])).toEqual([
      ['Ravi', [106, 108]],
      ['Kai', [111]],
      ['Tech writer', [120]],
    ]);
    expect(out.groups[2].tint).toBeNull();
    expect(out.gates).toEqual(['Delivery sign-off']);
  });

  it('lists tasks like the artboard', () => {
    expect(unlockTaskLine([task(106, 'Schema'), task(108, 'Auth'), task(109, 'Workspaces')])).toBe('TSK-106 Schema · 108 Auth · 109 Workspaces');
  });
});
