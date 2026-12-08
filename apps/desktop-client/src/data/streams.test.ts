// Token stream ring buffers (technical PRD §8.1, plan P2.2): 5,000 lines per buffer, and each
// watcher receives every line exactly once, with line numbers that survive overflow. A snapshot's
// recent tokens seed the buffers and continue what a watcher already holds.

import { describe, expect, it } from 'vitest';
import type { AgentStreams, StreamTail } from '../protocol';
import { LineRing, MAX_FILES_PER_AGENT, RING_CAPACITY, StreamCursor, StreamStore } from './streams';

const AGENT = 'agt_kai';

function lines(from: number, count: number, label = 'line'): string {
  return Array.from({ length: count }, (_, i) => `${label} ${from + i}\n`).join('');
}

/** What the daemon holds of one stream. */
function tail(firstLine: number, text: string, path: string | null = null, taskId: string | null = 'tsk_1'): StreamTail {
  return { task_id: taskId, path, first_line: firstLine, text };
}

/** One agent's entry in `OfficeSnapshot.streams`. */
function tails(over: Partial<AgentStreams> = {}): AgentStreams {
  return { agent_id: AGENT, thought: null, code: [], active_path: null, ...over };
}

describe('LineRing', () => {
  it('splits lines, carries the partial one over and drops carriage returns', () => {
    const r = new LineRing(10);
    r.append('const a');
    r.append(' = 1;\r\nconst b = 2;\nlet');
    expect(r.since(0)).toEqual({ first: 0, lines: ['const a = 1;', 'const b = 2;'] });
    expect(r.partial).toBe('let');
    r.append(' c;\n');
    expect(r.since(2)).toEqual({ first: 2, lines: ['let c;'] });
    expect(r.partial).toBe('');
    expect(r.total).toBe(3);
  });

  it('keeps the newest lines when full, numbered from the start of the stream', () => {
    const r = new LineRing(5);
    r.append(lines(0, 12));
    expect(r.length).toBe(5);
    expect(r.first).toBe(7);
    expect(r.since(0)).toEqual({ first: 7, lines: ['line 7', 'line 8', 'line 9', 'line 10', 'line 11'] });
    expect(r.since(10).lines).toEqual(['line 10', 'line 11']);
    expect(r.text()).toBe('line 7\nline 8\nline 9\nline 10\nline 11');
  });

  it('continues from the tail the daemon sends when it agrees with what is held', () => {
    const r = new LineRing(10);
    r.append('one\ntw');
    const epoch = r.epoch;
    r.sync(0, 'one\ntwo\nthree\nfo');
    expect([r.epoch, r.text(), r.total]).toEqual([epoch, 'one\ntwo\nthree\nfo', 3]);

    // The daemon dropped lines the ring still holds: they stay, the end is appended.
    r.sync(2, 'three\nfour\nfive\n');
    expect([r.epoch, r.first, r.text()]).toEqual([epoch, 0, 'one\ntwo\nthree\nfour\nfive']);
    const v = r.version;
    r.sync(4, 'five\n');
    expect([r.epoch, r.version]).toEqual([epoch, v]);
  });

  it('takes the tail as a new trace when it does not continue what is held', () => {
    const cases: [string, number, string][] = [
      ['other lines', 0, 'uno\ndos\n'],
      ['a gap after the held lines', 5, 'six\n'],
      ['fewer lines than held', 0, 'one\n'],
      ['another partial line', 2, 'tx'],
    ];
    for (const [why, first, text] of cases) {
      const r = new LineRing(10);
      r.append('one\ntwo\nth');
      const epoch = r.epoch;
      r.sync(first, text);
      expect(r.epoch, why).not.toBe(epoch);
      expect([r.first, r.total, r.text()], why).toEqual([first, first + text.split('\n').length - 1, text.replace(/\n$/, '')]);
    }
  });

  it('changes its version on every change and empties on clear', () => {
    const r = new LineRing(3);
    const v = r.version;
    r.append('');
    expect(r.version).toBe(v);
    r.append('a');
    expect(r.version).not.toBe(v);
    const epoch = r.epoch;
    r.clear();
    expect([r.total, r.length, r.partial, r.text()]).toEqual([0, 0, '', '']);
    expect(r.epoch).not.toBe(epoch);
  });
});

