// The data hub that runs inside the SharedWorker (plan P2.2, technical PRD §8.1).
//
// - Owns the one WebSocket to the daemon: `Hello{token, last_seen_seq}` first, reconnect with
//   jittered backoff, a heartbeat, replay or snapshot after a gap (TC-WIRE-01/02).
// - Keeps the normalized office state and fans every applied event out to the pages.
// - Routes commands (`request_id` → `CommandAck`) back to the page that sent them.
// - Holds token streams in ring buffers (seeded from the snapshot's recent tokens) and flushes
//   only the watched agent, 30 times a second.
//
// Everything outside (socket, timers, clock) is injected, so tests drive it with fakes.

import type { ClientCommand, ClientFrame, CommandResult, Envelope, ServerFrame } from '../protocol';
import { decodeFrame, encodeFrame } from './codec';
import type { ClientError, ConnInfo, Endpoint, FromWorker, ToWorker } from './messages';
import { initialConn } from './messages';
import { applyEnvelope, emptyData, fromSnapshot, type OfficeData } from './state';
import { StreamCursor, StreamStore } from './streams';

export const PROTOCOL_VERSION = 1;
export const STREAM_FLUSH_MS = 1000 / 30;
export const BACKOFF_MS = [250, 500, 1000, 2000, 4000, 8000] as const;
export const PING_EVERY_MS = 15_000;
export const SILENCE_LIMIT_MS = 45_000;
export const DEFAULT_COMMAND_TIMEOUT_MS = 30_000;
/** After this many failed attempts in a row the pages are asked to discover the endpoint again. */
export const REDISCOVER_AFTER = 3;
const MAX_QUEUED = 200;
/** Stream info (tokens per second) is resent this often even without new lines. */
const INFO_EVERY_MS = 500;

export interface SocketLike {
  binaryType: string;
  readonly readyState: number;
  send(data: Uint8Array | string): void;
  close(code?: number, reason?: string): void;
  onopen: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  onclose: ((ev: { code: number; reason: string }) => void) | null;
  onerror: ((ev: unknown) => void) | null;
}

export interface PortLike {
  postMessage(message: FromWorker): void;
}

export interface HubDeps {
  openSocket(url: string): SocketLike;
  now(): number;
  setTimeout(fn: () => void, ms: number): unknown;
  clearTimeout(handle: unknown): void;
  setInterval(fn: () => void, ms: number): unknown;
  clearInterval(handle: unknown): void;
  random(): number;
}

export function browserDeps(): HubDeps {
  return {
    openSocket: (url) => new WebSocket(url) as unknown as SocketLike,
    now: () => Date.now(),
    setTimeout: (fn, ms) => setTimeout(fn, ms),
    clearTimeout: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
    setInterval: (fn, ms) => setInterval(fn, ms),
    clearInterval: (h) => clearInterval(h as ReturnType<typeof setInterval>),
    random: () => Math.random(),
  };
}

interface PortState {
  id: number;
  port: PortLike;
  watch: string | null;
  cursor: StreamCursor;
  lastInfoAt: number;
}

interface Pending {
  portId: number;
  id: number;
  command: ClientCommand;
  timer: unknown;
  sent: boolean;
}

const OPEN = 1;

export class Hub {
  state: OfficeData = emptyData();
  conn: ConnInfo;
  readonly streams = new StreamStore();
  private ports = new Map<number, PortState>();
  private nextPortId = 1;
  private nextRequest = 1;
  private socket: SocketLike | null = null;
  private endpoint: Endpoint | null = null;
  private client = 'desktop-client';
  private follow: string | null = null;
  private pending = new Map<string, Pending>();
  /** Request ids of commands waiting for the connection. */
  private queue: string[] = [];
  private retryTimer: unknown = null;
  private pingTimer: unknown = null;
  private flushTimer: unknown = null;
  private lastFrameAt = 0;
  private pingSentAt = new Map<number, number>();
  private stopped = false;
  /** True once a Welcome arrived on the current socket. */
  private welcomed = false;

