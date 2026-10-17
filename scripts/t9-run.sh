#!/usr/bin/env bash
# Qualified AWS or Azure Ubuntu VM. Keeps every raw trial and profiler failure.
set -euo pipefail
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
out=${1:?usage: t9-run.sh OUTPUT_DIRECTORY --max-hours HOURS --stage-budgets JSON --credit-balance USD [--pilot | --pilot-receipt PILOT_DIRECTORY] [--allow-noisy]}
shift
mode=full
allow_noisy=false
max_hours=
stage_budgets=
credit_balance=
pilot_receipt=
while (( $# )); do
  case "$1" in
    --pilot) mode=pilot ;;
    --allow-noisy) allow_noisy=true ;;
    --max-hours|--stage-budgets|--credit-balance|--pilot-receipt)
      option=$1
      shift
      (( $# )) || { echo "Missing value for $option" >&2; exit 2; }
      case "$option" in
        --max-hours) max_hours=$1 ;;
        --stage-budgets) stage_budgets=$1 ;;
        --credit-balance) credit_balance=$1 ;;
        --pilot-receipt) pilot_receipt=$1 ;;
      esac ;;
    *) echo "Unknown T9 option: $1" >&2; exit 2 ;;
  esac
  shift
done
[[ -n "$max_hours" && -n "$stage_budgets" && -n "$credit_balance" ]] || {
  echo 'Require --max-hours, --stage-budgets, and --credit-balance.' >&2; exit 2;
}
[[ -f "$stage_budgets" ]] || { echo "Stage budgets file missing: $stage_budgets" >&2; exit 2; }
stage_budgets=$(realpath -- "$stage_budgets")
if [[ "$mode" == pilot && "$allow_noisy" == true ]]; then
  echo '--allow-noisy has no effect in pilot mode.' >&2; exit 2
fi
if [[ "$mode" == pilot && -n "$pilot_receipt" ]]; then
  echo '--pilot-receipt is only for a full run.' >&2; exit 2
fi
if [[ "$mode" == full ]]; then
  [[ -n "$pilot_receipt" && -f "$pilot_receipt/pilot-estimate.json" ]] || {
    echo 'Full T9 requires --pilot-receipt DIRECTORY from a completed pilot on this host.' >&2; exit 2;
  }
  pilot_receipt=$(realpath -- "$pilot_receipt/pilot-estimate.json")
fi
mkdir -p -- "$out"
out=$(cd -- "$out" && pwd)
[[ -z "$(find "$out" -mindepth 1 -maxdepth 1 -print -quit)" ]] || {
  echo "Output directory is not empty: $out" >&2; exit 2;
}
for key in T9_PROVIDER T9_INSTANCE_TYPE T9_REGION T9_TENANCY T9_HOURLY_PRICE_USD; do
  [[ -n "${!key:-}" ]] || { echo "Set $key for the platform manifest." >&2; exit 2; }
