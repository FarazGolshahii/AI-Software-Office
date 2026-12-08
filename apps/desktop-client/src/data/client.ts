// The page side of the data layer (plan P2.2): starts the data worker, finds the daemon when the
// worker asks, and turns commands into promises. Pages never touch the WebSocket.
//
// Transport fallbacks, in order: SharedWorker (one connection for every window), a dedicated
// Worker (spike S2's macOS fallback), and finally the hub inside the page itself.

import type { ClientCommand, CommandResult } from '../protocol';
import { discoverEndpoint, EndpointError, type Discovered } from './endpoint';
import { browserDeps, Hub } from './hub';
import type { ClientError, FromWorker, ToWorker } from './messages';

export type TransportKind = 'shared' | 'dedicated' | 'inline';

export interface Transport {
  readonly kind: TransportKind;
  post(msg: ToWorker): void;
  close(): void;
}

type Sink = (msg: FromWorker) => void;

function sharedTransport(sink: Sink, onFail: (why: string) => void): Transport {
  const worker = new SharedWorker(new URL('../workers/data.worker.ts', import.meta.url), {
    type: 'module',
    name: 'office-data',
  });
  worker.onerror = () => onFail('the shared data worker failed to start');
  worker.port.onmessage = (e: MessageEvent<FromWorker>) => sink(e.data);
  worker.port.onmessageerror = () => onFail('a message from the shared data worker could not be read');
  worker.port.start();
  return {
    kind: 'shared',
    post: (msg) => worker.port.postMessage(msg),
    close: () => {
      try {
        worker.port.postMessage({ t: 'bye' } satisfies ToWorker);
      } finally {
        worker.port.close();
      }
    },
  };
}

function dedicatedTransport(sink: Sink, onFail: (why: string) => void): Transport {
  const worker = new Worker(new URL('../workers/data.worker.ts', import.meta.url), {
    type: 'module',
    name: 'office-data',
  });
  worker.onerror = () => onFail('the data worker failed to start');
  worker.onmessage = (e: MessageEvent<FromWorker>) => sink(e.data);
  return {
    kind: 'dedicated',
    post: (msg) => worker.postMessage(msg),
    close: () => worker.terminate(),
  };
}

/** The hub in the page itself. Messages are cloned so the page never shares objects with it. */
export function inlineTransport(sink: Sink, hub = new Hub(browserDeps())): Transport {
  const handle = hub.attach({
    postMessage: (msg) => {
      const copy = structuredClone(msg);
      queueMicrotask(() => sink(copy));
    },
  });
  return {
    kind: 'inline',
    post: (msg) => {
      const copy = structuredClone(msg);
      queueMicrotask(() => handle(copy));
    },
    close: () => {
      handle({ t: 'bye' });
      hub.stop();
    },
  };
}

/** A command that failed: the daemon's error code, or `ERR_OFFLINE` / `ERR_TIMEOUT`. */
export class CommandError extends Error {
  readonly code: ClientError['code'];
  constructor(error: ClientError) {
    super(error.message);
    this.code = error.code;
    this.name = 'CommandError';
  }
}

export interface RequestOptions {
  timeoutMs?: number;
}

export interface OfficeClientOptions {
  /** Preferred transport; falls back down the chain on failure. */
  prefer?: TransportKind;
  client?: string;
  discover?: (refresh: boolean, start: boolean) => Promise<Discovered>;
  /** Builds a transport (tests). */
  makeTransport?: (kind: TransportKind, sink: Sink, onFail: (why: string) => void) => Transport;
}

const DISCOVERY_BACKOFF_MS = [500, 1000, 2000, 4000, 8000];

export interface DiscoveryState {
  busy: boolean;
  error: string | null;
  /** False when retrying will not help (wrong build, no desktop shell). */
  transient: boolean;
  source: Discovered['source'] | null;
}

export class OfficeClient {
  private transport: Transport | null = null;
  private listeners = new Set<Sink>();
  private nextId = 1;
  private waiting = new Map<number, { resolve: (r: CommandResult | null) => void; reject: (e: CommandError) => void }>();
  private watching: string | null = null;
  private projectId: string | null = null;
  private discovering = false;
  private discoveryAttempt = 0;
  private discoveryTimer: ReturnType<typeof setTimeout> | null = null;
  private closed = false;
  discovery: DiscoveryState = { busy: false, error: null, transient: true, source: null };
  onDiscovery: ((state: DiscoveryState) => void) | null = null;

  constructor(private readonly options: OfficeClientOptions = {}) {}

  get transportKind(): TransportKind | null {
    return this.transport?.kind ?? null;
  }

  /** Starts the worker and introduces this page. */
  start(projectId: string | null = null): void {
    this.projectId = projectId;
    this.open(this.options.prefer ?? 'shared');
  }

