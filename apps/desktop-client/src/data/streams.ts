// Ring buffers for live token streams (technical PRD §8.1, plan P2.2).
//
// The worker appends every `TokenStreamChunk` here; nothing reaches a page until it `watch`es
// an agent, and then only that agent's new lines, at most 30 times a second. Each buffer keeps
// the last 5,000 complete lines plus the line still being written. A snapshot brings the
// daemon's recent tokens (`OfficeSnapshot.streams`), so a page that connects mid-turn shows
// what the team is writing right away.

import type { AgentStreams as AgentTails } from '../protocol';

export const RING_CAPACITY = 5000;
/** Code files remembered per agent (the inspector's file tabs). */
export const MAX_FILES_PER_AGENT = 12;
/** Window for the tokens-per-second estimate. */
const RATE_WINDOW_MS = 3000;

let epochs = 0;

export class LineRing {
  private readonly buf: string[];
  private head = 0;
  private size = 0;
  /** Complete lines ever pushed; absolute index of the next line. */
  total = 0;
  /** The line still being streamed (no newline yet). */
  partial = '';
  /** Bumped on every change, so watchers can skip untouched buffers. */
  version = 0;
  /**
   * Which contents these are: new for every ring and on every `clear`, so a watcher never takes
   * a fresh trace (a new task, a new turn writing the same file) for the one it already holds.
   */
  epoch = ++epochs;

  constructor(readonly capacity = RING_CAPACITY) {
    this.buf = new Array<string>(capacity);
  }

  /** Absolute index of the oldest line still held. */
  get first(): number {
    return this.total - this.size;
  }

  get length(): number {
    return this.size;
  }

  private push(line: string): void {
    if (this.size < this.capacity) {
      this.buf[(this.head + this.size) % this.capacity] = line;
      this.size++;
    } else {
      this.buf[this.head] = line;
      this.head = (this.head + 1) % this.capacity;
    }
    this.total++;
  }

  append(text: string): void {
    if (!text) return;
    let start = 0;
    for (;;) {
      const nl = text.indexOf('\n', start);
      if (nl < 0) break;
      let piece = text.slice(start, nl);
      if (piece.endsWith('\r')) piece = piece.slice(0, -1);
      this.push(this.partial + piece);
      this.partial = '';
      start = nl + 1;
    }
    this.partial += text.slice(start);
    this.version++;
  }

  /** Complete lines with absolute index ≥ `from` (clamped to what is still held). */
  since(from: number): { first: number; lines: string[] } {
    const begin = Math.max(from, this.first);
    const lines: string[] = [];
    for (let abs = begin; abs < this.total; abs++) {
      lines.push(this.buf[(this.head + (abs - this.first)) % this.capacity]);
    }
    return { first: begin, lines };
  }

  /** Every held line plus the partial one, for tests and copy-out. */
  text(): string {
    const { lines } = this.since(0);
    return this.partial ? [...lines, this.partial].join('\n') : lines.join('\n');
  }

  clear(): void {
    this.head = 0;
    this.size = 0;
    this.total = 0;
    this.partial = '';
    this.version++;
    this.epoch = ++epochs;
  }

  /** Replaces the contents with `text`, whose first line is line `first` of the stream. */
  seed(first: number, text: string): void {
    this.clear();
    this.total = first;
    this.append(text);
  }

  /**
   * Brings the ring up to the daemon's tail of the same stream: `text` from line `first` on.
   * When what the ring holds agrees with it, only the missing end is appended and watchers keep
   * their place; otherwise the tail replaces it, as a new epoch.
   */
  sync(first: number, text: string): void {
    const tail = splitLines(text);
    const end = first + tail.lines.length;
    const at = this.total;
    const agrees =
      at >= first &&
      at <= end &&
      (at < end ? tail.lines[at - first] : tail.partial).startsWith(this.partial) &&
      this.since(first).lines.every((line, i) => line === tail.lines[Math.max(this.first, first) - first + i]);
    if (!agrees) {
      this.seed(first, text);
      return;
    }
    if (at === end) {
      this.append(tail.partial.slice(this.partial.length));
      return;
    }
    const rest = tail.lines.slice(at - first);
    rest[0] = rest[0].slice(this.partial.length);
    this.append(`${rest.join('\n')}\n${tail.partial}`);
  }
}

/** `text` as `LineRing.append` would split it: complete lines and the one still being written. */
function splitLines(text: string): { lines: string[]; partial: string } {
  const lines = text.split('\n');
  const partial = lines.pop() ?? '';
  return { lines: lines.map((l) => (l.endsWith('\r') ? l.slice(0, -1) : l)), partial };
}

