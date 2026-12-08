// @vitest-environment node
// The data hub against a real office-daemon (plan P2.2: "TC-WIRE-01/02 end to end through the
// worker"; TC-UI-03 through the commands the Inspector sends). Each run starts the daemon in a
// temporary home and stops it again. Skipped when no daemon binary is built: run
// `cargo build -p office-daemon` first, or point OFFICE_DAEMON_BIN at one.

import { spawn, spawnSync, type ChildProcess } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import type { ClientCommand, CommandResult, CompiledPrompt } from '../protocol';
import { browserDeps, Hub, type SocketLike } from './hub';
import type { Endpoint, FromWorker, ToWorker } from './messages';

// Node's own resolution: the test runner resolves for the browser, where `ws` is a stub.
const { WebSocket } = createRequire(import.meta.url)('ws') as typeof import('ws');
type WebSocket = import('ws').WebSocket;

/** The packaged app's origin, which the daemon accepts without `--dev`. */
const ORIGIN = 'http://tauri.localhost';
const REPO = fileURLToPath(new URL('../../../../', import.meta.url));
const EXE = process.platform === 'win32' ? '.exe' : '';

function daemonBinary(): string | null {
  const candidates = [
    process.env.OFFICE_DAEMON_BIN,
    process.env.CARGO_TARGET_DIR && join(process.env.CARGO_TARGET_DIR, 'debug', `office-daemon${EXE}`),
    join(REPO, 'target', 'debug', `office-daemon${EXE}`),
  ];
  return candidates.find((p): p is string => !!p && existsSync(p)) ?? null;
}

const BIN = daemonBinary();
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** One page talking to its own hub over a real socket. */
class Client {
  readonly hub: Hub;
  inbox: FromWorker[] = [];
  /** While set, new sockets fail as if the network were down. */
  offline = false;
  private readonly sockets: WebSocket[] = [];
  private readonly post: (msg: ToWorker) => void;
  private nextId = 1;
  private readonly waiting = new Map<number, (m: Extract<FromWorker, { t: 'ack' }>) => void>();

  constructor(endpoint: Endpoint, name: string) {
    this.hub = new Hub({
      ...browserDeps(),
      openSocket: (url) => {
        if (this.offline) throw new Error('offline for the test');
        const ws = new WebSocket(url, { origin: ORIGIN });
        this.sockets.push(ws);
        return ws as unknown as SocketLike;
      },
    });
    this.post = this.hub.attach({
      postMessage: (m) => {
        const copy = structuredClone(m);
        this.inbox.push(copy);
        if (copy.t === 'ack') this.waiting.get(copy.id)?.(copy);
      },
    });
    this.post({ t: 'init', endpoint, client: `e2e-${name}/0.1.0` });
  }

  request(command: ClientCommand, timeoutMs = 15_000): Promise<CommandResult | null> {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, (m) => {
        this.waiting.delete(id);
        if (m.ok) resolve(m.result);
        else reject(new Error(`${command.type} failed: ${m.error?.code} ${m.error?.message}`));
      });
      this.post({ t: 'cmd', id, command, timeoutMs });
    });
  }

  async query<K extends CommandResult['kind']>(command: ClientCommand, kind: K): Promise<Extract<CommandResult, { kind: K }>> {
    const result = await this.request(command);
    if (result?.kind !== kind) throw new Error(`${command.type}: expected ${kind}, got ${result?.kind ?? 'nothing'}`);
    return result as Extract<CommandResult, { kind: K }>;
  }

  async until(ok: () => boolean, what: string, ms = 20_000): Promise<void> {
    const end = Date.now() + ms;
    while (!ok()) {
      if (Date.now() > end) throw new Error(`timed out waiting for ${what} (conn: ${JSON.stringify(this.hub.conn)})`);
      await sleep(20);
    }
  }

  /** Persisted sequence numbers received as events, in order. */
  seqs(from = 0, to = Number.MAX_SAFE_INTEGER): number[] {
    return this.inbox
      .flatMap((m) => (m.t === 'events' ? m.envelopes.map((e) => e.seq) : []))
      .filter((s) => s > from && s <= to);
  }

  states(): number {
    return this.inbox.filter((m) => m.t === 'state').length;
  }

  /** The network goes away: the socket closes and reconnects fail until `back`. */
  drop(): void {
    this.offline = true;
    this.sockets[this.sockets.length - 1]?.close();
  }

  back(): void {
    this.offline = false;
    this.post({ t: 'retry' });
  }

  close(): void {
    this.post({ t: 'bye' });
    this.hub.stop();
  }
}

