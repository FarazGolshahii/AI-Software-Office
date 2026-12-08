// The data hub that runs in the SharedWorker (plan P2.2), driven with a fake socket and a fake
// clock: the ADR-0011 handshake, TC-WIRE-01 (a short gap is replayed exactly once), TC-WIRE-02
// (a long gap brings a fresh snapshot), reconnects, command routing, and the worker side of
// TC-UI-01 (only the watched agent, at most 30 times a second, 5,000 lines per buffer).
// `hub.e2e.test.ts` runs the same hub against a real daemon.

import { decode, encode } from '@msgpack/msgpack';
import { afterEach, describe, expect, it } from 'vitest';
import type { ClientFrame, Envelope, ServerFrame } from '../protocol';
import { StreamMirror } from '../stores/streams';
import { BACKOFF_MS, Hub, PING_EVERY_MS, REDISCOVER_AFTER, SILENCE_LIMIT_MS, STREAM_FLUSH_MS, type HubDeps, type SocketLike } from './hub';
import type { Endpoint, FromWorker, ToWorker } from './messages';
import { RING_CAPACITY, StreamCursor } from './streams';
import { activity, chunk, envelope, goldenEvent, goldenSnapshot, KAI, PROJECT, range, T0 } from './testing';

const ENDPOINT: Endpoint = { url: 'ws://127.0.0.1:5123/v1', token: 'launch-token' };
const CONNECTING = 0;
const OPEN = 1;
const CLOSED = 3;

/** A socket whose daemon side the test plays. */
class FakeSocket implements SocketLike {
  binaryType = 'blob';
  readyState = CONNECTING;
  sent: ClientFrame[] = [];
  closedWith: { code?: number; reason?: string } | null = null;
  onopen: SocketLike['onopen'] = null;
  onmessage: SocketLike['onmessage'] = null;
  onclose: SocketLike['onclose'] = null;
  onerror: SocketLike['onerror'] = null;

  constructor(readonly url: string) {}

  send(data: Uint8Array | string): void {
    if (this.readyState !== OPEN) throw new Error('the socket is not open');
    this.sent.push((typeof data === 'string' ? JSON.parse(data) : decode(data)) as ClientFrame);
  }

  close(code?: number, reason?: string): void {
    this.closedWith = { code, reason };
    this.readyState = CLOSED;
  }

  accept(): void {
    this.readyState = OPEN;
    this.onopen?.({});
  }

  frame(f: ServerFrame): void {
    const bytes = encode(f, { ignoreUndefined: true });
    this.onmessage?.({ data: bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) });
  }

  drop(code = 1006, reason = ''): void {
    this.readyState = CLOSED;
    this.onclose?.({ code, reason });
  }

  commands(): Extract<ClientFrame, { type: 'Command' }>[] {
    return this.sent.filter((f): f is Extract<ClientFrame, { type: 'Command' }> => f.type === 'Command');
  }
}

/** Timers and a clock that only move when the test says so. */
class Clock {
  now = T0;
  private ids = 0;
  private timers = new Map<number, { at: number; every: number | null; fn: () => void }>();

  deps(sockets: FakeSocket[], random: () => number): HubDeps {
    return {
      openSocket: (url) => {
        const s = new FakeSocket(url);
        sockets.push(s);
        return s;
      },
      now: () => this.now,
      setTimeout: (fn, ms) => this.add(fn, ms, null),
      clearTimeout: (h) => void this.timers.delete(h as number),
      setInterval: (fn, ms) => this.add(fn, ms, ms),
      clearInterval: (h) => void this.timers.delete(h as number),
      random,
    };
  }

  private add(fn: () => void, ms: number, every: number | null): number {
    const id = ++this.ids;
    this.timers.set(id, { at: this.now + ms, every, fn });
    return id;
  }