/** One stream patch for a page: lines to append (or a reset) and the current partial line. */
export interface StreamPatch {
  stream: 'THOUGHT' | 'CODE';
  /** File the CODE stream writes; null for THOUGHT. */
  path: string | null;
  taskId: string | null;
  /** Replace what the page holds instead of appending. */
  reset: boolean;
  /** The file left the buffer (a new turn, or more than 12 files); drop its tab. */
  removed: boolean;
  /** Absolute index of `lines[0]` (line numbers survive ring overflow). */
  first: number;
  lines: string[];
  partial: string;
}

export interface AgentStreamInfo {
  /** Approximate tokens per second over the last few seconds (chars / 4). */
  tokensPerSecond: number;
  /** When the last chunk arrived. */
  lastChunkAt: number;
  /** CODE files in the order they were first written, most recent last. */
  files: string[];
  /** The file written most recently. */
  activePath: string | null;
}

/** Lines one buffer holds and has ever received (diagnostics, TC-UI-01). */
export interface RingStats {
  lines: number;
  total: number;
}

export interface AgentStreamStats {
  agentId: string;
  thought: RingStats;
  files: (RingStats & { path: string })[];
}

interface FileBuffer {
  ring: LineRing;
  taskId: string | null;
}

class AgentStreams {
  readonly thought = new LineRing();
  thoughtTask: string | null = null;
  readonly code = new Map<string, FileBuffer>();
  activePath: string | null = null;
  lastChunkAt = 0;
  private samples: { at: number; chars: number }[] = [];

  record(at: number, chars: number): void {
    this.lastChunkAt = at;
    this.samples.push({ at, chars });
    const cutoff = at - RATE_WINDOW_MS;
    while (this.samples.length && this.samples[0].at < cutoff) this.samples.shift();
  }

  rate(now: number): number {
    const cutoff = now - RATE_WINDOW_MS;
    let chars = 0;
    for (const s of this.samples) if (s.at >= cutoff) chars += s.chars;
    return Math.round(chars / 4 / (RATE_WINDOW_MS / 1000));
  }
}

/** Where a watcher is in one ring. */
interface RingMark {
  epoch: number;
  total: number;
  version: number;
}

/** Per-watcher read positions, so each page receives every line exactly once. */
export class StreamCursor {
  /** Null until the watcher has been sent the reasoning trace. */
  thought: RingMark | null = null;
  code = new Map<string, RingMark>();
}

function mark(r: LineRing): RingMark {
  return { epoch: r.epoch, total: r.total, version: r.version };
}

/** What a watcher at `at` is missing from `r`: new lines, or everything held after a reset. */
function catchUp(r: LineRing, at: RingMark | null | undefined): Pick<StreamPatch, 'reset' | 'first' | 'lines' | 'partial'> {
  const reset = !at || at.epoch !== r.epoch || at.total < r.first || at.total > r.total;
  const { first, lines } = r.since(reset ? r.first : at.total);
  return { reset, first, lines, partial: r.partial };
}

export class StreamStore {
  private readonly agents = new Map<string, AgentStreams>();
  /** Agents changed since the last flush. */
  readonly dirty = new Set<string>();

  private get(agentId: string): AgentStreams {
    let a = this.agents.get(agentId);
    if (!a) {
      a = new AgentStreams();
      this.agents.set(agentId, a);
    }
    return a;
  }

  append(agentId: string, stream: 'THOUGHT' | 'CODE', text: string, path: string | null, taskId: string | null, at: number): void {
    const a = this.get(agentId);
    a.record(at, text.length);
    if (stream === 'THOUGHT') {
      if (taskId && a.thoughtTask && taskId !== a.thoughtTask) {
        // A new task starts a fresh reasoning trace.
        a.thought.clear();
      }
      a.thoughtTask = taskId ?? a.thoughtTask;
      a.thought.append(text);
    } else {
      // The engine's final flush of a turn carries no path: it belongs to the file in progress.
      const key = path ?? a.activePath ?? '(untitled)';
      let file = a.code.get(key);
      if (!file) {
        file = { ring: new LineRing(), taskId };
        a.code.set(key, file);
        if (a.code.size > MAX_FILES_PER_AGENT) {
          const oldest = a.code.keys().next().value;
          if (oldest !== undefined && oldest !== key) a.code.delete(oldest);
        }
      }
      file.taskId = taskId ?? file.taskId;
      file.ring.append(text);
      a.activePath = key;
    }
    this.dirty.add(agentId);
  }

  info(agentId: string, now: number): AgentStreamInfo {
    const a = this.agents.get(agentId);
    if (!a) return { tokensPerSecond: 0, lastChunkAt: 0, files: [], activePath: null };
    return {
      tokensPerSecond: a.rate(now),
      lastChunkAt: a.lastChunkAt,
      files: [...a.code.keys()],
      activePath: a.activePath,
    };
  }

