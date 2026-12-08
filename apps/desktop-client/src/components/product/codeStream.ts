// How the code view keeps up with text that changes under it (plan P2.9, TC-UI-01). A stream
// only grows at the end and, once its 5,000-line buffer is full, loses lines at the top; the
// editor follows with small edits, so the syntax tree is reused instead of rebuilt, and takes a
// long run of new lines in steps, so no single task parses and draws more than a few dozen.

import type { ChangeSpec, Text } from '@codemirror/state';

/** An edit for the editor, and the document length after it. */
export interface StreamEdit {
  changes: ChangeSpec[];
  length: number;
}

/**
 * The edit that turns `before` (what the editor holds, numbered from `beforeFirst`) into `after`
 * (numbered from `afterFirst`). Text that only grew at the end and lost lines at the top is
 * edited in place; anything else replaces the document. Returns null when nothing changed.
 */
export function streamEdit(doc: Text, before: string, beforeFirst: number, after: string, afterFirst: number): StreamEdit | null {
  if (after === before) return null;
  const dropped = afterFirst - beforeFirst;
  // Offsets into `before` are document positions only while the editor holds the text as given
  // (CodeMirror reads CR LF as a single line break).
  if (doc.length === before.length && dropped >= 0 && dropped < doc.lines) {
    const cut = dropped > 0 ? doc.line(dropped + 1).from : 0;
    const kept = before.length - cut;
    if (after.length >= kept && after.startsWith(cut ? before.slice(cut) : before)) {
      const changes: ChangeSpec[] = [];
      if (cut) changes.push({ from: 0, to: cut });
      const insert = after.slice(kept);
      if (insert) changes.push({ from: doc.length, insert });
      return { changes, length: kept + docLength(insert) };
    }
  }
  return { changes: [{ from: 0, to: doc.length, insert: after }], length: docLength(after) };
}

/** Length of `text` once CodeMirror holds it: each CR LF becomes one line break. */
function docLength(text: string): number {
  let n = text.length;
  for (let i = text.indexOf('\r\n'); i >= 0; i = text.indexOf('\r\n', i + 2)) n--;
  return n;
}

/** A live stream as the page mirrors it (`StreamView` in stores/streams.ts). */
export interface StreamSource {
  /** Names one run of the stream; a new run starts the editor over. */
  epoch: number;
  /** Number (0-based) of `lines[0]`. */
  first: number;
  /** Complete lines. */
  lines: readonly string[];
  /** The line still being written. */
  partial: string;
}

/** What the editor holds of a stream. */
export interface HeldStream {
  epoch: number;
  /** Number (0-based) of the editor's first line. */
  first: number;
  /** Complete lines held. */
  count: number;
  /** The editor's last line while it is still being written; '' once it is complete. */
  partial: string;
}

export interface StreamStep {
  changes: ChangeSpec[];
  held: HeldStream;
  /** Lines are still waiting: take the next step in a later task. */
  more: boolean;
}

/** New lines the editor takes in one step. Parsing and drawing them costs about 2 ms. */
export const STREAM_STEP_LINES = 40;

/** A line as the editor stores it: a CR before the line break is part of the break. */
const clean = (line: string) => (line.endsWith('\r') ? line.slice(0, -1) : line);

/** The editor's text for a stream: its lines, then the line still being written. */
export function streamText(src: StreamSource): string {
  const rows = src.lines.map(clean);
  if (src.partial) rows.push(clean(src.partial));
  return rows.join('\n');
}

/** What the editor holds once it shows the whole stream. */
export function heldAll(src: StreamSource): HeldStream {
  return { epoch: src.epoch, first: src.first, count: src.lines.length, partial: clean(src.partial) };
}

/**
 * The next edit that brings the editor (holding `held` as `doc`) closer to `src`: drop the
 * lines that left the buffer, then add at most `maxLines` new lines, finishing the line that was
 * being written. A stream that started over, or text that does not follow on from what the
 * editor holds, replaces the document. Returns null when the editor is up to date.
 */
export function streamStep(doc: Text, held: HeldStream | null, src: StreamSource, maxLines = STREAM_STEP_LINES): StreamStep | null {
  const replace = (): StreamStep => ({ changes: [{ from: 0, to: doc.length, insert: streamText(src) }], held: heldAll(src), more: false });
  if (!held || held.epoch !== src.epoch) return replace();
  const dropped = src.first - held.first;
  const kept = held.count - dropped;
  if (dropped < 0 || kept < 0 || kept > src.lines.length || (dropped > 0 && kept === 0)) return replace();
  // A stream only grows at the end, so lines that match at both ends of what the editor keeps
  // vouch for the lines between them.
  if (kept > 0 && (doc.line(dropped + 1).text !== clean(src.lines[0]) || doc.line(held.count).text !== clean(src.lines[kept - 1]))) {
    return replace();
  }
  const next = kept < src.lines.length ? clean(src.lines[kept]) : clean(src.partial);
  if (held.partial && !next.startsWith(held.partial)) return replace();

  const take = Math.min(src.lines.length - kept, maxLines);
  const more = kept + take < src.lines.length;
  const rows = src.lines.slice(kept, kept + take).map(clean);
  if (!more && src.partial) rows.push(clean(src.partial));
  let insert = rows.join('\n');
  if (held.partial) insert = insert.slice(held.partial.length);
  else if (insert && kept > 0) insert = `\n${insert}`;

  const changes: ChangeSpec[] = [];
  if (dropped > 0) changes.push({ from: 0, to: doc.line(dropped + 1).from });
  if (insert) changes.push({ from: doc.length, insert });
  const now: HeldStream = { epoch: src.epoch, first: src.first, count: kept + take, partial: more ? '' : clean(src.partial) };
  if (!changes.length && now.count === held.count && now.first === held.first && now.partial === held.partial) return null;
  return { changes, held: now, more };
}