  /** Runs every timer that falls due within `ms`, in order. */
  advance(ms: number): void {
    const end = this.now + ms;
    for (;;) {
      let due: [number, { at: number; every: number | null; fn: () => void }] | null = null;
      for (const entry of this.timers) if (entry[1].at <= end && (!due || entry[1].at < due[1].at)) due = entry;
      if (!due) break;
      const [id, t] = due;
      this.now = t.at;
      if (t.every !== null) t.at += t.every;
      else this.timers.delete(id);
      t.fn();
    }
    this.now = end;
  }
}

/** One page: what the hub posted to it, cloned the way `postMessage` would. */
class Page {
  inbox: FromWorker[] = [];
  readonly send: (msg: ToWorker) => void;

  constructor(hub: Hub) {
    this.send = hub.attach({ postMessage: (m) => this.inbox.push(structuredClone(m)) });
  }

  of<T extends FromWorker['t']>(t: T): Extract<FromWorker, { t: T }>[] {
    return this.inbox.filter((m): m is Extract<FromWorker, { t: T }> => m.t === t);
  }

  last<T extends FromWorker['t']>(t: T): Extract<FromWorker, { t: T }> | undefined {
    const all = this.of(t);
    return all[all.length - 1];
  }

  take(): FromWorker[] {
    const out = this.inbox;
    this.inbox = [];
    return out;
  }

  /** Sequence numbers of the envelopes the page received as events, in order. */
  seqs(): number[] {
    return this.of('events').flatMap((m) => m.envelopes.map((e) => e.seq));
  }
}

const hubs: Hub[] = [];
afterEach(() => {
  for (const h of hubs.splice(0)) h.stop();
});

function setup(random: () => number = () => 0) {
  const clock = new Clock();
  const sockets: FakeSocket[] = [];
  const hub = new Hub(clock.deps(sockets, random));
  hubs.push(hub);
  const page = new Page(hub);
  page.send({ t: 'init', endpoint: ENDPOINT, client: 'desktop-client/test' });
  return { clock, sockets, hub, page };
}

function welcome(replay: boolean, project: string | null = PROJECT): ServerFrame {
  return { type: 'Welcome', daemon_version: '0.1.0', protocol: 1, session_id: 'ses_1', project_id: project, replay };
}

/** A snapshot as of `lastSeq`; it brings no token streams unless `over` gives them. */
function snapshotAt(lastSeq: number, over: Parameters<typeof goldenSnapshot>[0] = {}): Envelope {
  return envelope(0, { type: 'OfficeSnapshot', snapshot: goldenSnapshot({ last_seq: lastSeq, streams: null, ...over }) });
}

/** Opens the socket and plays the daemon's side of a first connection: Welcome, then a snapshot. */
function open(s: FakeSocket, lastSeq = 120, over: Parameters<typeof goldenSnapshot>[0] = {}): void {
  s.accept();
  s.frame(welcome(false));
  s.frame({ type: 'Envelope', envelope: snapshotAt(lastSeq, over) });
}

/** A successful `CommandAck` with no result. */
function ack(requestId: string): ServerFrame {
  return { type: 'Envelope', envelope: envelope(0, { type: 'CommandAck', request_id: requestId, ok: true, error: null, result: null }) };
}

