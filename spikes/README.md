# Phase 0 spikes

Measurement code for plan step P0.3 (`docs/implementation_plan.md`). It is throwaway: it is not product code, CI does not build it, and it stays out of the main Cargo workspace. It is kept so the numbers in `docs/budget-ledger.md` and the spike ADRs can be re-run.

Results: [`docs/spikes.md`](../docs/spikes.md) has the measurements and the go / no-go for each spike. The ADRs that the spikes settle are listed there.

| Spike | Question | Code |
|---|---|---|
| S1 Client footprint | Idle RAM and cold start of the release client; PixiJS renderer | `apps/desktop-client/src/screens/dev/PixiProbe.tsx`, `scripts/s1-measure.ps1`, `scripts/cdp.mjs` |
| S2 Worker transport | SharedWorker and the loopback WebSocket from the app origin, under a strict CSP | `apps/desktop-client/src/screens/dev/TransportProbe.tsx`, `transport.worker.ts`, `s2-ws-echo/`, `scripts/tauri-spike.conf.json` |
| S3 Wasmtime | Runtime-only size, AOT `.cwasm`, preopens, fuel, epoch deadline, 64 MB cap; tree-sitter for `tool-ast` | `s3-guest/`, `s3-ast-guest/`, `s3-host/`, `scripts/build-s3.sh` |
| S4 Vector memory | sqlite-vec vs LanceDB; local embeddings with candle | `s4-sqlite-vec/`, `s4-lancedb/`, `s4-candle/` |
| S5 Git | gix vs the git CLI for the per-turn operations | `s5-git/` |
| S6 Containers | bollard against Docker Desktop: limits, `--network none`, internal network | `s6-docker/` |
| S7 Process jail | Windows Job Objects: 500-process tree, fork bomb, memory cap, crash cleanup | `s7-jail/` |

`baseline/` is an empty tokio binary, the reference for binary-size deltas. `memstat/` reads the process's memory counters.

## Running

Windows with the GNU toolchain needs a target directory without spaces (ADR-0022):

```powershell
$env:CARGO_TARGET_DIR = "C:\vo-target"   # any path without spaces
```

```bash
cd spikes
./scripts/build-s3.sh      # S3: guest, jit host, runtime-only host, baseline → out/
./scripts/build-rest.sh    # S2, S4 (sqlite-vec, candle), S5, S6, S7 → out/
cargo build --release -p s4-lancedb   # long; needs protoc on PATH (building it from source failed under MinGW)
# tool-ast hello world: tree-sitter + 8 grammars; needs the WASI SDK (plan Appendix C)
WASI_SDK_PATH=<sdk> cargo build --release -p s3-ast-guest --target wasm32-wasip2
```

Then from `spikes/out/`:

```bash
./s3-host-jit.exe precompile s3-guest.wasm s3-guest.cwasm
./s3-host-runtime.exe run s3-guest.cwasm s3-data
./s3-host-jit.exe precompile s3-ast-guest.wasm s3-ast-all.cwasm   # copied from the target dir
MSYS_NO_PATHCONV=1 ./s3-host-runtime.exe exec s3-ast-all.cwasm s3-data 150000000 rust /data/samples/sample.rs
./s4-sqlite-vec.exe .          # and s4-sqlite-base.exe for the size baseline
./s4-candle.exe
./s5-git.exe s5-data
./s6-docker.exe s6-workspace   # container cases need busybox:1.37 present locally
./s7-jail.exe
```

S1 and S2 run against the release client, built with the spike CSP. The DevTools variant also opens WebView2's DevTools port 9222 (on `[::1]`), which the timing marks and probes are read through:

```powershell
cd apps/desktop-client
pnpm tauri build --no-bundle --config ../../spikes/scripts/tauri-spike-cdp.conf.json
# A GNU build needs WebView2Loader.dll next to the exe; copy it along if you move the exe.
# S1: start-up and idle memory, then the same on the Pixi floor (WebGPU, then WebGL)
pwsh spikes/scripts/s1-measure.ps1 -Exe <target>\release\desktop-client.exe -CdpPort 9222 -Runs 5
pwsh spikes/scripts/s1-measure.ps1 -Exe <target>\release\desktop-client.exe -CdpPort 9222 -Runs 2 -Route '#/dev/pixi'
pwsh spikes/scripts/s1-measure.ps1 -Exe <target>\release\desktop-client.exe -CdpPort 9222 -Runs 2 -Route '#/dev/pixi?renderer=webgl'
# S2: start the echo server, open the transport probe in a running app, read the result
spikes/out/s2-ws-echo.exe 47823 spike-token
node spikes/scripts/cdp.mjs 9222 "location.hash = '#/dev/transport'"
node spikes/scripts/cdp.mjs 9222 "JSON.stringify(window.__spike)"
```

Memory numbers come from a build without the DevTools port (`tauri-spike.conf.json`); the difference was within run-to-run noise. End every run with no app instance left: WebView2 shares one browser process per profile, so a leftover instance changes the next launch.
