# ADR-0001: Stack and pinned versions

- Status: Accepted
- Date: 2026-11-30
- Refs: `technical_prd.md` §3; `implementation_plan.md` §3

## Context

The specs fix the stack: a Rust daemon, a Wasmtime (WASI P2) sandbox, and a Tauri v2 client with SolidJS, PixiJS v8 and CodeMirror 6. The plan fills the open choices (§3.2). Versions are pinned at scaffold time so builds are reproducible.

## Decision

Resolved at scaffold time (Phase 0, P0.1):

| Area | Version |
|---|---|
| Rust toolchain | 1.97.1 (`rust-toolchain.toml`), edition 2024, resolver 3, target `wasm32-wasip2` |
| Tauri | `tauri` 2.13.0, `tauri-build` 2.8.0, `tauri-plugin-opener` 2.7.3, `wry` 0.58.2, `tao` 0.38.0, `webview2-com` 0.39.1 |
| Tauri JS | `@tauri-apps/cli` 2.13.0, `@tauri-apps/api` 2.13.0 |
| Front end | `solid-js` 1.9.20, `vite` 8.4.0, `vite-plugin-solid` 2.11.17, `typescript` 6.0.3 |
| Tests | `vitest` 5.1.2, `jsdom` 31.0.1 |
| Fonts | `@fontsource/inter`, `@fontsource/space-grotesk`, `@fontsource/jetbrains-mono` 5.3.0 |
| Office floor | `pixi.js` 8.23.0 (added for spike S1's probe; the floor itself is Phase 3) |
| Tooling | Node 22.23.2, pnpm 10.34.5 (`packageManager`) |

CodeMirror 6 and the daemon crates are pinned in the step that first uses them. The spikes (`docs/spikes.md`) tested the versions to start from: Wasmtime 51, gix 0.91, bollard 0.22, rusqlite 0.43 with sqlite-vec 0.1.9, tree-sitter 0.27. Lockfiles (`Cargo.lock`, `pnpm-lock.yaml`) are committed.

Pinned in Phase 1 (`[workspace.dependencies]` in the root `Cargo.toml`):

| Area | Version |
|---|---|
| Async | `tokio` 1.54.1, `tokio-util` 0.7.20, `tokio-stream` 0.1.19, `futures-util` 0.3.34, `bytes` 1.12.2 |
| Serialisation | `serde` 1.0.229, `serde_json` 1.0.154, `rmp-serde` 1.3.1 (named fields), `ts-rs` 12.0.1 |
| Errors, ids, time | `thiserror` 2.0.21, `anyhow` 1.0.105, `ulid` 3.0.0, `chrono` 0.4.45, `sha2` 0.10.9, `hex` 0.4.3, `getrandom` 0.3.4 |
| Logs | `tracing` 0.1.44, `tracing-subscriber` 0.3.23 |
| Storage | `rusqlite` 0.43.0 (bundled SQLite) |
| Network | `reqwest` 0.12.28, `eventsource-stream` 0.2.3, `axum` 0.8.9 (WebSocket server), `tokio-tungstenite` 0.30.0 (tests) |
| Sandbox | `wasmtime` / `wasmtime-wasi` 51.0.0 (runtime only; Cranelift in `xtask` only, ADR-0023), `globset` 0.4.22, `aho-corasick` 1.1.5, `regex` 1.13.2, `similar` 3.2.1, `sysinfo` 0.38.4, `windows-sys` 0.61.2, `libc` 0.2.191 |
| Git | `gix` 0.91.0 |
| Secrets | `keyring` 3.6.3 |
| CLI, paths | `clap` 4.6.7, `dirs` 6.0.0, `tempfile` 3.27.0 |
| WASI tools | tree-sitter 0.27 and eight grammars in `wasm-tools/` (its own workspace and lockfile), WASI SDK 34 to build `tool-ast` |

The command policy uses its own parser instead of `brush-parser` (ADR-0029).

## Consequences

- Upgrades are deliberate: bump in a PR and update this table.
- The scaffold's `staticlib` / `cdylib` crate types were dropped from the Tauri crate (desktop only; see ADR-0022).
