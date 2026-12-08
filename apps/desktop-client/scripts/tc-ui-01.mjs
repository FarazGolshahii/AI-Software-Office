#!/usr/bin/env node
// TC-UI-01, main-thread isolation (QA plan; implementation plan P2.2 and P2.9).
//
// Streams 10,000 lines of code and 10,000 lines of reasoning for each of 8 agents at once while
// the Inspector shows one agent's live code in CodeMirror 6, records a DevTools performance trace
// of that window, and checks two things:
//   - no main-thread task that runs JavaScript takes longer than 16 ms;
//   - the SharedWorker's ring buffers hold at most 5,000 lines per agent and stream.
// It also checks that the code view ends up with exactly the last 5,000 lines, numbered from
// where the buffer starts.
//
// Everything on the client side is the real thing: the app's build, the SharedWorker data layer,
// the office store, the Office screen and the Inspector drawer, in headless Edge or Chrome (the
// engine behind WebView2). The daemon is a stand-in that speaks the wire protocol
// (ADR-0011): it answers the handshake with a snapshot of 8 working agents and then streams.
//
//   node scripts/tc-ui-01.mjs [--agents 8] [--lines 10000] [--per-batch 50] [--every 16]
//                             [--browser <path>] [--headful] [--out <file>] [--trace <file>]
//                             [--profile] [--dev]
//
// By default the app is a production build (what the desktop shell ships), built with the
// stream-buffer diagnostics switched on; --dev runs the Vite dev server instead.
//
// --profile also samples the page's JavaScript and records the stacks of forced layouts, to
// show what the slowest tasks spent their time on (the timings then include the overhead).
//
// The browser comes from --browser or $TC_BROWSER, else the first of the usual Edge and Chrome
// install paths that starts (a managed machine may keep one from running headless). It runs on a
// throwaway profile in the temp folder, which the run closes and deletes when it ends; what a run
// stopped halfway left there (a profile, perhaps with its browser still open) is cleared by the
// next run once it is an hour old.
//
// The 16 ms budget is a timing check, so it needs a quiet machine with steady clocks. On a power
// plan that lets the processor slow down between bursts of work (the Windows default, Balanced),
// a rendering frame now and then takes several times as long as the same work a moment earlier;
// use a high-performance plan, or a dedicated runner, when the result has to be trusted.
//
// Exit code 0 when every check passes, 1 when one fails, 2 when the run itself failed or proves
// nothing: when task lengths fail while the stand-in daemon could not keep its own pace, the
// machine was short of CPU and the run should be repeated on a quiet one.

import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer as createNetServer } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';
import { decode, encode } from '@msgpack/msgpack';
import { build as viteBuild, createServer as createViteServer, preview as vitePreview } from 'vite';
import { WebSocket, WebSocketServer } from 'ws';

const APP = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const REPO = resolve(APP, '../..');
/** The TC's budget for one main-thread task. */
const TASK_LIMIT_MS = 16;
/** `RING_CAPACITY` in src/data/streams.ts. */
const RING_CAPACITY = 5000;
const TOKEN = 'tc-ui-01-token';
const NAMES = ['Kai', 'Omar', 'Ravi', 'Mia', 'Lena', 'Theo', 'Sana', 'Juno', 'Ines', 'Arlo', 'Nia', 'Pax'];

// Arguments ---------------------------------------------------------------------------------

function parseArgs(argv) {
  const opts = { agents: 8, lines: 10_000, perBatch: 50, every: 16, browser: null, headful: false, out: null, trace: null, profile: false, dev: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const value = () => {
      const v = argv[++i];
      if (v === undefined) throw new Error(`${a} needs a value`);
      return v;
    };
    if (a === '--agents') opts.agents = Number(value());
    else if (a === '--lines') opts.lines = Number(value());
    else if (a === '--per-batch') opts.perBatch = Number(value());
    else if (a === '--every') opts.every = Number(value());
    else if (a === '--browser') opts.browser = value();
    else if (a === '--headful') opts.headful = true;
    else if (a === '--out') opts.out = value();
    else if (a === '--trace') opts.trace = value();
    else if (a === '--profile') opts.profile = true;
    else if (a === '--dev') opts.dev = true;
    else if (a === '--help' || a === '-h') {
      const header = readFileSync(fileURLToPath(import.meta.url), 'utf8').split(/\r?\n/).slice(1);
      console.log(header.slice(0, header.findIndex((l) => !l.startsWith('//'))).join('\n').replace(/^\/\/ ?/gm, ''));
      process.exit(0);
    } else throw new Error(`unknown argument ${a}`);
  }
  if (!(opts.agents >= 1 && opts.agents <= NAMES.length)) throw new Error(`--agents must be 1 to ${NAMES.length}`);
  for (const k of ['lines', 'perBatch', 'every']) if (!(opts[k] > 0)) throw new Error(`--${k} must be positive`);
  opts.out = resolve(opts.out ?? join(REPO, 'target', 'tc-ui-01', 'report.json'));
  return opts;
}

// The office the stand-in daemon serves ------------------------------------------------------

