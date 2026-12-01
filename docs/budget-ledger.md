# Budget ledger

Every quantitative budget from the QA SLA table (`comprehensive_qa_stress_testing_benchmark_plan.md` §2), which governs releases (ADR-0014), and what has been measured so far. Each spike and phase adds its numbers here. The Phase 0 spike measurements are in `docs/spikes.md`, which also records the machine they ran on.

## SLA table

| Metric | Pass | Warning | Hard fail | Measured | Source |
|---|---|---|---|---|---|
| Daemon idle RSS | ≤ 22 MB | 25 MB | > 30 MB | **18.9–19.1 MB** working set (6.3–6.4 MB private) on a fresh home; **20.1 MB** (6.8 MB private) with a delivered project loaded. Size-optimised release build (`opt-level = "s"`, 2026-12-01), Windows x64, WASI tools loaded, measured 4–16 s after start. The `opt-level = 3` build measured 19.6 / 21.2 MB in the same session (P1.10: 20.0 / 21.0 MB). Parts from the spikes: SQLite + sqlite-vec process 8.4 MB; Wasmtime host after 211 tool calls 7.0 MB | P1.10; S3, S4 |
| Client idle RSS (client process, ADR-0015) | ≤ 50 MB | 60 MB | > 75 MB | **28.6–29.0 MB** working set, release build, Windows | S1 |
| Combined peak (8 agents + canvas; daemon + client process) | ≤ 180 MB | 210 MB | > 250 MB | — | P3.10 |
| 8-hour soak heap growth | < 2 MB | 5 MB | > 10 MB | — | P5.1 |
| Cold launch to interactive (process start → `app-mounted`) | ≤ 650 ms | 900 ms | > 1,200 ms | Bimodal: 0.50–0.71 s (17 of 24 launches, median 0.56 s); 2.27–2.46 s (7 of 24) | S1 |
| Canvas FPS (8 walking + streaming) | 60 | 55 | < 50 | — | P3.10 |
| Main-thread long task during bursts | ≤ 8 ms | 14 ms | > 16 ms | — | P2.9 |
| Tap-on-shoulder interrupt | ≤ 25 ms | 50 ms | > 100 ms | **0.1–0.8 ms** in the engine, command to worker stopped with its file lease released (5 runs, debug build, Windows; `office-engine` tap test). Release build: 0.10–0.13 ms with `opt-level = "s"` (one run 0.59 ms), 0.07–0.11 ms with `opt-level = 3` (5 alternating runs each, 2026-12-01). Cancelling a streaming model call: under 25 ms (`office-llm` contract test). Transport: 0.2 ms p50 / 0.4 ms p95 round trip page ↔ daemon (S2). End to end from the client is measured in P2 | P1.7; S2 |
| SQLite WAL write p99 | ≤ 1.5 ms | 3.0 ms | > 5.0 ms | **0.76–0.80 ms** with the size-optimised release profile (SQLite's C code stays at -O3), against 0.78–0.80 ms for `opt-level = 3`: three alternating runs each, p50 0.10–0.12 ms for both (2026-12-01). 1.46 ms when first measured in P1.2. 5,000 ledger + spend + event commits through the writer thread, `cargo bench -p office-db`, Windows | P1.2 |
| Vector top-10 query (50k LOC) | ≤ 18 ms | 35 ms | > 60 ms | **3.7 ms p50 / 5.4 ms p95** (sqlite-vec, 2,500 vectors) | S4 |
| Installer size | ≤ 18 MB | 24 MB | > 30 MB | — (allocation below) | P5.4 |

Tracked, not gating (ADR-0015): the whole webview tree at idle, measured as the sum of private working sets. Budget ≤ 200 MB with the office floor drawn, warning at 250 MB. Measured on Windows: 104–129 MB without a canvas, 168–188 MB with the Pixi floor.

Stretch targets tracked but not gating: combined RAM < 150 MB (tech PRD Phase 3 exit); daemon < 25 MB and client < 55 MB (tech PRD NFRs).

## Sizes measured

Release profile (fat LTO, one codegen unit, stripped), Windows x64, GNU toolchain. "Compressed" is `xz -9`, close to an installer's LZMA. The release profile is `opt-level = "s"` since 2026-12-01; the spike rows and the P1.10 row were measured at `opt-level = 3`. The `office-daemon.exe` rows count MB as MiB (2^20 bytes), as P1.10 did, with exact byte counts alongside.

| Component | Raw | Compressed | Notes |
|---|---|---|---|
| Desktop client exe, web assets embedded | 6.38 MB | 2.27 MB | Phase 0 screens plus the spike probes, at `opt-level = 3`. The client shares the workspace release profile, so its next build is size-optimised as well (not re-measured yet). Web assets 1.2 MB / 0.57 MB, of which about 0.6 MB raw is Pixi (lazy) |
| Fonts (in the web assets) | about 220 KB | — | Fontsource also emits woff files (about 270 KB) that a system webview never requests; drop them before release |
| Empty tokio binary (baseline for the deltas below) | 0.26 MB | 0.11 MB | |
| + Wasmtime runtime-only + WASI P2 | +2.99 MB | +0.90 MB | Cranelift would add a further +10.2 MB / +2.4 MB (S3) |
| SQLite (bundled `rusqlite`) | 2.26 MB | 1.00 MB | The daemon needs it anyway |
| + sqlite-vec | +0.20 MB | +0.07 MB | S4 |
| + gix (default features) | +4.4 MB | +1.8 MB | S5; trimming features will cut this |
| + bollard | +2.0 MB | +0.67 MB | S6; shares hyper and tokio with the WebSocket server |
| + candle + tokenizers | +4.5 MB | +1.2 MB | S4; only in the optional `office-indexer` helper |
| WASI tool components (empty stubs) | 13 KB each | — | `tool-fs`, `tool-git` |
| `tool-ast`: tree-sitter + 8 grammars, `.cwasm` | 11.08 MB | 1.75 MB | S3 (`.wasm` 7.09 MB / 0.68 MB) |
| `tool-fs.cwasm`, `tool-git.cwasm` (P1.5) | 2.02 MB, 2.08 MB | — | Real tools now (path policy host-side, WASI preopen guest-side); `cargo xtask build-wasm` |
| `tool-ast.cwasm` (P1.5) | 10.51 MB | — | tree-sitter 0.27 + 8 grammars, symbols and queries |
| `office-daemon.exe` (P1.10, `opt-level = 3`: every daemon crate, `gix` without default features (the eight `office-sandbox` lists), the testkit's mock server for `run --mock`) | 22.89 MB | 6.79 MB | 24,005,632 / 7,122,000 bytes. Was over the 6.0 MB installer allocation by 0.8 MB, before sqlite-vec and bollard. Code (`.text`) is 19.0 MB of the 22.9 |
| `office-daemon.exe`, size-optimised (2026-12-01): `opt-level = "s"`, SQLite's C code at -O3 without the unused extensions | **15.15 MB** | **4.95 MB** | 15,887,360 / 5,190,068 bytes. Same features and behaviour: clippy, the 251 workspace tests and both P1.10 scenarios pass. Levers below |
| Spike guest `.wasm` → `.cwasm` | 92 KB → 372 KB | — | Precompiled code is about 4× the wasm |

Daemon size levers, measured one build at a time on 2026-12-01 (compressed, MiB; the baseline is the P1.10 binary at 6.79 MB):

| Lever | Compressed | Applied |
|---|---|---|
| `opt-level = "s"` for all code | 4.80 MB (−1.99) | Yes, `[profile.release]` |
| …with SQLite's C code back at -O3 (`[profile.release.package.libsqlite3-sys]`; cc reads the opt level from the profile) | 5.17 MB (+0.37) | Yes: the WAL-write path keeps the same SQLite machine code |
| Bundled SQLite without FTS3/FTS5, R*Tree, dbstat and soundex, which libsqlite3-sys enables by default (`LIBSQLITE3_FLAGS` in `.cargo/config.toml`) | −0.22 (the same at `opt-level = 3`: 6.57 MB) | Yes: no office SQL uses them |
| `tracing-subscriber` without `ansi` | about −0.002 | Yes: the daemon log always sets `with_ansi(false)` |
| **Applied together** | **4.95 MB** | |
| `opt-level = "z"` instead of `"s"` | 4.42 MB | No: it also turns off loop vectorisation, and `"s"` already fits |
| `opt-level = "s"` for the office crates only, dependencies at 3 | 6.23 MB | No: Wasmtime, gix, regex, hyper/h2 and SQLite are most of the code |
| `reqwest` without `charset` (encoding_rs tables) | −0.11 | No: provider error bodies in a non-UTF-8 charset would decode lossily |
| `office-testkit` mock server behind a cargo feature | −0.04 | No: it shares axum with the WebSocket server, so it costs 44 KB, and gating it takes `run --mock` out of the default build |
| `gix` features | not measured | Already minimal for what `git.rs` calls: status (which pulls in dirwalk, index, excludes and attributes), linked worktrees, the filter pipeline and tree edits. `revision` is unused, but dropping it only removes a `core.disambiguate` check when a repository opens: LTO already drops the code nothing calls |
| MSVC instead of the GNU toolchain | not measured | Releases build with MSVC (ADR-0022). Its linker folds identical functions (`/OPT:ICF`), which GNU `ld` does not, so the MSVC binary should be smaller still |

## Installer allocation (compressed)

| Part | Budget | Measured / estimated |
|---|---|---|
| Tauri client + web assets | 3.0 MB | 2.3 MB (Phase 0) |
| `office-daemon`: core, SQLite + sqlite-vec, gix, bollard, Wasmtime runtime | 6.0 MB | **4.95 MB measured** for the size-optimised Phase 1 binary (no sqlite-vec or bollard yet); with their spike deltas (+0.07 and +0.67 MB, measured at `opt-level = 3`) about 5.7 MB, within budget. P1.10 measured 6.79 MB at `opt-level = 3`. When sqlite-vec joins (P4.1), give its C code the same -O3 override as SQLite's (vector top-10 budget) |
| WASI tools (`.cwasm`) | 6.0 MB | `tool-ast` with all eight grammars 1.75 MB (S3); `tool-fs` and `tool-git` still stubs |
| `office-indexer` (local embeddings, optional) | 0 in the base installer | +1.2 MB if bundled; downloaded with the model otherwise |
| Embedding model | 0 | Downloaded on first index (about 130 MB) |
| Installer stub, icons, licences | 1.0 MB | — |
| Reserve | 2.0 MB | — |
| **Total** | **18.0 MB** | |

## Idle memory allocation

| Part | Budget | Measured |
|---|---|---|
| Client process | ≤ 50 MB (SLA) | 29 MB working set |
| Webview tree (tracked) | ≤ 200 MB private working set | 104–129 MB; 168–188 MB with the floor |
| Daemon (SLA ≤ 22 MB) | tokio + WebSocket 3 MB · SQLite + sqlite-vec 6 MB · Wasmtime engine + pre-linked tools 6 MB · engine state 5 MB · reserve 2 MB | Measured per part in P1.10 |
| `office-indexer` helper (local embeddings) | Not counted at idle: it exits after indexing | 318 MB private while running |
