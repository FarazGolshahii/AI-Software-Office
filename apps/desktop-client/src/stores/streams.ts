// A page-side mirror of one agent's live streams (plan P2.2 / P2.9). The worker sends patches at
// most 30 times a second; small views (the side panel's mini stream) read the mirror, and the
// inspector's CodeMirror view also takes each patch as a transaction.

import { batch, createEffect, createSignal, onCleanup, type Accessor } from 'solid-js';
import { RING_CAPACITY, type AgentStreamInfo, type StreamPatch } from '../data/streams';
import { subscribeStream } from './office';

export interface StreamView {
  /**
   * Names one run of the stream: every file and every restart (a new turn writing the same
   * file) gets a new number, so a view that follows the stream knows when to start over.
   */
  epoch: number;
  path: string | null;
  taskId: string | null;
  /** Absolute line number (0-based) of `lines[0]`. */
  first: number;
  lines: string[];
  /** The line still being written. */
  partial: string;
}

let epochs = 0;
const emptyView = (path: string | null = null): StreamView => ({ epoch: ++epochs, path, taskId: null, first: 0, lines: [], partial: '' });

/** A view's lines as one text, ending with the line still being written. */
export function viewText(v: StreamView): string {
  return v.partial ? [...v.lines, v.partial].join('\n') : v.lines.join('\n');
}

export const EMPTY_INFO: AgentStreamInfo = { tokensPerSecond: 0, lastChunkAt: 0, files: [], activePath: null };

export class StreamMirror {
  thought: StreamView = emptyView();
  files = new Map<string, StreamView>();
  info: AgentStreamInfo = EMPTY_INFO;

  apply(patches: readonly StreamPatch[], info: AgentStreamInfo): void {
    for (const p of patches) {
      if (p.stream === 'THOUGHT') {
        this.thought = merge(p.reset ? emptyView() : this.thought, p);
        continue;
      }
      const key = p.path ?? '(untitled)';
      if (p.removed) {
        this.files.delete(key);
        continue;
      }
      const prev = p.reset ? emptyView(key) : (this.files.get(key) ?? emptyView(key));
      this.files.set(key, merge(prev, p));
    }
    this.info = info;
  }

  /** The file written most recently, or the first one. */
  activeFile(): StreamView | null {
    const active = this.info.activePath;
    if (active && this.files.has(active)) return this.files.get(active)!;
    const first = this.files.values().next();
    return first.done ? null : first.value;
  }

  clear(): void {
    this.thought = emptyView();
    this.files.clear();
    this.info = EMPTY_INFO;
  }
}

function merge(view: StreamView, p: StreamPatch): StreamView {
  const lines = p.reset ? [...p.lines] : view.lines.concat(p.lines);
  let first = p.reset ? p.first : view.first;
  if (lines.length > RING_CAPACITY) {
    const drop = lines.length - RING_CAPACITY;
    lines.splice(0, drop);
    first += drop;
  }
  return { epoch: view.epoch, path: p.path ?? view.path, taskId: p.taskId ?? view.taskId, first, lines, partial: p.partial };
}

export interface AgentStream {
  /** Bumps on every patch; read it to re-render. */
  version: Accessor<number>;
  mirror: StreamMirror;
  info: Accessor<AgentStreamInfo>;
  /** Raw patches, for views that append incrementally (CodeMirror). */
  onPatches(fn: (patches: readonly StreamPatch[], info: AgentStreamInfo) => void): () => void;
}

/** Watches the given agent while the calling component lives. */
export function createAgentStream(agentId: Accessor<string | null | undefined>): AgentStream {
  const [version, setVersion] = createSignal(0);
  const [info, setInfo] = createSignal<AgentStreamInfo>(EMPTY_INFO);
  const mirror = new StreamMirror();
  const raw = new Set<(patches: readonly StreamPatch[], info: AgentStreamInfo) => void>();

  createEffect(() => {
    const id = agentId();
    mirror.clear();
    setInfo(EMPTY_INFO);
    setVersion((v) => v + 1);
    if (!id) return;
    const stop = subscribeStream(id, (patches, nextInfo) => {
      mirror.apply(patches, nextInfo);
      for (const fn of raw) fn(patches, nextInfo);
      // One update for both, so the code view redraws once per patch.
      batch(() => {
        setInfo(nextInfo);
        if (patches.length) setVersion((v) => v + 1);
      });
    });
    onCleanup(stop);
  });

  return {
    version,
    mirror,
    info,
    onPatches(fn) {
      raw.add(fn);
      return () => raw.delete(fn);
    },
  };
}
