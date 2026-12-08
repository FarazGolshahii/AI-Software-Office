// The side panel's mini live stream: which lines it shows and how it colours them.

import { describe, expect, it } from 'vitest';
import type { StreamView } from '../../stores/streams';
import { isStreaming, lineKind, tail } from './LiveStream';

const view = (lines: string[], partial = ''): StreamView => ({ epoch: 1, path: 'src/a.ts', taskId: null, first: 0, lines, partial });

describe('tail', () => {
  it('ends with the line still being written', () => {
    expect(tail(view(['a', 'b', 'c', 'd', 'e'], 'f'), 3)).toEqual(['d', 'e', 'f']);
    expect(tail(view(['a', 'b', 'c', 'd', 'e'], 'f'), 1)).toEqual(['f']);
  });

  it('takes the last complete lines when nothing is being written', () => {
    expect(tail(view(['a', 'b', 'c', 'd', 'e']), 3)).toEqual(['c', 'd', 'e']);
  });

  it('shows what there is', () => {
    expect(tail(view(['a'], 'b'), 7)).toEqual(['a', 'b']);
    expect(tail(view([]), 7)).toEqual([]);
    expect(tail(null, 7)).toEqual([]);
    expect(tail(view(['a']), 0)).toEqual([]);
  });

  it('copies only the lines it shows', () => {
    const lines = Array.from({ length: 5000 }, (_, i) => `line ${i}`);
    const shown = tail(view(lines, 'next'), 7);
    expect(shown).toEqual([...lines.slice(-6), 'next']);
    expect(lines).toHaveLength(5000);
  });
});

describe('lineKind', () => {
  it('colours diff marks, test results and hunks', () => {
    expect(lineKind('+ const a = 1;')).toBe('add');
    expect(lineKind('  ✓ moves the card')).toBe('add');
    expect(lineKind('- const a = 0;')).toBe('del');
    expect(lineKind('  ✕ rolls back on 409')).toBe('del');
    expect(lineKind('@@ -1,4 +1,6 @@')).toBe('hunk');
    expect(lineKind('12 passed')).toBe('hunk');
    expect(lineKind('+++ b/src/a.ts')).toBe('ctx');
    expect(lineKind('const a = 1;')).toBe('ctx');
  });
});

describe('isStreaming', () => {
  it('lasts three seconds after the last chunk', () => {
    expect(isStreaming(0, 10_000)).toBe(false);
    expect(isStreaming(10_000, 12_999)).toBe(true);
    expect(isStreaming(10_000, 13_000)).toBe(false);
  });
});