  private open(kind: TransportKind): void {
    const sink: Sink = (msg) => this.receive(msg);
    const next: Record<TransportKind, TransportKind | null> = { shared: 'dedicated', dedicated: 'inline', inline: null };
    const onFail = (why: string) => {
      const fallback = next[kind];
      console.warn(`[office] ${why}; falling back to ${fallback ?? 'nothing'}`);
      if (!fallback || this.closed) return;
      this.transport?.close();
      this.open(fallback);
    };
    const make =
      this.options.makeTransport ??
      ((k: TransportKind, s: Sink, f: (why: string) => void): Transport => {
        if (k === 'shared') {
          if (typeof SharedWorker === 'undefined') throw new Error('no SharedWorker');
          return sharedTransport(s, f);
        }
        if (k === 'dedicated') {
          if (typeof Worker === 'undefined') throw new Error('no Worker');
          return dedicatedTransport(s, f);
        }
        return inlineTransport(s);
      });
    try {
      this.transport = make(kind, sink, onFail);
    } catch (e) {
      const fallback = next[kind];
      if (!fallback) throw e;
      this.open(fallback);
      return;
    }
    this.transport.post({ t: 'init', endpoint: null, client: this.options.client ?? 'desktop-client', projectId: this.projectId });
    if (this.watching) this.transport.post({ t: 'watch', agentId: this.watching });
  }

  /** Every message from the worker (state, events, conn, stream, …). */
  subscribe(fn: Sink): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private receive(msg: FromWorker): void {
    if (msg.t === 'ack') {
      const w = this.waiting.get(msg.id);
      if (w) {
        this.waiting.delete(msg.id);
        if (msg.ok) w.resolve(msg.result);
        else w.reject(new CommandError(msg.error ?? { code: 'ERR_INTERNAL', message: 'The command failed.' }));
      }
    } else if (msg.t === 'need-endpoint') {
      void this.discover(msg.reason !== 'no endpoint yet');
    } else if (msg.t === 'conn' && msg.conn.status === 'open') {
      this.discoveryAttempt = 0;
      if (this.discovery.error) this.setDiscovery({ error: null, transient: true });
    }
    for (const fn of this.listeners) fn(msg);
  }

  private setDiscovery(patch: Partial<DiscoveryState>): void {
    this.discovery = { ...this.discovery, ...patch };
    this.onDiscovery?.(this.discovery);
  }

  /** Finds the daemon and hands the endpoint to the worker. */
  async discover(refresh = false, start = false): Promise<void> {
    if (this.discovering || this.closed) return;
    this.discovering = true;
    if (this.discoveryTimer) clearTimeout(this.discoveryTimer);
    this.discoveryTimer = null;
    this.setDiscovery({ busy: true });
    try {
      const found = await (this.options.discover ?? discoverEndpoint)(refresh, start);
      this.discoveryAttempt = 0;
      this.setDiscovery({ busy: false, error: null, transient: true, source: found.source });
      this.transport?.post({ t: 'endpoint', endpoint: found.endpoint });
    } catch (e) {
      const transient = e instanceof EndpointError ? e.transient : true;
      this.setDiscovery({ busy: false, error: e instanceof Error ? e.message : String(e), transient });
      if (transient && !this.closed) {
        const delay = DISCOVERY_BACKOFF_MS[Math.min(this.discoveryAttempt, DISCOVERY_BACKOFF_MS.length - 1)];
        this.discoveryAttempt++;
        this.discoveryTimer = setTimeout(() => void this.discover(true), delay);
      }
    } finally {
      this.discovering = false;
    }
  }

  /** Sends a command; resolves with its result, rejects with a `CommandError`. */
  request(command: ClientCommand, options: RequestOptions = {}): Promise<CommandResult | null> {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      if (!this.transport) {
        reject(new CommandError({ code: 'ERR_OFFLINE', message: 'The office is not connected.' }));
        return;
      }
      this.waiting.set(id, { resolve, reject });
      this.transport.post({ t: 'cmd', id, command, timeoutMs: options.timeoutMs });
    });
  }

  /** Receive one agent's live stream (null stops). */
  watch(agentId: string | null): void {
    this.watching = agentId;
    this.transport?.post({ t: 'watch', agentId });
  }

  follow(projectId: string): void {
    this.projectId = projectId;
    this.transport?.post({ t: 'follow', projectId });
  }

  resync(): void {
    this.transport?.post({ t: 'resync' });
  }

  /** Reconnect now (the banner's "Try again"). */
  retry(): void {
    this.transport?.post({ t: 'retry' });
    // The person asked: the desktop shell may start a service they stopped.
    if (this.discovery.error) void this.discover(true, true);
  }

  close(): void {
    this.closed = true;
    if (this.discoveryTimer) clearTimeout(this.discoveryTimer);
    for (const w of this.waiting.values()) w.reject(new CommandError({ code: 'ERR_OFFLINE', message: 'The page closed.' }));
    this.waiting.clear();
    this.transport?.close();
    this.transport = null;
  }
}
