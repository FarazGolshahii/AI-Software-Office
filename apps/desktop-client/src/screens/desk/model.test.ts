import { describe, expect, it } from 'vitest';
import {
  askNote,
  briefError,
  briefHint,
  capError,
  capText,
  castOf,
  dailyError,
  DEFAULT_GATES,
  defaultDaily,
  fileName,
  gateText,
  isReferenceFile,
  nameError,
  planSteps,
  projectGlyph,
  projectSub,
  projectTarget,
  sortProjects,
  warnLine,
} from './model';

const FULL = [
  { name: 'Nora', role: 'PM_ANALYST' },
  { name: 'Omar', role: 'ARCHITECT' },
  { name: 'Lena', role: 'UI_DESIGNER' },
  { name: 'Kai', role: 'FRONTEND_DEV' },
  { name: 'Ravi', role: 'BACKEND_DEV' },
  { name: 'Mia', role: 'QA_TESTER' },
  { name: 'Sam', role: 'SCRUM_MASTER' },
];

describe('the plan preview', () => {
  it('reads like the artboard for the full team', () => {
    expect(planSteps(castOf(FULL), DEFAULT_GATES).map((s) => s.text)).toEqual([
      'Nora drafts the PRD and user stories.',
      'Omar and Lena design the architecture and UI side by side. Then you approve.',
      'Kai and Ravi build in parallel; Mia tests every handoff.',
      'Bugs go straight back to whoever wrote them.',
      'Sam reports the result, the cost and what is left.',
    ]);
  });

  it('marks every gate that is on', () => {
    const steps = planSteps(castOf(FULL), { after_requirements: true, after_blueprint: false, before_delivery: true });
    expect(steps.map((s) => s.gate)).toEqual([true, false, false, true, false]);
    expect(steps[0].text).toBe('Nora drafts the PRD and user stories. Then you approve.');
    expect(steps[3].text).toBe('Bugs go straight back to whoever wrote them. Then you approve.');
  });

  it('adapts to a smaller team', () => {
    const steps = planSteps(castOf([{ name: 'Ada', role: 'PM_ANALYST' }, { name: 'Kai', role: 'FRONTEND_DEV' }, { name: 'Omar', role: 'ARCHITECT' }]), DEFAULT_GATES);
    expect(steps[1].text).toBe('Omar designs the architecture and UI. Then you approve.');
    expect(steps[2].text).toBe('Kai builds it and tests every handoff.');
    expect(steps[4].text).toBe('You get the result, the cost and what is left.');
    const empty = planSteps(castOf([]), DEFAULT_GATES);
    expect(empty[0].text).toBe('The analyst drafts the PRD and user stories.');
    expect(empty[1].text).toBe('The team settles the architecture and UI. Then you approve.');
    expect(empty[2].text).toBe('The team builds it and tests every handoff.');
  });

  it('names the analyst and the Scrum Master in the hints', () => {
    const c = castOf(FULL);
    expect(briefHint(c)).toBe('Nora turns this into a PRD and asks you questions if anything is unclear.');
    expect(warnLine(c)).toBe('Sam warns you at 80%. At 100% every agent pauses at its next step until you raise the cap.');
    expect(warnLine(castOf([]), 0.75)).toMatch(/^The Scrum Master warns you at 75%/);
    expect(gateText('after_requirements', c).desc).toBe('Review Nora’s PRD before anyone designs.');
    expect(gateText('after_requirements', castOf([])).desc).toBe('Review the PRD before anyone designs.');
    expect(gateText('before_delivery', c).title).toBe('Before delivery');
  });

  it('says what the ask switches do', () => {
    expect(askNote(null)).toBe('Package installs and deleting folders always wait for you.');
    expect(askNote({ install: true, del: true })).toBe('Package installs and deleting folders always wait for you.');
    expect(askNote({ install: true, del: false })).toMatch(/^Package installs always wait/);
    expect(askNote({ install: false, del: true })).toMatch(/^Deleting folders always waits/);
    expect(askNote({ install: false, del: false })).toMatch(/run without asking/);
  });
});

