#!/usr/bin/env bash
# Measures every metric of budgets.toml on release builds against the fakes, and prints them:
# `metric = value`. `standards run budgets` runs it and holds the numbers to their budgets, as CI does.
# (On macOS starting a process alone costs several milliseconds more: the budgets are for Linux.)
set -euo pipefail
cd "$(dirname "$0")/../.."
out=$PWD/target/budgets; mkdir -p "$out"; rm -f "$out/measured.toml"

{
  go build -trimpath -ldflags "-s -w" -o "$out/devbox-gateway" ./cmd/devbox-gateway
  cargo build --release --locked -p devbox-cli
  go run ./tests/perf/gateway -gateway "$out/devbox-gateway" -out "$out/measured.toml"
  go run ./tests/perf/ssh -out "$out/measured.toml"
  for what in sync context cli; do
    go run "./tests/perf/$what" -devbox target/release/devbox -out "$out/measured.toml"
  done
} >&2
cat "$out/measured.toml"
