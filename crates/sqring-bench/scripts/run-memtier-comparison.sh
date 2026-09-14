#!/usr/bin/env bash
set -euo pipefail

# Authoritative RESP server characterization uses memtier_benchmark, not the
# SQRing client harness. Run this on a disposable Linux host with at least four
# logical CPUs. The server and load generator deliberately use disjoint CPU
# sets and host networking.

MEMTIER_IMAGE='redislabs/memtier_benchmark@sha256:5f15b74f657fd30ee73453af9caa1781de1614f4d934d46feee711dc19b758af'
REDIS_IMAGE='redis@sha256:96cb544fa0af5aa898d160cffb7dae70c3df117190fc123831c64712cda425ff'
DRAGONFLY_IMAGE='ghcr.io/dragonflydb/dragonfly@sha256:18228a84e2305d60de390f972f9622ec252120834b22c12b9e5025144b0b37fe'

SERVER_CPUSET=${SQRING_MEMTIER_SERVER_CPUSET:-0}
CLIENT_CPUSET=${SQRING_MEMTIER_CLIENT_CPUSET:-1-3}
OUTPUT_DIRECTORY=${1:-}
PORT=${SQRING_MEMTIER_PORT:-6379}

if [[ -z "$OUTPUT_DIRECTORY" ]]; then
  echo "usage: $0 OUTPUT_DIRECTORY" >&2
  exit 2
fi
if [[ $(uname -s) != Linux ]]; then
  echo "error: authoritative memtier runs require Linux; Docker Desktop on macOS is not eligible" >&2
  exit 2
fi
for command in docker jq lscpu sha256sum; do
  command -v "$command" >/dev/null || {
    echo "error: required command is missing: $command" >&2
    exit 2
  }
done

logical_cpus=$(getconf _NPROCESSORS_ONLN)
if (( logical_cpus < 2 )); then
  echo "error: at least two logical CPUs are required for disjoint server/client pinning" >&2
  exit 2
fi

python3 - "$SERVER_CPUSET" "$CLIENT_CPUSET" <<'PY'
import sys

def expand(spec):
    result = set()
    for part in spec.split(','):
        bounds = [int(value) for value in part.split('-', 1)]
        result.update(range(bounds[0], bounds[-1] + 1))
    return result

server, client = map(expand, sys.argv[1:])
if not server or not client:
    raise SystemExit("error: CPU sets must be non-empty")
overlap = sorted(server & client)
if overlap:
    raise SystemExit(f"error: server and client CPU sets overlap: {overlap}")
PY

mkdir -p "$OUTPUT_DIRECTORY"
OUTPUT_DIRECTORY=$(cd "$OUTPUT_DIRECTORY" && pwd)
THP_PATH=/sys/kernel/mm/transparent_hugepage/enabled
if [[ ! -w "$THP_PATH" ]]; then
  echo "error: $THP_PATH must be writable so the run can disable THP" >&2
  exit 2
fi

thp_before=$(<"$THP_PATH")
thp_mode_before=$(sed -n 's/.*\[\([^]]*\)\].*/\1/p' <<<"$thp_before")
cleanup() {
  docker rm -f sqring-memtier-server >/dev/null 2>&1 || true
  if [[ -n "$thp_mode_before" ]]; then
    printf '%s\n' "$thp_mode_before" >"$THP_PATH" || true
  fi
}
trap cleanup EXIT
printf 'never\n' >"$THP_PATH"

for image in "$MEMTIER_IMAGE" "$REDIS_IMAGE" "$DRAGONFLY_IMAGE"; do
  docker pull "$image"
done

memtier_version=$(docker run --rm "$MEMTIER_IMAGE" --version 2>&1)
redis_version=$(docker run --rm "$REDIS_IMAGE" redis-server --version 2>&1)
dragonfly_version=$(docker run --rm "$DRAGONFLY_IMAGE" --version 2>&1)
IFS=$'\n' read -r memtier_version _ <<<"$memtier_version"
IFS=$'\n' read -r redis_version _ <<<"$redis_version"
IFS=$'\n' read -r dragonfly_version _ <<<"$dragonfly_version"