describe('the projects list', () => {
  const p = (id: string, status: 'DRAFT' | 'ACTIVE' | 'PAUSED' | 'COMPLETED' | 'ARCHIVED', updated_at: number) => ({
    id,
    status,
    updated_at,
    spent_usd: 1.42,
    budget_limit_usd: 5,
  });

  it('describes each project like the artboard', () => {
    expect(projectSub(p('a', 'ACTIVE', 0))).toBe('Building · $1.42 of $5.00');
    expect(projectSub(p('a', 'PAUSED', 0))).toBe('Paused · $1.42 of $5.00');
    expect(projectSub({ ...p('a', 'COMPLETED', 0), spent_usd: 2.85 })).toBe('Delivered · $2.85');
    expect(projectSub(p('a', 'DRAFT', 0))).toBe('Draft');
    expect(projectSub(p('a', 'ARCHIVED', 0))).toBe('Archived');
    expect(projectGlyph('ACTIVE')).toBe('building');
    expect(projectGlyph('COMPLETED')).toBe('delivered');
  });

  it('opens each project where its work is', () => {
    expect(projectTarget(p('prj_1', 'DRAFT', 0))).toBe('/desk');
    expect(projectTarget(p('prj_1', 'ACTIVE', 0))).toBe('/office');
    expect(projectTarget(p('prj_1', 'PAUSED', 0))).toBe('/office');
    expect(projectTarget(p('prj 1', 'COMPLETED', 0))).toBe('/projects/prj%201/delivered');
    expect(projectTarget(p('prj_1', 'ARCHIVED', 0))).toBeNull();
  });

  it('lists drafts, then running, delivered and archived work, newest first', () => {
    const list = [p('old', 'ARCHIVED', 9), p('done', 'COMPLETED', 8), p('run', 'ACTIVE', 1), p('pause', 'PAUSED', 5), p('draft', 'DRAFT', 2)];
    expect(sortProjects(list).map((x) => x.id)).toEqual(['draft', 'pause', 'run', 'done', 'old']);
  });
});

describe('the brief form', () => {
  it('checks the name and brief', () => {
    expect(nameError('  ')).toBe('Give the project a name.');
    expect(nameError('Tracker')).toBeNull();
    expect(briefError('')).toMatch(/^Write a brief/);
    expect(briefError('Build a tracker')).toBeNull();
  });

  it('checks the caps', () => {
    expect(capError('')).toBe('Enter a budget cap.');
    expect(capError('abc')).toBe('Use dollars and cents, like 5.00.');
    expect(capError('5.123')).toBe('Use dollars and cents, like 5.00.');
    expect(capError('0')).toBe('The cap must be more than $0.');
    expect(capError('$1,200.50')).toBeNull();
    expect(dailyError('')).toMatch(/turn it off/);
    expect(dailyError('0.00')).toBe('The daily cap must be more than $0.');
    expect(dailyError('2')).toBeNull();
  });

  it('suggests a daily cap and formats amounts', () => {
    expect(defaultDaily(5)).toBe(3);
    expect(defaultDaily(2)).toBe(1);
    expect(defaultDaily(25)).toBe(13);
    expect(defaultDaily(Number.NaN)).toBe(1);
    expect(capText(5)).toBe('5.00');
    expect(capText(Number.NaN)).toBe('');
  });

  it('accepts text references only', () => {
    expect(isReferenceFile('brief.md')).toBe(true);
    expect(isReferenceFile('API.JSON')).toBe(true);
    expect(isReferenceFile('logo.png')).toBe(false);
    expect(isReferenceFile('Makefile')).toBe(false);
    expect(fileName('C:\\Users\\me\\docs\\brief.md')).toBe('brief.md');
    expect(fileName('/home/me/notes.txt')).toBe('notes.txt');
  });
});
