// The code view's edits (plan P2.9, TC-UI-01): append while text streams in, drop the lines that
// left the 5,000-line buffer from the top, take long runs of new lines in steps, and start over
// only when the text is something else.

import { EditorState, type Text } from '@codemirror/state';
import { describe, expect, it } from 'vitest';
import { heldAll, streamEdit, streamStep, streamText, type HeldStream, type StreamEdit, type StreamSource } from './codeStream';

const docOf = (text: string) => EditorState.create({ doc: text }).doc;
const lines = (from: number, to: number) => Array.from({ length: to - from }, (_, i) => `line ${from + i}`);

/** Applies `edit` to an editor holding `before` and returns the text it ends up with. */
function apply(before: string, edit: StreamEdit): string {
  const after = EditorState.create({ doc: before }).update({ changes: edit.changes }).state.doc;
  expect(after.length).toBe(edit.length);
  return after.toString();
}

describe('streamEdit', () => {
  it('does nothing when the text is the same', () => {
    expect(streamEdit(docOf('a\nb'), 'a\nb', 1, 'a\nb', 1)).toBeNull();
  });

  it('appends what was added, finishing the line that was being written', () => {
    const before = 'const a = 1;\nconst b';
    const after = 'const a = 1;\nconst b = 2;\nconst c';
    const edit = streamEdit(docOf(before), before, 1, after, 1)!;
    expect(edit.changes).toEqual([{ from: before.length, insert: ' = 2;\nconst c' }]);
    expect(apply(before, edit)).toBe(after);
  });

  it('drops the lines that left the buffer from the top and appends the new ones', () => {
    const before = [...lines(0, 5), 'par'].join('\n');
    // The buffer moved on by two lines: line 0 and 1 are gone, the partial line was finished.
    const after = [...lines(2, 5), 'partial', 'line 6', 'li'].join('\n');
    const edit = streamEdit(docOf(before), before, 1, after, 3)!;
    const cut = 'line 0\nline 1\n'.length;
    expect(edit.changes).toEqual([
      { from: 0, to: cut },
      { from: before.length, insert: 'tial\nline 6\nli' },
    ]);
    expect(apply(before, edit)).toBe(after);
  });

  it('only drops lines when nothing new arrived after them', () => {
    const before = lines(0, 4).join('\n');
    const after = lines(1, 4).join('\n');
    const edit = streamEdit(docOf(before), before, 10, after, 11)!;
    expect(edit.changes).toEqual([{ from: 0, to: 'line 0\n'.length }]);
    expect(apply(before, edit)).toBe(after);
  });

  it('replaces the text when it is something else', () => {
    const before = lines(0, 3).join('\n');
    // A new turn on the same file: different text, numbered from 1 again.
    const reset = 'export {};';
    const edit = streamEdit(docOf(before), before, 1, reset, 1)!;
    expect(edit.changes).toEqual([{ from: 0, to: before.length, insert: reset }]);
    expect(apply(before, edit)).toBe(reset);
    // The numbering moved on but the kept lines do not start the new text.
    const other = ['other', 'text'].join('\n');
    expect(apply(before, streamEdit(docOf(before), before, 1, other, 2)!)).toBe(other);
    // More lines dropped than the editor holds.
    const far = lines(10, 12).join('\n');
    expect(apply(before, streamEdit(docOf(before), before, 1, far, 11)!)).toBe(far);
    // Numbering that went backwards.
    expect(apply(before, streamEdit(docOf(before), before, 5, before.slice(0, 6), 4)!)).toBe(before.slice(0, 6));
  });

  it('replaces the text when the editor does not hold it character for character', () => {
    // CodeMirror reads CR LF as one line break, so string offsets are not positions.
    const before = 'a\r\nb\r\nc';
    const after = 'b\r\nc\r\nd';
    const edit = streamEdit(docOf(before), before, 1, after, 2)!;
    expect(edit.changes).toEqual([{ from: 0, to: docOf(before).length, insert: after }]);
    expect(apply(before, edit)).toBe('b\nc\nd');
  });
});

const source = (over: Partial<StreamSource> = {}): StreamSource => ({ epoch: 1, first: 0, lines: [], partial: '', ...over });

/** An editor following `src` from `held`, one step at a time, as the code view does. */
class Follower {
  doc: Text;
  held: HeldStream;
  steps = 0;

  constructor(start: StreamSource) {
    this.doc = docOf(streamText(start));
    this.held = heldAll(start);
  }

  /** Takes every step towards `src`; returns the number of steps taken. */
  follow(src: StreamSource, maxLines?: number): number {
    let taken = 0;
    for (;;) {
      const step = streamStep(this.doc, this.held, src, maxLines);
      if (!step) return taken;
      this.doc = EditorState.create({ doc: this.doc }).update({ changes: step.changes }).state.doc;
      this.held = step.held;
      taken++;
      // What the editor holds is always a run of the stream's own lines.
      const rows = src.lines.slice(0, this.held.count).map((l) => l.replace(/\r$/, ''));
      expect(this.doc.toString()).toBe((this.held.partial ? [...rows, this.held.partial] : rows).join('\n'));
      if (!step.more) {
        expect(streamStep(this.doc, this.held, src, maxLines)).toBeNull();
        return taken;
      }
    }
  }
}

