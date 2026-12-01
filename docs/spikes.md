# Phase 0 spike results (plan step P0.3)

**Date:** 2026-11-30 · **Code:** `spikes/` (see its README to re-run) · **Decisions:** the ADRs named per spike.

Each spike answers the question in plan §5 P0.3 with numbers and a go / no-go. Everything was measured on one Windows machine. The macOS halves (WKWebView, `setsid` / `killpg`, Docker Desktop for Mac) still need a Mac and are listed per spike.

## Summary

| Spike | Verdict | Headline | Decision |
|---|---|---|---|
| S1 Client footprint | **Go** on Windows; macOS to run | Client process 29 MB (SLA 50 MB); webview tree 104–129 MB, or 168–188 MB with the Pixi floor. Start-up is bimodal: 0.56 s median warm, 2.3 s in 7 of 24 launches. Pixi: WebGL initialises in 64 ms, WebGPU in 575 ms | ADR-0015, ADR-0028 |
| S2 Worker transport | **Go** on Windows; macOS to run | SharedWorker + loopback WebSocket work from `http://tauri.localhost` under a strict CSP. Round trip 0.2 ms p50; foreign origins get 403; wrong token gets 4001 | ADR-0011, ADR-0027 |
| S3 Wasmtime | **Go**, including `tool-ast` | Runtime-only Wasmtime + WASI P2 adds 0.9 MB compressed. tree-sitter with all eight grammars builds for `wasm32-wasip2`: 1.75 MB compressed `.cwasm`; a 10 KB Rust file parses in 9 ms. A flat 50 M fuel is too small for parsing, so fuel scales with input size. Every limit holds | ADR-0023 |
| S4 Vector memory | **sqlite-vec** (chosen 2026-11-30, replaces LanceDB); provider embeddings first, local ones only in a helper process | sqlite-vec adds 0.2 MB; top-10 over 2,500 vectors (a 50k-line repo) is 3.7 ms p50 / 5.4 ms p95. A local bge-small in candle needs 320 MB while loaded and does not give it back | ADR-0024 |
| S5 Git | **Go for gix** on every per-turn path; the CLI is not needed | One `git` process costs 28 ms on Windows. gix: commit 7 ms, diff 7 ms, restore 9 ms, worktree add 0.5 s (CLI: 88, 51, 62 ms, 2.3 s). Trees match the CLI once gix's to-git filters run | ADR-0010 |
| S6 Containers | **Go** (P4.3); the install proxy is still to build | Every isolation setting holds: no network, 1 GB / 2 CPUs / 256 PIDs, read-only root, uid 65534. A fork bomb is capped at 255 processes and killed in 84 ms; a memory bomb is OOM-killed. Each container costs about 335 ms | ADR-0025 |
| S7 Process jail | **Go** on Windows; macOS to run | A 507-process tree dies 86 ms after `TerminateJobObject`; a fork bomb is capped at 256; a killed supervisor takes its tree down in 148 ms (budget 1.5 s) | ADR-0026 |

## Environment

- Windows 11 Enterprise 10.0.26300; Intel Core i5-12400 (6 cores, 12 threads); 32 GB; Intel UHD Graphics 730.
- Disks: NVMe SSD (`C:`, where the timing runs used scratch data) and a 7,200 rpm HDD (`E:`, where this repository lives).
- Rust 1.97.1 `x86_64-pc-windows-gnu` (ADR-0022). Release profile (`spikes/Cargo.toml`): fat LTO, one codegen unit, `opt-level = 3`, stripped. The product workspace used the same profile until 2026-12-01, when it moved to `opt-level = "s"` (`budget-ledger.md`), so spike sizes are `opt-level = 3` sizes.
- Sizes are given raw and as `xz -9`, which is close to the LZMA compression of an NSIS or MSI installer.
- WebView2 158; Docker Desktop 29.9.3 (WSL2, API 1.56); Git for Windows 2.45.1 (`core.autocrlf = true` from its system config); Node 22.23.2.
- Wall-clock numbers are p50 / p95 over the stated number of runs, taken with no build running.

## S1 Client footprint

**Setup.** A release build of the desktop client (`tauri build --no-bundle` with the spike CSP, see S2). The exe is 6.38 MB (2.27 MB compressed) with the web assets embedded: 1.2 MB on disk (0.57 MB compressed), of which about 0.6 MB are PixiJS chunks loaded only on the probe route. WebView2 158.0.4370.45.

