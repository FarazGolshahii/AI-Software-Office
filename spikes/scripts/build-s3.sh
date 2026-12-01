#!/usr/bin/env bash
# S3 build: the guest component, the host with Cranelift (jit), the runtime-only host and
# the size baseline. Copies the results to spikes/out/. Needs CARGO_TARGET_DIR without
# spaces on Windows GNU builds (ADR-0022).
set -euo pipefail
cd "$(dirname "$0")/.."
T="${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR}"
mkdir -p out
time cargo build --release -p s3-guest --target wasm32-wasip2
cp "$T/wasm32-wasip2/release/s3-guest.wasm" out/
time cargo build --release -p s3-host --features jit
cp "$T/release/s3-host.exe" out/s3-host-jit.exe
time cargo build --release -p s3-host
cp "$T/release/s3-host.exe" out/s3-host-runtime.exe
time cargo build --release -p baseline
cp "$T/release/baseline.exe" out/baseline.exe
ls -l out/