done
[[ -z "${CARGO_TARGET_DIR:-}" ]] || {
  echo 'Unset CARGO_TARGET_DIR: per-stage build disk floor assumes the repository target/ directory.' >&2; exit 2;
}
[[ "$T9_TENANCY" == shared && ( "$T9_PROVIDER" == aws || "$T9_PROVIDER" == azure ) ]] || {
  echo 'T9 requires provider aws or azure and shared tenancy.' >&2; exit 2;
}
max_seconds=$(python3 - "$max_hours" "$credit_balance" <<'PY'
import decimal, os
import sys
try:
    price = decimal.Decimal(os.environ['T9_HOURLY_PRICE_USD'])
    hours = decimal.Decimal(sys.argv[1])
    balance = decimal.Decimal(sys.argv[2])
except decimal.InvalidOperation:
    raise SystemExit('Price, max-hours, and credit balance must be decimal numbers')
if not all(v.is_finite() and v > 0 for v in (price, hours, balance)):
    raise SystemExit('Price, max-hours, and credit balance must be positive and finite')
if hours * price >= balance:
    raise SystemExit('Runner compute ceiling reaches reported credit balance; refuse to start')
if hours * price > balance * decimal.Decimal('0.10'):
    print('WARNING: runner compute ceiling exceeds 10% of reported credits; disk, network and other charges excluded', file=sys.stderr)
seconds = int((hours * 3600).to_integral_value(rounding=decimal.ROUND_FLOOR))
if seconds < 60:
    raise SystemExit('--max-hours must allow at least 60 seconds')
print(seconds)
PY
)
run_started=$(date +%s)
run_deadline=$((run_started + max_seconds))
if [[ "$T9_PROVIDER" == aws ]]; then
  shutdown_guard=ec2-instance-initiated-terminate-timer
  shutdown_file="$HOME/.sqring-t9-shutdown-deadline-epoch"
  shutdown_boot_file="$HOME/.sqring-t9-shutdown-boot-id"
  [[ -r "$shutdown_file" ]] || {
    echo "Missing shutdown timer record: $shutdown_file. Run scripts/start-bench-timer.sh first." >&2; exit 2;
  }
  [[ -r "$shutdown_boot_file" && "$(<"$shutdown_boot_file")" == "$(< /proc/sys/kernel/random/boot_id)" ]] || {
    echo 'Shutdown timer was not armed during this boot; re-arm it before T9.' >&2; exit 2;
  }
  shutdown_epoch=$(<"$shutdown_file")
else
  shutdown_guard=azure-portal-autoshutdown-operator-attested
  [[ "${T9_AZURE_AUTOSHUTDOWN_CONFIRMED:-}" == 1 ]] || {
    echo 'Azure Auto-shutdown must be verified in the portal before T9.' >&2; exit 2;
  }
  shutdown_epoch=${T9_AZURE_AUTOSHUTDOWN_EPOCH:-}
fi
[[ "$shutdown_epoch" =~ ^[0-9]+$ ]] || { echo 'Invalid shutdown deadline epoch.' >&2; exit 2; }
reserve_seconds=1800
safe_shutdown_deadline=$((shutdown_epoch - reserve_seconds))
if (( safe_shutdown_deadline <= run_started )); then
  echo 'Less than 30 minutes remain before host shutdown deadline; refusing to start.' >&2; exit 2
fi
if [[ "$T9_PROVIDER" == azure ]] && (( shutdown_epoch > run_started + 86400 )); then
  echo 'Azure Auto-shutdown deadline is more than 24 hours away; refuse unbounded operator attestation.' >&2; exit 2
fi
if [[ "$mode" == full ]]; then
  python3 - "$pilot_receipt" "$repo" "$T9_PROVIDER" "$T9_INSTANCE_TYPE" "$T9_REGION" "$T9_TENANCY" <<'PY'
import json, pathlib, subprocess, sys
receipt = json.loads(pathlib.Path(sys.argv[1]).read_text())
platform = receipt.get('platform', {})
checks = {'provider': sys.argv[3], 'instance_type': sys.argv[4],
          'region': sys.argv[5], 'tenancy': sys.argv[6],
          'git_sha': subprocess.check_output(['git', '-C', sys.argv[2], 'rev-parse', 'HEAD'], text=True).strip(),
          'boot_id': pathlib.Path('/proc/sys/kernel/random/boot_id').read_text().strip()}
for key, expected in checks.items():
    if platform.get(key) != expected:
        raise SystemExit(f'Pilot receipt {key} mismatch: full run must use the same source and VM boot')
if receipt.get('qualification') != 'planning extrapolation only; pilot is not publishable or preregistered evidence':
    raise SystemExit('Pilot receipt is incomplete or not a T9 pilot')
PY
fi
if (( safe_shutdown_deadline < run_deadline )); then
  run_deadline=$safe_shutdown_deadline
  printf 'Capping runner deadline 30 minutes before instance shutdown timer.\n'