`spikes/scripts/s1-measure.ps1` starts the exe, waits for the main window, reads `performance.timeOrigin` and the page's `app-mounted` mark over the DevTools protocol, waits, then sums memory over the process tree. Task Manager's "Memory" column is the *private working set*.

**Idle memory** (10 s after start; Foundations screen; 8 runs):

| Scope | Working set | Private bytes | Private working set |
|---|---|---|---|
| Client process (`desktop-client.exe`) | 28.6–29.0 MB | 5.3–5.7 MB | 3.9–4.1 MB |
| Whole tree (client + 6 WebView2 processes) | 384–435 MB | 165–191 MB | **104–129 MB** |

Per process (private working set): GPU 51 MB, browser 25 MB, renderer 18–21 MB, network service 6.5 MB, client 4.0 MB, storage service 2.8 MB, crash handler 1.6–2.1 MB.

**With the Pixi floor** (the 18 × 13 isometric floor, rendered once, no ticker): the tree's private working set is 168–177 MB with WebGPU and 185–188 MB with WebGL. The GPU process grows to 107–117 MB; the client process is unchanged (29 MB working set).

**PixiJS 8.23.**

| | WebGPU | WebGL |
|---|---|---|
| Available here | Yes (Intel `gen-12lp` adapter) | Yes (WebGL2) |
| Lazy import of Pixi | 21 ms | 20 ms |
| `init` + first render | 575 ms | **64 ms** |
| Tree private working set, idle | 168–177 MB | 185–188 MB |

Both renderers ran under the strict CSP with no violations and without `'unsafe-eval'`.

**Start-up** (process start → `app-mounted`, 24 launches): **bimodal.**

- 17 launches took **0.50–0.71 s** (median 0.56 s).
- 7 launches, mostly the first of a series, took **2.27–2.46 s**.
- In both modes the page mounts 35–45 ms after navigation starts. The rest is WebView2 creating its environment and controller.
- The (blank) window exists 26–150 ms after start.

**Findings.**

1. **Gate the 50 MB row on the client process.** At 29 MB working set it passes. No system webview fits a whole tree under 50 MB, so the tree gets its own tracked budget (see Budgets).
2. **Prefer WebGL.** It initialises 9× faster (64 vs 575 ms) for about 10 MB more GPU-process memory, and WebGPU in WKWebView is newer. Use `preference: 'webgl'`, and re-measure WebGPU on macOS before changing it.
3. **Start-up passes warm and fails in the slow mode.** The median warm launch (0.56 s) is inside the 650 ms pass band; the 2.3 s mode is past the 1.2 s hard limit. The cost is inside WebView2, not in the app's code. Follow-ups:
   - Paint the window in the canvas colour at once: it exists at about 50 ms, so the perceived start can be good.
   - Find the slow mode on a clean Windows 11 VM: WebView2 profile, GPU-process start, antivirus.
   - The QA protocol must say which launch it measures: first after login, or a relaunch.
4. **Measuring traps** (each cost a re-run):
   - GNU builds load `WebView2Loader.dll` from the exe's folder (MSVC links it statically). An exe copied without it shows a "DLL not found" dialog instead of starting.
   - WebView2 ignores `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` when the host passes its own arguments, as Tauri does. The spike build sets `additionalBrowserArgs` in a spike-only config instead.
   - The DevTools port listens on `[::1]`, not `127.0.0.1`.
   - WebView2 shares one browser process per profile, so a second app instance attaches to the first one's browser. Every run has to end with no instance left.

## S2 Worker transport

**Setup.** The transport probe (`#/dev/transport`) ran in the release build under this CSP (`spikes/scripts/tauri-spike.conf.json`):

```text
default-src 'self'; connect-src 'self' ipc: http://ipc.localhost ws://127.0.0.1:*;
worker-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'
```

The page starts a module SharedWorker. The worker opens the loopback WebSocket and sends the hello frame, and a hidden same-origin iframe attaches to the same worker. `s2-ws-echo` implements the ADR-0011 handshake: an `Origin` allowlist, then a first frame `{"type":"hello","token":…}`, then echo.

