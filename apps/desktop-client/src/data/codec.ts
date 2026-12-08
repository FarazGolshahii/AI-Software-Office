// Wire codec for the data channel (ADR-0011): binary frames are MessagePack with named fields,
// text frames are JSON (the daemon's `--json` debug mode).

import { decode, encode } from '@msgpack/msgpack';
import type { ClientFrame, ServerFrame } from '../protocol';

/**
 * Encodes a client frame. `undefined` fields are left out rather than sent as nil, because
 * several command fields have serde defaults (`resume_all`, `limit`, …) that refuse nil.
 */
export function encodeFrame(frame: ClientFrame): Uint8Array {
  return encode(frame, { ignoreUndefined: true });
}

/** Decodes one server frame from a WebSocket message payload. */
export function decodeFrame(data: ArrayBuffer | ArrayBufferView | string | Blob): ServerFrame {
  if (typeof data === 'string') return JSON.parse(data) as ServerFrame;
  if (data instanceof ArrayBuffer) return decode(new Uint8Array(data)) as ServerFrame;
  if (ArrayBuffer.isView(data)) {
    return decode(new Uint8Array(data.buffer, data.byteOffset, data.byteLength)) as ServerFrame;
  }
  throw new Error('Blob frames are not supported; set binaryType to "arraybuffer"');
}