describe('Hub · the handshake (ADR-0011)', () => {
  it('says Hello with the token first and opens on Welcome', () => {
    const { sockets, page } = setup();
    expect(sockets).toHaveLength(1);
    const s = sockets[0];
    expect(s.url).toBe(ENDPOINT.url);
    expect(s.binaryType).toBe('arraybuffer');
    expect(page.last('conn')?.conn.status).toBe('connecting');

    s.accept();
    expect(s.sent).toEqual([
      { type: 'Hello', token: 'launch-token', client: 'desktop-client/test', protocol: 1, last_seen_seq: null, project_id: null, encoding: 'MSGPACK' },
    ]);
    s.frame(welcome(false));
    expect(page.last('conn')?.conn).toMatchObject({
      status: 'open',
      attempt: 0,
      retryAt: null,
      daemonVersion: '0.1.0',
      sessionId: 'ses_1',
      projectId: PROJECT,
      lastError: null,
    });
    s.frame({ type: 'Envelope', envelope: snapshotAt(120) });
    expect(page.last('state')?.state).toMatchObject({ lastSeq: 120, running: true });
  });

  it('asks the page for an endpoint when it has none', () => {
    const clock = new Clock();
    const sockets: FakeSocket[] = [];
    const hub = new Hub(clock.deps(sockets, () => 0));
    hubs.push(hub);
    const page = new Page(hub);
    page.send({ t: 'init', endpoint: null, client: 'desktop-client/test' });
    expect(page.of('need-endpoint')).toEqual([{ t: 'need-endpoint', reason: 'no endpoint yet' }]);
    expect(sockets).toHaveLength(0);
    page.send({ t: 'endpoint', endpoint: ENDPOINT });
    expect(sockets).toHaveLength(1);
  });

  it('gives a page that opens later the state it already holds, on the same socket', () => {
    const { sockets, hub } = setup();
    open(sockets[0]);
    const late = new Page(hub);
    late.send({ t: 'init', endpoint: ENDPOINT, client: 'desktop-client/test' });
    expect(late.of('conn')[0].conn.status).toBe('open');
    expect(late.of('state')[0].state.lastSeq).toBe(120);
    expect(sockets).toHaveLength(1);
    expect(hub.portCount).toBe(2);
  });

  it('reads JSON text frames and survives one it cannot read', () => {
    const { sockets, page } = setup();
    const s = sockets[0];
    s.accept();
    s.onmessage?.({ data: JSON.stringify(welcome(false)) });
    expect(page.last('conn')?.conn.status).toBe('open');
    s.onmessage?.({ data: new Uint8Array([0xc1]).buffer });
    expect(page.last('conn')?.conn.lastError).toMatch(/^unreadable frame/);
    s.frame({ type: 'Envelope', envelope: snapshotAt(120) });
    expect(page.last('state')?.state.lastSeq).toBe(120);
  });
});

describe('Hub · TC-WIRE-01: a short gap is replayed exactly once', () => {
  it('asks for what came after the last event it applied and applies each one once', () => {
    const { clock, sockets, hub, page } = setup();
    open(sockets[0], 100);
    sockets[0].frame({ type: 'Envelope', envelope: envelope(101, activity(101)) });
    sockets[0].frame({ type: 'Batch', events: range(102, 120).map((n) => envelope(n, activity(n))) });
    expect(page.seqs()).toEqual(range(101, 120));

    // The socket drops for a while; the daemon logs seq 121 … 200 meanwhile.
    sockets[0].drop(1006);
    expect(page.last('conn')?.conn).toMatchObject({ status: 'reconnecting', attempt: 1, retryAt: clock.now + BACKOFF_MS[0] });
    clock.advance(BACKOFF_MS[0]);
    expect(sockets).toHaveLength(2);
    sockets[1].accept();
    expect(sockets[1].sent[0]).toMatchObject({ type: 'Hello', last_seen_seq: 120, project_id: PROJECT });
    sockets[1].frame(welcome(true));
    page.take();

    // The replay, starting with an overlap: nothing already applied is applied again.
    sockets[1].frame({ type: 'Batch', events: range(115, 160).map((n) => envelope(n, activity(n))) });
    sockets[1].frame({ type: 'Batch', events: range(161, 200).map((n) => envelope(n, activity(n))) });
    expect(page.seqs()).toEqual(range(121, 200));
    expect(page.of('state')).toHaveLength(0);
    expect(hub.state.lastSeq).toBe(200);
    const texts = hub.state.activity.map((a) => a.text);
    expect(new Set(texts).size).toBe(texts.length);
    expect(texts.slice(0, 3)).toEqual(['event 200', 'event 199', 'event 198']);
    expect(texts).toContain('event 101');
  });

  it('does not count live token chunks as events', () => {
    const { sockets, hub, page } = setup();
    open(sockets[0]);
    sockets[0].frame({ type: 'Batch', events: [envelope(0, chunk(KAI, 'CODE', 'x\n', 'a.ts')), envelope(121, activity(121))] });
    expect(page.seqs()).toEqual([121]);
    expect(hub.state.lastSeq).toBe(121);
  });
});

