# Contributing

Thanks for your interest in the Virtual AI Software Office. This guide covers setting up a development machine, the checks every change must pass, and the conventions the repository follows.

## Before you start

- For anything beyond a small fix, open an issue first so the approach can be agreed before you write code.
- Report security problems privately as described in [SECURITY.md](SECURITY.md), never in a public issue.
- Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).
- The specs in [`docs/`](docs/) are the source of truth: the technical PRD, the security specification, the QA plan and the [implementation plan](docs/implementation_plan.md), whose Progress section shows what is built.

## Development setup

Install the prerequisites listed in the [README](README.md#prerequisites) (Rust through rustup, Node 22, pnpm 10 and the WASI SDK 34), then:

```powershell
pnpm install
cargo xtask build-wasm   # precompiled WASI tools in target/tools; the sandbox, engine and daemon tests load them
cargo build --workspace
```

On Windows without the Visual Studio C++ workload, the GNU toolchain needs `CARGO_TARGET_DIR` set to a path without spaces ([ADR-0022](docs/adr/0022-windows-dev-toolchain.md)).

## Checks

CI ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)) runs on macOS (Apple Silicon) and Windows (x64). Run the same checks before opening a pull request:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p office-daemon -- run --scenario crates/office-testkit/fixtures/saas_mvp
cargo run -p office-daemon -- run --scenario crates/office-testkit/fixtures/three_agent --mock
pnpm typecheck
pnpm test
pnpm build:web
```

### Generated files

Some files are generated and checked in, and CI fails when they are out of date. Do not edit them by hand: change the source, regenerate, and commit the result.

| Files | Source | Regenerate with |
|---|---|---|
| `apps/desktop-client/src/protocol/` (`generated/` and `index.ts`), `crates/office-protocol/fixtures/parity/` | `crates/office-protocol` | `cargo xtask gen-ts` |
| `apps/desktop-client/src/design/icons.ts` | `design/DS-Icons.dc.html` | `cargo xtask extract-icons` |

## Conventions

- **Decisions.** Architecture decisions are recorded in [`docs/adr/`](docs/adr/). A change that makes or reverses one adds an ADR (next free number, same layout) and a row in the [ADR index](docs/adr/README.md).
- **Dependencies.** Versions are pinned in the root `Cargo.toml` (`[workspace.dependencies]`) and `package.json` files, and recorded in [ADR-0001](docs/adr/0001-stack-and-versions.md). A version change updates both.
- **Design.** `design/` is a read-only export of the design canvas. Re-export the canvas instead of editing it ([design/README.md](design/README.md)).
- **Budgets.** Size, memory and latency budgets live in [`docs/budget-ledger.md`](docs/budget-ledger.md). A change that moves a measured number updates the ledger.
- **Tests.** A test that implements a case from the [QA plan](docs/comprehensive_qa_stress_testing_benchmark_plan.md) names its ID (for example `TC-WIRE-01` or `SEC-CMD-03`), so every case can be traced to code.
- **Style.** `rustfmt` and [`.editorconfig`](.editorconfig): UTF-8, LF line endings, a final newline, 4-space indents in Rust and 2 elsewhere. Clippy warnings are errors.

## Commits and pull requests

- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/): `type(scope): summary`, imperative mood, at most 72 characters, for example `fix(sandbox): reject symlinked preopens`.
  - Types: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`.
  - Scopes: a crate or area, such as `protocol`, `db`, `llm`, `sandbox`, `mcp`, `engine`, `scrum`, `daemon`, `testkit`, `client`, `wasm-tools`, `xtask`, `spikes` or `design`.
- Keep each pull request to one logical change, with its tests, and fill in the pull request template.
- CI must be green before a pull request is merged.

## License

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as in the [README](README.md#license), without any additional terms or conditions.