| Check | Result (Windows, WebView2 158) |
|---|---|
| Page origin | `http://tauri.localhost`, secure context |
| Module SharedWorker from the app origin | Starts; the iframe attaches to the same worker (2 clients) |
| WebSocket from the worker to `ws://127.0.0.1:47823/v1` | Connects; the server sees `Origin: http://tauri.localhost` |
| Hello with the right token / a wrong token | Welcome / closed with code 4001 |
| 200 round trips page → worker → socket → server and back | **0.2 ms p50, 0.4 ms p95**, 13.9 ms max |
| Foreign origin (`Origin: http://evil.example`, by hand) | 403 |
| No `Origin` header | 403 |
| From another machine | Connection refused (loopback bind) |
| CSP enforced | Yes: a fetch to `http://127.0.0.2` and an injected inline script were blocked and reported. The app, the worker and Pixi caused no violations |

The same probe in Chromium against the Vite dev server (`Origin: http://localhost:1420`) behaves the same, at 0.4 ms p50 / 2.5 ms p95.

**Findings.**

1. **Go on Windows.** The SharedWorker and the loopback socket work from the app origin under a strict CSP. Tauri appends hashes for its own scripts to `script-src` and leaves `style-src` alone, so Solid's inline styles keep working. The CSP above is the starting point for P2.1 (ADR-0027).
2. **Origins to allow:** `http://tauri.localhost` (Windows), `tauri://localhost` (macOS, to confirm), and `http://localhost:1420` in dev builds only. Requests without an `Origin` are refused. A future CLI or the mobile tunnel needs its own path (the control pipe, or a separate listener).
3. **macOS is still open:** SharedWorker in WKWebView from `tauri://localhost`, and whether `ws://` from a custom scheme counts as mixed content. The fallbacks stay as planned: a dedicated Worker, then a Tauri-event bridge.

## S3 Wasmtime (WASI P2, AOT, limits)

**Setup.** `s3-guest` is a Rust WASI P2 command (`wasm32-wasip2`) whose first argument picks a behaviour. `s3-host` runs it with Wasmtime 51.0.0 and `wasmtime-wasi` 51 (`p2` only) under the limits of security spec §2.1. The host is built twice: with Cranelift (`--features jit`, which precompiles the guest) and runtime-only (`default-features = false`, `runtime` + `component-model` + `std`, which can only load `.cwasm`).

**Size.**

| Binary | Raw | `xz -9` |
|---|---|---|
| Empty tokio binary (baseline) | 0.26 MB | 0.11 MB |
| Host, runtime-only Wasmtime + WASI P2 | 3.24 MB | 1.01 MB |
| Host with Cranelift | 13.45 MB | 3.41 MB |
| Guest component `.wasm` → precompiled `.cwasm` | 92 KB → 372 KB (405 KB with epoch checks compiled in) | — |

Runtime-only Wasmtime costs **+3.0 MB raw / +0.9 MB compressed**. Cranelift would add another 10.2 MB raw / 2.4 MB compressed, so it belongs in the build tool only.

**Speed and memory.** Precompiling the guest takes 138 ms (build time). At run time:

- loading the `.cwasm` takes 0.48 ms;
- linking WASI once (`instantiate_pre`) takes 0.08 ms;
- a whole tool call (new `Store`, instantiate, run `hello`) takes **0.017 ms p50 / 0.035 ms p95** over 200 calls.

After 211 calls the runtime-only host uses 7.0 MB working set and 1.7 MB private bytes. With epoch checks compiled in, the per-call cost is unchanged (0.017 ms p50, 0.025 ms p95). The fuel-exhaustion loop takes 3.1 ms instead of 1.2 ms, because the epoch check sits in the loop.

**Limits** (`/data` = a read-only preopen, `/work` = a read-write preopen, `secret.txt` outside both):

| Case | Result |
|---|---|
| Read inside `/data` | Allowed |
| Write to read-only `/data` | Denied ("Operation not permitted") |
| Write inside `/work` | Allowed |
| `/data/../secret.txt` | Denied ("Operation not permitted") |
| Absolute host path `C:/Windows/win.ini` | Denied (not found: no preopen) |
| Symlink in `/data` pointing to `secret.txt` | Denied (not found: the link is not followed out) |
| Infinite loop, 50 M fuel | `Trap::OutOfFuel` after **1.2 ms** |
| Infinite loop, fuel unlimited, epoch deadline of 2 ticks (100 ms each) | `Trap::Interrupt` after **160–183 ms** |
| Allocate 32 MB | Allowed (used 33.6 M fuel: a byte-by-byte fill) |
| Allocate 100 MB, fallible (`try_reserve`) | Refused; the guest reports it and exits normally |
| Allocate 100 MB, infallible (`vec!`) | `Trap::UnreachableCodeReached` ("memory allocation of 104857600 bytes failed") |