  constructor(private readonly deps: HubDeps) {
    this.conn = initialConn(deps.now());
  }

  // Pages ------------------------------------------------------------------------------

  /** Registers a page; returns the handler for its messages. */
  attach(port: PortLike): (msg: ToWorker) => void {
    const id = this.nextPortId++;
    const ps: PortState = { id, port, watch: null, cursor: new StreamCursor(), lastInfoAt: 0 };
    this.ports.set(id, ps);
    return (msg) => this.handle(ps, msg);
  }

  get portCount(): number {
    return this.ports.size;
  }

  private post(ps: PortState, msg: FromWorker): void {
    try {
      ps.port.postMessage(msg);
    } catch {
      // A closed page; it is removed on `bye` or when posting keeps failing.
      this.ports.delete(ps.id);
    }
  }

  private broadcast(msg: FromWorker): void {
    for (const ps of [...this.ports.values()]) this.post(ps, msg);
  }

  private handle(ps: PortState, msg: ToWorker): void {
    switch (msg.t) {
      case 'init': {
        this.client = msg.client || this.client;
        if (msg.projectId && !this.follow) this.follow = msg.projectId;
        this.post(ps, { t: 'conn', conn: this.conn });
        if (this.conn.status === 'open' || this.state.lastSeq > 0 || this.state.project) {
          this.post(ps, { t: 'state', state: this.state });
        }
        if (msg.endpoint) this.setEndpoint(msg.endpoint);
        else if (!this.endpoint) this.post(ps, { t: 'need-endpoint', reason: 'no endpoint yet' });
        break;
      }
      case 'endpoint':
        this.setEndpoint(msg.endpoint);
        break;
      case 'cmd':
        this.command(ps, msg.id, msg.command, msg.timeoutMs ?? DEFAULT_COMMAND_TIMEOUT_MS);
        break;
      case 'follow':
        this.follow = msg.projectId;
        this.conn = { ...this.conn, projectId: msg.projectId };
        if (this.isOpen()) this.sendFrame({ type: 'Follow', project_id: msg.projectId });
        break;
      case 'watch':
        ps.watch = msg.agentId;
        ps.cursor = new StreamCursor();
        ps.lastInfoAt = 0;
        this.ensureFlush();
        if (msg.agentId) this.flushPort(ps, this.deps.now(), true);
        break;
      case 'resync':
        this.post(ps, { t: 'state', state: this.state });
        break;
      case 'retry':
        if (this.conn.status === 'reconnecting' || this.conn.status === 'idle') {
          this.cancelRetry();
          this.connect();
        }
        break;
      case 'bye':
        this.detach(ps.id);
        break;
    }
  }

  private detach(id: number): void {
    this.ports.delete(id);
    for (const [rid, p] of this.pending) {
      if (p.portId === id) {
        this.deps.clearTimeout(p.timer);
        this.pending.delete(rid);
      }
    }
    this.ensureFlush();
  }

  // Connection -------------------------------------------------------------------------

  private setEndpoint(endpoint: Endpoint): void {
    const changed = !this.endpoint || this.endpoint.url !== endpoint.url || this.endpoint.token !== endpoint.token;
    this.endpoint = endpoint;
    if (!changed && (this.conn.status === 'open' || this.conn.status === 'connecting')) return;
    if (changed) this.conn = { ...this.conn, attempt: 0 };
    this.cancelRetry();
    this.dropSocket();
    this.connect();
  }

  private setConn(patch: Partial<ConnInfo>): void {
    const statusChanged = patch.status !== undefined && patch.status !== this.conn.status;
    this.conn = { ...this.conn, ...patch, since: statusChanged ? this.deps.now() : this.conn.since };
    this.broadcast({ t: 'conn', conn: this.conn });
  }

  private isOpen(): boolean {
    return this.socket !== null && this.socket.readyState === OPEN && this.welcomed;
  }

