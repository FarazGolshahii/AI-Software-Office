// Test-only helpers for the data layer. The golden events are the protocol fixtures that
// crates/office-protocol encodes and `protocol/parity.test.ts` decodes, so these tests run on
// exactly what the daemon sends. Nothing in the app imports this file.

import fixtures from '../../../../crates/office-protocol/fixtures/parity/parity.json';
import type { Envelope, OfficeSnapshot, ServerEvent, Task } from '../protocol';

interface Fixture {
  name: string;
  json: unknown;
}

const golden = fixtures as Fixture[];

/** Ids in the golden snapshot. */
export const PROJECT = 'prj_01jdgolden0000000000000000';
export const KAI = 'agt_01jdkai00000000000000000000';
export const TASK_111 = 'tsk_01jdtask1110000000000000000';
export const TASK_108 = 'tsk_01jdtask1080000000000000000';
export const LOOP_ALERT = 'alr_01jdloop000000000000000000';
export const INSTALL_APPROVAL = 'apr_01jdinstall0000000000000000';

/** A time after everything in the golden snapshot. */
export const T0 = 1_764_511_900_000;

export type EventOf<T extends ServerEvent['type']> = Extract<ServerEvent, { type: T }>;

/** A fresh copy of the golden event of this type (the first, when there are several). */
export function goldenEvent<T extends ServerEvent['type']>(type: T): EventOf<T> {
  const f = golden.find((x) => x.name.startsWith('event-') && x.name.endsWith(`-${type}`));
  if (!f) throw new Error(`no golden ${type} event`);
  return structuredClone(f.json) as EventOf<T>;
}

/** Every golden event except the snapshot, in fixture order. */
export function goldenEvents(): ServerEvent[] {
  return golden
    .filter((x) => x.name.startsWith('event-') && !x.name.endsWith('-OfficeSnapshot'))
    .map((x) => structuredClone(x.json) as ServerEvent);
}

/** The golden snapshot: a project in BUILD, Kai coding TSK-111, `last_seq` 120. */
export function goldenSnapshot(over: Partial<OfficeSnapshot> = {}): OfficeSnapshot {
  return { ...goldenEvent('OfficeSnapshot').snapshot, ...over };
}

/** The golden TSK-111 under another id. */
export function taskLike(id: string, over: Partial<Task> = {}): Task {
  const t = goldenSnapshot().tasks.find((x) => x.id === TASK_111);
  if (!t) throw new Error('the golden snapshot lost TSK-111');
  return { ...t, id, ...over };
}

export function envelope(seq: number, event: ServerEvent, ts = T0 + seq, project: string | null = PROJECT): Envelope {
  return { v: 1, seq, project_id: project, ts, event };
}

/** Activity line `n`: the cheap persisted event the daemon's own wire tests use. */
export function activity(n: number, project = PROJECT): EventOf<'ActivityLogged'> {
  return {
    type: 'ActivityLogged',
    activity: { id: `act_${n}`, project_id: project, ts: T0 + n, actor: 'system', text: `event ${n}`, task_id: null, agent_id: null },
  };
}

/** A live token chunk (ephemeral: sent with `seq` 0). */
export function chunk(
  agentId: string,
  stream: 'THOUGHT' | 'CODE',
  text: string,
  path: string | null = null,
  taskId: string | null = TASK_111,
): EventOf<'TokenStreamChunk'> {
  return { type: 'TokenStreamChunk', agent_id: agentId, stream_type: stream, delta_text: text, path, task_id: taskId };
}

/** `[from, from + 1, …, to]`. */
export function range(from: number, to: number): number[] {
  return Array.from({ length: Math.max(0, to - from + 1) }, (_, i) => from + i);
}
