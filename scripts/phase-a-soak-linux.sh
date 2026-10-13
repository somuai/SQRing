#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != "Linux" ]]; then
  printf 'The authoritative soak requires Linux.\n' >&2
  exit 2
fi
if [[ $# -ne 1 ]]; then
  printf 'usage: %s OUTPUT_DIRECTORY\n' "$0" >&2
  exit 2
fi

sqring_soak_output=$1
mkdir -p "$sqring_soak_output"
sqring_soak_output=$(cd "$sqring_soak_output" && pwd)
if ! command -v jq >/dev/null; then
  printf 'Phase A persistent soak requires jq to generate its explicit config.\n' >&2
  exit 2
fi
mkdir -p "$sqring_soak_output/native-memory"
jq --arg directory "$sqring_soak_output/native-memory" \
  '.native_memory_dir = $directory' tests/fixtures/goal11-production.json \
  >"$sqring_soak_output/server-config.json"
uname -a >"$sqring_soak_output/host.txt"
lscpu >>"$sqring_soak_output/host.txt"
rustc --version --verbose >>"$sqring_soak_output/host.txt"
git rev-parse HEAD >>"$sqring_soak_output/host.txt"

cargo build --locked --release --bin iouring-mcp-redis
cargo build --locked --release -p sqring-bench --bin goal11-soak

sqring_soak_server_pid=
stop_sqring_soak_server() {
  if [[ -n "$sqring_soak_server_pid" ]]; then
    kill -TERM "$sqring_soak_server_pid" 2>/dev/null || true
    wait "$sqring_soak_server_pid" 2>/dev/null || true
  fi
}
trap stop_sqring_soak_server EXIT

target/release/iouring-mcp-redis \
  --config "$sqring_soak_output/server-config.json" \
  >"$sqring_soak_output/server.log" 2>&1 &
sqring_soak_server_pid=$!
for attempt in $(seq 1 100); do
  if curl --fail --silent http://127.0.0.1:38082/readyz >/dev/null; then
    break
  fi
  if [[ $attempt -eq 100 ]]; then
    printf 'server did not become ready; see %s/server.log\n' "$sqring_soak_output" >&2
    exit 1
  fi
  sleep 0.1
done
curl --fail --silent http://127.0.0.1:38082/metrics \
  >"$sqring_soak_output/metrics-before.txt"

SQRING_SOAK_WARMUP_SECONDS=60 \
SQRING_SOAK_DURATION_SECONDS=3600 \
SQRING_SOAK_WORKERS=100 \
SQRING_SOAK_PERSISTENT_WRITES=1 \
  target/release/goal11-soak 127.0.0.1:38082 "$sqring_soak_server_pid" \
  "$sqring_soak_output/soak.json" \
  >"$sqring_soak_output/soak.stdout.txt" 2>&1
curl --fail --silent http://127.0.0.1:38082/metrics \
  >"$sqring_soak_output/metrics-after.txt"