/** The golden snapshot (crates/office-protocol fixtures) grown to `agents` working agents. */
function stressSnapshot(agents) {
  const fixtures = JSON.parse(readFileSync(join(REPO, 'crates/office-protocol/fixtures/parity/parity.json'), 'utf8'));
  const golden = Object.values(fixtures).find((f) => f.json?.type === 'OfficeSnapshot');
  if (!golden) throw new Error('no OfficeSnapshot in the parity fixtures');
  const snap = structuredClone(golden.json.snapshot);
  const [agent] = snap.agents;
  const [task] = snap.tasks;
  const id = (prefix, i) => (i === 0 ? null : `${prefix}_01stress${String(i).padStart(18, '0')}`);
  const cols = 4;
  const slots = [];
  const furniture = [];
  snap.agents = [];
  snap.tasks = [];
  for (let i = 0; i < agents; i++) {
    const x = 1 + 3 * (i % cols);
    const y = 1 + 4 * Math.floor(i / cols);
    const slotId = `${String.fromCharCode(65 + Math.floor(i / cols))}${(i % cols) + 1}`;
    const agentId = id('agt', i) ?? agent.id;
    const taskId = id('tsk', i) ?? task.id;
    slots.push({ id: slotId, agent_id: agentId, x, y, wing: 0, facing: 'SOUTH', access: { x: x + 1, y: y + 1 }, seat: { x: x + 1, y: y + 1.55 } });
    furniture.push({ id: `desk-${slotId}`, kind: 'DESK', x, y, w: 2, h: 1, blocks: true });
    snap.agents.push({
      ...agent,
      id: agentId,
      name: NAMES[i],
      desk_slot: slotId,
      desk_x: x + 1,
      desk_y: y + 1.55,
      current_task_id: taskId,
      state: 'CODING',
      status_bubble: `Writing ${codePath(i)}`,
    });
    snap.tasks.push({
      ...task,
      id: taskId,
      key: `TSK-${task.seq + i}`,
      seq: task.seq + i,
      title: `Stream test ${i + 1}`,
      assigned_agent_id: agentId,
      depends_on: [],
      board_rank: `a${i}`,
    });
  }
  const w = 1 + 3 * cols + 2;
  const h = 1 + 4 * Math.ceil(agents / cols) + 1;
  snap.layout = {
    ...snap.layout,
    tiles_w: w,
    tiles_h: h,
    walkable: new Array(w * h).fill(1),
    desk_slots: slots,
    furniture,
    zones: [{ id: 'base', kind: 'BASE', label: 'Office', x: 0, y: 0, w, h }],
    ceo_desk: { x: w - 1.5, y: 1.5 },
  };
  // Nobody has streamed yet: every line the rings and the code view hold comes in the run.
  snap.streams = [];
  return snap;
}

const codePath = (agent) => `src/stress/agent-${agent + 1}.ts`;

/** Line `n` of the file agent `agent` writes: plausible TypeScript, so highlighting has work. */
function codeLine(agent, n) {
  const k = Math.floor(n / 6);
  switch (n % 6) {
    case 0:
      return `export function handle${k}(input: Input${agent}): Output {`;
    case 1:
      return `  const rows = input.items.filter((item) => item.rank > ${k % 97} && item.owner === 'agent-${agent}');`;
    case 2:
      return `  // Keep the board sorted by rank; ${k} handlers so far.`;
    case 3:
      return `  const total = rows.reduce((sum, row) => sum + row.points * ${(k % 9) + 1}, 0);`;
    case 4:
      return `  return { ok: true, total, label: \`batch ${k}\` };`;
    default:
      return '}';
  }
}

function thoughtLine(agent, n) {
  return `${NAMES[agent]}, step ${n}: the drop handler has to roll back on a 409 before the card moves.`;
}

/**
 * The text of each batch: `perBatch` lines, cut in the middle of the last one so the client also
 * sees lines that arrive in two pieces. Together the batches are every line followed by "\n".
 */
function* batches(lineAt, total, perBatch) {
  let n = 0;
  let rest = '';
  while (n < total || rest) {
    let text = rest;
    rest = '';
    const end = Math.min(total, n + perBatch);
    while (n < end) {
      const line = `${lineAt(n)}\n`;
      n++;
      if (n === end && end < total) {
        const half = Math.ceil(line.length / 2);
        text += line.slice(0, half);
        rest = line.slice(half);
      } else {
        text += line;
      }
    }
    yield text;
  }
}

// The stand-in daemon -------------------------------------------------------------------------

