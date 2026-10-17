#!/usr/bin/env bash
# Bare-metal Linux T9/W2 subset. No cloud API, licensed cache, or host shutdown.
set -euo pipefail
usage='usage: bash scripts/t9-run-local-linux.sh OUTPUT --max-hours H --stage-budgets JSON (--pilot | --full --pilot-receipt DIR) | --dry-run [pilot|full] | --abort OUTPUT'
if [[ "${1:-}" == --dry-run ]]; then
  # Static parse/preview only: do not expand the live runner or source preflight.
  # Even shell command substitution can have side effects, so no "trace" run.
  [[ $# == 1 || ( $# == 2 && ( "$2" == pilot || "$2" == full ) ) ]] || {
    echo "$usage" >&2; exit 2;
  }
  repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
  printf 'STATIC DRY RUN: %s; no benchmark, setup, sudo, or file writes.\n' "${2:-both branches}"
  printf 'Commands below are source templates, not expanded runtime commands.\n'
  printf 'Conditional branches, loop counts, CPU IDs, budgets and paths resolve only on Linux.\n'
  for file in scripts/t9-run-local-linux.sh scripts/setup-linux-bench-host.sh \
              scripts/bench-host-preflight.sh scripts/t9-stage-disk.sh; do
    printf '\n### %s (syntax checked, commands not executed)\n' "$file"
    bash -nv "$repo/$file" 2>&1 || exit 2
  done
  printf '\n### scripts/t9-gateway-bench.py (invoked by the runner; not executed)\n'
  sed -n '1,240p' "$repo/scripts/t9-gateway-bench.py"
  exit 0
fi
if [[ "${1:-}" == --abort ]]; then
  [[ $# == 2 && -r "$2/.runner.pid" ]] || { echo "$usage" >&2; exit 2; }
  touch -- "$2/.abort-requested"
  pid=$(<"$2/.runner.pid")
  [[ "$pid" =~ ^[0-9]+$ ]] || { echo 'Invalid runner PID.' >&2; exit 2; }
  ps -p "$pid" -o args= | grep -Fq 't9-run-local-linux.sh' || {
    echo 'PID does not belong to the local T9 runner; abort flag retained, no signal sent.' >&2; exit 2;
  }
  kill -TERM "$pid"
  echo "Abort requested for runner PID $pid; retain output directory $2."
  exit 0
fi
(( $# >= 6 )) || { echo "$usage" >&2; exit 2; }
out=$1; shift
mode=; max_hours=; budgets=; pilot_receipt=
while (( $# )); do
  case "$1" in
    --pilot) mode=pilot ;;
    --full) mode=full ;;
    --max-hours|--stage-budgets|--pilot-receipt)
      key=$1; shift; (( $# )) || { echo "Missing $key" >&2; exit 2; }
      case "$key" in
        --max-hours) max_hours=$1 ;;
        --stage-budgets) budgets=$1 ;;
        --pilot-receipt) pilot_receipt=$1 ;;
      esac ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done
[[ "$(uname -s)" == Linux && -n "$mode" && -n "$max_hours" && -f "$budgets" ]] || {
  echo "$usage" >&2; exit 2;
}
[[ "$mode" != full || -f "$pilot_receipt/pilot-estimate.json" ]] || {
  echo 'Full run requires a completed pilot receipt.' >&2; exit 2;
}
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
budgets=$(realpath -- "$budgets")
[[ -d "$out" && -z "$(find "$out" -mindepth 1 -maxdepth 1 -print -quit)" ]] || {
  echo 'Output must be an existing empty directory outside the checkout.' >&2; exit 2;
}
out=$(cd -- "$out" && pwd)
[[ "$out" != "$repo" && "$out" != "$repo/"* ]] || { echo 'Output must be outside the checkout.' >&2; exit 2; }
deadline=$(python3 - "$max_hours" <<'PY'
from decimal import Decimal, InvalidOperation
import sys, time
try: hours = Decimal(sys.argv[1])
except InvalidOperation: raise SystemExit('Invalid --max-hours')
if not hours.is_finite() or hours <= 0: raise SystemExit('Invalid --max-hours')
print(int(time.time() + float(hours) * 3600))
PY
)
stages=(prepare aa-1 aa-2 pilot-summary)
if [[ "$mode" == full ]]; then stages=(prepare aa-1 aa-2 noise w2 sweep profile); fi
sum_minutes=0
for stage in "${stages[@]}"; do
  minutes=$(jq -er --arg s "$stage" '.[$s] | select(type=="number" and .>0 and .==floor)' "$budgets") || {
    echo "Missing positive whole-minute budget for $stage" >&2; exit 2;
  }
  sum_minutes=$((sum_minutes + minutes))
done
(( sum_minutes * 60 <= deadline - $(date +%s) )) || {
  echo 'Allocated stage budgets exceed --max-hours; no run started.' >&2; exit 2;
}
[[ -z "$(git -C "$repo" status --porcelain --untracked-files=all)" ]] || {
  echo 'A clean checkout of a committed bundle is required.' >&2; exit 2;
}
sha=$(git -C "$repo" rev-parse HEAD)
protocol=$(git -C "$repo" rev-parse prereg-2026-10-14)
if [[ "$mode" == full ]]; then
  python3 - "$pilot_receipt/pilot-estimate.json" "$sha" "$protocol" <<'PY'
import json, sys
p=json.load(open(sys.argv[1]))
if p.get('source_sha') != sys.argv[2] or p.get('protocol_sha') != sys.argv[3] or p.get('status') != 'complete':
    raise SystemExit('Pilot receipt does not match source/protocol or is incomplete')
PY
fi
mkdir -p "$out/stages"
printf 'No deviations recorded. Add dated environment-only changes here; do not patch measurement code.\n' >"$out/deviations.md"
echo "$$" >"$out/.runner.pid"
redis_pid=; child_pgid=; current_stage=; stage_deadline=0
governor_file="$out/governors-before.tsv"
for file in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
  [[ -r "$file" ]] && printf '%s\t%s\n' "$file" "$(<"$file")" >>"$governor_file"
done
cleanup() {
  code=$?
  trap - EXIT INT TERM
  if [[ -n "$child_pgid" ]]; then kill -TERM -- "-$child_pgid" 2>/dev/null || true; fi
  if [[ -n "$redis_pid" ]]; then kill "$redis_pid" 2>/dev/null || true; wait "$redis_pid" 2>/dev/null || true; fi
  if [[ -s "$governor_file" ]]; then
    while IFS=$'\t' read -r file value; do
      [[ -e "$file" ]] || continue
      [[ "$(<"$file")" == "$value" ]] && continue
      if ! printf '%s\n' "$value" | sudo -n tee "$file" >/dev/null; then
        echo "RESTORE FAILED: $file; human must restore from governors-before.tsv" >>"$out/deviations.md"
        code=2
      fi
    done <"$governor_file"
  fi
  for name in aa-noise-summary.json redis-sweep-summary.json profile-summary.json; do
    if [[ -f "$out/$name" && ! -L "$out/$name" && -n "${stage_dir:-}" ]]; then
      mv -- "$out/$name" "$stage_dir/$name"
      ln -s "stages/$current_stage/$name" "$out/$name"
    fi
  done
  printf 'exit_code=%s\nfinished_utc=%s\nlast_stage=%s\n' "$code" "$(date -u +%FT%TZ)" "$current_stage" >"$out/final-status.txt"
  if (( code != 0 )); then printf 'Stage %s stopped with exit %s; no retry or code change is authorized.\n' "$current_stage" "$code" >>"$out/deviations.md"; fi
  python3 - "$out" <<'PY'
import hashlib, pathlib, sys
root=pathlib.Path(sys.argv[1])
with (root/'SHA256SUMS').open('w') as sink:
    for path in sorted(root.rglob('*')):
        if not path.is_file() or path.is_symlink() or path.name == 'SHA256SUMS': continue
        sink.write(f'{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.relative_to(root)}\n')
PY
  archive="$out.tar.gz"
  if [[ ! -e "$archive" ]]; then
    tar -C "$(dirname "$out")" -czf "$archive" "$(basename "$out")"
    sha256sum "$archive" >"$archive.sha256"
    echo "Return archive: $archive (SHA-256: $archive.sha256)"
  else
    echo "Archive target exists; not overwriting: $archive" >&2
    code=2
  fi
  rm -f -- "$out/.runner.pid"
  exit "$code"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
stage_dir=
begin_stage() {
  current_stage=$1
  [[ ! -e "$out/.abort-requested" ]] || { echo 'Abort requested.' >&2; exit 130; }
  minutes=$(jq -er --arg s "$current_stage" '.[$s]' "$budgets")
  now=$(date +%s)
  (( now + minutes * 60 <= deadline )) || { echo "Stage $current_stage cannot fit within --max-hours." >&2; exit 2; }
  stage_dir="$out/stages/$current_stage"
  mkdir -p "$stage_dir"
  bash "$repo/scripts/t9-stage-disk.sh" "$current_stage" "$repo" "$out" >"$stage_dir/disk-check.txt"
  stage_deadline=$((now + minutes * 60))
  printf 'stage=%s\nstarted_utc=%s\nallocated_minutes=%s\n' "$current_stage" "$(date -u +%FT%TZ)" "$minutes" >"$stage_dir/stage-status.txt"
  echo "Starting $current_stage with ${minutes}m allocation"
}
run_logged() {
  local log=$1; shift
  local remaining=$((stage_deadline - $(date +%s)))
  (( remaining > 0 )) || { echo "Stage $current_stage exhausted." >&2; exit 124; }
  setsid timeout --signal=TERM --kill-after=10s "${remaining}s" "$@" >"$log" 2>&1 &
  child_pgid=$!
  local status=0
  wait "$child_pgid" || status=$?
  child_pgid=
  (( status == 0 )) || { echo "Stage $current_stage command failed ($status); see $log" >&2; exit "$status"; }
}
finish_stage() {
  printf 'finished_utc=%s\nstatus=complete\n' "$(date -u +%FT%TZ)" >>"$stage_dir/stage-status.txt"
  echo "Completed $current_stage; raw files retained in $stage_dir"
}
link_root() { ln -s "stages/$current_stage/$1" "$out/$1"; }
attach_platform() {
  jq --slurpfile platform "$out/platform.json" '.platform=$platform[0]' "$1" >"$1.with-platform"
  mv "$1.with-platform" "$1"
}
host_state() {
  local dest=$1
  {
    date -u +%FT%TZ; uname -a; lscpu; cat /proc/cmdline
    grep -Ei 'microcode|model name' /proc/cpuinfo | head -12 || true
    cat /etc/os-release; cat /proc/sys/kernel/io_uring_disabled
    free -h; lsblk -o NAME,TYPE,SIZE,ROTA,MODEL; df -h "$repo" "$out"
    for f in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor /sys/devices/system/cpu/intel_pstate/no_turbo /sys/devices/system/cpu/cpufreq/boost; do
      [[ -r "$f" ]] && printf '%s=%s\n' "$f" "$(<"$f")"
    done
    command -v sensors >/dev/null && sensors || true
  } >"$dest"
}
cd "$repo"
prepare_started=$(date +%s)
begin_stage prepare
host_state "$stage_dir/host-before.txt"
# The friend must review and approve governor changes and sudo before this run.
source "$repo/scripts/bench-host-preflight.sh" >"$stage_dir/preflight.txt"
source "$HOME/.cargo/env"
export CARGO_PROFILE_RELEASE_DEBUG=1 RUSTFLAGS='-C force-frame-pointers=yes'
python3 - "$out/platform.json" "$sha" "$protocol" <<'PY'
import hashlib, json, os, platform, subprocess, sys
def cmd(*args): return subprocess.check_output(args, text=True).strip()
d={'schema_version':1,'provider':'friend-bare-metal-linux','tenancy':'bare-metal',
   'source_sha':sys.argv[2],'git_sha':sys.argv[2],'protocol_sha':sys.argv[3],
   'pre_registration_sha':sys.argv[3],'prereg_tag':'prereg-2026-10-14',
   'kernel':platform.release(),'architecture':platform.machine(),
   'hostname':platform.node(),
   'machine_id_sha256':hashlib.sha256(open('/etc/machine-id','rb').read().strip()).hexdigest(),
   'cpu_model':cmd('lscpu','-J'),'io_uring_disabled':open('/proc/sys/kernel/io_uring_disabled').read().strip(),
   'governor':os.environ['T9_GOVERNOR_STATUS'],'perf_events':os.environ['T9_PERF_EVENTS'].split(','),
   'cpus':{k:os.environ[k] for k in ('T9_REDIS_CPU','T9_DRIVER_CPU','T9_LOAD_CPU','T9_UPSTREAM_CPU')},
   'condition_label':'friend bare-metal Linux; independent host; no cloud VM'}
open(sys.argv[1],'w').write(json.dumps(d,indent=2)+'\n')
PY
if [[ "$mode" == full ]]; then
  python3 - "$pilot_receipt/pilot-estimate.json" "$out/platform.json" <<'PY'
import json, sys
p=json.load(open(sys.argv[1])); n=json.load(open(sys.argv[2]))
if p.get('machine_id_sha256') != n.get('machine_id_sha256') or p.get('architecture') != n.get('architecture'):
    raise SystemExit('Pilot host does not match full-run host')
PY
fi
run_logged "$stage_dir/linux-forced-shard.log" cargo test --locked -p sqring-shard --no-default-features --features io-uring-runtime
run_logged "$stage_dir/linux-forced-persist.log" cargo test --locked -p sqring-persist --no-default-features --features io-uring-runtime
run_logged "$stage_dir/npm-install.log" npm ci --prefix "$repo/tests/fixtures/mcp-everything" --no-audit --no-fund
upstream="$repo/tests/fixtures/mcp-everything/node_modules/@modelcontextprotocol/server-everything/dist/index.js"
[[ -f "$upstream" ]] || { echo 'Pinned Everything entry missing.' >&2; exit 2; }
export T9_UPSTREAM_JSON
T9_UPSTREAM_JSON=$(jq -cn --arg path "$upstream" '["node",$path]')
run_logged "$stage_dir/build-server.log" cargo build --locked --release -p iouring-mcp-redis --bin iouring-mcp-redis
run_logged "$stage_dir/build-bench.log" cargo build --locked --release -p sqring-bench --bin goal11-benchmark --bin t9-redis-sweep --bin t9-hdr-summary
sha256sum "$upstream" tests/fixtures/mcp-everything/package-lock.json Cargo.lock \
  target/release/iouring-mcp-redis target/release/goal11-benchmark target/release/t9-redis-sweep \
  >"$stage_dir/input-sha256.txt"
if redis-cli -h 127.0.0.1 -p 6399 ping >/dev/null 2>&1 || pgrep -x redis-server >/dev/null; then
  echo 'Existing Redis or port 6399 occupied; refusing to interfere.' >&2; exit 2
fi
taskset -c "$T9_REDIS_CPU" redis-server --bind 127.0.0.1 --port 6399 --save '' --appendonly no --protected-mode yes \
  --daemonize no >"$stage_dir/redis.log" 2>&1 &
redis_pid=$!
for _ in $(seq 1 50); do redis-cli -h 127.0.0.1 -p 6399 ping >/dev/null 2>&1 && break; sleep 0.1; done
redis-cli -h 127.0.0.1 -p 6399 ping | grep -qx PONG
run_logged "$stage_dir/forced-io_uring-smoke.log" taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
  127.0.0.1:6399 1 1 io-first "$stage_dir/forced-io_uring-smoke.json" io
attach_platform "$stage_dir/forced-io_uring-smoke.json"
finish_stage
prepare_elapsed=$(( $(date +%s) - prepare_started ))
trials=10; measured=300000
if [[ "$mode" == pilot ]]; then trials=3; measured=20000; fi
aa_started=$(date +%s)
for index in 1 2; do
  begin_stage "aa-$index"
  mkdir "$stage_dir/gateway-aa-$index"
  link_root "gateway-aa-$index"
  run_logged "$stage_dir/gateway-aa-$index/client.log" taskset -c "$T9_LOAD_CPU" python3 scripts/t9-gateway-bench.py \
    --out "$stage_dir/gateway-aa-$index" --upstream-json "$T9_UPSTREAM_JSON" \
    --gateway "$repo/target/release/iouring-mcp-redis" --upstream-cpu "$T9_UPSTREAM_CPU" \
    --driver-cpu "$T9_DRIVER_CPU" --platform-json "$out/platform.json" \
    --run-index "$index" --trials "$trials" --warmup 1000 --measured "$measured"
  for csv in "$stage_dir/gateway-aa-$index"/*.csv; do
    run_logged "${csv%.csv}.hdr.log" target/release/t9-hdr-summary "$csv" "${csv%.csv}.hdr.json"
    attach_platform "${csv%.csv}.hdr.json"
  done
  if [[ "$mode" == full ]]; then
    run_logged "$stage_dir/redis-aa-$index.log" taskset -c "$T9_DRIVER_CPU" target/release/goal11-benchmark \
      redis 127.0.0.1:6399 "$stage_dir/redis-aa-$index.json"
    attach_platform "$stage_dir/redis-aa-$index.json"
    link_root "redis-aa-$index.json"
  fi
  finish_stage
done
aa_elapsed=$(( $(date +%s) - aa_started ))
if [[ "$mode" == pilot ]]; then
  begin_stage pilot-summary
  pilot_redis_started=$(date +%s)
  run_logged "$stage_dir/pilot-redis-aa.log" taskset -c "$T9_DRIVER_CPU" target/release/goal11-benchmark \
    redis 127.0.0.1:6399 "$stage_dir/pilot-redis-aa.json"
  pilot_redis_elapsed=$(( $(date +%s) - pilot_redis_started ))
  pilot_sweep_started=$(date +%s)
  for n in 1 16 64 256; do
    ops=$(( (20000+n-1)/n ))
    run_logged "$stage_dir/pilot-sweep-$n.log" taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
      127.0.0.1:6399 "$n" "$ops" io-first "$stage_dir/pilot-sweep-$n.json"
  done
  pilot_sweep_elapsed=$(( $(date +%s) - pilot_sweep_started ))
  pilot_profile_started=$(date +%s)
  for driver in io epoll; do
    run_logged "$stage_dir/pilot-strace-$driver.log" strace -f -c -o "$stage_dir/pilot-strace-$driver.txt" \
      taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
      127.0.0.1:6399 1 1000 io-first "$stage_dir/pilot-profile-$driver.json" "$driver"
    if [[ -n "$T9_PERF_EVENTS" ]]; then
      run_logged "$stage_dir/pilot-perf-$driver.log" perf stat -e "$T9_PERF_EVENTS" -o "$stage_dir/pilot-perf-$driver.txt" -- \
        taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
        127.0.0.1:6399 1 1000 io-first "$stage_dir/pilot-perf-$driver.json" "$driver"
    fi
  done
  if [[ -n "$T9_PERF_EVENTS" ]]; then
    pilot_flame_event=cycles
    [[ ",$T9_PERF_EVENTS," == *,cycles,* ]] || pilot_flame_event=cpu-clock
    pilot_wrapper=$(jq -cn --arg path "$stage_dir/pilot-gateway-flamegraph.svg" --arg event "$pilot_flame_event" \
      '["flamegraph","--output",$path,"--event",$event,"--"]')
    mkdir "$stage_dir/pilot-gateway-profile"
    run_logged "$stage_dir/pilot-gateway-profile.log" taskset -c "$T9_LOAD_CPU" python3 scripts/t9-gateway-bench.py \
      --out "$stage_dir/pilot-gateway-profile" --upstream-json "$T9_UPSTREAM_JSON" \
      --gateway "$repo/target/release/iouring-mcp-redis" --upstream-cpu "$T9_UPSTREAM_CPU" \
      --driver-cpu "$T9_DRIVER_CPU" --gateway-wrapper-json "$pilot_wrapper" --arm gateway \
      --run-index 1 --platform-json "$out/platform.json" --trials 1 --warmup 1000 --measured 1000
  fi
  pilot_profile_elapsed=$(( $(date +%s) - pilot_profile_started ))
  python3 - "$out" "$aa_elapsed" "$sha" "$protocol" "$prepare_elapsed" "$pilot_redis_elapsed" \
    "$pilot_sweep_elapsed" "$pilot_profile_elapsed" "$max_hours" <<'PY' >"$stage_dir/pilot-estimate.json"
import json, pathlib, sys
root=pathlib.Path(sys.argv[1]); p=json.loads((root/'platform.json').read_text())
elapsed=float(sys.argv[2]); projected=elapsed*50/3600
components={'prepare_seconds':int(sys.argv[5]),'gateway_aa_and_w2_extrapolated_seconds':elapsed*75,
 'redis_aa_extrapolated_seconds':int(sys.argv[6])*2,
 'sweep_extrapolated_seconds':int(sys.argv[7])*15,
 'profile_extrapolated_seconds':int(sys.argv[8])*10}
total_hours=sum(components.values())/3600
print(json.dumps({'status':'complete' if total_hours<=float(sys.argv[9]) else 'projected_limit_exceeded',
 'source_sha':sys.argv[3],'protocol_sha':sys.argv[4],
 'machine_id_sha256':p['machine_id_sha256'],'architecture':p['architecture'],'pilot_gateway_aa_seconds':elapsed,
 'projected_full_gateway_aa_hours':projected,
 'projected_separate_w2_hours':projected/2,
 'projected_gateway_aa_plus_w2_hours':projected*1.5,
 'projected_total_hours':total_hours,'projected_components_seconds':components,
 'projection_scope':'linear planning extrapolation from this host; not a guaranteed upper bound or benchmark evidence',
 'pilot_only':True},indent=2))
PY
  link_root pilot-estimate.json
  jq -e '.status == "complete"' "$stage_dir/pilot-estimate.json" >/dev/null || {
    echo "Pilot projects more than --max-hours; full run forbidden." >&2; exit 2;
  }
  finish_stage
  echo "Pilot finished. Review $out/pilot-estimate.json and set full stage budgets; no confirmatory result yet."
  exit 0
fi
begin_stage noise
run_logged "$stage_dir/noise.log" python3 scripts/t9-noise-check.py "$out"
mv "$out/aa-noise-summary.json" "$stage_dir/aa-noise-summary.json"
link_root aa-noise-summary.json
finish_stage
begin_stage w2
mkdir "$stage_dir/w2"
link_root w2
run_logged "$stage_dir/w2/client.log" taskset -c "$T9_LOAD_CPU" python3 scripts/t9-gateway-bench.py \
  --out "$stage_dir/w2" --upstream-json "$T9_UPSTREAM_JSON" \
  --gateway "$repo/target/release/iouring-mcp-redis" --upstream-cpu "$T9_UPSTREAM_CPU" \
  --driver-cpu "$T9_DRIVER_CPU" --platform-json "$out/platform.json" \
  --run-index 3 --trials 10 --warmup 1000 --measured 300000
for csv in "$stage_dir/w2"/*.csv; do
  run_logged "${csv%.csv}.hdr.log" target/release/t9-hdr-summary "$csv" "${csv%.csv}.hdr.json"
  attach_platform "${csv%.csv}.hdr.json"
done
finish_stage
begin_stage sweep
for n in 1 16 64 256; do
  ops=$(( (300000+n-1)/n ))
  if (( n == 1 || n == 64 )); then order=io-first; else order=epoll-first; fi
  run_logged "$stage_dir/redis-sweep-$n.log" taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
    127.0.0.1:6399 "$n" "$ops" "$order" "$stage_dir/redis-sweep-$n.json"
  attach_platform "$stage_dir/redis-sweep-$n.json"
  link_root "redis-sweep-$n.json"
done
run_logged "$stage_dir/sweep-summary.log" python3 scripts/t9-sweep-report.py "$out"
mv "$out/redis-sweep-summary.json" "$stage_dir/redis-sweep-summary.json"
link_root redis-sweep-summary.json
finish_stage
begin_stage profile
for driver in io epoll; do
  run_logged "$stage_dir/strace-$driver.log" strace -f -c -o "$stage_dir/strace-$driver.txt" \
    taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
    127.0.0.1:6399 1 10000 io-first "$stage_dir/profile-strace-$driver.json" "$driver"
  attach_platform "$stage_dir/profile-strace-$driver.json"
  for name in "strace-$driver.txt" "profile-strace-$driver.json"; do link_root "$name"; done
  if [[ -n "$T9_PERF_EVENTS" ]]; then
    run_logged "$stage_dir/perf-$driver.log" perf stat -e "$T9_PERF_EVENTS" -o "$stage_dir/perf-$driver.txt" -- \
      taskset -c "$T9_DRIVER_CPU" target/release/t9-redis-sweep \
      127.0.0.1:6399 1 10000 io-first "$stage_dir/profile-perf-$driver.json" "$driver"
    attach_platform "$stage_dir/profile-perf-$driver.json"
    for name in "perf-$driver.txt" "profile-perf-$driver.json"; do link_root "$name"; done
  else
    echo 'No perf events available; strace retained.' >"$stage_dir/perf-$driver.log"
  fi
done
run_logged "$stage_dir/profile-summary.log" python3 scripts/t9-profile-summary.py "$out"
mv "$out/profile-summary.json" "$stage_dir/profile-summary.json"
link_root profile-summary.json
flame_event=cycles
[[ ",$T9_PERF_EVENTS," == *,cycles,* ]] || flame_event=cpu-clock
wrapper=$(jq -cn --arg path "$stage_dir/gateway-flamegraph.svg" --arg event "$flame_event" \
  '["flamegraph","--output",$path,"--event",$event,"--"]')
mkdir "$stage_dir/gateway-profile"
if [[ -n "$T9_PERF_EVENTS" ]]; then
  run_logged "$stage_dir/gateway-profile.log" taskset -c "$T9_LOAD_CPU" python3 scripts/t9-gateway-bench.py \
    --out "$stage_dir/gateway-profile" --upstream-json "$T9_UPSTREAM_JSON" \
    --gateway "$repo/target/release/iouring-mcp-redis" --upstream-cpu "$T9_UPSTREAM_CPU" \
    --driver-cpu "$T9_DRIVER_CPU" --gateway-wrapper-json "$wrapper" --arm gateway \
    --run-index 1 --platform-json "$out/platform.json" --trials 1 --warmup 1000 --measured 10000
else
  printf 'No usable perf software event; flamegraph unavailable, not zero.\n' >"$stage_dir/gateway-profile.log"
fi
finish_stage
host_state "$out/host-after.txt"
echo "Raw Linux outputs complete in $out. Final archive is created during cleanup."