  private connect(): void {
    if (this.stopped || !this.endpoint) return;
    const endpoint = this.endpoint;
    this.welcomed = false;
    this.setConn({ status: this.conn.attempt > 0 ? 'reconnecting' : 'connecting', retryAt: null });
    let socket: SocketLike;
    try {
      socket = this.deps.openSocket(endpoint.url);
    } catch (e) {
      this.setConn({ lastError: String(e) });
      this.scheduleRetry();
      return;
    }
    this.socket = socket;
    socket.binaryType = 'arraybuffer';
    socket.onopen = () => {
      if (this.socket !== socket) return;
      this.lastFrameAt = this.deps.now();
      const hello: ClientFrame = {
        type: 'Hello',
        token: endpoint.token,
        client: this.client,
        protocol: PROTOCOL_VERSION,
        last_seen_seq: this.state.lastSeq > 0 ? this.state.lastSeq : null,
        project_id: this.follow,
        encoding: 'MSGPACK',
      };
      socket.send(encodeFrame(hello));
    };
    socket.onmessage = (ev) => {
      if (this.socket !== socket) return;
      this.lastFrameAt = this.deps.now();
      let frame: ServerFrame;
      try {
        frame = decodeFrame(ev.data as ArrayBuffer | string);
      } catch (e) {
        this.setConn({ lastError: `unreadable frame: ${String(e)}` });
        return;
      }
      this.onFrame(frame);
    };
    socket.onerror = () => {
      // `onclose` follows and decides what to do.
    };
    socket.onclose = (ev) => {
      if (this.socket !== socket) return;
      this.socket = null;
      this.welcomed = false;
      this.stopPing();
      this.failPending('ERR_OFFLINE', 'The connection to the office dropped before it answered. Check the result and try again.');
      if (ev.code === 4001) {
        this.setConn({ status: 'unauthorized', lastError: ev.reason || 'the daemon refused the token' });
        this.broadcast({ t: 'need-endpoint', reason: 'unauthorized' });
        // Retry slowly in case no page answers (for example the daemon is restarting).
        this.scheduleRetry();
        return;
      }
      if (ev.code === 4002) {
        this.setConn({ status: 'mismatch', lastError: ev.reason || 'protocol mismatch', retryAt: null });
        return;
      }
      this.setConn({ lastError: ev.reason || (ev.code ? `closed (${ev.code})` : 'closed') });
      this.scheduleRetry();
    };
  }

  private dropSocket(): void {
    const s = this.socket;
    this.socket = null;
    this.welcomed = false;
    this.stopPing();
    if (s) {
      s.onopen = s.onmessage = s.onerror = null;
      s.onclose = null;
      try {
        s.close(1000, 'reconnecting');
      } catch {
        /* already closed */
      }
    }
  }

  private scheduleRetry(): void {
    if (this.stopped) return;
    const attempt = this.conn.attempt + 1;
    const base = BACKOFF_MS[Math.min(attempt - 1, BACKOFF_MS.length - 1)];
    const delay = Math.round(base * (1 + this.deps.random() * 0.2));
    const retryAt = this.deps.now() + delay;
    const status = this.conn.status === 'unauthorized' ? 'unauthorized' : 'reconnecting';
    this.setConn({ status, attempt, retryAt });
    if (attempt % REDISCOVER_AFTER === 0 && status !== 'unauthorized') {
      this.broadcast({ t: 'need-endpoint', reason: 'unreachable' });
    }
    this.cancelRetry();
    this.retryTimer = this.deps.setTimeout(() => {
      this.retryTimer = null;
      this.connect();
    }, delay);
  }

  private cancelRetry(): void {
    if (this.retryTimer !== null) {
      this.deps.clearTimeout(this.retryTimer);
      this.retryTimer = null;
    }
  }

  private startPing(): void {
    this.stopPing();
    this.pingTimer = this.deps.setInterval(() => {
      const now = this.deps.now();
      if (now - this.lastFrameAt > SILENCE_LIMIT_MS) {
        // Silent for too long: treat the socket as dead.
        const s = this.socket;
        this.dropSocket();
        if (s) this.failPending('ERR_OFFLINE', 'The office stopped answering.');
        this.scheduleRetry();
        return;
      }
      const nonce = now;
      this.pingSentAt.set(nonce, now);
      if (this.pingSentAt.size > 8) this.pingSentAt.delete(this.pingSentAt.keys().next().value as number);
      this.sendFrame({ type: 'Ping', nonce });
    }, PING_EVERY_MS);
  }

