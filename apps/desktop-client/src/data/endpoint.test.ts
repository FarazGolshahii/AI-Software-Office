// Finding the daemon (ADR-0011, plan P2.1): the page URL, the desktop shell's `daemon_endpoint`
// command, or the Vite dev server, and which failures are worth retrying.

import { afterEach, describe, expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invoke(...args) }));

const { discoverEndpoint, EndpointError, shellError, STOPPED_PREFIX } = await import('./endpoint');

const ENDPOINT = { url: 'ws://127.0.0.1:5123/v1', token: 'launch-token' };

function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
}

afterEach(() => {
  vi.unstubAllGlobals();
  invoke.mockReset();
});

describe('shellError', () => {
  it('treats "you stopped the service" as final and anything else as worth retrying', () => {
    const stopped = shellError(`${STOPPED_PREFIX}You stopped the office service. Press Retry now to start it again.`);
    expect(stopped).toBeInstanceOf(EndpointError);
    expect(stopped.transient).toBe(false);
    expect(stopped.message).toBe('You stopped the office service. Press Retry now to start it again.');
    expect(shellError('The office service did not answer within 20 s.').transient).toBe(true);
    expect(shellError(new Error('pipe busy')).message).toBe('pipe busy');
    expect(shellError(42).message).toBe('42');
  });
});

describe('discoverEndpoint', () => {
  it('takes a loopback endpoint from the page URL', async () => {
    vi.stubGlobal('location', { search: `?daemon=${encodeURIComponent(ENDPOINT.url)}&token=launch-token` });
    await expect(discoverEndpoint()).resolves.toEqual({ endpoint: ENDPOINT, source: 'url' });
  });

  it('ignores an endpoint in the URL that is not on this machine', async () => {
    vi.stubGlobal('location', { search: '?daemon=ws://example.com/v1&token=t' });
    vi.stubGlobal('fetch', vi.fn(async () => json(200, ENDPOINT)));
    await expect(discoverEndpoint()).resolves.toEqual({ endpoint: ENDPOINT, source: 'dev-server' });
  });

  it('asks the desktop shell, passing whether the person asked to start the service', async () => {
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
    invoke.mockResolvedValueOnce(ENDPOINT);
    await expect(discoverEndpoint(true, true)).resolves.toEqual({ endpoint: ENDPOINT, source: 'tauri' });
    expect(invoke).toHaveBeenCalledWith('daemon_endpoint', { refresh: true, start: true });

    invoke.mockRejectedValueOnce(`${STOPPED_PREFIX}You stopped the office service.`);
    const err = await discoverEndpoint().catch((e: unknown) => e);
    expect(err).toBeInstanceOf(EndpointError);
    expect(err).toMatchObject({ transient: false, message: 'You stopped the office service.' });
  });

  it('reads the dev server, and says when the service is not running', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => json(200, ENDPOINT)));
    await expect(discoverEndpoint()).resolves.toEqual({ endpoint: ENDPOINT, source: 'dev-server' });

    vi.stubGlobal('fetch', vi.fn(async () => json(503, { error: 'The office service is not running.' })));
    await expect(discoverEndpoint()).rejects.toMatchObject({ transient: true, message: 'The office service is not running.' });

    vi.stubGlobal('fetch', vi.fn(async () => new Response('Not found', { status: 404, headers: { 'content-type': 'text/html' } })));
    await expect(discoverEndpoint()).rejects.toMatchObject({ transient: false });

    vi.stubGlobal('fetch', vi.fn(async () => Promise.reject(new TypeError('connection refused'))));
    await expect(discoverEndpoint()).rejects.toMatchObject({ transient: true });
  });
});
