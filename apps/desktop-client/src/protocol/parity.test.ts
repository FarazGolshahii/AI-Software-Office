// Protocol parity (plan P1.1, CI stage 1): Rust encodes every frame, event and command as JSON and
// as MessagePack (crates/office-protocol/tests/parity.rs); here TypeScript decodes the MessagePack
// with the same library the SharedWorker uses and deep-compares it with the JSON.
import { decode } from '@msgpack/msgpack';
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/office-protocol/fixtures/parity/parity.json';
import type { ClientFrame, Envelope, ServerEvent, ServerFrame } from './index';

interface Fixture {
  name: string;
  json: unknown;
  msgpack: string;
}

function fromBase64(text: string): Uint8Array {
  const binary = atob(text);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

const all = fixtures as Fixture[];

describe('protocol parity: MessagePack decodes to the same value as JSON', () => {
  it('has fixtures for events, commands and frames', () => {
    const names = all.map((f) => f.name);
    expect(names.filter((n) => n.startsWith('event-')).length).toBeGreaterThanOrEqual(34);
    expect(names.filter((n) => n.startsWith('command-')).length).toBeGreaterThanOrEqual(50);
    expect(names.some((n) => n.startsWith('client-frame-'))).toBe(true);
    expect(names.some((n) => n.startsWith('server-frame-'))).toBe(true);
  });

  for (const fixture of all) {
    it(fixture.name, () => {
      const decoded = decode(fromBase64(fixture.msgpack));
      expect(decoded).toEqual(fixture.json);
    });
  }

  it('decoded values satisfy the generated types', () => {
    const event = all.find((f) => f.name.includes('TaskTransitioned'));
    const typed = decode(fromBase64(event!.msgpack)) as ServerEvent;
    if (typed.type !== 'TaskTransitioned') throw new Error('wrong fixture');
    expect(typed.to_status).toBe('BLOCKED');
    expect(typed.rework_count).toBe(3);

    const batch = all.find((f) => f.name === 'server-frame-02');
    const frame = decode(fromBase64(batch!.msgpack)) as ServerFrame;
    if (frame.type !== 'Batch') throw new Error('wrong fixture');
    const envelopes: Envelope[] = frame.events;
    expect(envelopes[1].seq).toBe(0); // ephemeral token chunk
    expect(envelopes[0].event.type).toBe('OfficeRunState');

    const hello = all.find((f) => f.name === 'client-frame-00');
    const clientFrame = decode(fromBase64(hello!.msgpack)) as ClientFrame;
    expect(clientFrame.type).toBe('Hello');
  });
});