  private stopPing(): void {
    if (this.pingTimer !== null) {
      this.deps.clearInterval(this.pingTimer);
      this.pingTimer = null;
    }
  }

  private sendFrame(frame: ClientFrame): boolean {
    if (!this.socket || this.socket.readyState !== OPEN) return false;
    try {
      this.socket.send(encodeFrame(frame));
      return true;
    } catch {
      return false;
    }
  }

  // Frames and events ------------------------------------------------------------------

  private onFrame(frame: ServerFrame): void {
    switch (frame.type) {
      case 'Welcome': {
        this.welcomed = true;
        this.follow = frame.project_id ?? this.follow;
        this.setConn({
          status: 'open',
          attempt: 0,
          retryAt: null,
          daemonVersion: frame.daemon_version,
          sessionId: frame.session_id,
          projectId: frame.project_id,
          lastError: null,
        });
        this.startPing();
        this.flushQueue();
        break;
      }
      case 'Envelope':
        this.onEnvelopes([frame.envelope]);
        break;
      case 'Batch':
        this.onEnvelopes(frame.events);
        break;
      case 'Pong': {
        const sent = this.pingSentAt.get(frame.nonce);
        if (sent !== undefined) {
          this.pingSentAt.delete(frame.nonce);
          this.conn = { ...this.conn, latencyMs: this.deps.now() - sent };
        }
        break;
      }
      case 'Error':
        this.setConn({ lastError: frame.error.message });
        break;
    }
  }

  private onEnvelopes(envelopes: readonly Envelope[]): void {
    const forward: Envelope[] = [];
    for (const env of envelopes) {
      const e = env.event;
      if (e.type === 'TokenStreamChunk') {
        this.streams.append(e.agent_id, e.stream_type, e.delta_text, e.path, e.task_id, env.ts || this.deps.now());
        continue;
      }
      if (e.type === 'CommandAck') {
        this.onAck(e.request_id, e.ok, e.error, e.result);
        continue;
      }
      if (e.type === 'OfficeSnapshot') {
        this.state = fromSnapshot(e.snapshot, this.state);
        this.follow = e.snapshot.project?.id ?? this.follow;
        // The agents' recent tokens, cut at the same instant: the chunks that follow continue them.
        if (e.snapshot.streams) this.streams.sync(e.snapshot.streams);
        // The snapshot covers the events before it. Pages get the state as it is right now
        // (posting copies it) and then only what follows, so nothing reaches them twice.
        forward.length = 0;
        this.broadcast({ t: 'state', state: this.state });
        continue;
      }
      if (e.type === 'TurnStarted') this.streams.resetCode(e.turn.agent_id);
      if (e.type === 'AgentUpdated' && e.agent.dismissed_at != null) this.streams.reset(e.agent.id);
      if (applyEnvelope(this.state, env)) forward.push(env);
    }
    if (forward.length) this.broadcast({ t: 'events', envelopes: forward });
    if (this.streams.dirty.size) this.ensureFlush();
  }

  // Commands ---------------------------------------------------------------------------

