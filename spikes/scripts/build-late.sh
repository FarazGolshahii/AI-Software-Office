#!/usr/bin/env bash
# Second build round: S3 with the epoch deadline, then LanceDB (S4, long; needs protoc, see docs/spikes.md).
set -uo pipefail
cd "$(dirname "$0")/.."
T="${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR}"
# (s4-candle is built by build-rest.sh)
echo "=== s3-host jit"; time cargo build --release -p s3-host --features jit && cp "$T/release/s3-host.exe" out/s3-host-jit.exe
echo "=== s3-host runtime"; time cargo build --release -p s3-host && cp "$T/release/s3-host.exe" out/s3-host-runtime.exe
echo "=== s4-lancedb"; time cargo build --release -p s4-lancedb && cp "$T/release/s4-lancedb.exe" out/
echo "=== done"
