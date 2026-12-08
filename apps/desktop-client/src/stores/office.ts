// The page's copy of the office (plan P2.3). The worker sends the full state once and then
// envelopes; the page applies them with the same reducer the worker runs, inside `produce`, so
// a card or a counter updates on its own instead of the whole tree being replaced.

import { batch, createRoot, createSignal } from 'solid-js';
import { createStore, produce, reconcile, unwrap } from 'solid-js/store';
import { CommandError, OfficeClient, type DiscoveryState, type OfficeClientOptions } from '../data/client';
import { initialConn, type ConnInfo, type FromWorker } from '../data/messages';
import { applyEnvelope, emptyData, pruneWalks, type OfficeData } from '../data/state';
import type { AgentStreamInfo, StreamPatch } from '../data/streams';
import type { ClientCommand, CommandResult, Envelope } from '../protocol';

export { CommandError };

type StreamListener = (patches: StreamPatch[], info: AgentStreamInfo) => void;

interface OfficeRuntime {
  office: OfficeData;
  setOffice: ReturnType<typeof createStore<OfficeData>>[1];
  conn: () => ConnInfo;
  setConn: (c: ConnInfo) => void;
  hydrated: () => boolean;
  setHydrated: (v: boolean) => void;
  discovery: () => DiscoveryState;
  setDiscovery: (d: DiscoveryState) => void;
  now: () => number;
}

const runtime: OfficeRuntime = createRoot(() => {
  const [office, setOffice] = createStore<OfficeData>(emptyData());
  const [conn, setConn] = createSignal<ConnInfo>(initialConn());
  const [hydrated, setHydrated] = createSignal(false);
  const [discovery, setDiscovery] = createSignal<DiscoveryState>({ busy: false, error: null, transient: true, source: null });
  const [now, setNow] = createSignal(Date.now());
  // One clock for every ticking label (elapsed times, waiting timers, "2 min ago").
  if (typeof window !== 'undefined') {
    setInterval(() => {
      setNow(Date.now());
      if (office.walks.length) setOffice(produce((d) => pruneWalks(d, Date.now())));
    }, 1000);
  }
  return { office, setOffice, conn, setConn, hydrated, setHydrated, discovery, setDiscovery, now };
});

/** The office state. Read-only for components; change it through `request`. */
export const office = runtime.office;
export const conn = runtime.conn;
/** True once the first full state arrived. */
export const hydrated = runtime.hydrated;
export const discovery = runtime.discovery;
/** Wall clock, ticking every second. */
export const now = runtime.now;

let client: OfficeClient | null = null;
const eventListeners = new Set<(envelopes: Envelope[]) => void>();
const streamListeners = new Map<string, Set<StreamListener>>();
const lastStream = new Map<string, AgentStreamInfo>();

function receive(msg: FromWorker): void {
  switch (msg.t) {
    case 'conn':
      runtime.setConn(msg.conn);
      break;
    case 'state':
      batch(() => {
        runtime.setOffice(reconcile(msg.state, { key: 'id', merge: false }));
        runtime.setHydrated(true);
      });
      break;
    case 'events':
      runtime.setOffice(
        produce((d) => {
          for (const env of msg.envelopes) applyEnvelope(d, env);
        }),
      );
      for (const fn of eventListeners) {
        try {
          fn(msg.envelopes);
        } catch (e) {
          console.error('[office] event listener failed', e);
        }
      }
      break;
    case 'stream': {
      lastStream.set(msg.agentId, msg.info);
      const set = streamListeners.get(msg.agentId);
      if (set) for (const fn of set) fn(msg.patches, msg.info);
      break;
    }
    default:
      break;
  }
}

/** Starts the data layer once per page. */
export function startOffice(options: OfficeClientOptions = {}): OfficeClient {
  if (client) return client;
  client = new OfficeClient({ client: 'desktop-client/0.1.0', ...options });
  client.subscribe(receive);
  client.onDiscovery = (d) => runtime.setDiscovery(d);
  client.start();
  if (typeof window !== 'undefined') {
    window.addEventListener('pagehide', () => client?.close(), { once: true });
  }
  return client;
}