async function startDaemon(snapshot, opts) {
  const projectId = snapshot.project.id;
  const wss = new WebSocketServer({ host: '127.0.0.1', port: 0, path: '/v1' });
  await new Promise((ok, fail) => {
    wss.once('listening', ok);
    wss.once('error', fail);
  });
  const clients = new Set();
  const commands = [];
  const envelope = (event, seq = 0) => ({ v: 1, seq, ts: Date.now(), project_id: projectId, event });
  const send = (ws, frame) => ws.send(encode(frame));

  wss.on('connection', (ws) => {
    ws.on('message', (data, binary) => {
      const frame = binary ? decode(data) : JSON.parse(String(data));
      if (frame.type === 'Hello') {
        if (frame.token !== TOKEN) return ws.close(4001, 'bad token');
        send(ws, { type: 'Welcome', daemon_version: '0.0.0-tc-ui-01', protocol: 1, session_id: 'ses_tc_ui_01', project_id: projectId, replay: false });
        send(ws, { type: 'Envelope', envelope: envelope({ type: 'OfficeSnapshot', snapshot }, snapshot.last_seq) });
        clients.add(ws);
      } else if (frame.type === 'Command') {
        commands.push(frame.command.type);
        const error = { code: 'ERR_NOT_FOUND', message: `The TC-UI-01 stand-in daemon does not answer ${frame.command.type}.` };
        send(ws, { type: 'Envelope', envelope: envelope({ type: 'CommandAck', request_id: frame.request_id, ok: false, error, result: null }) });
      } else if (frame.type === 'Ping') {
        send(ws, { type: 'Pong', nonce: frame.nonce });
      }
    });
    ws.on('close', () => clients.delete(ws));
  });

  // One generator per agent and stream; each tick sends every agent's next piece in one frame.
  const streams = [];
  for (let a = 0; a < opts.agents; a++) {
    const taskId = snapshot.agents[a].current_task_id;
    streams.push({ agent: snapshot.agents[a].id, taskId, kind: 'CODE', path: codePath(a), gen: batches((n) => codeLine(a, n), opts.lines, opts.perBatch) });
    streams.push({ agent: snapshot.agents[a].id, taskId, kind: 'THOUGHT', path: null, gen: batches((n) => thoughtLine(a, n), opts.lines, opts.perBatch) });
  }
  const sent = { ticks: 0, bytes: 0, chunks: 0, startedAt: 0, endedAt: 0 };

  /** Sends one tick; false once every stream is done. */
  const tick = () => {
    const events = [];
    for (const s of streams) {
      const next = s.gen.next();
      if (next.done) continue;
      events.push(envelope({ type: 'TokenStreamChunk', agent_id: s.agent, task_id: s.taskId, stream_type: s.kind, delta_text: next.value, path: s.path }));
    }
    if (!events.length) return false;
    const frame = encode({ type: 'Batch', events });
    for (const ws of clients) ws.send(frame);
    if (!sent.startedAt) sent.startedAt = performance.now();
    sent.ticks++;
    sent.chunks += events.length;
    sent.bytes += frame.byteLength;
    return true;
  };

  /** Ticks every `opts.every` ms until `ticks` more were sent (or everything). */
  const run = async (ticks = Infinity) => {
    const t0 = performance.now();
    let i = 0;
    while (i < ticks && tick()) {
      i++;
      const wait = t0 + i * opts.every - performance.now();
      if (wait > 0) await sleep(wait);
    }
    sent.endedAt = performance.now();
    sent.lastRun = { ticks: i, ms: sent.endedAt - t0 };
  };

  return {
    url: `ws://127.0.0.1:${wss.address().port}/v1`,
    clients,
    commands,
    sent,
    run,
    close: () =>
      new Promise((ok) => {
        for (const ws of clients) ws.terminate();
        wss.close(() => ok());
      }),
  };
}

// The browser and the DevTools protocol -------------------------------------------------------

/** The browsers to try, in order: the one asked for, else every Edge and Chrome installed. */
function findBrowsers(explicit) {
  const asked = explicit ?? process.env.TC_BROWSER;
  if (asked) {
    if (!existsSync(asked)) throw new Error(`no browser at ${asked}`);
    return [asked];
  }
  const local = process.env.LOCALAPPDATA;
  const candidates = [
    'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
    'C:/Program Files/Microsoft/Edge/Application/msedge.exe',
    'C:/Program Files/Google/Chrome/Application/chrome.exe',
    local && join(local, 'Google/Chrome/Application/chrome.exe'),
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
    '/usr/bin/google-chrome',
    '/usr/bin/google-chrome-stable',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
    '/usr/bin/microsoft-edge',
  ];
  const found = candidates.filter((c) => c && existsSync(c));
  if (!found.length) throw new Error('No Edge or Chrome found; pass --browser <path> or set TC_BROWSER.');
  return found;
}

/**
 * Starts the first browser that opens DevTools. A managed machine may stop one from running
 * headless or with remote debugging (it then quits at once), so the next one is tried.
 */
async function launchAnyBrowser(exes, headful) {
  const failures = [];
  for (const exe of exes) {
    try {
      return await launchBrowser(exe, headful);
    } catch (e) {
      failures.push(`${exe}: ${e instanceof Error ? e.message : e}`);
    }
  }
  throw new Error(`no browser opened DevTools (${failures.join('; ')})`);
}

async function launchBrowser(exe, headful) {
  const profile = mkdtempSync(join(tmpdir(), 'tc-ui-01-'));
  try {
    return await startBrowser(exe, headful, profile);
  } catch (e) {
    // A browser may still run on the profile although the process started here is gone.
    await closeBrowserIn(profile);
    try {
      await removeTree(profile);
    } catch (rm) {
      throw new Error(`${message(e)}; ${profile} is left behind: ${message(rm)}`);
    }
    throw e;
  }
}

async function startBrowser(exe, headful, profile) {
  const args = [
    headful ? null : '--headless=new',
    '--remote-debugging-port=0',
    `--user-data-dir=${profile}`,
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-extensions',
    '--disable-sync',
    // No component downloads, background requests or crash handler: less going on beside the
    // measurement and less written to the profile (an Edge left running for a day had 450 MB).
    '--disable-component-update',
    '--disable-background-networking',
    '--disable-breakpad',
    '--disable-crash-reporter',
    // Edge on Windows may relaunch itself without its compatibility layer: the process started
    // here then quits while the relaunched browser runs on (Playwright passes this too).
    '--edge-skip-compat-layer-relaunch',
    '--disable-background-timer-throttling',
    '--disable-renderer-backgrounding',
    '--disable-backgrounding-occluded-windows',
    '--window-size=1440,900',
    'about:blank',
  ].filter(Boolean);
  const child = spawn(exe, args, { stdio: 'ignore' });
  let exited = null;
  let exitedAt = 0;
  child.once('exit', (code) => {
    exited = code ?? -1;
    exitedAt = Date.now();
  });
  // The browser writes its DevTools port and path here once it listens.
  const portFile = join(profile, 'DevToolsActivePort');
  const deadline = Date.now() + 30_000;
  for (;;) {
    if (existsSync(portFile)) {
      let text = '';
      try {
        text = readFileSync(portFile, 'utf8');
      } catch {
        // Still being written (Windows locks it meanwhile).
      }
      const [port, path] = text.split(/\r?\n/);
      // If the process started here has quit, this is a browser it relaunched. The run closes
      // that one through DevTools (`closeBrowserIn`), since it is not the child.
      if (port && path) return { child, profile, endpoint: `ws://127.0.0.1:${port}${path}` };
    }
    // A browser that may not run headless or with remote debugging quits at once; one that
    // relaunched itself opens DevTools a moment after the first process quit.
    if (exited !== null && Date.now() - exitedAt > 5_000) throw new Error(`the browser exited (${exited}) before opening DevTools`);
    if (Date.now() > deadline) {
      if (exited === null) {
        child.kill();
        await new Promise((ok) => (exited !== null ? ok() : child.once('exit', ok)));
      }
      throw new Error('the browser did not open DevTools within 30 s');
    }
    await sleep(50);
  }
}

