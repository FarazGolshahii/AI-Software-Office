// Scratch offices for the browser suites (plan P2.4 and Appendix D). Each one is a real
// office-daemon in a temporary home: either the golden scenario played to a checkpoint and held
// there, or an empty office as a first launch finds it. The suite stops the daemon and removes
// the home afterwards. Needs a built daemon: `cargo build -p office-daemon`, or set
// OFFICE_DAEMON_BIN to one.

import { spawn, spawnSync, type ChildProcess } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const REPO = fileURLToPath(new URL('../../../../', import.meta.url));
const EXE = process.platform === 'win32' ? '.exe' : '';
const GOLDEN = join(REPO, 'crates', 'office-testkit', 'fixtures', 'saas_mvp');

/** The Appendix D checkpoints, in story order. */
export const CHECKPOINTS = ['kickoff', 'gate', 'live', 'tap', 'warning', 'frozen', 'done'] as const;
export type Checkpoint = (typeof CHECKPOINTS)[number];

/** Both branches share the story up to `tap`; the budget screens are drawn on the runaway one. */
const BRANCH: Record<Checkpoint, 'happy' | 'runaway'> = {
  kickoff: 'happy',
  gate: 'happy',
  live: 'happy',
  tap: 'happy',
  warning: 'runaway',
  frozen: 'runaway',
  done: 'happy',
};

export interface Office {
  /** The checkpoint it holds, or null for a first launch. */
  readonly checkpoint: Checkpoint | null;
  readonly url: string;
  readonly token: string;
  /**
   * The office clock at the checkpoint, in epoch ms: the scenario's times are today's local times.
   * Pages run with `Date.now()` fixed here, so "idle 3 min" reads as the design draws it.
   */
  readonly clock: number;
  stop(): Promise<void>;
}

export function daemonBinary(): string | null {
  const candidates = [
    process.env.OFFICE_DAEMON_BIN,
    process.env.CARGO_TARGET_DIR && join(process.env.CARGO_TARGET_DIR, 'debug', `office-daemon${EXE}`),
    join(REPO, 'target', 'debug', `office-daemon${EXE}`),
  ];
  return candidates.find((p): p is string => !!p && existsSync(p)) ?? null;
}

interface Beat {
  t: string;
  do: string;
  name?: string;
}

/** The checkpoint's time on today's office clock, from the golden fixture. */
export function checkpointClock(checkpoint: Checkpoint): number {
  const golden = JSON.parse(readFileSync(join(GOLDEN, 'scenario.json'), 'utf8')) as {
    beats: Beat[];
    branch_beats: Record<string, Beat[]>;
  };
  const beats = [...golden.beats, ...(golden.branch_beats[BRANCH[checkpoint]] ?? [])];
  const beat = beats.find((b) => b.do === 'checkpoint' && b.name === checkpoint);
  if (!beat) throw new Error(`The golden scenario has no \`${checkpoint}\` checkpoint.`);
  const [h = 0, m = 0, s = 0] = beat.t.split(':').map(Number);
  const midnight = new Date();
  midnight.setHours(0, 0, 0, 0);
  return midnight.getTime() + ((h * 60 + m) * 60 + s) * 1000;
}

/**
 * Starts an office: the golden scenario held at `checkpoint`, or an empty one for a first launch
 * (`null`). Resolves once the office holds still and its endpoint file is written.
 */
export async function startOffice(checkpoint: Checkpoint | null, timeoutMs = 120_000): Promise<Office> {
  const bin = daemonBinary();
  if (!bin) {
    throw new Error('No office-daemon binary: run `cargo build -p office-daemon`, or set OFFICE_DAEMON_BIN.');
  }
  // The scenario puts its workspace next to the home, so every office gets a folder of its own.
  const root = mkdtempSync(join(tmpdir(), `office-ui-${checkpoint ?? 'first-run'}-`));
  const home = join(root, 'home');
  const args = checkpoint
    ? ['--home', home, 'run', '--scenario', GOLDEN, '--branch', BRANCH[checkpoint], '--stop-at', checkpoint, '--dev']
    : ['--home', home, 'serve', '--dev'];
  const child = spawn(bin, args, { cwd: REPO, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
  const log: string[] = [];
  const keep = (chunk: Buffer) => {
    log.push(...chunk.toString('utf8').split(/\r?\n/).filter(Boolean));
    if (log.length > 200) log.splice(0, log.length - 200);
  };
  child.stdout?.on('data', keep);
  child.stderr?.on('data', keep);

  const office = {
    checkpoint,
    clock: checkpoint ? checkpointClock(checkpoint) : Date.now(),
    stop: () => stopDaemon(bin, home, child, root),
  };
  try {
    await waitFor(
      () => {
        if (child.exitCode !== null) throw new Error(`office-daemon exited with ${child.exitCode}`);
        const held = !checkpoint || log.some((l) => l.includes(`Stopped at checkpoint \`${checkpoint}\``));
        return held && existsSync(join(home, 'run', 'endpoint.json'));
      },
      timeoutMs,
      `the office to reach ${checkpoint ?? 'first launch'}`,
    );
    const endpoint = JSON.parse(readFileSync(join(home, 'run', 'endpoint.json'), 'utf8')) as { url: string; token: string };
    return { ...office, url: endpoint.url, token: endpoint.token };
  } catch (e) {
    await office.stop();
    throw new Error(`${(e as Error).message}\n--- office-daemon ${args.join(' ')}\n${log.slice(-40).join('\n')}`);
  }
}

async function stopDaemon(bin: string, home: string, child: ChildProcess, root: string): Promise<void> {
  if (child.exitCode === null) {
    // The control channel first, so the office closes its database cleanly; then the process.
    spawnSync(bin, ['--home', home, 'ctl', 'shutdown'], { timeout: 10_000, windowsHide: true });
    const exited = await new Promise<boolean>((resolve) => {
      if (child.exitCode !== null) return resolve(true);
      const timer = setTimeout(() => resolve(false), 10_000);
      child.once('exit', () => {
        clearTimeout(timer);
        resolve(true);
      });
    });
    if (!exited) child.kill();
  }
  rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}

async function waitFor(ok: () => boolean, ms: number, what: string): Promise<void> {
  const end = Date.now() + ms;
  while (!ok()) {
    if (Date.now() > end) throw new Error(`Timed out after ${ms} ms waiting for ${what}.`);
    await new Promise((r) => setTimeout(r, 100));
  }
}