describe('streamStep', () => {
  it('is up to date when nothing changed', () => {
    const src = source({ lines: lines(0, 3), partial: 'li' });
    expect(streamStep(docOf(streamText(src)), heldAll(src), src)).toBeNull();
  });

  it('finishes the line being written and appends the new lines', () => {
    const f = new Follower(source({ lines: ['const a = 1;'], partial: 'const b' }));
    const src = source({ lines: ['const a = 1;', 'const b = 2;', 'const c = 3;'], partial: 'con' });
    const step = streamStep(f.doc, f.held, src)!;
    expect(step.changes).toEqual([{ from: f.doc.length, insert: ' = 2;\nconst c = 3;\ncon' }]);
    expect(f.follow(src)).toBe(1);
    expect(f.doc.toString()).toBe(streamText(src));
  });

  it('takes a long run of new lines in steps', () => {
    const f = new Follower(source({ lines: lines(0, 10), partial: 'li' }));
    const src = source({ lines: lines(0, 110), partial: 'tail' });
    // 100 new lines, 40 a step: the line being written is finished in the first, the new
    // partial line only arrives with the last.
    expect(f.follow(src, 40)).toBe(3);
    expect(f.held).toEqual({ epoch: 1, first: 0, count: 110, partial: 'tail' });
    expect(f.doc.toString()).toBe(streamText(src));
  });

  it('drops the lines that left the buffer from the top', () => {
    const f = new Follower(source({ lines: lines(0, 6), partial: 'par' }));
    // The buffer moved on by two lines while the partial line and one more arrived.
    const src = source({ first: 2, lines: [...lines(2, 6), 'partial', 'line 7'], partial: 'li' });
    const step = streamStep(f.doc, f.held, src)!;
    expect(step.changes).toEqual([
      { from: 0, to: 'line 0\nline 1\n'.length },
      { from: f.doc.length, insert: 'tial\nline 7\nli' },
    ]);
    f.follow(src);
    expect(f.held.first).toBe(2);
    expect(f.doc.toString()).toBe(streamText(src));
    // Only dropping: nothing new arrived.
    const later = source({ first: 4, lines: [...lines(4, 6), 'partial', 'line 7'], partial: 'li' });
    expect(f.follow(later)).toBe(1);
    expect(f.doc.toString()).toBe(streamText(later));
  });

  it('starts from an empty editor', () => {
    const f = new Follower(source());
    const src = source({ lines: ['', 'b'], partial: 'c' });
    f.follow(src);
    expect(f.doc.toString()).toBe('\nb\nc');
  });

  it('starts over for a new run of the stream or text that does not follow on', () => {
    const start = source({ lines: lines(0, 4), partial: 'pa' });
    const replaced = (src: StreamSource, from = start) => {
      const doc = docOf(streamText(from));
      const step = streamStep(doc, heldAll(from), src)!;
      expect(step.changes).toEqual([{ from: 0, to: doc.length, insert: streamText(src) }]);
      expect(step.held).toEqual(heldAll(src));
    };
    // A new turn writing the same text again.
    replaced(source({ epoch: 2, lines: lines(0, 4), partial: 'pa' }));
    // Fewer lines than the editor holds; line numbers that went backwards, or moved past
    // everything the editor holds.
    replaced(source({ lines: lines(0, 2) }));
    replaced(source({ first: 1, lines: lines(1, 6) }), source({ first: 2, lines: lines(2, 6) }));
    replaced(source({ first: 9, lines: lines(9, 12) }));
    // Different lines where the kept ones should be.
    replaced(source({ lines: ['other', ...lines(1, 5)] }));
    replaced(source({ first: 1, lines: [...lines(1, 3), 'changed', 'line 4'] }));
    // The line being written changed instead of growing.
    replaced(source({ lines: lines(0, 4), partial: 'xx' }));
    replaced(source({ lines: [...lines(0, 4), 'other'] }));
    // No editor state yet.
    const doc = docOf('');
    expect(streamStep(doc, null, start)!.held).toEqual(heldAll(start));
  });

  it('keeps following lines that end in CR', () => {
    const f = new Follower(source({ lines: ['a\r', 'b\r'], partial: 'c' }));
    expect(f.doc.toString()).toBe('a\nb\nc');
    const src = source({ first: 1, lines: ['b\r', 'c\r', 'd\r'], partial: '' });
    const step = streamStep(f.doc, f.held, src)!;
    // Edited in place, not replaced.
    expect(step.changes).toEqual([
      { from: 0, to: 2 },
      { from: f.doc.length, insert: '\nd' },
    ]);
  });
});