/**
 * Closes the browser that listens on this profile's DevTools port, whichever process it is (a
 * browser that relaunched itself is not the child that was started). True when one was closed.
 */
async function closeBrowserIn(profile) {
  let text = '';
  try {
    text = readFileSync(join(profile, 'DevToolsActivePort'), 'utf8');
  } catch {
    return false;
  }
  const [port, path] = text.split(/\r?\n/);
  if (!port || !path) return false;
  // The path names this browser, so no other one that took the port later can be closed.
  const close = (async () => {
    const cdp = await Cdp.connect(`ws://127.0.0.1:${port}${path}`);
    const dropped = new Promise((ok) => cdp.ws.once('close', ok));
    await cdp.send('Browser.close').catch(() => {});
    // It drops the connection as it quits.
    await Promise.race([dropped, sleep(5_000)]);
    cdp.close();
    return true;
  })().catch(() => false);
  return Promise.race([close, sleep(10_000).then(() => false)]);
}

/**
 * Deletes a folder. A browser that is quitting still writes to its profile and holds files there
 * for a moment, so each try walks the folder again, for up to about 15 s.
 */
async function removeTree(dir) {
  for (let attempt = 1; ; attempt++) {
    try {
      rmSync(dir, { recursive: true, force: true, maxRetries: 2, retryDelay: 100 });
      return;
    } catch (e) {
      if (attempt === 20) throw e;
      await sleep(500);
    }
  }
}

/**
 * Clears what runs stopped halfway left in the temp folder: browser profiles, with any browser
 * still open on one, and build folders. Only those over an hour old, so that a run going on at the
 * same time keeps its own. Returns a line for each folder.
 */
async function sweepOldRuns() {
  const notes = [];
  const before = Date.now() - 60 * 60 * 1000;
  for (const name of readdirSync(tmpdir())) {
    if (!name.startsWith('tc-ui-01-')) continue;
    const dir = join(tmpdir(), name);
    try {
      const stat = statSync(dir);
      // A browser still open on a profile keeps changing it, so its age is its creation time.
      if (!stat.isDirectory() || (stat.birthtimeMs || stat.mtimeMs) > before) continue;
      const closed = await closeBrowserIn(dir);
      await removeTree(dir);
      notes.push(`${closed ? 'closed the browser on and removed' : 'removed'} ${dir}`);
    } catch (e) {
      notes.push(`could not remove ${dir}: ${message(e)}`);
    }
  }
  return notes;
}

class Cdp {
  static async connect(url) {
    const ws = new WebSocket(url, { perMessageDeflate: false, maxPayload: 1024 * 1024 * 1024 });
    await new Promise((ok, fail) => {
      ws.once('open', ok);
      ws.once('error', fail);
    });
    return new Cdp(ws);
  }

  constructor(ws) {
    this.ws = ws;
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Set();
    ws.on('message', (data) => {
      const msg = JSON.parse(String(data));
      if (msg.id !== undefined) {
        const p = this.pending.get(msg.id);
        if (!p) return;
        this.pending.delete(msg.id);
        if (msg.error) p.reject(new Error(`${p.method}: ${msg.error.message}`));
        else p.resolve(msg.result);
        return;
      }
      for (const fn of this.listeners) fn(msg);
    });
    ws.on('close', () => {
      for (const p of this.pending.values()) p.reject(new Error(`${p.method}: the DevTools connection closed`));
      this.pending.clear();
    });
  }

  send(method, params = {}, sessionId = undefined) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject, method });
      this.ws.send(JSON.stringify(sessionId ? { id, method, params, sessionId } : { id, method, params }));
    });
  }

  on(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  close() {
    this.ws.close();
  }
}

async function evaluate(cdp, sessionId, expression) {
  const r = await cdp.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId);
  if (r.exceptionDetails) throw new Error(`in the page: ${r.exceptionDetails.exception?.description ?? r.exceptionDetails.text}`);
  return r.result.value;
}

async function waitFor(what, fn, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const v = await fn().catch(() => null);
    if (v) return v;
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await sleep(100);
  }
}

// What the page and the worker show ------------------------------------------------------------

/** The Inspector's Live work section, and whether its code view is up. */
const LIVE = `(() => {
  const live = document.querySelector('section[aria-label="Live work"]');
  return live ? { code: !!live.querySelector('.code-view .cm-content'), origin: performance.timeOrigin } : null;
})()`;