/** For tests: replace the state directly. */
export function resetOffice(state: OfficeData = emptyData(), isHydrated = true): void {
  batch(() => {
    runtime.setOffice(reconcile(structuredClone(state), { key: 'id', merge: false }));
    runtime.setHydrated(isHydrated);
  });
}

/** For tests and the dev gallery: feed envelopes as if they came from the worker. */
export function injectEnvelopes(envelopes: Envelope[]): void {
  receive({ t: 'events', envelopes });
}

export function injectConn(c: ConnInfo): void {
  receive({ t: 'conn', conn: c });
}

/** Called after the page applied a batch of events (toasts, notifications). */
export function onEvents(fn: (envelopes: Envelope[]) => void): () => void {
  eventListeners.add(fn);
  return () => eventListeners.delete(fn);
}

export interface RequestOptions {
  /** Applied to the page's state at once; undone by a resync if the command fails. */
  optimistic?: (d: OfficeData) => void;
  timeoutMs?: number;
}

/** Sends a command to the daemon. Rejects with `CommandError`. */
export async function request(command: ClientCommand, options: RequestOptions = {}): Promise<CommandResult | null> {
  if (!client) throw new CommandError({ code: 'ERR_OFFLINE', message: 'The office is not connected.' });
  if (options.optimistic) runtime.setOffice(produce(options.optimistic));
  try {
    return await client.request(command, { timeoutMs: options.timeoutMs });
  } catch (e) {
    if (options.optimistic) client.resync();
    throw e;
  }
}

type ResultOf<K extends CommandResult['kind']> = Extract<CommandResult, { kind: K }>;

/** A query whose answer must be of one kind (`GetDoc` → `Doc`, …). */
export async function query<K extends CommandResult['kind']>(
  command: ClientCommand,
  kind: K,
  options: RequestOptions = {},
): Promise<ResultOf<K>> {
  const result = await request(command, options);
  if (!result || result.kind !== kind) {
    throw new CommandError({ code: 'ERR_INTERNAL', message: `Expected a ${kind} answer, got ${result?.kind ?? 'nothing'}.` });
  }
  return result as ResultOf<K>;
}

/** Follows another project (the worker re-subscribes on the same socket). */
export function followProject(projectId: string): void {
  client?.follow(projectId);
}

export function retryConnection(): void {
  client?.retry();
}

export function resync(): void {
  client?.resync();
}

// Live streams ---------------------------------------------------------------------------

let watched: string | null = null;

function updateWatch(): void {
  // The most recently subscribed agent wins; the worker streams one agent per page.
  let next: string | null = null;
  for (const [agentId, set] of streamListeners) if (set.size) next = agentId;
  if (next !== watched) {
    watched = next;
    client?.watch(next);
  }
}

/** Receives an agent's stream patches (30 Hz) until the returned function is called. */
export function subscribeStream(agentId: string, fn: StreamListener): () => void {
  let set = streamListeners.get(agentId);
  if (!set) {
    set = new Set();
    streamListeners.set(agentId, set);
  } else {
    // Re-insert so this agent becomes the most recent.
    streamListeners.delete(agentId);
    streamListeners.set(agentId, set);
  }
  set.add(fn);
  if (watched === agentId) {
    // Already streaming: ask for a full copy for the new listener.
    client?.watch(agentId);
  }
  updateWatch();
  return () => {
    set!.delete(fn);
    if (!set!.size) streamListeners.delete(agentId);
    updateWatch();
  };
}

export function lastStreamInfo(agentId: string): AgentStreamInfo | undefined {
  return lastStream.get(agentId);
}

/** A plain (non-reactive) copy of the state, for exports and tests. */
export function snapshotOffice(): OfficeData {
  return structuredClone(unwrap(office));
}

/** Opens another project: the daemon makes it the active one and this window follows it. */
export async function switchToProject(projectId: string): Promise<void> {
  await request({ type: 'SwitchProject', project_id: projectId });
  followProject(projectId);
}