fi
stage_name=
stage_deadline=0
stage_started=0
begin_stage() {
  local name=$1 now minutes projection
  minutes=$(jq -er --arg key "$name" '.[$key] | select(type == "number" and . > 0 and . == floor)' "$stage_budgets") || {
    echo "Missing positive whole-minute allocation for stage $name in $stage_budgets" >&2; exit 2;
  }
  projection=$((minutes * 60))
  now=$(date +%s)
  if (( now + projection > run_deadline )); then
    echo "Refusing stage $name: allocated ${minutes}m exceeds remaining $((run_deadline - now))s under --max-hours." >&2
    exit 2
  fi
  bash "$repo/scripts/t9-stage-disk.sh" "$name" "$repo" "$out" | tee "$out/disk-$name.txt"
  stage_name=$name
  stage_started=$now
  stage_deadline=$((now + projection))
  printf 'Starting %s; operator allocation=%sm; run remaining=%ss\n' "$name" "$minutes" "$((run_deadline - now))"
}
bounded() {
  local remaining=$((stage_deadline - $(date +%s)))
  (( remaining > 0 )) || { echo "Stage $stage_name exhausted its time allocation." >&2; return 124; }
  timeout --signal=TERM --kill-after=10s "${remaining}s" "$@"
}
archive_stage() {
  local name=$1 entry base dir="$out/stages/$1"
  shift
  set -- "disk-$name.txt" "$@"
  mkdir -p -- "$dir"
  for entry in "$@"; do
    [[ -e "$out/$entry" || -L "$out/$entry" ]] || continue
    base=${entry##*/}
    mv -- "$out/$entry" "$dir/$base"
    ln -s "stages/$name/$base" "$out/$entry"
  done
  jq -n --arg stage "$name" --arg finished_utc "$(date -u +%FT%TZ)" \
    --slurpfile platform "$out/platform.json" \
    --argjson started_epoch "$stage_started" --argjson finished_epoch "$(date +%s)" \
    --argjson exit_code "${T9_STAGE_EXIT_STATUS:-0}" \
    --argjson allocation_seconds "$((stage_deadline - stage_started))" \
    '{stage:$stage,platform:$platform[0],started_epoch:$started_epoch,finished_epoch:$finished_epoch,
      finished_utc:$finished_utc,allocation_seconds:$allocation_seconds,
      exit_code:$exit_code,status:(if $exit_code == 0 then "complete" else "failed" end)}' \
    >"$dir/stage-complete.json"
}
begin_stage prepare
if [[ "$mode" == full ]]; then
  for key in T9_GOAL12_V3_CACHE T9_GOAL12_V3_MANIFEST; do
    [[ -f "${!key:-}" ]] || { echo "Set $key to the external Goal 12 v3 input file." >&2; exit 2; }
  done
fi
cd "$repo"
if [[ "$mode" == full ]]; then
  cache_path=$(realpath -- "$T9_GOAL12_V3_CACHE")
  manifest_path=$(realpath -- "$T9_GOAL12_V3_MANIFEST")
  [[ "$cache_path" != "$repo/"* && "$manifest_path" != "$repo/"* ]] || {
    echo 'Goal 12 v3 cache and manifest must stay outside the Git checkout.' >&2; exit 2;
  }
  jq -e '.protocol_version == "sqring-goal12-v3" and .vector_dimensions == 1024 and (.embedding_model | startswith("Qwen3-Embedding-0.6B"))' \
    "$manifest_path" >/dev/null || { echo 'Goal 12 v3 manifest provenance mismatch.' >&2; exit 2; }
fi
[[ -z "$(git status --porcelain)" ]] || { echo 'Clean, committed source required for reproducible T9.' >&2; exit 2; }
# shellcheck disable=SC1091 # Installed by rustup on the benchmark host.
source "$HOME/.cargo/env"
# shellcheck disable=SC1091 # Dynamic repo path; sourced for exported CPU assignments.
source "$repo/scripts/bench-host-preflight.sh" >"$out/preflight.txt"
(( $(date +%s) < stage_deadline )) || { echo 'Preflight exceeded prepare allocation.' >&2; exit 124; }
cat "$out/preflight.txt"
export CARGO_PROFILE_RELEASE_DEBUG=1
export RUSTFLAGS='-C force-frame-pointers=yes'
attach_platform() {
  local file=$1
  jq --slurpfile platform "$out/platform.json" '.platform = $platform[0]' "$file" >"$file.with-platform"
  mv -- "$file.with-platform" "$file"
}

