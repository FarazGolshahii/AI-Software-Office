import { createSignal, onCleanup, onMount } from 'solid-js';
import { record } from './diagnostics';
import './Probes.css';

// Spike S2 (plan P0.3, ADR-0011): from the app's own origin, start the SharedWorker, let it
// open the loopback WebSocket with the hello token, and time 200 echo round trips through
// worker → socket → daemon → socket → worker → page. A hidden same-origin iframe attaches to
// the same worker to prove it is shared, and a direct socket with a wrong token must be
// refused with close code 4001.
//
// Query options on the hash: `port` (default 47823), `token` (default spike-token).
// `child=1` marks the iframe instance, which only attaches.

interface Frame {
  kind: string;
  data?: string;
  clients?: number;
  origin?: string;
  secureContext?: boolean;
  code?: number;
  reason?: string;
}

interface TransportResult {
  attached?: Frame;
  welcome: boolean;
  rttMs?: { p50: number; p95: number; max: number; n: number };
  childClients?: number;
  badTokenClose?: number;
  closed?: { code?: number; reason?: string };
  errors: string[];
}

const PINGS = 200;

export default function TransportProbe() {
  const params = new URLSearchParams(location.hash.split('?')[1] ?? '');
  const port = params.get('port') ?? '47823';
  const token = params.get('token') ?? 'spike-token';
  const child = params.get('child') === '1';
  const url = `ws://127.0.0.1:${port}/v1`;
  const [status, setStatus] = createSignal('starting');
  const result: TransportResult = { welcome: false, errors: [] };
  const publish = () => {
    record(child ? 'transportChild' : 'transport', result);
    setStatus(JSON.stringify(result, null, 2));
  };
  let pending: ((data: string) => void) | null = null;
  let worker: SharedWorker | undefined;
  let iframe: HTMLIFrameElement | undefined;

  const ping = (i: number) =>
    new Promise<number>((resolve) => {
      const sent = performance.now();
      pending = () => resolve(performance.now() - sent);
      worker?.port.postMessage({ kind: 'send', data: `ping:${i}` });
    });

  const runPings = async () => {
    const samples: number[] = [];
    for (let i = 0; i < PINGS; i++) samples.push(await ping(i));
    samples.sort((a, b) => a - b);
    const at = (q: number) => Math.round(samples[Math.floor((samples.length - 1) * q)] * 100) / 100;
    result.rttMs = { p50: at(0.5), p95: at(0.95), max: at(1), n: samples.length };
    const childRecord = iframe?.contentWindow?.__spike?.transportChild as TransportResult | undefined;
    result.childClients = childRecord?.attached?.clients;
    publish();
  };

  onMount(() => {
    try {
      worker = new SharedWorker(new URL('./transport.worker.ts', import.meta.url), {
        type: 'module',
        name: 'office-data',
      });
    } catch (error) {
      result.errors.push(`SharedWorker: ${String(error)}`);
      publish();
      return;
    }
    worker.onerror = (event) => {
      result.errors.push(`worker error: ${event.message ?? 'unknown'}`);
      publish();
    };
    worker.port.onmessage = (event: MessageEvent<Frame>) => {
      const frame = event.data;
      if (frame.kind === 'attached') result.attached = frame;
      else if (frame.kind === 'error') result.errors.push('socket error');
      else if (frame.kind === 'closed') result.closed = { code: frame.code, reason: frame.reason };
      else if (frame.kind === 'frame' && frame.data) {
        if (frame.data.includes('"welcome"')) {
          result.welcome = true;
          if (!child) void runPings();
        } else if (frame.data.startsWith('ping:') && pending) {
          const done = pending;
          pending = null;
          done(frame.data);
        }
      }
      publish();
    };
    worker.port.start();
    if (child) return;

    worker.port.postMessage({ kind: 'connect', url, token });

    iframe = document.createElement('iframe');
    iframe.src = `${location.pathname}#/dev/transport?child=1&port=${port}`;
    document.querySelector('.transport-probe')?.appendChild(iframe);

    const bad = new WebSocket(url);
    bad.onopen = () => bad.send(JSON.stringify({ type: 'hello', token: 'wrong-token' }));
    bad.onclose = (close) => {
      result.badTokenClose = close.code;
      publish();
    };
  });
  onCleanup(() => worker?.port.close());

  return (
    <div class="transport-probe">
      <pre class="mono">{status()}</pre>
    </div>
  );
}