  /** What every buffer holds right now. */
  stats(): AgentStreamStats[] {
    return [...this.agents].map(([agentId, a]) => ({
      agentId,
      thought: { lines: a.thought.length, total: a.thought.total },
      files: [...a.code].map(([path, f]) => ({ path, lines: f.ring.length, total: f.ring.total })),
    }));
  }

  /**
   * Takes the daemon's recent tokens from a snapshot. They cover every agent with something on
   * screen: an agent or a file they leave out is dropped, a buffer that agrees with its tail keeps
   * its lines and epoch (a watcher gets only what it missed), and any other one is replaced.
   * When the tokens arrived is unknown, so they do not count as streaming.
   */
  sync(tails: readonly AgentTails[]): void {
    const listed = new Set<string>();
    for (const t of tails) {
      listed.add(t.agent_id);
      const a = this.get(t.agent_id);
      if (t.thought) {
        const { task_id, first_line, text } = t.thought;
        if (task_id && a.thoughtTask && task_id !== a.thoughtTask) a.thought.seed(first_line, text);
        else a.thought.sync(first_line, text);
        a.thoughtTask = task_id ?? a.thoughtTask;
      } else if (a.thought.total || a.thought.partial) {
        a.thought.clear();
        a.thoughtTask = null;
      }
      // Rebuilt in the daemon's order: the order the files were first written.
      const held = new Map(a.code);
      a.code.clear();
      for (const tail of t.code) {
        const path = tail.path ?? '(untitled)';
        let file = held.get(path);
        if (file && (!tail.task_id || !file.taskId || tail.task_id === file.taskId)) {
          file.ring.sync(tail.first_line, tail.text);
        } else {
          file = { ring: new LineRing(), taskId: null };
          file.ring.seed(tail.first_line, tail.text);
        }
        file.taskId = tail.task_id ?? file.taskId;
        a.code.set(path, file);
      }
      a.activePath = t.active_path ?? [...a.code.keys()].pop() ?? null;
      this.dirty.add(t.agent_id);
    }
    for (const agentId of [...this.agents.keys()]) if (!listed.has(agentId)) this.reset(agentId);
  }

  /** Forget an agent's buffers (dismissed). */
  reset(agentId: string): void {
    this.agents.delete(agentId);
    this.dirty.add(agentId);
  }

  /** A new turn starts with a clean code view; the reasoning trace carries on. */
  resetCode(agentId: string): void {
    const a = this.agents.get(agentId);
    if (!a || a.code.size === 0) return;
    a.code.clear();
    a.activePath = null;
    this.dirty.add(agentId);
  }

  /** Patches that bring a watcher holding `cursor` up to date, advancing the cursor. */
  patches(agentId: string, cursor: StreamCursor): StreamPatch[] {
    const a = this.agents.get(agentId);
    const out: StreamPatch[] = [];
    if (!a) {
      // Forgotten (dismissed): empty whatever this watcher was shown.
      if (cursor.thought) {
        out.push({ stream: 'THOUGHT', path: null, taskId: null, reset: true, removed: false, first: 0, lines: [], partial: '' });
      }
      for (const path of cursor.code.keys()) {
        out.push({ stream: 'CODE', path, taskId: null, reset: true, removed: true, first: 0, lines: [], partial: '' });
      }
      cursor.thought = null;
      cursor.code.clear();
      return out;
    }
    const t = a.thought;
    const at = cursor.thought;
    // A watcher that holds nothing needs nothing for a trace that has not started.
    const thoughtChanged = at ? at.epoch !== t.epoch || at.version !== t.version : t.total > 0 || t.partial !== '';
    if (thoughtChanged) {
      out.push({ stream: 'THOUGHT', path: null, taskId: a.thoughtTask, removed: false, ...catchUp(t, at) });
      cursor.thought = mark(t);
    }
    for (const [path, file] of a.code) {
      const c = cursor.code.get(path);
      const r = file.ring;
      if (c && c.epoch === r.epoch && c.version === r.version) continue;
      out.push({ stream: 'CODE', path, taskId: file.taskId, removed: false, ...catchUp(r, c) });
      cursor.code.set(path, mark(r));
    }
    // Files that fell out of the buffer.
    for (const path of [...cursor.code.keys()]) {
      if (!a.code.has(path)) {
        cursor.code.delete(path);
        out.push({ stream: 'CODE', path, taskId: null, reset: true, removed: true, first: 0, lines: [], partial: '' });
      }
    }
    return out;
  }
}