describe('StreamStore', () => {
  it('hands each watcher every line exactly once', () => {
    const s = new StreamStore();
    const a = new StreamCursor();
    s.append(AGENT, 'THOUGHT', 'one\ntw', null, 'tsk_1', 0);
    expect(s.patches(AGENT, a)).toEqual([
      { stream: 'THOUGHT', path: null, taskId: 'tsk_1', reset: true, removed: false, first: 0, lines: ['one'], partial: 'tw' },
    ]);
    s.append(AGENT, 'THOUGHT', 'o\nthree\n', null, 'tsk_1', 10);
    expect(s.patches(AGENT, a)).toEqual([
      { stream: 'THOUGHT', path: null, taskId: 'tsk_1', reset: false, removed: false, first: 1, lines: ['two', 'three'], partial: '' },
    ]);
    expect(s.patches(AGENT, a)).toEqual([]);

    // A second watcher starts from everything still held.
    const b = new StreamCursor();
    expect(s.patches(AGENT, b)[0]).toMatchObject({ reset: true, first: 0, lines: ['one', 'two', 'three'] });
  });

  it('sends a lagging watcher what is still held, with its real line numbers', () => {
    const s = new StreamStore();
    const c = new StreamCursor();
    s.append(AGENT, 'THOUGHT', 'first\n', null, null, 0);
    s.patches(AGENT, c);
    s.append(AGENT, 'THOUGHT', lines(1, RING_CAPACITY + 9), null, null, 1);
    const [p] = s.patches(AGENT, c);
    expect(p.reset).toBe(true);
    expect(p.first).toBe(10);
    expect(p.lines).toHaveLength(RING_CAPACITY);
    expect(p.lines[0]).toBe('line 10');
    expect(p.lines[p.lines.length - 1]).toBe(`line ${RING_CAPACITY + 9}`);
  });

  it('starts a fresh reasoning trace for a new task, however long the old one was', () => {
    const s = new StreamStore();
    const c = new StreamCursor();
    s.append(AGENT, 'THOUGHT', 'old\n', null, 'tsk_1', 0);
    s.patches(AGENT, c);
    // The new trace is already as long as the old one by the next flush.
    s.append(AGENT, 'THOUGHT', 'new\nmore\n', null, 'tsk_2', 1);
    expect(s.patches(AGENT, c)).toEqual([
      { stream: 'THOUGHT', path: null, taskId: 'tsk_2', reset: true, removed: false, first: 0, lines: ['new', 'more'], partial: '' },
    ]);
  });

  it('writes path-less chunks to the file in progress', () => {
    const s = new StreamStore();
    const c = new StreamCursor();
    s.append(AGENT, 'CODE', 'a\n', 'src/a.ts', 'tsk_1', 0);
    s.append(AGENT, 'CODE', 'b\n', null, 'tsk_1', 1);
    expect(s.patches(AGENT, c)).toEqual([
      { stream: 'CODE', path: 'src/a.ts', taskId: 'tsk_1', reset: true, removed: false, first: 0, lines: ['a', 'b'], partial: '' },
    ]);
    expect(s.info(AGENT, 1)).toMatchObject({ files: ['src/a.ts'], activePath: 'src/a.ts' });
  });

  it('keeps the 12 most recent files and tells watchers which one fell out', () => {
    const s = new StreamStore();
    const c = new StreamCursor();
    for (let i = 0; i < MAX_FILES_PER_AGENT; i++) s.append(AGENT, 'CODE', `${i}\n`, `f${i}.ts`, null, i);
    s.patches(AGENT, c);
    s.append(AGENT, 'CODE', 'x\n', 'f12.ts', null, 99);
    const out = s.patches(AGENT, c);
    expect(out).toContainEqual({ stream: 'CODE', path: 'f0.ts', taskId: null, reset: true, removed: true, first: 0, lines: [], partial: '' });
    expect(out).toContainEqual({ stream: 'CODE', path: 'f12.ts', taskId: null, reset: true, removed: false, first: 0, lines: ['x'], partial: '' });
    expect(out).toHaveLength(2);
    expect(s.info(AGENT, 99).files).toEqual([...Array.from({ length: 11 }, (_, i) => `f${i + 1}.ts`), 'f12.ts']);
  });

  it('starts each turn with a clean code view, even for the same file', () => {
    const s = new StreamStore();
    const c = new StreamCursor();
    s.append(AGENT, 'CODE', 'old\n', 'src/a.ts', 'tsk_1', 0);
    s.patches(AGENT, c);
    s.resetCode(AGENT);
    // The new turn writes the same file again before the next flush.
    s.append(AGENT, 'CODE', 'new\n', 'src/a.ts', 'tsk_1', 1);
    expect(s.patches(AGENT, c)).toEqual([
      { stream: 'CODE', path: 'src/a.ts', taskId: 'tsk_1', reset: true, removed: false, first: 0, lines: ['new'], partial: '' },
    ]);
  });

  it('drops the tabs of files a new turn has not written yet', () => {
    const s = new StreamStore();
    const c = new StreamCursor();
    s.append(AGENT, 'CODE', 'old\n', 'src/a.ts', 'tsk_1', 0);
    s.patches(AGENT, c);
    s.resetCode(AGENT);
    expect(s.patches(AGENT, c)).toEqual([
      { stream: 'CODE', path: 'src/a.ts', taskId: null, reset: true, removed: true, first: 0, lines: [], partial: '' },
    ]);
    expect(s.info(AGENT, 1)).toMatchObject({ files: [], activePath: null });
  });

  it('forgets a dismissed agent', () => {
    const s = new StreamStore();
    const c = new StreamCursor();
    s.append(AGENT, 'THOUGHT', 'x\n', null, null, 0);
    s.append(AGENT, 'CODE', 'y\n', 'a.ts', null, 0);
    s.patches(AGENT, c);
    s.reset(AGENT);
    expect(s.patches(AGENT, c)).toEqual([
      { stream: 'THOUGHT', path: null, taskId: null, reset: true, removed: false, first: 0, lines: [], partial: '' },
      { stream: 'CODE', path: 'a.ts', taskId: null, reset: true, removed: true, first: 0, lines: [], partial: '' },
    ]);
    expect(s.patches(AGENT, c)).toEqual([]);
    expect(s.info(AGENT, 0)).toEqual({ tokensPerSecond: 0, lastChunkAt: 0, files: [], activePath: null });

    // Streaming again later starts from scratch.
    s.append(AGENT, 'THOUGHT', 'back\n', null, null, 5);
    expect(s.patches(AGENT, c)[0]).toMatchObject({ reset: true, first: 0, lines: ['back'] });
  });

  it('estimates tokens per second over the last three seconds', () => {
    const s = new StreamStore();
    s.append(AGENT, 'THOUGHT', 'x'.repeat(1200), null, null, 0);
    s.append(AGENT, 'THOUGHT', 'x'.repeat(1200), null, null, 2000);
    // 2,400 characters ≈ 600 tokens over 3 s.
    expect(s.info(AGENT, 2000).tokensPerSecond).toBe(200);
    // The first chunk has left the window.
    expect(s.info(AGENT, 4500)).toMatchObject({ tokensPerSecond: 100, lastChunkAt: 2000 });
  });

  it('marks changed agents until the flush clears them', () => {
    const s = new StreamStore();
    s.append('agt_a', 'THOUGHT', 'x', null, null, 0);
    s.append('agt_b', 'CODE', 'y', 'b.ts', null, 0);
    expect([...s.dirty].sort()).toEqual(['agt_a', 'agt_b']);
  });
});