describe('Hub · TC-WIRE-02: a long gap brings a fresh snapshot', () => {
  it('replaces the state instead of replaying, keeping what the snapshot does not carry', () => {
    const { clock, sockets, page } = setup();
    open(sockets[0]);
    sockets[0].frame({ type: 'Envelope', envelope: envelope(121, goldenEvent('HandoffDelivered')) });
    sockets[0].drop(1006);
    clock.advance(BACKOFF_MS[0]);
    sockets[1].accept();
    expect(sockets[1].sent[0]).toMatchObject({ type: 'Hello', last_seen_seq: 121 });
    page.take();

    // 600 events later (more than the daemon's replay ring of 500): Welcome without replay, then a snapshot.
    sockets[1].frame(welcome(false));
    sockets[1].frame({ type: 'Envelope', envelope: snapshotAt(721, { running: false }) });
    sockets[1].frame({ type: 'Envelope', envelope: envelope(722, activity(722)) });
    const states = page.of('state');
    expect(states).toHaveLength(1);
    expect(states[0].state).toMatchObject({ lastSeq: 721, running: false });
    expect(states[0].state.handoffs).toHaveLength(1);
    expect(page.seqs()).toEqual([722]);
  });

  it('drops events that came before a snapshot in the same batch', () => {
    const { sockets, page } = setup();
    open(sockets[0]);
    page.take();
    const walk = envelope(0, goldenEvent('AgentWalkTriggered'));
    sockets[0].frame({ type: 'Batch', events: [envelope(121, activity(121)), snapshotAt(700), walk, envelope(701, activity(701))] });
    expect(page.inbox.map((m) => m.t)).toEqual(['state', 'events']);
    // The state as of the snapshot; what came after it arrives once, as events.
    const state = page.last('state')!.state;
    expect(state.lastSeq).toBe(700);
    expect(state.walks).toEqual([]);
    expect(page.seqs()).toEqual([0, 701]);
  });
});

