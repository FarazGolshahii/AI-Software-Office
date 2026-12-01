# ADR-0023: Runtime-only Wasmtime with precompiled tools

- Status: Accepted (spike S3, Windows), including the tree-sitter build for `tool-ast`
- Date: 2026-11-30
- Refs: security spec §2.1; `technical_prd.md` §5.1; plan P1.5; QA installer ≤ 18 MB; `docs/spikes.md` §S3

## Context

File and AST tools run as WASI P2 components inside Wasmtime. The limits are preopened directories, 50 M fuel, 64 MB of linear memory and an epoch deadline. Wasmtime with its Cranelift compiler is large; the installer budget is 18 MB.

## Decision

- **The daemon embeds Wasmtime runtime-only:** `default-features = false`, features `runtime` + `component-model` + `std`, and `wasmtime-wasi` with only `p2`.
- **`xtask` precompiles every tool** to `.cwasm` with Cranelift at build time, and the daemon loads them with `Component::deserialize`. Cranelift never ships.
- **One `sandbox_config()`** in `office-sandbox`, used by both `xtask` and the daemon, keeps the `Config` identical. Fuel metering and epoch interruption are both on, because they are compiled into the code.
  - A `.cwasm` is valid only for the same Wasmtime version and `Config`. A mismatch fails at load with an error; it never runs wrong code.
  - `xtask` rebuilds the tools whenever Wasmtime is updated.
- **Per call:** a fresh `Store` with `StoreLimits` (64 MB), fuel, and an epoch deadline. A ticker thread increments the epoch every 100 ms.
  - Each tool has one `InstancePre`, linked at start-up.
  - Fuel scales with the input: `tool-ast` gets 150 M + 6,000 per input byte, and other tools get their own measured formula. The security spec's 50 M is too small for parsing (below).
  - `tool-ast` refuses inputs over 1 MB (generated or minified files): at 2.6 MB tree-sitter hits the 64 MB cap.
- **Preopens are the second wall.** The host policy (deny list, role globs, canonical paths) runs before the guest, as in P1.5. Preopens cannot exclude single files such as `.env` inside the workspace.
- **Large allocations in tools use fallible APIs** (`try_reserve`), so running out of the 64 MB returns an error instead of a trap.

## Evidence (S3, Wasmtime 51.0.0, Windows 11)

| | Result |
|---|---|
| Runtime-only Wasmtime + WASI P2 | +3.0 MB raw / **+0.9 MB compressed** (Cranelift: +10.2 / +2.4 MB more) |
| Guest `.wasm` → `.cwasm` | 92 KB → 372 KB; 405 KB with epoch checks |
| Load a `.cwasm` / link WASI once | 0.48 ms / 0.08 ms |
| One tool call (new `Store`, instantiate, run) | **0.017 ms p50**, 0.025–0.035 ms p95, with or without epoch checks |
| Host memory after 211 calls | 7.0 MB working set, 1.7 MB private |
| Read-only preopen, `..`, absolute path, symlink out | Denied |
| Infinite loop, 50 M fuel | `OutOfFuel` after 1.2 ms (3.1 ms with epoch checks) |
| Infinite loop, unlimited fuel, 2-tick deadline | `Interrupt` after 160–183 ms |
| 100 MB against the 64 MB cap | Refused (fallible) or `UnreachableCodeReached` (infallible) |
| `tool-ast` (tree-sitter 0.27 + 8 grammars) | 7.09 MB `.wasm`, 11.08 MB `.cwasm`, **1.75 MB compressed** |
| Parse + symbol query, 4–23 KB sources | 27–86 M fuel, 6–18 ms; 7 of 10 sample inputs exceed 50 M |
| Parse + query, 1.29 MB TypeScript | 5.57 G fuel, 483 ms, within 64 MB; 2.6 MB traps at the cap |

## Consequences

- Wasmtime costs under 1 MB of the installer, and `tool-ast` with all eight grammars 1.75 MB. Grammar data does not grow much when precompiled (1.6×), unlike code (4×).
- Building `tool-ast` needs the WASI SDK (34: 619 MB download, 1.5 GB unpacked) and `WASI_SDK_PATH`. Developers and CI need it; the installer does not. In P1.5, `xtask build-wasm` checks the variable and says where to get the SDK.
- Fuel is a guard against runaway code, not a time budget. 50 M lasts 1.2 ms in a tight loop and 8–23 ms of tree-sitter work. The epoch deadline bounds wall-clock time.
- Each call compiles its tree-sitter query again (1–10 ms), the price of a fresh `Store` per call. Revisit only if `ast_search` latency matters.