python3 - "$out/platform.json" <<'PY'
import json, os, platform, subprocess, sys
def cmd(*argv): return subprocess.check_output(argv, text=True).strip()
def read(path):
    try: return open(path).read().strip()
    except OSError: return None
data = {"schema_version": 1, "provider": os.environ["T9_PROVIDER"],
        "instance_type": os.environ["T9_INSTANCE_TYPE"],
        "region": os.environ["T9_REGION"], "tenancy": os.environ["T9_TENANCY"],
        "hourly_price_usd": os.environ["T9_HOURLY_PRICE_USD"],
        "condition_label": "Azure VM, shared host" if os.environ["T9_PROVIDER"] == "azure" else "cloud VM, shared host",
        "vcpus_available": len(os.sched_getaffinity(0)), "kernel": platform.release(),
        "boot_id": read("/proc/sys/kernel/random/boot_id"),
        "architecture": platform.machine(), "cpu_model": cmd("lscpu", "-J"),
        "governor": os.environ["T9_GOVERNOR_STATUS"],
        "perf_events_available": os.environ["T9_PERF_EVENTS"].split(",") if os.environ["T9_PERF_EVENTS"] else [],
        "io_uring_disabled": read("/proc/sys/kernel/io_uring_disabled"),
        "perf_event_paranoid": read("/proc/sys/kernel/perf_event_paranoid"),
        "git_sha": cmd("git", "rev-parse", "HEAD"),
        "pre_registration_sha": cmd("git", "rev-parse", "prereg-2026-10-14"),
        "rustc": cmd("rustc", "--version"), "node": cmd("node", "--version"),
        "redis": cmd("redis-server", "--version"),
        "release_debug": os.environ["CARGO_PROFILE_RELEASE_DEBUG"],
        "rustflags": os.environ["RUSTFLAGS"],
        "free_disk_kib_before_build": int(cmd("df", "-Pk", ".").splitlines()[-1].split()[3]),
        "turbo_controls": {p: read(p) for p in (
            "/sys/devices/system/cpu/intel_pstate/no_turbo",
            "/sys/devices/system/cpu/cpufreq/boost")},
        "cpus": {key: os.environ[key] for key in ("T9_REDIS_CPU", "T9_DRIVER_CPU", "T9_LOAD_CPU", "T9_UPSTREAM_CPU")}}
open(sys.argv[1], "w").write(json.dumps(data, indent=2) + "\n")
PY
jq --argjson max_hours "$max_hours" --arg credit_balance_usd "$credit_balance" \
  --argjson shutdown_epoch "$shutdown_epoch" --argjson runner_deadline_epoch "$run_deadline" \
  --arg shutdown_guard "$shutdown_guard" \
  --arg pilot_receipt_sha256 "$(if [[ "$mode" == full ]]; then sha256sum "$pilot_receipt" | awk '{print $1}'; fi)" \
  --arg stage_budget_sha256 "$(sha256sum "$stage_budgets" | awk '{print $1}')" \
  '. + {max_hours:$max_hours,operator_reported_credit_balance_usd:$credit_balance_usd,
         shutdown_epoch:$shutdown_epoch,shutdown_guard:$shutdown_guard,
         shutdown_deadline_checked_by_runner:true,
         provider_shutdown_policy_verified_by_runner:false,
         pilot_receipt_sha256:(if $pilot_receipt_sha256 == "" then null else $pilot_receipt_sha256 end),
         runner_deadline_epoch:$runner_deadline_epoch,
         stage_budget_sha256:$stage_budget_sha256}' "$out/platform.json" >"$out/platform.json.tmp"
mv -- "$out/platform.json.tmp" "$out/platform.json"

# Use the project's committed npm lockfile for the exact independent upstream.
bounded npm ci --prefix "$repo/tests/fixtures/mcp-everything" --no-audit --no-fund \
  >"$out/npm-install.log" 2>&1
