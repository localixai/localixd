#!/bin/sh
# Builds the daemon and the test kit's fake agent as they are released and runs the bench
# (AGENTS.md V8) with the arguments given (`--runs N`, `--quick`, `--note <text>`). Results go to
# `benches/results/` (D8); the gate is `benches/compare-budgets.json`. A full run takes about a
# quarter of an hour: it leaves the daemon at rest for a minute twice a run.
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
cd "$repo"
cargo build --release -p localixd -p localixd-testkit --bin fake-agent -p localixd-bench --bin compare
exec "$repo/target/release/compare" --rust "$repo/target/release/localixd" \
  --fake-agent "$repo/target/release/fake-agent" "$@"
