// The wire codec (ADR-0011): MessagePack with named fields, JSON in the daemon's debug mode.

import { decode, encode } from '@msgpack/msgpack';
import { describe, expect, it } from 'vitest';
import type { ClientCommand, ServerFrame } from '../protocol';
import { decodeFrame, encodeFrame } from './codec';

const PONG: ServerFrame = { type: 'Pong', nonce: 7 };

describe('codec', () => {
  it('leaves undefined fields out, so serde defaults apply on the daemon', () => {
    const command = { type: 'GetSnapshot', project_id: undefined } as unknown as ClientCommand;
    const bytes = encodeFrame({ type: 'Command', request_id: 'r1', command });
    expect(decode(bytes)).toEqual({ type: 'Command', request_id: 'r1', command: { type: 'GetSnapshot' } });
  });

  it('keeps nulls, which the daemon reads as None', () => {
    const bytes = encodeFrame({ type: 'Command', request_id: 'r2', command: { type: 'PauseAll', project_id: null } });
    expect(decode(bytes)).toEqual({ type: 'Command', request_id: 'r2', command: { type: 'PauseAll', project_id: null } });
  });

  it('reads binary frames from a buffer or a view into a larger one, and JSON text frames', () => {
    const bytes = encode(PONG);
    expect(decodeFrame(Uint8Array.from(bytes).buffer)).toEqual(PONG);
    const padded = new Uint8Array(bytes.byteLength + 8);
    padded.set(bytes, 4);
    expect(decodeFrame(padded.subarray(4, 4 + bytes.byteLength))).toEqual(PONG);
    expect(decodeFrame(JSON.stringify(PONG))).toEqual(PONG);
  });

  it('refuses Blob frames, which need binaryType "arraybuffer"', () => {
    expect(() => decodeFrame(new Blob([Uint8Array.from(encode(PONG))]))).toThrow(/arraybuffer/);
  });
});