/** The code view's document (CodeMirror keeps its view on the content element). */
const CODE_VIEW = `(() => {
  const content = document.querySelector('section[aria-label="Live work"] .code-view .cm-content');
  const view = content && (content.cmTile?.root?.view ?? content.cmView?.rootView?.view ?? null);
  const doc = view && view.state.doc;
  const numbers = [...document.querySelectorAll('section[aria-label="Live work"] .cm-lineNumbers .cm-gutterElement')]
    .map((e) => e.textContent).filter((t) => t && /\\d/.test(t));
  return {
    found: !!content,
    lines: doc ? doc.lines : null,
    first: doc ? doc.line(1).text : null,
    last: doc ? doc.line(doc.lines).text : null,
    lastNumber: numbers.length ? numbers[numbers.length - 1] : null,
    scroll: view ? { top: Math.round(view.scrollDOM.scrollTop), height: view.scrollDOM.scrollHeight, client: view.scrollDOM.clientHeight } : null,
    viewport: view ? { from: view.viewport.from, to: view.viewport.to, length: doc.length } : null,
    // How much the editor keeps in the DOM: what each redraw has to lay out.
    rendered: view ? { lines: content.querySelectorAll('.cm-line').length, elements: view.dom.getElementsByTagName('*').length, sample: content.querySelector('.cm-line:nth-last-child(3)')?.outerHTML ?? null } : null,
    tabs: [...document.querySelectorAll('section[aria-label="Live work"] [role="tab"]')].map((e) => e.textContent.trim()),
  };
})()`;

async function workerStats(cdp) {
  const { targetInfos } = await cdp.send('Target.getTargets');
  const worker = targetInfos.find((t) => t.type === 'shared_worker' && t.url.includes('data.worker'));
  if (!worker) return { kind: null, stats: null };
  const { sessionId } = await cdp.send('Target.attachToTarget', { targetId: worker.targetId, flatten: true });
  const stats = await evaluate(cdp, sessionId, 'typeof self.__officeStreamStats === "function" ? self.__officeStreamStats() : null');
  await cdp.send('Target.detachFromTarget', { sessionId }).catch(() => {});
  return { kind: worker.type, stats };
}

// The trace -------------------------------------------------------------------------------------

const TASK_NAMES = new Set(['RunTask', 'ThreadControllerImpl::RunTask']);
/** Trace events that mean JavaScript ran inside a task. */
const JS_NAMES = new Set([
  'FunctionCall',
  'EvaluateScript',
  'v8.callFunction',
  'v8.run',
  'v8.compile',
  'v8.compileModule',
  'v8.evaluateModule',
  'TimerFire',
  'FireAnimationFrame',
  'FireIdleCallback',
  'EventDispatch',
  'HandlePostMessage',
  'RunMicrotasks',
]);

/**
 * Self time per function for the CPU samples taken between `from` and `to` (trace clock, µs), and
 * time including callees for the app's own functions. The profile and the trace share one clock.
 */
function hottest(profile, from, to, frame) {
  const nodes = new Map(profile.nodes.map((n) => [n.id, n]));
  const parent = new Map();
  for (const n of profile.nodes) for (const c of n.children ?? []) parent.set(c, n.id);
  const self = new Map();
  const total = new Map();
  let at = profile.startTime;
  for (let i = 0; i < profile.samples.length; i++) {
    at += profile.timeDeltas[i];
    if (at < from || at > to) continue;
    const step = (profile.timeDeltas[i + 1] ?? 0) / 1000;
    const leaf = nodes.get(profile.samples[i]);
    const key = frame(leaf.callFrame);
    self.set(key, (self.get(key) ?? 0) + step);
    const seen = new Set();
    for (let id = leaf.id; id !== undefined; id = parent.get(id)) {
      const f = nodes.get(id).callFrame;
      if (!f.url.includes('/src/')) continue;
      const k = frame(f);
      if (seen.has(k)) continue;
      seen.add(k);
      total.set(k, (total.get(k) ?? 0) + step);
    }
  }
  const top = (m, n) =>
    [...m]
      .sort((a, b) => b[1] - a[1])
      .slice(0, n)
      .map(([k, v]) => `${round(v)} ms ${k}`);
  return { self: top(self, 10), appIncludingCallees: top(total, 8) };
}

