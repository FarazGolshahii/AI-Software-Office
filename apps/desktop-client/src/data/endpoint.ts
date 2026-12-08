// Finding the daemon (ADR-0011, plan P2.1).
//
// 1. `?daemon=ws://127.0.0.1:port/ws&token=…` in the page URL (tests, manual runs).
// 2. Inside the desktop app: the `daemon_endpoint` Tauri command, which asks the daemon over
//    its control channel and starts it when nothing answers (src-tauri/src/daemon.rs).
//    After "Quit service" it starts the daemon again only when the person asks (`start`).
// 3. In the Vite dev server: `/__office/endpoint`, served by a dev-only middleware that reads
//    the same file (vite.config.ts). Run the daemon with `--dev` so it accepts that origin.

import type { Endpoint } from './messages';

export type EndpointSource = 'url' | 'tauri' | 'dev-server';

export interface Discovered {
  endpoint: Endpoint;
  source: EndpointSource;
}

export class EndpointError extends Error {
  constructor(
    message: string,
    /** True when retrying later may help (daemon starting, file not written yet). */
    readonly transient: boolean,
  ) {
    super(message);
  }
}

export function inTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function fromUrl(): Endpoint | null {
  if (typeof location === 'undefined') return null;
  const params = new URLSearchParams(location.search);
  const url = params.get('daemon');
  const token = params.get('token');
  if (!url || !token) return null;
  if (!/^wss?:\/\/(127\.0\.0\.1|localhost|\[::1\])(:\d+)?\//.test(url)) return null;
  return { url, token };
}

/** The shell's prefix for "you stopped the service": not worth retrying until the person asks. */
export const STOPPED_PREFIX = 'STOPPED: ';

/** A shell error as an `EndpointError`; "stopped" is final, anything else may pass. */
export function shellError(e: unknown): EndpointError {
  const text = typeof e === 'string' ? e : e instanceof Error ? e.message : String(e);
  if (text.startsWith(STOPPED_PREFIX)) return new EndpointError(text.slice(STOPPED_PREFIX.length), false);
  return new EndpointError(text, true);
}

async function fromTauri(refresh: boolean, start: boolean): Promise<Endpoint> {
  const { invoke } = await import('@tauri-apps/api/core');
  try {
    return await invoke<Endpoint>('daemon_endpoint', { refresh, start });
  } catch (e) {
    throw shellError(e);
  }
}

async function fromDevServer(): Promise<Endpoint> {
  let res: Response;
  try {
    res = await fetch('/__office/endpoint', { cache: 'no-store', credentials: 'same-origin' });
  } catch (e) {
    throw new EndpointError(`The dev server did not answer: ${String(e)}`, true);
  }
  if (res.status === 404 && !(res.headers.get('content-type') ?? '').includes('json')) {
    throw new EndpointError('This build has no way to find the office service.', false);
  }
  const body = (await res.json().catch(() => null)) as (Partial<Endpoint> & { error?: string }) | null;
  if (!res.ok || !body?.url || !body.token) {
    throw new EndpointError(body?.error ?? `The office service is not running (${res.status}).`, true);
  }
  return { url: body.url, token: body.token };
}

/**
 * Finds the daemon. `refresh` says the last endpoint failed; `start` says the person asked
 * (Retry now), so the desktop shell may start a service they stopped earlier.
 */
export async function discoverEndpoint(refresh = false, start = false): Promise<Discovered> {
  const url = fromUrl();
  if (url && !refresh) return { endpoint: url, source: 'url' };
  if (inTauri()) return { endpoint: await fromTauri(refresh, start), source: 'tauri' };
  if (import.meta.env.DEV) return { endpoint: await fromDevServer(), source: 'dev-server' };
  if (url) return { endpoint: url, source: 'url' };
  throw new EndpointError('Open AI Office from the desktop app to reach the office service.', false);
}
