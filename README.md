# Virtual AI Software Office (`office-core`)

[![CI](https://github.com/FarazGolshahii/AI-Software-Office/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/FarazGolshahii/AI-Software-Office/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Rust 1.97.1](https://img.shields.io/badge/rust-1.97.1-orange.svg)](rust-toolchain.toml)

A local-first desktop app in which a team of AI agents builds software while you watch, steer and budget them on a live office floor.

- **Specs:** `docs/`: business and technical PRDs, agent prompts and SOP, security, QA plan, product story.
- **Plan:** `docs/implementation_plan.md`: phases, steps and their status (see its Progress section).
- **Decisions:** `docs/adr/`. **Budgets:** `docs/budget-ledger.md`. **Spike results (Phase 0):** `docs/spikes.md`.
- **Design:** `design/`: the exported design canvas (34 artboards), read-only.

## Layout

```text
crates/            Rust daemon crates (protocol, daemon, engine, scrum, llm, sandbox, mcp, db, testkit)
wasm-tools/        WASI tool modules for the sandbox (wasm32-wasip2, separate workspace)
xtask/             build orchestration: cargo xtask build-wasm | extract-icons | gen-ts
spikes/            Phase 0 measurement spikes (own workspace, not built by CI; see spikes/README.md)
apps/desktop-client/
  src-tauri/       Tauri v2 shell
  src/             SolidJS front end (design tokens, icons, screens; PixiJS floor from Phase 3)
```

## Prerequisites

- Rust via rustup. `rust-toolchain.toml` pins 1.97.1 and the `wasm32-wasip2` target.
- Node 22 and pnpm 10 (`packageManager` in `package.json`). Node also runs the agents' test commands in the engine and harness tests.
- WASI SDK 34 with `WASI_SDK_PATH` pointing at it, to build `tool-ast` (tree-sitter's C sources; plan Appendix C).
- Windows: the Visual Studio C++ workload, so local builds use MSVC like CI. Until then, see ADR-0022.
- macOS: Xcode command-line tools.

## Commands

```powershell
pnpm install
cargo xtask build-wasm   # precompiled WASI tools into target/tools (needed by the sandbox, engine and daemon tests)
cargo build --workspace
pnpm dev                 # web client at http://localhost:1420
pnpm tauri dev           # desktop window
pnpm typecheck
pnpm test
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask gen-ts       # protocol TypeScript bindings and parity fixtures
```

## The daemon

`office-daemon` owns the office: the database in `~/.virtual-office/`, the agents, the sandbox and the git worktrees. Clients reach it over `ws://127.0.0.1:<port>/v1`, found through `~/.virtual-office/run/endpoint.json` (ADR-0011).

```powershell
cargo run -p office-daemon                       # serve (the default); add --dev for the Vite origin, -v for debug logs
cargo run -p office-daemon -- ctl health         # also: version, endpoint, shutdown
cargo run -p office-daemon -- doctor             # checks the home, database, tools, programs, disk and loopback
```

Phase 1 exit harness (plan P1.10, ADR-0030):

```powershell
# The design's golden story, every checkpoint of plan Appendix D checked, both branches:
cargo run -p office-daemon -- run --scenario crates/office-testkit/fixtures/saas_mvp
# Hold the office at a drawn state for the client (kickoff, gate, live, tap, warning, frozen, done):
cargo run -p office-daemon -- run --scenario crates/office-testkit/fixtures/saas_mvp --branch runaway --stop-at frozen --dev
# Analyst → Coder → QA build and test a small Node.js library (scripted models; --live uses your providers):
cargo run -p office-daemon -- run --scenario crates/office-testkit/fixtures/three_agent --mock
```

## Contributing

Contributions are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) covers the development setup, the checks CI runs and the repository's conventions. Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).

## Security

Please report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md), not in public issues.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