describe('Hub · reconnecting', () => {
  it('backs off with jitter and asks for the endpoint again every third failure', () => {
    const { clock, sockets, page } = setup(() => 0.5);
    const delays: number[] = [];
    for (let i = 0; i < 8; i++) {
      sockets[sockets.length - 1].drop(1006);
      const retryAt = page.last('conn')?.conn.retryAt ?? 0;
      delays.push(retryAt - clock.now);
      clock.advance(retryAt - clock.now);
    }
    expect(delays).toEqual([...BACKOFF_MS, BACKOFF_MS[5], BACKOFF_MS[5]].map((ms) => Math.round(ms * 1.1)));
    expect(page.of('need-endpoint').map((m) => m.reason)).toEqual(['unreachable', 'unreachable']);
    expect(REDISCOVER_AFTER).toBe(3);
    expect(sockets).toHaveLength(9);
  });

  it('tries again at once on Retry or a new endpoint', () => {
    const { clock, sockets, page } = setup();
    sockets[0].drop(1006);
    page.send({ t: 'retry' });
    expect(sockets).toHaveLength(2);
    clock.advance(10_000);
    expect(sockets).toHaveLength(2);

    sockets[1].drop(1006);
    page.send({ t: 'endpoint', endpoint: { url: 'ws://127.0.0.1:6000/v1', token: 'fresh' } });
    expect(sockets).toHaveLength(3);
    expect(sockets[2].url).toBe('ws://127.0.0.1:6000/v1');
    expect(page.last('conn')?.conn).toMatchObject({ status: 'connecting', attempt: 0 });
    sockets[2].accept();
    expect(sockets[2].sent[0]).toMatchObject({ type: 'Hello', token: 'fresh' });
  });

  it('asks for a new token when the daemon refuses it (4001)', () => {
    const { clock, sockets, page } = setup();
    sockets[0].accept();
    sockets[0].drop(4001, 'bad token');
    expect(page.last('conn')?.conn).toMatchObject({ status: 'unauthorized', lastError: 'bad token', attempt: 1 });
    expect(page.of('need-endpoint').map((m) => m.reason)).toEqual(['unauthorized']);
    // In case no page answers (the daemon restarting), it still tries again, slowly.
    clock.advance(BACKOFF_MS[0]);
    expect(sockets).toHaveLength(2);
  });

  it('stops on a protocol mismatch (4002)', () => {
    const { clock, sockets, page } = setup();
    sockets[0].accept();
    sockets[0].drop(4002, 'protocol 2 required');
    expect(page.last('conn')?.conn).toMatchObject({ status: 'mismatch', lastError: 'protocol 2 required', retryAt: null });
    clock.advance(60_000);
    expect(sockets).toHaveLength(1);
  });

  it('pings, measures the round trip and gives up on a silent daemon', () => {
    const { clock, sockets, hub } = setup();
    open(sockets[0]);
    clock.advance(PING_EVERY_MS);
    const ping = sockets[0].sent.find((f): f is Extract<ClientFrame, { type: 'Ping' }> => f.type === 'Ping');
    expect(ping).toBeDefined();
    clock.advance(40);
    sockets[0].frame({ type: 'Pong', nonce: ping!.nonce });
    expect(hub.conn.latencyMs).toBe(40);

    // Nothing more arrives: after 45 s of silence the socket is closed and a retry scheduled.
    clock.advance(SILENCE_LIMIT_MS + PING_EVERY_MS);
    expect(sockets[0].closedWith).toEqual({ code: 1000, reason: 'reconnecting' });
    expect(hub.conn.status).toBe('reconnecting');
  });
});