function analyse(events, origin, profile = null) {
  const threadName = new Map();
  for (const e of events) if (e.ph === 'M' && e.name === 'thread_name') threadName.set(`${e.pid}:${e.tid}`, e.args?.name);
  // The renderer that shows the app: from the frames listed when tracing started, else the one
  // that ran the app's scripts.
  const started = events.find((e) => e.name === 'TracingStartedInBrowser');
  const pids = new Set((started?.args?.data?.frames ?? []).filter((f) => String(f.url ?? '').startsWith(origin)).map((f) => f.processId));
  if (!pids.size) for (const e of events) if (e.name === 'FunctionCall' && String(e.args?.data?.url ?? '').startsWith(origin)) pids.add(e.pid);
  const mains = new Set([...threadName].filter(([k, n]) => n === 'CrRendererMain' && pids.has(Number(k.split(':')[0]))).map(([k]) => k));
  if (!mains.size) throw new Error('the trace has no main thread for the app page');

  const onMain = events.filter((e) => e.ph === 'X' && typeof e.dur === 'number' && mains.has(`${e.pid}:${e.tid}`)).sort((a, b) => a.ts - b.ts || b.dur - a.dur);
  const tasks = [];
  let end = -Infinity;
  for (const e of onMain) {
    if (!TASK_NAMES.has(e.name) || e.ts < end) continue;
    tasks.push({ ts: e.ts, dur: e.dur, inner: [] });
    end = e.ts + e.dur;
  }
  // What ran inside each task.
  let t = 0;
  for (const e of onMain) {
    if (TASK_NAMES.has(e.name)) continue;
    while (t < tasks.length && tasks[t].ts + tasks[t].dur < e.ts) t++;
    if (t < tasks.length && e.ts >= tasks[t].ts) tasks[t].inner.push(e);
  }
  const first = tasks.length ? tasks[0].ts : 0;
  const last = tasks.length ? tasks[tasks.length - 1].ts + tasks[tasks.length - 1].dur : 0;
  const summary = tasks.map((task) => ({
    atMs: round((task.ts - first) / 1000),
    ms: round(task.dur / 1000),
    js: task.inner.some((e) => JS_NAMES.has(e.name)),
    task,
  }));
  const ms = summary.map((s) => s.ms).sort((a, b) => a - b);
  const pct = (q) => (ms.length ? ms[Math.min(ms.length - 1, Math.floor(q * ms.length))] : 0);
  const busy = ms.reduce((a, b) => a + b, 0);
  const frame = (f) => `${f.functionName || '(anonymous)'} ${String(f.url ?? '').replace(origin, '').replace(/\?.*$/, '')}:${(f.lineNumber ?? 0) + 1}`;
  const describe = (s) => ({
    atMs: s.atMs,
    ms: s.ms,
    js: s.js,
    inside: s.task.inner
      .slice()
      .sort((a, b) => b.dur - a.dur)
      .slice(0, 6)
      .map((e) => {
        const d = e.args?.data ?? {};
        const where = d.functionName || d.url ? ` ${d.functionName || '(anonymous)'} ${String(d.url ?? '').replace(origin, '')}:${d.lineNumber ?? ''}` : d.type ? ` ${d.type}` : '';
        return `${e.name}${where} ${round(e.dur / 1000)} ms`;
      }),
    // With --profile: what forced a layout in the middle of the task.
    forcedLayouts: s.task.inner
      .filter((e) => e.name === 'Layout' && e.args?.beginData?.stackTrace?.length)
      .map((e) => `${round(e.dur / 1000)} ms from ${e.args.beginData.stackTrace.slice(0, 4).map(frame).join(' < ')}`),
    // With --profile: the functions the samples landed in.
    hottest: profile ? hottest(profile, s.task.ts, s.task.ts + s.task.dur, frame) : undefined,
  });
  return {
    mainThreads: mains.size,
    tasks: summary.length,
    windowMs: round((last - first) / 1000),
    busyMs: round(busy),
    busyShare: last > first ? round(busy / ((last - first) / 1000)) : 0,
    p50Ms: pct(0.5),
    p95Ms: pct(0.95),
    p99Ms: pct(0.99),
    maxMs: ms.length ? ms[ms.length - 1] : 0,
    maxJsMs: Math.max(0, ...summary.filter((s) => s.js).map((s) => s.ms)),
    overLimit: summary.filter((s) => s.ms > TASK_LIMIT_MS).map(describe),
    // The longest tasks whatever their length, to see how much room is left.
    longest: summary
      .slice()
      .sort((a, b) => b.ms - a.ms)
      .slice(0, 5)
      .map(describe),
  };
}