  private command(ps: PortState, id: number, command: ClientCommand, timeoutMs: number): void {
    const requestId = `r${this.nextRequest++}`;
    const timer = this.deps.setTimeout(() => {
      const p = this.pending.get(requestId);
      if (!p) return;
      this.pending.delete(requestId);
      const queued = this.queue.indexOf(requestId);
      if (queued >= 0) this.queue.splice(queued, 1);
      this.post(ps, {
        t: 'ack',
        id,
        ok: false,
        error: p.sent
          ? { code: 'ERR_TIMEOUT', message: 'The office did not answer in time.' }
          : { code: 'ERR_OFFLINE', message: 'The office is not connected.' },
        result: null,
      });
    }, timeoutMs);
    const pending: Pending = { portId: ps.id, id, command, timer, sent: false };
    this.pending.set(requestId, pending);
    if (this.isOpen()) {
      pending.sent = this.sendFrame({ type: 'Command', request_id: requestId, command });
      if (pending.sent) return;
    }
    if (this.queue.length >= MAX_QUEUED) {
      this.deps.clearTimeout(timer);
      this.pending.delete(requestId);
      this.post(ps, { t: 'ack', id, ok: false, error: { code: 'ERR_OFFLINE', message: 'Too many commands are waiting for the office.' }, result: null });
      return;
    }
    this.queue.push(requestId);
  }

  private flushQueue(): void {
    const queued = this.queue.splice(0);
    for (const requestId of queued) {
      const p = this.pending.get(requestId);
      if (!p) continue;
      p.sent = this.sendFrame({ type: 'Command', request_id: requestId, command: p.command });
    }
  }

  private failPending(code: ClientError['code'], message: string): void {
    for (const [rid, p] of [...this.pending]) {
      if (!p.sent) continue; // queued commands wait for the next connection
      this.deps.clearTimeout(p.timer);
      this.pending.delete(rid);
      const ps = this.ports.get(p.portId);
      if (ps) this.post(ps, { t: 'ack', id: p.id, ok: false, error: { code, message }, result: null });
    }
  }

  private onAck(requestId: string, ok: boolean, error: ClientError | null, result: CommandResult | null): void {
    const p = this.pending.get(requestId);
    if (!p) return;
    this.pending.delete(requestId);
    this.deps.clearTimeout(p.timer);
    // `SwitchProject` moves this connection to another project: its snapshot is the new state.
    if (ok && p.command.type === 'SwitchProject' && result?.kind === 'Snapshot') {
      this.state = fromSnapshot(result.snapshot, this.state);
      this.follow = p.command.project_id;
      this.conn = { ...this.conn, projectId: p.command.project_id };
      this.broadcast({ t: 'conn', conn: this.conn });
      this.broadcast({ t: 'state', state: this.state });
    }
    const ps = this.ports.get(p.portId);
    if (ps) this.post(ps, { t: 'ack', id: p.id, ok, error, result });
  }

  // Streams ----------------------------------------------------------------------------

  private ensureFlush(): void {
    const watching = [...this.ports.values()].some((p) => p.watch);
    if (watching && this.flushTimer === null) {
      this.flushTimer = this.deps.setInterval(() => this.flush(), STREAM_FLUSH_MS);
    } else if (!watching && this.flushTimer !== null) {
      this.deps.clearInterval(this.flushTimer);
      this.flushTimer = null;
    }
  }

  /** One 30 Hz tick: every watcher gets its agent's new lines. */
  flush(): void {
    const now = this.deps.now();
    for (const ps of this.ports.values()) this.flushPort(ps, now, false);
    this.streams.dirty.clear();
  }

  private flushPort(ps: PortState, now: number, force: boolean): void {
    const agentId = ps.watch;
    if (!agentId) return;
    const dirty = this.streams.dirty.has(agentId) || force;
    const infoDue = now - ps.lastInfoAt >= INFO_EVERY_MS;
    if (!dirty && !infoDue) return;
    const patches = dirty ? this.streams.patches(agentId, ps.cursor) : [];
    if (!patches.length && !infoDue && !force) return;
    ps.lastInfoAt = now;
    this.post(ps, { t: 'stream', agentId, patches, info: this.streams.info(agentId, now) });
  }

  // Lifecycle --------------------------------------------------------------------------

  /** Stops everything (tests). */
  stop(): void {
    this.stopped = true;
    this.cancelRetry();
    this.dropSocket();
    if (this.flushTimer !== null) this.deps.clearInterval(this.flushTimer);
    this.flushTimer = null;
    for (const p of this.pending.values()) this.deps.clearTimeout(p.timer);
    this.pending.clear();
  }
}