upstream_entry="$repo/tests/fixtures/mcp-everything/node_modules/@modelcontextprotocol/server-everything/dist/index.js"
[[ -f "$upstream_entry" ]] || { echo 'Pinned Everything entry point missing.' >&2; exit 2; }
jq '.everything_package_version = "2026.7.4"' "$out/platform.json" >"$out/platform.json.tmp"
mv -- "$out/platform.json.tmp" "$out/platform.json"
export T9_UPSTREAM_JSON
T9_UPSTREAM_JSON=$(jq -cn --arg path "$upstream_entry" '["node",$path]')
sha256sum "$upstream_entry" "$repo/tests/fixtures/mcp-everything/package-lock.json" Cargo.lock >"$out/input-sha256.txt"
if [[ "$mode" == full ]]; then
  cache_sha=$(bounded sha256sum "$cache_path" | awk '{print $1}')
  manifest_sha=$(bounded sha256sum "$manifest_path" | awk '{print $1}')
  jq -n --arg cache_path "$cache_path" --arg manifest_path "$manifest_path" \
    --arg cache_sha256 "$cache_sha" --arg manifest_sha256 "$manifest_sha" \
    --argjson cache_rows "$(wc -l <"$cache_path" | tr -d ' ')" \
    --slurpfile manifest "$manifest_path" \
    '{condition:"goal12-v3-real-embeddings",cache_path:$cache_path,
      manifest_path:$manifest_path,cache_sha256:$cache_sha256,
      manifest_sha256:$manifest_sha256,cache_rows:$cache_rows,
      embedding_model:$manifest[0].embedding_model,
      embedding_model_revision:$manifest[0].embedding_model_revision,
      vector_dimensions:$manifest[0].vector_dimensions,
      selection:"first 10020 distinct cache rows in file order; first 10000 indexed; next 20 disjoint queries"}' \
    >"$out/hnsw-goal12-v3-source.json"
  attach_platform "$out/hnsw-goal12-v3-source.json"
fi

bounded cargo build --locked --release -p iouring-mcp-redis --bin iouring-mcp-redis
bounded cargo build --locked --release -p sqring-bench --bin goal11-benchmark --bin t9-redis-sweep --bin t9-hdr-summary
if [[ "$mode" == full ]]; then
  bounded cargo build --locked --release -p sqring-memory --bin t9-hnsw-sweep
fi
sha256sum target/release/iouring-mcp-redis target/release/goal11-benchmark \
  target/release/t9-redis-sweep target/release/t9-hdr-summary >>"$out/input-sha256.txt"
if [[ "$mode" == full ]]; then
  sha256sum target/release/t9-hnsw-sweep >>"$out/input-sha256.txt"
fi

if redis-cli -h 127.0.0.1 -p 6399 ping >/dev/null 2>&1; then
  echo 'Port 6399 is occupied; refusing to touch an existing Redis.' >&2; exit 2
fi
if pgrep -x redis-server >/dev/null; then
  echo 'Another Redis process is running; stop it before this isolated measurement.' >&2; exit 2
fi
taskset -c "$T9_REDIS_CPU" redis-server --bind 127.0.0.1 --port 6399 \
  --save '' --appendonly no --protected-mode yes --daemonize no \
  >"$out/redis.log" 2>&1 &
redis_pid=$!
trap 'kill "$redis_pid" 2>/dev/null || true; wait "$redis_pid" 2>/dev/null || true' EXIT
for _ in $(seq 1 100); do
  redis-cli -h 127.0.0.1 -p 6399 ping >/dev/null 2>&1 && break
  sleep 0.1
done
redis-cli -h 127.0.0.1 -p 6399 ping | grep -qx PONG
bounded taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
  127.0.0.1:6399 1 1 io-first "$out/forced-io_uring-smoke.json" io \
  >"$out/forced-io_uring-smoke.log" 2>&1 || {
    echo 'Forced io_uring smoke failed; no A/A result is valid.' >&2; exit 2;
  }
