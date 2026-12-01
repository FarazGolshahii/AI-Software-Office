#!/usr/bin/env bash
# Builds the S2, S4 (sqlite-vec, candle), S5, S6 and S7 spikes and copies them to spikes/out/.
# Needs CARGO_TARGET_DIR without spaces on Windows GNU builds (ADR-0022).
set -uo pipefail
cd "$(dirname "$0")/.."
T="${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR}"
mkdir -p out
build() { # package, output name, extra args...
  local pkg=$1 name=$2; shift 2
  echo "=== $pkg $*"
  if time cargo build --release -p "$pkg" "$@"; then cp "$T/release/$pkg.exe" "out/$name.exe"; else echo "!!! $pkg failed"; fi
}
build s7-jail s7-jail && cp "$T/release/s7-child.exe" out/
build s5-git s5-git
build s2-ws-echo s2-ws-echo
build s6-docker s6-docker
build s4-sqlite-vec s4-sqlite-base
build s4-sqlite-vec s4-sqlite-vec --features vec
build s4-candle s4-candle
ls -l out/*.exe