describe.skipIf(!BIN)('Hub against office-daemon (end to end)', { timeout: 120_000 }, () => {
  let home = '';
  let daemon: ChildProcess | null = null;
  let stderr = '';
  let endpoint: Endpoint;
  let driver: Client;
  let projectId = '';
  const clients: Client[] = [];

  /**
   * Pauses and resumes the office `times` times (two persisted events each), ten commands in
   * flight at once, then resumes it for certain and waits until every event has arrived.
   */
  async function toggle(times: number): Promise<void> {
    for (let i = 0; i < times; i += 10) {
      const batch: Promise<unknown>[] = [];
      for (let j = i; j < Math.min(times, i + 10); j++) {
        batch.push(driver.request(j % 2 === 0 ? { type: 'PauseAll', project_id: projectId } : { type: 'ResumeAll', project_id: projectId }));
      }
      await Promise.all(batch);
    }
    await driver.request({ type: 'ResumeAll', project_id: projectId });
    // An acknowledgement can overtake the events of its command; wait for the stream to go quiet.
    let seen = -1;
    while (seen !== driver.hub.state.lastSeq) {
      seen = driver.hub.state.lastSeq;
      await sleep(300);
    }
  }

  async function caughtUp(c: Client): Promise<void> {
    await c.until(() => c.hub.state.lastSeq === driver.hub.state.lastSeq, 'the client to catch up');
  }

  async function client(name: string): Promise<Client> {
    const c = new Client(endpoint, name);
    clients.push(c);
    await c.until(() => c.hub.conn.status === 'open' && c.hub.state.project?.id === projectId, `${name} to load the project`);
    return c;
  }

  beforeAll(async () => {
    home = mkdtempSync(join(tmpdir(), 'office-e2e-'));
    daemon = spawn(BIN!, ['--home', home, 'serve'], { stdio: ['ignore', 'ignore', 'pipe'] });
    daemon.stderr?.on('data', (b: Buffer) => (stderr += b.toString()));
    const file = join(home, 'run', 'endpoint.json');
    const deadline = Date.now() + 60_000;
    for (;;) {
      if (daemon.exitCode !== null) throw new Error(`office-daemon exited (${daemon.exitCode}): ${stderr}`);
      if (existsSync(file)) {
        try {
          const parsed = JSON.parse(readFileSync(file, 'utf8')) as Partial<Endpoint>;
          if (parsed.url && parsed.token) {
            endpoint = { url: parsed.url, token: parsed.token };
            break;
          }
        } catch {
          // Still being written.
        }
      }
      if (Date.now() > deadline) throw new Error(`office-daemon did not write its endpoint: ${stderr}`);
      await sleep(50);
    }

    driver = new Client(endpoint, 'driver');
    await driver.until(() => driver.hub.conn.status === 'open', 'the driver to connect');
    const workspace = join(home, 'workspace');
    mkdirSync(workspace);
    const created = await driver.query(
      {
        type: 'CreateProject',
        name: 'Wire test',
        workspace_path: workspace,
        brief: 'Events only.',
        budget_limit_usd: 1,
        budget_daily_usd: null,
        gates: null,
        team_preset: 'scrum-only',
      },
      'Created',
    );
    projectId = created.id;
    await driver.request({ type: 'SwitchProject', project_id: projectId });
    await driver.until(() => driver.hub.state.project?.id === projectId, 'the driver to follow the project');
  }, 120_000);

  afterEach(() => {
    for (const c of clients.splice(0)) c.close();
  });

  afterAll(async () => {
    driver?.close();
    if (BIN && home) spawnSync(BIN, ['--home', home, 'ctl', 'shutdown'], { timeout: 15_000 });
    if (daemon && daemon.exitCode === null) {
      const exited = new Promise((r) => daemon!.once('exit', r));
      await Promise.race([exited, sleep(15_000)]);
      if (daemon.exitCode === null) daemon.kill();
    }
    if (home) rmSync(home, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  }, 60_000);

  it('TC-WIRE-01: after a short gap the daemon replays exactly the missed events, once each, in order', async () => {
    const a = await client('a');
    await toggle(10);
    await caughtUp(a);
    const before = a.hub.state.lastSeq;

    a.drop();
    await a.until(() => a.hub.conn.status === 'reconnecting', 'the client to notice');
    await toggle(40);
    const after = driver.hub.state.lastSeq;
    expect(after - before).toBeGreaterThanOrEqual(80);
    expect(after - before).toBeLessThanOrEqual(500);

    a.inbox = [];
    a.back();
    await caughtUp(a);
    expect(a.states()).toBe(0);
    const replayed = a.seqs(before, after);
    expect(replayed).toEqual(driver.seqs(before, after));
    expect(new Set(replayed).size).toBe(replayed.length);
    expect(a.hub.state.running).toBe(driver.hub.state.running);
  });

  it('TC-WIRE-02: after a gap longer than the replay ring the daemon sends a fresh snapshot instead', async () => {
    const a = await client('b');
    const before = a.hub.state.lastSeq;

    a.drop();
    await a.until(() => a.hub.conn.status === 'reconnecting', 'the client to notice');
    while (driver.hub.state.lastSeq - before <= 600) await toggle(50);
    const after = driver.hub.state.lastSeq;

    a.inbox = [];
    a.back();
    await a.until(() => a.hub.state.lastSeq >= after, 'the snapshot');
    expect(a.states()).toBe(1);
    expect(a.seqs(before, after)).toEqual([]);
    // The client now holds the daemon's current state. (A snapshot's `running` also says whether
    // the project is active, so this draft project reads as not running there.)
    const fresh = await driver.query({ type: 'GetSnapshot', project_id: projectId }, 'Snapshot');
    expect(a.hub.state.lastSeq).toBe(fresh.snapshot.last_seq);
    expect(a.hub.state.running).toBe(fresh.snapshot.running);
    expect(a.hub.state.activity[0]?.text).toBe(driver.hub.state.activity[0]?.text);
  });

  it('TC-UI-03: an edited prompt rolls back to v1 byte for byte', async () => {
    const sm = Object.values(driver.hub.state.agents).find((x) => x.role === 'SCRUM_MASTER');
    expect(sm).toBeDefined();
    const agentId = sm!.id;

    const start = await driver.query({ type: 'GetRevisions', agent_id: agentId }, 'Revisions');
    expect(start.revisions.map((r) => r.rev)).toEqual([1]);
    const v1 = await driver.query({ type: 'GetCompiledPrompt', agent_id: agentId, task_id: null }, 'CompiledPrompt');

    // "Edit prompt" in the Inspector saves v2.
    const edited = structuredClone(start.revisions[0].blueprint);
    edited.user_authored_prompt.mission_and_persona += '\n\nAnswer every question in one short sentence.';
    await driver.request({ type: 'UpdateAgentBlueprint', agent_id: agentId, blueprint: edited, note: 'Shorter answers' });
    const v2 = await driver.query({ type: 'GetCompiledPrompt', agent_id: agentId, task_id: null }, 'CompiledPrompt');
    expect(v2.prompt.rev).toBe(2);
    expect(v2.prompt.layers.map((l) => l.text).join('\n')).toContain('Answer every question in one short sentence.');

    // "Roll back to v1" saves v1's blueprint again, as v3.
    await driver.request({ type: 'RollbackAgentRevision', agent_id: agentId, rev: 1 });
    const end = await driver.query({ type: 'GetRevisions', agent_id: agentId }, 'Revisions');
    const byRev = new Map(end.revisions.map((r) => [r.rev, r]));
    expect([...byRev.keys()].sort()).toEqual([1, 2, 3]);
    expect(byRev.get(2)?.note).toBe('Shorter answers');
    expect(byRev.get(3)).toMatchObject({ source: 'ROLLBACK', note: 'Rolled back to v1' });
    expect(byRev.get(3)?.blueprint).toEqual(byRev.get(1)?.blueprint);

    const v3 = await driver.query({ type: 'GetCompiledPrompt', agent_id: agentId, task_id: null }, 'CompiledPrompt');
    expect(v3.prompt.rev).toBe(3);
    // Every layer the revision decides is back byte for byte. Layer 4 holds the office's shared
    // documents, where the Scrum Master's decision log now records the rollback itself.
    const fromRevision = (p: CompiledPrompt) => JSON.stringify(p.layers.filter((l) => l.layer !== 4));
    expect(fromRevision(v3.prompt)).toBe(fromRevision(v1.prompt));
    expect(v3.prompt.tools).toEqual(v1.prompt.tools);
    expect(v3.prompt.layers.find((l) => l.layer === 4)?.text).toContain(`Rolled ${sm!.name}'s prompt back to v1 (saved as v3).`);

    // Every window's copy follows.
    await driver.until(() => driver.hub.state.agents[agentId]?.current_rev === 3, 'the agent to show v3');
  });

  it("hands the daemon's answers and errors back to the page that asked", async () => {
    const a = await client('c');
    const [agentId] = Object.keys(a.hub.state.agents);
    const result = await a.query({ type: 'GetRevisions', agent_id: agentId }, 'Revisions');
    expect(result.revisions.length).toBeGreaterThan(0);
    await expect(a.request({ type: 'GetDoc', doc_id: 'doc_missing' })).rejects.toThrow(/ERR_NOT_FOUND/);
  });
});