attach_platform "$out/forced-io_uring-smoke.json"
archive_stage prepare preflight.txt npm-install.log input-sha256.txt \
  hnsw-goal12-v3-source.json redis.log forced-io_uring-smoke.json forced-io_uring-smoke.log

# A/A FIRST: identical binaries, host, workload and affinity, repeated twice.
aa_trials=10
aa_measured=300000
if [[ "$mode" == pilot ]]; then
  aa_trials=3
  aa_measured=20000
  echo 'PILOT ONLY: 3 trials x 20,000 calls per path; not preregistered evidence.'
fi
aa_started=$(date +%s)
for run in 1 2; do
  begin_stage "aa-$run"
  run_dir="$out/gateway-aa-$run"
  mkdir -p "$run_dir"
  bounded taskset -c "$T9_LOAD_CPU" python3 scripts/t9-gateway-bench.py \
    --out "$run_dir" --upstream-json "$T9_UPSTREAM_JSON" \
    --gateway "$repo/target/release/iouring-mcp-redis" \
    --upstream-cpu "$T9_UPSTREAM_CPU" --driver-cpu "$T9_DRIVER_CPU" \
    --platform-json "$out/platform.json" --run-index "$run" --trials "$aa_trials" --warmup 1000 --measured "$aa_measured" \
    >"$run_dir/client.log" 2>&1
  for csv in "$run_dir"/*.csv; do
    bounded target/release/t9-hdr-summary "$csv" "${csv%.csv}.hdr.json"
    attach_platform "${csv%.csv}.hdr.json"
  done
  if [[ "$mode" == full ]]; then
    bounded taskset -c "$T9_DRIVER_CPU" target/release/goal11-benchmark redis 127.0.0.1:6399 \
      "$out/redis-aa-$run.json" >"$out/redis-aa-$run.log" 2>&1
    attach_platform "$out/redis-aa-$run.json"
  fi
  archive_stage "aa-$run" "gateway-aa-$run" "redis-aa-$run.json" "redis-aa-$run.log"
done
aa_elapsed=$(( $(date +%s) - aa_started ))
if [[ "$mode" == pilot ]]; then
  begin_stage pilot-summary
  bounded python3 scripts/t9-pilot-estimate.py "$out" "$aa_elapsed" \
    --hourly-price "$T9_HOURLY_PRICE_USD" --credit-balance "$credit_balance" \
    --max-hours "$max_hours" | tee "$out/pilot-estimate.log"
  archive_stage pilot-summary pilot-estimate.json pilot-estimate.log
  printf 'T9 pilot artifacts (non-publishable): %s\n' "$out"
  exit 0
fi
begin_stage noise
noise_args=()
if [[ "$allow_noisy" == true ]]; then noise_args+=(--allow-noisy); fi
noise_status=0
bounded python3 scripts/t9-noise-check.py "$out" "${noise_args[@]}" | tee "$out/aa-noise-check.log" || noise_status=$?
T9_STAGE_EXIT_STATUS=$noise_status
archive_stage noise aa-noise-summary.json aa-noise-check.log
unset T9_STAGE_EXIT_STATUS
(( noise_status == 0 )) || exit "$noise_status"

# The A/A noise check exits nonzero before the sweep unless explicitly
# overridden for exploration. The sweep is closed-loop depth 1, not open-loop.
begin_stage sweep
sweep_files=()
for n in 1 16 64 256; do
  ops=$(( (300000 + n - 1) / n ))
  if (( n == 1 || n == 64 )); then order=io-first; else order=epoll-first; fi
  bounded taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
    127.0.0.1:6399 "$n" "$ops" "$order" "$out/redis-sweep-$n.json" \
    >"$out/redis-sweep-$n.log" 2>&1
  attach_platform "$out/redis-sweep-$n.json"
  sweep_files+=("redis-sweep-$n.json" "redis-sweep-$n.log")
done
bounded python3 scripts/t9-sweep-report.py "$out" | tee "$out/redis-sweep-summary.log"
archive_stage sweep "${sweep_files[@]}" redis-sweep-summary.json redis-sweep-summary.log

# Profilers perturb latency. Run isolated, reduced but declared 10k-request
# conditions; raw latency trials above are never replaced by these outputs.
begin_stage profile
profile_files=()
for driver in io epoll; do
  bounded strace -f -c -o "$out/strace-$driver.txt" \
    taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
    127.0.0.1:6399 1 10000 io-first "$out/profile-strace-$driver.json" "$driver" \
    >"$out/strace-$driver.log" 2>&1
  attach_platform "$out/profile-strace-$driver.json"
  if [[ -n "$T9_PERF_EVENTS" ]]; then
    bounded perf stat -e "$T9_PERF_EVENTS" -o "$out/perf-$driver.txt" -- \
      taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
      127.0.0.1:6399 1 10000 io-first "$out/profile-perf-$driver.json" "$driver" \
      >"$out/perf-$driver.log" 2>&1 || {
        echo "perf failed for $driver; strace result retained; see perf-$driver.log" >&2;
      }
    if [[ -f "$out/profile-perf-$driver.json" ]]; then attach_platform "$out/profile-perf-$driver.json"; fi
  else
    printf 'No perf events available; strace retained.\n' >"$out/perf-$driver.log"
  fi
  profile_files+=("strace-$driver.txt" "strace-$driver.log" "profile-strace-$driver.json"
    "perf-$driver.txt" "perf-$driver.log" "profile-perf-$driver.json")
done
bounded python3 scripts/t9-profile-summary.py "$out" | tee "$out/profile-summary.log"

# Profile the stdio gateway in a separate 10k-request pass. cargo-flamegraph
# writes the SVG; check its process tree when attributing child-upstream cost.
flamegraph_args=(flamegraph --output "$out/gateway-flamegraph.svg")
if [[ ",$T9_PERF_EVENTS," != *,cycles,* ]]; then
  flamegraph_args+=(--event cpu-clock)
fi
wrapper=$(printf '%s\n' "${flamegraph_args[@]}" | jq -R . | jq -s '. + ["--"]')
bounded taskset -c "$T9_LOAD_CPU" python3 scripts/t9-gateway-bench.py \
  --out "$out/gateway-profile" --upstream-json "$T9_UPSTREAM_JSON" \
  --gateway "$repo/target/release/iouring-mcp-redis" \
  --upstream-cpu "$T9_UPSTREAM_CPU" --driver-cpu "$T9_DRIVER_CPU" \
  --gateway-wrapper-json "$wrapper" --arm gateway --run-index 1 \
  --platform-json "$out/platform.json" \
  --trials 1 --warmup 1000 --measured 10000 \
  >"$out/gateway-profile.log" 2>&1 || {
    echo 'Gateway flamegraph unavailable in this VM; raw error retained.' >&2;
  }
archive_stage profile "${profile_files[@]}" profile-summary.json profile-summary.log \
  gateway-profile gateway-profile.log gateway-flamegraph.svg

begin_stage hnsw
bounded taskset -c "$T9_DRIVER_CPU" target/release/t9-hnsw-sweep --synthetic \
  "$out/hnsw-synthetic.json" >"$out/hnsw-synthetic.log" 2>&1
attach_platform "$out/hnsw-synthetic.json"
bounded taskset -c "$T9_DRIVER_CPU" target/release/t9-hnsw-sweep --goal12-v3 \
  "$cache_path" "$manifest_path" "$out/hnsw-goal12-v3.json" \
  >"$out/hnsw-goal12-v3.log" 2>&1
jq --slurpfile source "$out/hnsw-goal12-v3-source.json" \
  '.source = $source[0]' "$out/hnsw-goal12-v3.json" \
  >"$out/hnsw-goal12-v3.json.with-source"
mv -- "$out/hnsw-goal12-v3.json.with-source" "$out/hnsw-goal12-v3.json"
attach_platform "$out/hnsw-goal12-v3.json"
archive_stage hnsw hnsw-synthetic.json hnsw-synthetic.log hnsw-goal12-v3.json hnsw-goal12-v3.log
printf 'T9 raw artifacts: %s\n' "$out"
