// The data worker (plan P2.2, ADR-0011). Runs as a SharedWorker so every window shares one
// WebSocket, one state and one set of stream buffers; the same file also runs as a dedicated
// Worker where SharedWorker is missing (the macOS fallback from spike S2).

import { browserDeps, Hub } from '../data/hub';
import type { FromWorker, ToWorker } from '../data/messages';

interface PortMessageEvent {
  data: unknown;
  ports: readonly MessagePortLike[];
}

interface MessagePortLike {
  onmessage: ((event: { data: unknown }) => void) | null;
  postMessage(message: unknown): void;
  start(): void;
}

interface WorkerScope {
  onconnect?: ((event: PortMessageEvent) => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  postMessage(message: unknown): void;
}

const scope = self as unknown as WorkerScope;
const hub = new Hub(browserDeps());

// Development and diagnostic builds only: lets the TC-UI-01 check (scripts/tc-ui-01.mjs) read
// the stream buffers' sizes over the DevTools protocol.
if (import.meta.env.DEV || import.meta.env.VITE_OFFICE_DIAGNOSTICS === '1') {
  Object.assign(scope, { __officeStreamStats: () => hub.streams.stats() });
}

// SharedWorker: one port per page.
scope.onconnect = (event) => {
  const port = event.ports[0];
  const handle = hub.attach({ postMessage: (message: FromWorker) => port.postMessage(message) });
  port.onmessage = (e) => handle(e.data as ToWorker);
  port.start();
};

// Dedicated Worker: the worker's own scope is the only port.
let dedicated: ((msg: ToWorker) => void) | null = null;
scope.onmessage = (event) => {
  if (!dedicated) dedicated = hub.attach({ postMessage: (message: FromWorker) => scope.postMessage(message) });
  dedicated(event.data as ToWorker);
};