**Findings.**

1. **Fuel is a runaway guard, not a time budget.** 50 M fuel ran out in 1.2 ms in a tight loop, but lasted 8–23 ms of tree-sitter work (below). A flat 50 M is too small for `tool-ast`, so each tool's budget scales with its input, and the epoch deadline (P1.5) bounds wall-clock time.
2. **Fuel and epoch checks are compiled into the code.** Both must be on when the `.cwasm` is precompiled, and the runtime engine must use the identical `Config`. A `.cwasm` is also tied to the exact Wasmtime version. One shared `sandbox_config()` in `office-sandbox`, used by both `xtask` and the daemon, keeps them in step.
3. **Preopens cannot express the dotfile deny list.** They give a directory tree with read or read-write rights. Blocking `.env`, `*.pem` or `.git/config` inside the workspace stays the job of the host policy that runs before the guest, as P1.5 plans. The preopen is the second wall.
4. **tree-sitter builds for `wasm32-wasip2`** with the WASI SDK. See the `tool-ast` hello world below.

**`tool-ast` hello world.** `s3-ast-guest` is a WASI P2 command with tree-sitter 0.27 and the plan's eight grammars: TypeScript and TSX, JavaScript, Rust, Python, Go, JSON, CSS, Markdown. It parses a file from the read-only preopen and lists symbols with a tree-sitter query.

