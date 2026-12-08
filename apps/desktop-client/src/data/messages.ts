// Messages between a page and the data worker (plan P2.2). Pages never see the WebSocket.

import type { ClientCommand, CommandResult, Envelope, ErrorInfo } from '../protocol';
import type { OfficeData } from './state';
import type { AgentStreamInfo, StreamPatch } from './streams';

/** Where the daemon listens, from `endpoint.json` (ADR-0011). */
export interface Endpoint {
  url: string;
  token: string;
}

export type ConnStatus =
  /** No endpoint yet. */
  | 'idle'
  | 'connecting'
  | 'open'
  /** Lost the socket; retrying with backoff. */
  | 'reconnecting'
  /** The token was refused (close 4001): the page must fetch a fresh endpoint. */
  | 'unauthorized'
  /** Different protocol versions (close 4002): no retry. */
  | 'mismatch';

export interface ConnInfo {
  status: ConnStatus;
  /** Failed attempts since the last successful connection. */
  attempt: number;
  /** When the next attempt runs (epoch ms), while reconnecting. */
  retryAt: number | null;
  daemonVersion: string | null;
  sessionId: string | null;
  /** Project the connection follows. */
  projectId: string | null;
  lastError: string | null;
  /** When `status` last changed. */
  since: number;
  /** Round trip of the last ping, in ms. */
  latencyMs: number | null;
}

export function initialConn(now = Date.now()): ConnInfo {
  return {
    status: 'idle',
    attempt: 0,
    retryAt: null,
    daemonVersion: null,
    sessionId: null,
    projectId: null,
    lastError: null,
    since: now,
    latencyMs: null,
  };
}

/** Page → worker. */
export type ToWorker =
  /** First message of every page: the endpoint it discovered and who it is. */
  | { t: 'init'; endpoint: Endpoint | null; client: string; projectId?: string | null }
  /** A fresh endpoint after `need-endpoint`. */
  | { t: 'endpoint'; endpoint: Endpoint }
  | { t: 'cmd'; id: number; command: ClientCommand; timeoutMs?: number }
  /** Follow another project without reconnecting. */
  | { t: 'follow'; projectId: string }
  /** Receive one agent's live stream (null stops). */
  | { t: 'watch'; agentId: string | null }
  /** Send the full state again (after a failed optimistic update). */
  | { t: 'resync' }
  /** Reconnect now instead of waiting for the backoff. */
  | { t: 'retry' }
  /** The page is going away. */
  | { t: 'bye' };

/**
 * An error as a page sees it: the daemon's `ErrorInfo`, or one of the client's own codes when
 * the command never got an answer (`ERR_OFFLINE`, `ERR_TIMEOUT`).
 */
export interface ClientError {
  code: ErrorInfo['code'] | 'ERR_OFFLINE' | 'ERR_TIMEOUT';
  message: string;
}

/** Worker → page. */
export type FromWorker =
  | { t: 'conn'; conn: ConnInfo }
  | { t: 'state'; state: OfficeData }
  | { t: 'events'; envelopes: Envelope[] }
  | { t: 'ack'; id: number; ok: boolean; error: ClientError | null; result: CommandResult | null }
  | { t: 'stream'; agentId: string; patches: StreamPatch[]; info: AgentStreamInfo }
  /** The endpoint stopped working (new token or port): discover it again. */
  | { t: 'need-endpoint'; reason: string };