jq -n \
  --arg recorded_at "$(date --iso-8601=seconds)" \
  --arg kernel "$(uname -srvo)" \
  --arg cpu_model "$(lscpu | awk -F: '/Model name/{sub(/^[[:space:]]+/, "", $2); print $2; exit}')" \
  --arg virtualization "$(systemd-detect-virt 2>/dev/null || echo unknown)" \
  --arg thp_before "$thp_before" \
  --arg thp_during "$(<"$THP_PATH")" \
  --arg server_cpuset "$SERVER_CPUSET" \
  --arg client_cpuset "$CLIENT_CPUSET" \
  --arg memtier_image "$MEMTIER_IMAGE" \
  --arg redis_image "$REDIS_IMAGE" \
  --arg dragonfly_image "$DRAGONFLY_IMAGE" \
  --arg memtier_version "$memtier_version" \
  --arg redis_version "$redis_version" \
  --arg dragonfly_version "$dragonfly_version" \
  --argjson logical_cpus "$logical_cpus" \
  '{schema_version:1,recorded_at:$recorded_at,kernel:$kernel,cpu_model:$cpu_model,
    logical_cpus:$logical_cpus,virtualization:$virtualization,
    transparent_hugepages:{before:$thp_before,during:$thp_during},
    cpu_pinning:{server:$server_cpuset,client:$client_cpuset},
    images:{memtier:$memtier_image,redis:$redis_image,dragonfly:$dragonfly_image},
    software_versions:{memtier:$memtier_version,redis:$redis_version,dragonfly:$dragonfly_version},
    protocol:{ratio:"1:15 SET:GET",clients_per_thread:20,threads:4,data_size_bytes:256,
      requests_per_client:100000,total_requests_per_run:8000000,
      distinct_client_seed:true,run_count:3,percentiles:[50,99,99.9]}}' \
  >"$OUTPUT_DIRECTORY/environment.json"

wait_for_backend() {
  for _ in $(seq 1 200); do
    if docker run --rm --network host "$REDIS_IMAGE" \
      redis-cli -h 127.0.0.1 -p "$PORT" PING 2>/dev/null | grep -q PONG; then
      return 0
    fi
    sleep 0.1
  done
  echo "error: backend did not become ready" >&2
  return 1
}

run_backend() {
  local backend=$1
  local image=$2
  shift 2
  docker rm -f sqring-memtier-server >/dev/null 2>&1 || true
  docker run --detach --name sqring-memtier-server --network host \
    --cpuset-cpus "$SERVER_CPUSET" "$image" "$@" >/dev/null
  wait_for_backend

  for run in 1 2 3; do
    docker run --rm --network host "$REDIS_IMAGE" \
      redis-cli -h 127.0.0.1 -p "$PORT" FLUSHALL >/dev/null
    docker run --rm --network host --cpuset-cpus "$CLIENT_CPUSET" \
      --volume "$OUTPUT_DIRECTORY:/results" "$MEMTIER_IMAGE" \
      --server=127.0.0.1 --port="$PORT" --protocol=redis \
      --ratio=1:15 --clients=20 --threads=4 --data-size=256 \
      --requests=100000 --distinct-client-seed --hide-histogram \
      --print-percentiles=50,99,99.9 \
      --json-out-file="/results/${backend}-run-${run}.json" \
      --out-file="/results/${backend}-run-${run}.txt"
  done
  docker rm -f sqring-memtier-server >/dev/null
}

run_backend redis "$REDIS_IMAGE" redis-server --port "$PORT" --save '' --appendonly no
run_backend dragonfly "$DRAGONFLY_IMAGE" --bind 127.0.0.1 --port "$PORT"

python3 - "$OUTPUT_DIRECTORY" <<'PY'
import json
import pathlib
import re
import sys

directory = pathlib.Path(sys.argv[1])
runs = []
for backend in ("redis", "dragonfly"):
    for run in range(1, 4):
        path = directory / f"{backend}-run-{run}.txt"
        totals = [
            line for line in path.read_text().splitlines()
            if line.lstrip().startswith("Totals")
        ]
        if not totals:
            raise SystemExit(f"error: no Totals row in {path}")
        numbers = [float(value) for value in re.findall(r"-?\d+(?:\.\d+)?", totals[-1])]
        if len(numbers) < 8:
            raise SystemExit(f"error: malformed Totals row in {path}: {totals[-1]}")
        runs.append({
            "backend": backend,
            "run": run,
            "throughput_ops_per_second": numbers[0],
            "p50_latency_ms": numbers[4],
            "p99_latency_ms": numbers[5],
            "p99_9_latency_ms": numbers[6],
            "source": path.name,
        })

assessments = []
for backend in ("redis", "dragonfly"):
    selected = [row for row in runs if row["backend"] == backend]
    spreads = {}
    for metric in (
        "throughput_ops_per_second",
        "p50_latency_ms",
        "p99_latency_ms",
        "p99_9_latency_ms",
    ):
        values = [row[metric] for row in selected]
        minimum, maximum = min(values), max(values)
        spreads[metric] = float("inf") if minimum == 0 and maximum else (
            0.0 if minimum == 0 else (maximum - minimum) / minimum * 100.0
        )
    maximum_spread = max(spreads.values())
    assessments.append({
        "backend": backend,
        "relative_spread_percent": spreads,
        "maximum_relative_spread_percent": maximum_spread,
        "high_variance": maximum_spread > 10.0,
    })

(directory / "summary.json").write_text(json.dumps({
    "schema_version": 1,
    "runs": runs,
    "variance_assessments": assessments,
}, indent=2) + "\n")
PY

(
  cd "$OUTPUT_DIRECTORY"
  sha256sum environment.json summary.json redis-run-* dragonfly-run-* >SHA256SUMS
)

echo "completed six fixed memtier runs in $OUTPUT_DIRECTORY"