describe('Hub · commands', () => {
  it('sends each answer to the page that asked', () => {
    const { sockets, hub, page } = setup();
    const other = new Page(hub);
    other.send({ t: 'init', endpoint: ENDPOINT, client: 'desktop-client/test' });
    open(sockets[0]);
    page.send({ t: 'cmd', id: 7, command: { type: 'PauseAll', project_id: null } });
    other.send({ t: 'cmd', id: 7, command: { type: 'ResumeAll', project_id: null } });
    expect(sockets[0].commands()).toEqual([
      { type: 'Command', request_id: 'r1', command: { type: 'PauseAll', project_id: null } },
      { type: 'Command', request_id: 'r2', command: { type: 'ResumeAll', project_id: null } },
    ]);
    const error = { code: 'ERR_CONFLICT' as const, message: 'already running' };
    sockets[0].frame({ type: 'Envelope', envelope: envelope(0, { type: 'CommandAck', request_id: 'r2', ok: false, error, result: null }) });
    expect(other.of('ack')).toEqual([{ t: 'ack', id: 7, ok: false, error, result: null }]);
    expect(page.of('ack')).toEqual([]);
    sockets[0].frame(ack('r1'));
    expect(page.of('ack')).toEqual([{ t: 'ack', id: 7, ok: true, error: null, result: null }]);
  });

  it('holds commands until the office says Welcome, then sends them in order', () => {
    const { sockets, page } = setup();
    page.send({ t: 'cmd', id: 1, command: { type: 'PauseAll', project_id: null } });
    page.send({ t: 'cmd', id: 2, command: { type: 'ResumeAll', project_id: null } });
    sockets[0].accept();
    expect(sockets[0].commands()).toEqual([]);
    sockets[0].frame(welcome(false));
    expect(sockets[0].commands().map((c) => c.command.type)).toEqual(['PauseAll', 'ResumeAll']);
  });

  it('fails a sent command when the connection drops and keeps the waiting ones', () => {
    const { clock, sockets, page } = setup();
    open(sockets[0]);
    page.send({ t: 'cmd', id: 1, command: { type: 'PauseAll', project_id: null } });
    sockets[0].drop(1006);
    expect(page.of('ack')).toEqual([
      { t: 'ack', id: 1, ok: false, error: { code: 'ERR_OFFLINE', message: expect.stringContaining('dropped') }, result: null },
    ]);
    page.send({ t: 'cmd', id: 2, command: { type: 'ResumeAll', project_id: null } });
    clock.advance(BACKOFF_MS[0]);
    open(sockets[1]);
    expect(sockets[1].commands().map((c) => c.request_id)).toEqual(['r2']);
  });

  it('times out: unanswered after sending, or never sent', () => {
    const { clock, sockets, page } = setup();
    page.send({ t: 'cmd', id: 1, command: { type: 'PauseAll', project_id: null }, timeoutMs: 1000 });
    clock.advance(1000);
    expect(page.last('ack')).toEqual({ t: 'ack', id: 1, ok: false, error: { code: 'ERR_OFFLINE', message: 'The office is not connected.' }, result: null });
    open(sockets[0]);
    expect(sockets[0].commands()).toEqual([]);

    page.send({ t: 'cmd', id: 2, command: { type: 'PauseAll', project_id: null }, timeoutMs: 5000 });
    clock.advance(5000);
    expect(page.last('ack')).toMatchObject({ id: 2, ok: false, error: { code: 'ERR_TIMEOUT' } });
    // A late answer is dropped.
    sockets[0].frame(ack('r2'));
    expect(page.of('ack')).toHaveLength(2);
  });

  it('follows the project a SwitchProject answer brings', () => {
    const { clock, sockets, page } = setup();
    open(sockets[0]);
    page.send({ t: 'cmd', id: 3, command: { type: 'SwitchProject', project_id: 'prj_b' } });
    const snapshot = goldenSnapshot({ project: { ...goldenSnapshot().project!, id: 'prj_b', name: 'Second office' }, last_seq: 900 });
    sockets[0].frame({
      type: 'Envelope',
      envelope: envelope(0, { type: 'CommandAck', request_id: 'r1', ok: true, error: null, result: { kind: 'Snapshot', snapshot } }),
    });
    expect(page.last('conn')?.conn.projectId).toBe('prj_b');
    expect(page.last('state')?.state.project?.id).toBe('prj_b');
    expect(page.last('ack')).toMatchObject({ id: 3, ok: true });

    sockets[0].drop(1006);
    clock.advance(BACKOFF_MS[0]);
    sockets[1].accept();
    expect(sockets[1].sent[0]).toMatchObject({ type: 'Hello', project_id: 'prj_b', last_seen_seq: 900 });
  });

  it('forgets the commands of a page that left', () => {
    const { sockets, hub, page } = setup();
    open(sockets[0]);
    page.send({ t: 'cmd', id: 1, command: { type: 'PauseAll', project_id: null } });
    page.send({ t: 'bye' });
    expect(hub.portCount).toBe(0);
    sockets[0].frame(ack('r1'));
    expect(page.of('ack')).toEqual([]);
  });
});