- **Build setup:** the WASI SDK 34 (`wasi-sdk-34.0-x86_64-windows.tar.gz`, 619 MB, SHA-256 checked against GitHub's published digest; 1.5 GB unpacked), then `WASI_SDK_PATH=<sdk>` and `cargo build --target wasm32-wasip2`. The `cc` crate finds clang and the sysroot through that variable alone. tree-sitter 0.27 already leaves out the one call wasi-libc lacks (`dup`).
- **Download note:** curl on this network failed the certificate *revocation* check for GitHub's download host, so the download used `--ssl-revoke-best-effort` (the certificate itself is still validated) and resumed twice after stalls.

| | `.wasm` | `.cwasm` | `.cwasm` compressed |
|---|---|---|---|
| tree-sitter + Rust grammar | 2.53 MB | 5.68 MB | 1.29 MB |
| tree-sitter + all eight grammars | 7.09 MB | 11.08 MB | **1.75 MB** |

Grammars are mostly parse tables, which do not grow when precompiled (1.6× here against 4× for code-heavy guests). Precompiling the full guest takes 2.4 s at build time.

Parsing in the sandbox (runtime-only host, 64 MB cap):

| Input | Nodes | Fuel used | Call time |
|---|---|---|---|
| None (start, then exit) | — | 5.6 M (1.5 M with one grammar linked) | 2–4 ms |
| JS 1.7 KB, Go 3.6 KB, CSS 8.3 KB | 505–2,080 | 27–29 M | 6–7 ms |
| TS 4.4 KB, TSX 4.4 KB, Python 6.9 KB | 1,334–2,401 | 61–81 M (**over 50 M**) | 8–18 ms |
| Rust 10 KB, JSON 23 KB | 3,268–9,174 | 65–86 M (**over 50 M**) | 9–11 ms |
| Markdown 93 KB (`implementation_plan.md`) | 14,643 | 540 M | 54 ms |
| TypeScript 1.29 MB | 588,501 | 5.57 G | 483 ms (parse 366, query 98) |
| TypeScript 2.6 MB / 5.2 MB | — | — | Trap: "tree-sitter failed to allocate", at the 64 MB cap |

Compiling the symbol query costs 1–10 ms per call, and in the 1.29 MB case the query itself took 98 ms. A flat 50 M fuel fails seven of the ten real inputs. A budget of **150 M + 6,000 per input byte** covers every case above with margin. Inputs over about 1 MB (generated or minified files) are skipped by the code index anyway.

## S4 Vector memory

**Setup.** The same synthetic data for every store: N random unit vectors with 384 dimensions (the width of bge-small-en-v1.5), cosine distance, exact top-10, 100 timed queries after 20 warm-up queries, database on the SSD. A 50k-line repository chunked by function or by about 20–40 lines gives roughly 1,250–2,500 chunks.

**sqlite-vec 0.1.9** (in the bundled SQLite 3.54.1 the daemon ships anyway; `vec0` table, WAL):

| Vectors | Insert | Top-10 p50 | Top-10 p95 | File |
|---|---|---|---|---|
| 2,500 | 95 ms | **3.7 ms** | **5.4 ms** | 9.7 MB |
| 10,000 | 205 ms | 12.9 ms | 25.7 ms | 32 MB |
| 50,000 | 1.2 s | 74 ms | 117 ms | 157 MB |

- Size: **+0.20 MB raw, +0.07 MB compressed** over plain `rusqlite` (2.26 MB raw / 1.0 MB compressed, which the daemon needs anyway).
- Memory: the whole process stays at 8.4 MB working set (3.7 MB private) after the 50,000-vector runs. sqlite-vec searches by brute force through SQLite's page cache, so the vectors do not stay resident.
- The SLA (≤ 18 ms on a 50k-line repository) passes with margin. Past about 10,000 chunks the p95 leaves the pass band; the usual fix is binary quantization for a first pass (sqlite-vec has `bit[N]` columns), with exact re-ranking of the top hits. Not measured here.

**LanceDB 0.41** (`default-features = false`). The same benchmark is written (`s4-lancedb`), but it could not be built on this machine within the time box:

- The Lance crates need `protoc`, and none is installed. Building it from source (`protobuf-src`, protobuf 27.1 with Abseil) failed twice:
  - under CMake's MinGW Makefiles, at the compiler check;
  - under Ninja, on a path longer than Windows' 260-character limit.
- An MSVC machine with `protoc` on `PATH` (or long paths enabled) should build it. The size and latency numbers are therefore not measured.

What can be measured without building is the dependency tree:

| | Crates in the normal dependency tree |
|---|---|
| sqlite-vec spike | 13 |
| LanceDB spike | **427** (30 DataFusion, 22 Lance, 14 Arrow, plus prost, object_store and more) |

LanceDB brings a second storage engine and file format, a query engine and a protobuf toolchain into the build for one feature. The daemon's SQLite already covers it within the SLA. That and the numbers above made sqlite-vec the recommendation. LanceDB is the stack the tech PRD names; the owner accepted the change on 2026-11-30 (plan §8 question 7, D21).

**Local embeddings with candle 0.11** (pure Rust: `candle-transformers` BERT with the bge-small-en-v1.5 shape, 33 M parameters, f32, CPU, 12 threads). The weights are zeros. The real ones are downloaded on first use, and speed, memory and size do not depend on their values.

| Measure | Result |
|---|---|
| Binary (candle + `tokenizers` with Oniguruma) | 4.72 MB raw / 1.33 MB compressed, about **+4.5 MB / +1.2 MB** |
| Tokenize 2,000 chunks of 40 lines | 247 ms |
| Memory with the model loaded | 220 MB working set, **318 MB private** |
| Peak while embedding a batch of 32 × 256 tokens | 861 MB working set |
| After dropping the model | 189 MB working set, 200 MB private: not returned to the OS |
| Speed, one chunk of 128 tokens | 53 ms |
| Speed, batches of 256-token chunks | 140–160 ms per chunk, so about 6 minutes for a first index of 2,500 chunks |

Measured with this toolchain, candle reaches roughly a tenth of the CPU's peak float throughput.

**Not measured:** fastembed / ONNX Runtime. Its build downloads a prebuilt ONNX Runtime library from the `ort` project's CDN, a binary download outside crates.io. That needs your approval first, and its size would likely break the installer budget unless it is downloaded on first use too.

**Findings.**

1. **Vectors go in sqlite-vec.** It fits every budget with room to spare and needs no new storage engine or file format.
2. **Local embeddings cannot live in the daemon.** About 320 MB while loaded, which is not given back after dropping the model, against a 22 MB idle budget. Run them, when chosen, in a short-lived `office-indexer` helper process that exits after indexing.
3. **Provider embeddings cost nothing locally.** They come first wherever the user has an embeddings endpoint configured (accepted 2026-11-30, plan §8 question 4). Some providers, Anthropic among them, have none; then the local model is the opt-in.

## S5 Git

**Setup.** A synthetic repository of 2,000 files and 50,000 lines, committed with the CLI; a linked worktree on `ai-office/spike`; 30 simulated turns that each append a line to 5 files. Compares gix 0.91.0 in-process with Git for Windows 2.45.1. Run on the SSD.

| Operation (per turn) | gix | git CLI |
|---|---|---|
| Start one `git` process (`git --version`) | — | 28 ms p50 / 47 ms p95 |
| Add the worktree (checks out 2,000 files) | **0.52 s** (`Repository::add_worktree`) | 2.33 s |
| Snapshot, paths known (blobs + tree edit) | 64 / 83 ms | — |
| …same with objects kept in memory | 29 / 41 ms | — |
| Snapshot, full scan | 102 / 123 ms (status + blobs + tree edit) | 206 / 506 ms (`add -A` + `write-tree`, temporary index) |
| Commit + update-ref on the task branch | **7 / 10 ms** | 88 / 101 ms |
| Unified diff of a turn (5 files) | **7 / 10 ms** | 51 / 68 ms |
| Restore 5 paths from a snapshot (undo) | **9 / 22 ms** | 62 / 135 ms |

**Findings.**

1. **On Windows every CLI call costs at least 28 ms**, so the CLI cannot meet a 10 ms target for anything. gix stays in-process for all per-turn work.
2. **gix covers every operation the plan needs**, including adding a linked worktree (new in gix 0.91, and 4.5× faster than the CLI here). The CLI is not needed on any path.
3. **Line endings.** Git for Windows defaults to `core.autocrlf = true`, so both checkouts write CRLF files. Hashing worktree bytes raw gave 150 blobs that differ from what `git add` stores. With gix's to-git filter pipeline (`Repository::filter_pipeline`, which honours `core.autocrlf` and `.gitattributes`), gix's tree **matched the CLI's exactly**. The conversion costs 2.9 ms per 5 files.
   - Commits on task branches, which people review and merge, must go through the filter pipeline.
   - Undo snapshots can store raw bytes, so "undo last turn" restores exactly what was on disk, mixed line endings included.
4. **Snapshot cost is object writes.** Of the 64 ms, 49 ms is writing about 7 changed tree objects and 15 ms writing 5 blobs, each a separate loose-object file. Keeping objects in memory halves it (29 ms); the rest is reading loose objects in this freshly built repository, and a cloned (packed) repository reads faster. 64–100 ms per turn is acceptable next to a model turn of several seconds. The plan's "under 10 ms" is met by restore (p50), commit and diff.
5. On the HDD (`E:`) the same setup took about 110 s and the CLI worktree add 5.5 s. Workspaces on spinning disks will feel slow regardless of the git library.

## S6 Containers

**Setup.** `bollard` 0.22.0 against Docker Desktop 29.9.3 (WSL2 kernel 6.6.87, API 1.56) through the default named pipe.

- Connect and read the version: **180 ms**. `ping` over the named pipe: **2.5 ms p50**.
- The engine reports cgroup v2 (cgroupfs driver), 12 CPUs and 16.6 GB.
- Size: the spike binary is 2.26 MB raw / 0.78 MB compressed, about +2.0 MB / +0.67 MB over the tokio baseline. Part of that (hyper, tokio's I/O) the daemon needs anyway for its WebSocket server.

**Container cases** (`busybox:1.37`, pulled with your approval). Every container gets the security spec's settings:

- read-only root, `tmpfs /tmp`, `cap_drop ALL`, `no-new-privileges`;
- user 65534, 1 GB memory and swap, 2 CPUs, `--pids-limit 256`;
- the workspace bind-mounted at `/workspace`.

| Case | Result |
|---|---|
| A. Create + start + wait + remove of `true` | 335 ms p50 (377 ms max) when warm; the very first container took 8.3 s |
| B. `--network none` | Only `lo` exists; an HTTP request to 1.1.1.1 fails with "Network is unreachable" |
| C. Limits seen from inside | `memory.max` 1 GiB, `pids.max` 256, `cpu.max` 200000/100000 (2 CPUs), uid 65534, root read-only |
| D. Workspace bind mount | Writable by uid 65534; the host sees the file |
| E. Fork bomb | Peaks at 255 processes (limit 256); `SIGKILL` → exit 137 in **84 ms** |
| F. Memory bomb (1.5 GB against 1 GB) | **OOM-killed** (exit 137) after 4.4–5.8 s |
| G. `internal` Docker network | No egress and no DNS |

**Findings.**

1. **Go for P4.3.** Every isolation setting the security spec asks for is enforced by the engine, and a container full of processes dies in under 0.1 s.
2. **A container costs about a third of a second per command.** That is fine for builds and test runs, but too slow for many tiny commands. The runner should batch work into one container per task step and `exec` commands into it, not start one container per command. The cost of `exec` is not measured yet.
3. busybox `sh` exits when a fork fails, so the first fork-bomb version stopped by itself. Bombs are contained either way; the case now keeps PID 1 alive to time the kill.
4. Still open for P4.3: the allowlist proxy for installs on the internal network.

## S7 Process jail (Windows)

**Setup.** `s7-jail` starts each command suspended with `CreateProcessW`, assigns it to a Job Object, then resumes it, so nothing can be spawned before the jail is in place. `s7-child` builds a process tree (22 × 22 = 507 processes), a fork bomb, or a large allocation. Child processes inherit the root's windowless console, as the children of a real build would.

| Case | Result |
|---|---|
| The spike itself already runs inside a job (the terminal's) | Nested jobs work (Windows 8+) |
| 507-process tree, `TerminateJobObject` | Tree up in 683 ms; all processes gone **86 ms** after the call |
| Same tree, last job handle closed (`KILL_ON_JOB_CLOSE`) | Gone after **65 ms** |
| Fork bomb with `ActiveProcessLimit = 256` for 3 s | Capped at **256** children; gone **205 ms** after terminate |
| Per-process memory cap 256 MB | A 128 MB allocation succeeds; 512 MB fails (exit `0xC0000409`, Rust's abort) |
| The process holding the job is killed (daemon crash) | The tree is gone **148 ms** later |

**Findings.**

1. Every kill is far inside the 1.5 s budget of SEC-CMD-04.
2. **Start suspended, then assign.** `std::process::Command` cannot hand back the main thread of a suspended process, so the Tier 3 runner needs its own `CreateProcessW` call (or `PROC_THREAD_ATTRIBUTE_JOB_LIST`). Assigning after a normal spawn leaves a window in which grandchildren escape.
3. **One console per command.** The first run started every child with `CREATE_NO_WINDOW`. Each child then got its own `conhost.exe`, which joined the job and doubled the count, and conhost is not held to `ActiveProcessLimit`. Only the root gets `CREATE_NO_WINDOW`.
4. `KILL_ON_JOB_CLOSE` gives crash cleanup for free: if the daemon dies, Windows closes its job handles and the trees go with it.
5. macOS (`setsid` + `killpg`, plus an RSS watchdog) still has to be measured on a Mac.

## Budgets per component

The allocation now lives in `docs/budget-ledger.md`. In short:

- **Installer (18 MB, compressed):**
  - client 3 MB (2.3 MB measured);
  - daemon 6 MB (about 4.5 MB estimated from the spike deltas);
  - WASI tools 6 MB (`tool-ast` with all eight grammars: 1.75 MB measured);
  - installer overhead 1 MB;
  - reserve 2 MB.
  The embedding model is downloaded, never bundled.
- **Idle memory:**
  - client process ≤ 50 MB (29 MB measured);
  - webview tree tracked at ≤ 200 MB (up to 188 MB measured with the floor);
  - daemon ≤ 22 MB split across tokio and the socket, SQLite, Wasmtime and the engine state;
  - local embeddings only in a helper process that exits after indexing.

## What is still open

1. **macOS:** S1 (WKWebView memory and start-up, Pixi renderer), S2 (SharedWorker and `ws://` from `tauri://localhost`), S6 (Docker Desktop for Mac) and S7 (`setsid` + `killpg`). They need a Mac, or a macOS CI runner with a GUI session.
2. **WASI SDK location:** it is unpacked in a temporary folder. For P1.5 it needs a permanent home with `WASI_SDK_PATH` pointing at it (plan Appendix C).
3. **S6, installs:** the allowlist proxy on the internal network (P4.3).
4. **S4:** fastembed / ONNX Runtime not measured. It only matters if local embeddings ever become the default.
5. **S1:** the 2.3 s start-up mode, to find on a clean Windows 11 VM.
6. **CI** has not run yet (no remote).