// The run ----------------------------------------------------------------------------------------

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const snapshot = stressSnapshot(opts.agents);
  const watched = snapshot.agents[0];
  const cleanups = [];
  const report = { tc: 'TC-UI-01', at: new Date().toISOString(), options: { ...opts, out: undefined }, checks: {}, pass: false };
  try {
    const swept = await sweepOldRuns();
    if (swept.length) report.swept = swept;
    const daemon = await startDaemon(snapshot, opts);
    cleanups.push(() => daemon.close());

    const port = await freePort();
    const configFile = join(APP, 'vite.config.ts');
    if (opts.dev) {
      const vite = await createViteServer({ root: APP, configFile, logLevel: 'warn', clearScreen: false, server: { host: '127.0.0.1', port, strictPort: true } });
      await vite.listen();
      cleanups.push(() => vite.close());
    } else {
      const outDir = mkdtempSync(join(tmpdir(), 'tc-ui-01-dist-'));
      cleanups.push(() => removeTree(outDir));
      // The worker exposes its buffer sizes to DevTools only in diagnostic builds.
      process.env.VITE_OFFICE_DIAGNOSTICS = '1';
      await viteBuild({ root: APP, configFile, mode: 'production', logLevel: 'warn', clearScreen: false, build: { outDir, emptyOutDir: true, minify: !opts.profile } });
      const server = await vitePreview({ root: APP, configFile, logLevel: 'warn', clearScreen: false, build: { outDir }, preview: { host: '127.0.0.1', port, strictPort: true } });
      cleanups.push(() => new Promise((ok) => server.httpServer.close(() => ok())));
    }
    report.build = opts.dev ? 'vite dev server' : 'production build';
    const origin = `http://127.0.0.1:${port}`;

    const browser = await launchAnyBrowser(findBrowsers(opts.browser), opts.headful);
    cleanups.push(async () => {
      await sleep(100);
      const { child } = browser;
      const gone = () => child.exitCode !== null || child.signalCode !== null;
      if (!gone()) child.kill();
      await new Promise((ok) => (gone() ? ok() : child.once('exit', ok)));
      // A browser the child relaunched outlives it; close that one as well.
      await closeBrowserIn(browser.profile);
      await removeTree(browser.profile);
    });
    const cdp = await Cdp.connect(browser.endpoint);
    cleanups.push(async () => {
      await cdp.send('Browser.close').catch(() => {});
      cdp.close();
    });
    const version = await cdp.send('Browser.getVersion');
    report.browser = `${version.product}${opts.headful ? '' : ' (headless)'}`;

    const { targetInfos } = await cdp.send('Target.getTargets');
    const blank = targetInfos.find((t) => t.type === 'page') ?? { targetId: (await cdp.send('Target.createTarget', { url: 'about:blank' })).targetId };
    const { sessionId: page } = await cdp.send('Target.attachToTarget', { targetId: blank.targetId, flatten: true });
    await cdp.send('Page.enable', {}, page);
    await cdp.send('Runtime.enable', {}, page);
    // Warnings and errors the page logs while it streams (CodeMirror reports a viewport that
    // fails to settle this way).
    const console_ = [];
    report.console = console_;
    cdp.on((msg) => {
      if (msg.sessionId !== page) return;
      if (msg.method === 'Runtime.consoleAPICalled' && (msg.params.type === 'warning' || msg.params.type === 'error')) {
        if (console_.length < 50) console_.push(`${msg.params.type}: ${msg.params.args.map((a) => a.value ?? a.description ?? '').join(' ')}`);
      } else if (msg.method === 'Runtime.exceptionThrown') {
        if (console_.length < 50) console_.push(`exception: ${msg.params.exceptionDetails.exception?.description ?? msg.params.exceptionDetails.text}`);
      }
    });

    const url = `${origin}/?daemon=${encodeURIComponent(daemon.url)}&token=${TOKEN}#/office?panel=inspect&agent=${encodeURIComponent(watched.id)}`;
    await cdp.send('Page.navigate', { url }, page);
    // The first visit may make Vite optimise dependencies and reload the page: wait until the
    // Inspector has been up on the same document for a while.
    let seen = null;
    await waitFor(
      'the Inspector to open',
      async () => {
        const live = await evaluate(cdp, page, LIVE);
        if (!live) return (seen = null);
        if (!seen || seen.origin !== live.origin) seen = { origin: live.origin, since: Date.now() };
        return Date.now() - seen.since > 2000 && daemon.clients.size > 0;
      },
      180_000,
    );

    // Warm-up: the code view mounts with the first lines; the trace covers streaming, not that.
    await daemon.run(2);
    await waitFor('the code view', async () => (await evaluate(cdp, page, LIVE))?.code, 30_000);

    const trace = [];
    const stopListening = cdp.on((msg) => {
      if (msg.method === 'Tracing.dataCollected') for (const e of msg.params.value) trace.push(e);
    });
    const traced = new Promise((ok) => {
      const off = cdp.on((msg) => {
        if (msg.method === 'Tracing.tracingComplete') {
          off();
          ok();
        }
      });
    });
    await cdp.send('Tracing.start', {
      transferMode: 'ReportEvents',
      traceConfig: {
        recordMode: 'recordAsMuchAsPossible',
        includedCategories: [
          'devtools.timeline',
          'disabled-by-default-devtools.timeline',
          'toplevel',
          'v8.execute',
          'blink.user_timing',
          '__metadata',
          ...(opts.profile ? ['disabled-by-default-devtools.timeline.stack'] : []),
        ],
      },
    });
    if (opts.profile) {
      await cdp.send('Profiler.enable', {}, page);
      await cdp.send('Profiler.setSamplingInterval', { interval: 200 }, page);
      await cdp.send('Profiler.start', {}, page);
    }
    await daemon.run();
    // Let the last patches land and the editor finish what they started.
    await sleep(1500);
    await cdp.send('Tracing.end');
    await traced;
    stopListening();
    if (opts.trace) {
      mkdirSync(dirname(resolve(opts.trace)), { recursive: true });
      writeFileSync(resolve(opts.trace), JSON.stringify({ traceEvents: trace }));
    }

    const streamedMs = daemon.sent.endedAt - daemon.sent.startedAt;
    const measured = daemon.sent.lastRun;
    report.stream = {
      agents: opts.agents,
      linesPerStream: opts.lines,
      ticks: daemon.sent.ticks,
      chunks: daemon.sent.chunks,
      megabytes: round(daemon.sent.bytes / 1024 / 1024),
      seconds: round(streamedMs / 1000),
      linesPerSecond: Math.round((opts.agents * 2 * opts.lines) / (streamedMs / 1000)),
      // The stand-in daemon sends on a timer and never waits for the page, so falling far behind
      // its pace means the machine itself was short of CPU while the page was measured.
      measuredSeconds: round(measured.ms / 1000),
      plannedSeconds: round((measured.ticks * opts.every) / 1000),
      disturbed: measured.ms > measured.ticks * opts.every * 1.5 + 500,
      commandsAnswered: daemon.commands,
    };

    // 1. Main-thread tasks.
    const profile = opts.profile ? (await cdp.send('Profiler.stop', {}, page)).profile : null;
    const main = analyse(trace, origin, profile);
    const longJs = main.overLimit.filter((t) => t.js);
    report.mainThread = main;
    report.checks.mainThread = {
      pass: longJs.length === 0,
      detail: longJs.length ? `${longJs.length} task(s) with JavaScript over ${TASK_LIMIT_MS} ms; the longest took ${Math.max(...longJs.map((t) => t.ms))} ms` : `no task with JavaScript over ${TASK_LIMIT_MS} ms (longest ${main.maxJsMs} ms)`,
    };

    // 2. The SharedWorker's ring buffers.
    const worker = await workerStats(cdp);
    report.worker = worker;
    const rings = (worker.stats ?? []).flatMap((a) => [
      { agentId: a.agentId, stream: 'THOUGHT', ...a.thought },
      ...a.files.map((f) => ({ agentId: a.agentId, stream: `CODE ${f.path}`, lines: f.lines, total: f.total })),
    ]);
    const overfull = rings.filter((r) => r.lines > RING_CAPACITY);
    const short = rings.filter((r) => r.total !== opts.lines);
    report.checks.workerRings = {
      pass: worker.kind === 'shared_worker' && rings.length === opts.agents * 2 && !overfull.length && !short.length,
      detail:
        worker.kind !== 'shared_worker'
          ? 'no SharedWorker found'
          : rings.length !== opts.agents * 2
            ? `expected ${opts.agents * 2} buffers, found ${rings.length}`
            : overfull.length
              ? `${overfull.length} buffer(s) over ${RING_CAPACITY} lines`
              : short.length
                ? `${short.length} buffer(s) received fewer than ${opts.lines} lines`
                : `${rings.length} buffers received ${opts.lines} lines each and hold at most ${Math.max(...rings.map((r) => r.lines))}`,
    };

    // 3. The code view holds exactly the newest lines, numbered from where the buffer starts.
    const view = await evaluate(cdp, page, CODE_VIEW);
    const held = Math.min(RING_CAPACITY, opts.lines);
    const expected = { lines: held, first: codeLine(0, opts.lines - held), last: codeLine(0, opts.lines - 1), lastNumber: `+${opts.lines}` };
    report.codeView = { ...view, expected };
    const viewOk = view.lines === expected.lines && view.first === expected.first && view.last === expected.last && view.lastNumber === expected.lastNumber;
    report.checks.codeView = {
      pass: viewOk,
      detail: viewOk
        ? `${view.lines} lines, numbered ${opts.lines - held + 1} to ${opts.lines}, first and last lines as streamed`
        : `got ${view.lines} lines ending at ${view.lastNumber} (first ${JSON.stringify(view.first)}, last ${JSON.stringify(view.last)}); expected ${JSON.stringify(expected)}`,
    };

    report.pass = Object.values(report.checks).every((c) => c.pass);
    const c = report.checks;
    if (!report.pass && report.stream.disturbed && !c.mainThread.pass && c.workerRings.pass && c.codeView.pass) {
      const s = report.stream;
      report.inconclusive = `the stand-in daemon needed ${s.measuredSeconds} s for ${s.plannedSeconds} s of batches, so the machine was short of CPU and the task lengths prove nothing; run it again on a quiet machine`;
    }
  } catch (e) {
    report.error = e instanceof Error ? (e.stack ?? e.message) : String(e);
  } finally {
    for (const fn of cleanups.reverse()) {
      try {
        await fn();
      } catch (e) {
        // Keep cleaning up, and say what is left behind.
        (report.cleanup ??= []).push(message(e));
      }
    }
  }

  mkdirSync(dirname(opts.out), { recursive: true });
  writeFileSync(opts.out, JSON.stringify(report, null, 2));
  print(report, opts);
  process.exit(report.error || report.inconclusive ? 2 : report.pass ? 0 : 1);
}