describe('Hub · live streams (TC-UI-01, worker side)', () => {
  it('streams 10,000 lines from each of 8 agents: only the watched one reaches the page, 30 times a second at most, capped at 5,000 lines', () => {
    const AGENTS = Array.from({ length: 8 }, (_, i) => `agt_${i}`);
    const WATCHED = AGENTS[3];
    const LINES = 10_000;
    const PER_BATCH = 50;
    const { clock, sockets, hub, page } = setup();
    open(sockets[0]);
    page.send({ t: 'watch', agentId: WATCHED });
    page.take();

    const mirror = new StreamMirror();
    let posts = 0;
    let largest = 0;
    const deliver = () => {
      for (const m of page.take()) {
        if (m.t !== 'stream') continue;
        posts++;
        expect(m.agentId).toBe(WATCHED);
        for (const p of m.patches) largest = Math.max(largest, p.lines.length);
        mirror.apply(m.patches, m.info);
      }
    };

    const start = clock.now;
    // The daemon coalesces chunks into 16 ms batches (TC-WIRE-03).
    for (let from = 0; from < LINES; from += PER_BATCH) {
      const events: Envelope[] = [];
      for (const agent of AGENTS) {
        const code = range(from, from + PER_BATCH - 1).map((n) => `${agent} code ${n}\n`).join('');
        const thought = range(from, from + PER_BATCH - 1).map((n) => `${agent} thinks ${n}\n`).join('');
        events.push(envelope(0, chunk(agent, 'CODE', code, 'src/app.ts')), envelope(0, chunk(agent, 'THOUGHT', thought)));
      }
      sockets[0].frame({ type: 'Batch', events });
      clock.advance(16);
      deliver();
    }
    clock.advance(STREAM_FLUSH_MS);
    deliver();

    expect(posts).toBeLessThanOrEqual(Math.ceil((clock.now - start) / STREAM_FLUSH_MS) + 1);
    // Each message carries what arrived since the last tick, not whole buffers.
    expect(largest).toBeLessThanOrEqual(PER_BATCH * 4);

    // The page holds the last 5,000 lines of each stream, every one exactly once and in order,
    // numbered from where the agent started.
    const expected = (what: string) => range(LINES - RING_CAPACITY, LINES - 1).map((n) => `${WATCHED} ${what} ${n}`);
    const file = mirror.files.get('src/app.ts');
    expect(file?.first).toBe(LINES - RING_CAPACITY);
    expect(file?.lines).toEqual(expected('code'));
    expect(mirror.thought.first).toBe(LINES - RING_CAPACITY);
    expect(mirror.thought.lines).toEqual(expected('thinks'));
    expect(mirror.info.files).toEqual(['src/app.ts']);

    // Every agent's buffers stay capped inside the worker too.
    for (const agent of AGENTS) {
      const held = hub.streams.patches(agent, new StreamCursor());
      expect(held.map((p) => [p.stream, p.first, p.lines.length])).toEqual([
        ['THOUGHT', LINES - RING_CAPACITY, RING_CAPACITY],
        ['CODE', LINES - RING_CAPACITY, RING_CAPACITY],
      ]);
    }
    // Token chunks never move the event sequence.
    expect(hub.state.lastSeq).toBe(120);
  });

  it('sends each page its own agent, starting with what is already buffered', () => {
    const { clock, sockets, hub, page } = setup();
    const other = new Page(hub);
    other.send({ t: 'init', endpoint: ENDPOINT, client: 'desktop-client/test' });
    open(sockets[0]);
    sockets[0].frame({ type: 'Batch', events: [envelope(0, chunk('agt_a', 'THOUGHT', 'before\n'))] });

    page.send({ t: 'watch', agentId: 'agt_a' });
    expect(page.last('stream')?.patches).toEqual([
      { stream: 'THOUGHT', path: null, taskId: expect.any(String), reset: true, removed: false, first: 0, lines: ['before'], partial: '' },
    ]);
    other.send({ t: 'watch', agentId: 'agt_b' });
    page.take();
    other.take();

    sockets[0].frame({
      type: 'Batch',
      events: [envelope(0, chunk('agt_a', 'THOUGHT', 'x\n')), envelope(0, chunk('agt_b', 'THOUGHT', 'y\n')), envelope(0, chunk('agt_c', 'THOUGHT', 'z\n'))],
    });
    clock.advance(STREAM_FLUSH_MS);
    expect(page.of('stream').flatMap((m) => m.patches.flatMap((p) => p.lines))).toEqual(['x']);
    expect(other.of('stream').flatMap((m) => m.patches.flatMap((p) => p.lines))).toEqual(['y']);

    // Nobody watching: no more stream messages at all.
    page.send({ t: 'watch', agentId: null });
    other.send({ t: 'watch', agentId: null });
    page.take();
    other.take();
    sockets[0].frame({ type: 'Batch', events: [envelope(0, chunk('agt_a', 'THOUGHT', 'more\n'))] });
    clock.advance(1000);
    expect([...page.of('stream'), ...other.of('stream')]).toEqual([]);
  });

  it('shows a page that opens mid-turn what the agent is writing, and after a gap only what it missed', () => {
    const { clock, sockets, page } = setup();
    const [kai] = goldenSnapshot().streams!;
    open(sockets[0], 120, { streams: [kai] });
    page.send({ t: 'watch', agentId: KAI });
    const seeded = page.last('stream')!;
    expect(seeded.patches.map((p) => [p.stream, p.path, p.reset, p.first, p.lines.length, p.partial])).toEqual([
      ['THOUGHT', null, true, 3, 2, 'over can be null when the card is dropped outside a'],
      ['CODE', 'src/web/board/boardSlice.ts', true, 0, 2, ''],
      ['CODE', 'src/web/board/TaskBoard.tsx', true, 8, 6, '    <DndContext collisionDetection={closestCorners} onDragEnd={handleDragEnd}>'],
    ]);
    // When those tokens came is unknown, so the agent does not read as streaming.
    expect(seeded.info).toMatchObject({ files: ['src/web/board/boardSlice.ts', 'src/web/board/TaskBoard.tsx'], activePath: 'src/web/board/TaskBoard.tsx', lastChunkAt: 0 });
    page.take();

    // The connection drops while Kai finishes the sentence; the next snapshot carries it on.
    sockets[0].drop(1006);
    clock.advance(BACKOFF_MS[0]);
    sockets[1].accept();
    sockets[1].frame(welcome(false));
    const thought = { ...kai.thought!, text: `${kai.thought!.text} column.
` };
    sockets[1].frame({ type: 'Envelope', envelope: snapshotAt(721, { streams: [{ ...kai, thought }] }) });
    clock.advance(STREAM_FLUSH_MS);
    expect(page.of('stream').flatMap((m) => m.patches)).toEqual([
      { stream: 'THOUGHT', path: null, taskId: thought.task_id, reset: false, removed: false, first: 5, lines: ['over can be null when the card is dropped outside a column.'], partial: '' },
    ]);
    page.take();

    // A snapshot that says nothing about streams (a SwitchProject answer) leaves them be.
    sockets[1].frame({ type: 'Envelope', envelope: snapshotAt(722) });
    clock.advance(STREAM_FLUSH_MS);
    expect(page.of('stream').flatMap((m) => m.patches)).toEqual([]);
  });

  it('clears the code view when the agent starts a new turn, and forgets a dismissed agent', () => {
    const { clock, sockets, page } = setup();
    open(sockets[0]);
    page.send({ t: 'watch', agentId: KAI });
    sockets[0].frame({ type: 'Batch', events: [envelope(0, chunk(KAI, 'CODE', 'old\n', 'src/a.ts'))] });
    clock.advance(STREAM_FLUSH_MS);
    page.take();

    // A new turn writes the same file before the next tick: the page starts that file over.
    sockets[0].frame({ type: 'Batch', events: [envelope(121, goldenEvent('TurnStarted')), envelope(0, chunk(KAI, 'CODE', 'new\n', 'src/a.ts'))] });
    clock.advance(STREAM_FLUSH_MS);
    expect(page.of('stream').flatMap((m) => m.patches)).toEqual([
      { stream: 'CODE', path: 'src/a.ts', taskId: expect.any(String), reset: true, removed: false, first: 0, lines: ['new'], partial: '' },
    ]);
    page.take();

    const dismissed = goldenEvent('AgentUpdated');
    dismissed.agent.dismissed_at = T0;
    sockets[0].frame({ type: 'Envelope', envelope: envelope(122, dismissed) });
    clock.advance(STREAM_FLUSH_MS);
    expect(page.of('stream').flatMap((m) => m.patches)).toEqual([
      { stream: 'CODE', path: 'src/a.ts', taskId: null, reset: true, removed: true, first: 0, lines: [], partial: '' },
    ]);
  });
});