describe('StreamStore · the recent tokens a snapshot brings', () => {
  it('seeds an agent mid-turn, numbered where each stream is, but not as streaming', () => {
    const s = new StreamStore();
    s.sync([
      tails({
        thought: tail(3, 'Dispatch first.\nover can be null.\nNext: roll'),
        code: [tail(0, 'a\nb\n', 'src/a.ts'), tail(8, '  return (\n    <Dnd', 'src/b.tsx')],
        active_path: 'src/b.tsx',
      }),
    ]);
    expect(s.patches(AGENT, new StreamCursor())).toEqual([
      { stream: 'THOUGHT', path: null, taskId: 'tsk_1', reset: true, removed: false, first: 3, lines: ['Dispatch first.', 'over can be null.'], partial: 'Next: roll' },
      { stream: 'CODE', path: 'src/a.ts', taskId: 'tsk_1', reset: true, removed: false, first: 0, lines: ['a', 'b'], partial: '' },
      { stream: 'CODE', path: 'src/b.tsx', taskId: 'tsk_1', reset: true, removed: false, first: 8, lines: ['  return ('], partial: '    <Dnd' },
    ]);
    expect(s.info(AGENT, 5000)).toEqual({ tokensPerSecond: 0, lastChunkAt: 0, files: ['src/a.ts', 'src/b.tsx'], activePath: 'src/b.tsx' });
    expect([...s.dirty]).toEqual([AGENT]);

    // The live chunks that follow the snapshot continue the same lines.
    s.append(AGENT, 'CODE', 'Context>\n', null, 'tsk_1', 6000);
    const c = new StreamCursor();
    expect(s.patches(AGENT, c).find((p) => p.path === 'src/b.tsx')).toMatchObject({ first: 8, lines: ['  return (', '    <DndContext>'], partial: '' });
  });

  it('gives a watcher only what it missed while the connection was down', () => {
    const s = new StreamStore();
    const c = new StreamCursor();
    s.append(AGENT, 'THOUGHT', 'one\ntw', null, 'tsk_1', 0);
    s.append(AGENT, 'CODE', 'x\n', 'src/a.ts', 'tsk_1', 0);
    s.patches(AGENT, c);

    s.sync([tails({ thought: tail(0, 'one\ntwo\nthree\n'), code: [tail(0, 'x\ny', 'src/a.ts')], active_path: 'src/a.ts' })]);
    expect(s.patches(AGENT, c)).toEqual([
      { stream: 'THOUGHT', path: null, taskId: 'tsk_1', reset: false, removed: false, first: 1, lines: ['two', 'three'], partial: '' },
      { stream: 'CODE', path: 'src/a.ts', taskId: 'tsk_1', reset: false, removed: false, first: 1, lines: [], partial: 'y' },
    ]);

    // Nothing new: nothing to send.
    s.sync([tails({ thought: tail(0, 'one\ntwo\nthree\n'), code: [tail(0, 'x\ny', 'src/a.ts')], active_path: 'src/a.ts' })]);
    expect(s.patches(AGENT, c)).toEqual([]);
  });

  it('follows what changed in the gap: a new task, a new turn, files and agents that are gone', () => {
    const s = new StreamStore();
    const c = new StreamCursor();
    s.append(AGENT, 'THOUGHT', 'old task\n', null, 'tsk_1', 0);
    s.append(AGENT, 'CODE', 'a\n', 'src/a.ts', 'tsk_1', 0);
    s.append(AGENT, 'CODE', 'b\n', 'src/b.ts', 'tsk_1', 0);
    s.append('agt_gone', 'THOUGHT', 'bye\n', null, 'tsk_9', 0);
    s.patches(AGENT, c);
    const gone = new StreamCursor();
    s.patches('agt_gone', gone);

    // The new task's trace and the new turn's files, written in another order.
    s.sync([tails({ thought: tail(0, 'new task\n', null, 'tsk_2'), code: [tail(0, 'b2\n', 'src/b.ts', 'tsk_2'), tail(0, 'c\n', 'src/c.ts', 'tsk_2')], active_path: 'src/c.ts' })]);
    expect(s.patches(AGENT, c)).toEqual([
      { stream: 'THOUGHT', path: null, taskId: 'tsk_2', reset: true, removed: false, first: 0, lines: ['new task'], partial: '' },
      { stream: 'CODE', path: 'src/b.ts', taskId: 'tsk_2', reset: true, removed: false, first: 0, lines: ['b2'], partial: '' },
      { stream: 'CODE', path: 'src/c.ts', taskId: 'tsk_2', reset: true, removed: false, first: 0, lines: ['c'], partial: '' },
      { stream: 'CODE', path: 'src/a.ts', taskId: null, reset: true, removed: true, first: 0, lines: [], partial: '' },
    ]);
    expect(s.info(AGENT, 0)).toMatchObject({ files: ['src/b.ts', 'src/c.ts'], activePath: 'src/c.ts' });
    expect(s.patches('agt_gone', gone)).toEqual([
      { stream: 'THOUGHT', path: null, taskId: null, reset: true, removed: false, first: 0, lines: [], partial: '' },
    ]);

    // A turn that has written nothing yet, on the same task: the trace stays, the files go.
    s.sync([tails({ thought: tail(0, 'new task\n', null, 'tsk_2') })]);
    expect(s.patches(AGENT, c)).toEqual([
      { stream: 'CODE', path: 'src/b.ts', taskId: null, reset: true, removed: true, first: 0, lines: [], partial: '' },
      { stream: 'CODE', path: 'src/c.ts', taskId: null, reset: true, removed: true, first: 0, lines: [], partial: '' },
    ]);
    expect(s.info(AGENT, 0)).toMatchObject({ files: [], activePath: null });

    // Nobody streaming at all.
    s.sync([]);
    expect(s.patches(AGENT, c)).toEqual([
      { stream: 'THOUGHT', path: null, taskId: null, reset: true, removed: false, first: 0, lines: [], partial: '' },
    ]);
    expect(s.stats()).toEqual([]);
  });
});