function print(report, opts) {
  const line = (label, text) => console.log(`  ${label.padEnd(12)} ${text}`);
  console.log(`TC-UI-01: main-thread isolation while streaming${report.browser ? ` (${report.browser})` : ''}`);
  if (report.stream) {
    const s = report.stream;
    line('stream', `${s.agents} agents × ${s.linesPerStream.toLocaleString('en-US')} lines of code and of reasoning, ${s.ticks} batches over ${s.seconds} s (${s.linesPerSecond.toLocaleString('en-US')} lines/s, ${s.megabytes} MB)`);
    if (s.disturbed) line('', `the measured batches took ${s.measuredSeconds} s instead of ${s.plannedSeconds} s: the machine was short of CPU`);
  }
  if (report.mainThread) {
    const m = report.mainThread;
    line('main thread', `${m.tasks} tasks in ${m.windowMs} ms, ${Math.round(m.busyShare * 100)} % busy; p50 ${m.p50Ms} ms, p95 ${m.p95Ms} ms, p99 ${m.p99Ms} ms, longest ${m.maxMs} ms (with JavaScript ${m.maxJsMs} ms)`);
    for (const t of m.overLimit) {
      console.log(`      ${t.ms} ms at +${t.atMs} ms${t.js ? '' : ' (no JavaScript)'}: ${t.inside.join(' · ')}`);
      for (const f of t.forcedLayouts ?? []) console.log(`        forced layout ${f}`);
      if (t.hottest) {
        console.log(`        self time: ${t.hottest.self.join(' · ')}`);
        console.log(`        app code incl. callees: ${t.hottest.appIncludingCallees.join(' · ')}`);
      }
    }
  }
  for (const [name, c] of Object.entries(report.checks)) line(c.pass ? 'PASS' : 'FAIL', `${name}: ${c.detail}`);
  if (report.inconclusive) console.log(`  INCONCLUSIVE ${report.inconclusive}`);
  if (report.error) console.log(`  ERROR        ${report.error}`);
  for (const note of report.swept ?? []) line('swept', note);
  for (const note of report.cleanup ?? []) line('left behind', note);
  console.log(`  report       ${opts.out}`);
}

function freePort() {
  return new Promise((ok, fail) => {
    const s = createNetServer();
    s.unref();
    s.once('error', fail);
    s.listen(0, '127.0.0.1', () => {
      const { port } = s.address();
      s.close(() => ok(port));
    });
  });
}

function sleep(ms) {
  return new Promise((ok) => setTimeout(ok, ms));
}

function message(e) {
  return e instanceof Error ? e.message : String(e);
}

function round(n) {
  return Math.round(n * 100) / 100;
}

await main();
