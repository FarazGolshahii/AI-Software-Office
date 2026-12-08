// The page's mirror of one agent's streams (plan P2.2 / P2.9): what the Inspector's code and
// reasoning tabs show, rebuilt from the worker's patches.

import { describe, expect, it } from 'vitest';
import { RING_CAPACITY, type AgentStreamInfo, type StreamPatch } from '../data/streams';
import { EMPTY_INFO, StreamMirror } from './streams';

function patch(over: Partial<StreamPatch>): StreamPatch {
  return { stream: 'CODE', path: 'src/a.ts', taskId: 'tsk_1', reset: false, removed: false, first: 0, lines: [], partial: '', ...over };
}

const info = (over: Partial<AgentStreamInfo> = {}): AgentStreamInfo => ({ ...EMPTY_INFO, ...over });

describe('StreamMirror', () => {
  it('appends to what it holds and starts over on a reset', () => {
    const m = new StreamMirror();
    m.apply([patch({ stream: 'THOUGHT', path: null, reset: true, lines: ['one'], partial: 'tw' })], info());
    m.apply([patch({ stream: 'THOUGHT', path: null, first: 1, lines: ['two'], partial: '' })], info());
    expect(m.thought).toMatchObject({ first: 0, lines: ['one', 'two'], partial: '', taskId: 'tsk_1' });
    m.apply([patch({ stream: 'THOUGHT', path: null, taskId: 'tsk_2', reset: true, lines: ['fresh'] })], info());
    expect(m.thought).toMatchObject({ first: 0, lines: ['fresh'], taskId: 'tsk_2' });
  });

  it('keeps a tab per file and drops the ones the worker removed', () => {
    const m = new StreamMirror();
    m.apply(
      [patch({ path: 'src/a.ts', reset: true, lines: ['a1'] }), patch({ path: 'src/b.ts', reset: true, lines: ['b1'] })],
      info({ files: ['src/a.ts', 'src/b.ts'], activePath: 'src/b.ts' }),
    );
    expect([...m.files.keys()]).toEqual(['src/a.ts', 'src/b.ts']);
    expect(m.activeFile()?.lines).toEqual(['b1']);

    m.apply([patch({ path: 'src/b.ts', reset: true, removed: true })], info({ files: ['src/a.ts'], activePath: null }));
    expect([...m.files.keys()]).toEqual(['src/a.ts']);
    expect(m.activeFile()?.path).toBe('src/a.ts');

    m.clear();
    expect(m.files.size).toBe(0);
    expect(m.activeFile()).toBeNull();
    expect(m.info).toEqual(EMPTY_INFO);
  });

  it('names each run of a stream, so a view following it knows when to start over', () => {
    const m = new StreamMirror();
    m.apply([patch({ path: 'src/a.ts', reset: true, lines: ['a1'] }), patch({ path: 'src/b.ts', reset: true, lines: ['b1'] })], info());
    const a = m.files.get('src/a.ts')!.epoch;
    expect(m.files.get('src/b.ts')!.epoch).not.toBe(a);
    m.apply([patch({ path: 'src/a.ts', first: 1, lines: ['a2'] })], info());
    expect(m.files.get('src/a.ts')!.epoch).toBe(a);
    // A new turn writes the same file again from the top.
    m.apply([patch({ path: 'src/a.ts', reset: true, lines: ['a1'] })], info());
    expect(m.files.get('src/a.ts')!.epoch).not.toBe(a);
  });

  it('holds at most 5,000 lines, keeping their line numbers', () => {
    const m = new StreamMirror();
    const lines = (from: number, n: number) => Array.from({ length: n }, (_, i) => `line ${from + i}`);
    m.apply([patch({ reset: true, lines: lines(0, RING_CAPACITY - 10) })], info());
    m.apply([patch({ first: RING_CAPACITY - 10, lines: lines(RING_CAPACITY - 10, 30) })], info());
    const file = m.files.get('src/a.ts')!;
    expect(file.lines).toHaveLength(RING_CAPACITY);
    expect(file.first).toBe(20);
    expect(file.lines[0]).toBe('line 20');
    expect(file.lines[file.lines.length - 1]).toBe(`line ${RING_CAPACITY + 19}`);
  });
});
