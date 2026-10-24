#!/usr/bin/env bash
# Exploratory macOS W2 path. It does not qualify or emulate the Linux/io_uring gate.
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
usage='usage: w2-run-macos.sh EXTERNAL_OUTPUT --pilot | EXTERNAL_OUTPUT --full --pilot-receipt DIR --protocol-commit SHA --attempt 2|3 --environment-confirmed [--state-file EXTERNAL_JSON]'
[[ $# -ge 2 ]] || { echo "$usage" >&2; exit 2; }
out=$1; shift
mode=
pilot_receipt=
attempt=
expected_protocol_commit=
environment_confirmed=false
state_file="$HOME/SQRing-private-evidence/w2-macos-host-state.json"
while (($#)); do
  case "$1" in
    --pilot) mode=pilot ;;
    --full) mode=full ;;
    --environment-confirmed) environment_confirmed=true ;;
    --attempt|--state-file|--pilot-receipt|--protocol-commit)
      option=$1
      shift; (($#)) || { echo 'Missing pilot receipt directory.' >&2; exit 2; }
      case "$option" in
        --attempt) attempt=$1 ;;
        --state-file) state_file=$1 ;;
        --pilot-receipt) pilot_receipt=$1 ;;
        --protocol-commit) expected_protocol_commit=$1 ;;
      esac ;;
    *) echo "$usage" >&2; exit 2 ;;
  esac
  shift
done
[[ "$(uname -s)" == Darwin ]] || { echo 'This exploratory adapter is macOS-only.' >&2; exit 2; }
[[ "$mode" == pilot && -z "$pilot_receipt" || "$mode" == full && -n "$pilot_receipt" ]] || {
  echo "$usage" >&2; exit 2;
}
[[ -d "$out" && -z "$(find "$out" -mindepth 1 -maxdepth 1 -print -quit)" ]] || {
  echo 'OUTPUT_DIR must already exist and be empty.' >&2; exit 2;
}
for tool in cargo node npm python3 jq shasum; do
  command -v "$tool" >/dev/null || { echo "Missing required command: $tool" >&2; exit 2; }
done
[[ -f "$repo/tests/fixtures/mcp-everything/package-lock.json" ]] || {
  echo 'Pinned Everything lockfile is missing.' >&2; exit 2;
}

out=$(cd -- "$out" && pwd)
if [[ "$mode" == pilot && -f "$state_file" ]]; then
  echo 'A pilot receipt already precedes this host attempt registry; further pilots are blocked.' >&2
  exit 2
fi
python3 - "$out" "$repo" <<'PY'
from pathlib import Path
import sys
out, repo=map(lambda x:Path(x).resolve(),sys.argv[1:])
if out==repo or repo in out.parents:
    raise SystemExit('Raw output must be outside the checkout')
PY
if [[ "$mode" == full ]]; then
  [[ "$environment_confirmed" == true && ( "$attempt" == 2 || "$attempt" == 3 ) ]] || {
    echo 'Require confirmed preparation and next bounded attempt (2 or 3).' >&2; exit 2;
  }
  git -C "$repo" diff --quiet HEAD -- docs/preregistration.md || {
    echo 'Pre-registration amendment must be reviewed and committed before measurement.' >&2; exit 2;
  }
  actual_protocol_commit=$(git -C "$repo" log -1 --format=%H -- docs/preregistration.md)
  [[ -n "$expected_protocol_commit" && "$actual_protocol_commit" == "$expected_protocol_commit" ]] || {
    echo "Require exact approved --protocol-commit SHA; latest protocol commit is $actual_protocol_commit." >&2; exit 2;
  }
fi
bash "$repo/scripts/w2-macos-readiness.sh" --manifest "$out/readiness-initial.json" \
  >"$out/readiness-initial.log" || { cat "$out/readiness-initial.log" >&2; exit 2; }
source_sha=$(git -C "$repo" rev-parse HEAD)
protocol_sha=$(git -C "$repo" log -1 --format=%H -- docs/preregistration.md)
protocol_tag=prereg-2026-10-14
fixture_lock_sha=$(shasum -a 256 "$repo/tests/fixtures/mcp-everything/package-lock.json" | awk '{print $1}')
bench_sha=$(shasum -a 256 "$repo/scripts/t9-gateway-bench.py" | awk '{print $1}')

if [[ "$mode" == full ]]; then
  [[ -f "$pilot_receipt/pilot-estimate.json" && -f "$pilot_receipt/platform.json" ]] || {
    echo 'Full run requires a completed Mac pilot and its manifest.' >&2; exit 2;
  }
  python3 - "$pilot_receipt/platform.json" "$source_sha" "$protocol_sha" "$fixture_lock_sha" "$bench_sha" <<'PY'
import json, sys
platform = json.load(open(sys.argv[1]))
for key, expected in (("fixture_lock_sha256", sys.argv[4]),
                      ("benchmark_client_sha256", sys.argv[5])):
    if platform.get(key) != expected:
        raise SystemExit(f"Pilot receipt {key} mismatch: expected same source/protocol/fixture")
PY
  for key in source_sha protocol_sha; do
    pilot_revision=$(jq -er --arg key "$key" '.[$key]' "$pilot_receipt/platform.json")
    git -C "$repo" merge-base --is-ancestor "$pilot_revision" HEAD || {
      echo "Pilot $key is not an ancestor of the recorded source." >&2; exit 2;
    }
  done
  # Three extra discarded pairs add 1.8M calls to the existing 18M-call plan.
  jq -e '(.pilot_projection_hours * 1.1) <= 12' "$pilot_receipt/pilot-estimate.json" >/dev/null || {
    echo 'Pilot projection exceeds the 12-hour local run ceiling; refusing full run.' >&2; exit 2;
  }
fi

echo 'Building release gateway from the recorded worktree...'
cargo build --locked --release -p iouring-mcp-redis --bin iouring-mcp-redis \
  >"$out/cargo-build.log" 2>&1 || { tail -80 "$out/cargo-build.log" >&2; exit 1; }
cargo build --locked --release -p sqring-bench --bin t9-hdr-summary \
  >"$out/hdr-build.log" 2>&1 || { tail -80 "$out/hdr-build.log" >&2; exit 1; }
if [[ "$mode" == full ]]; then
  [[ "$(shasum -a 256 "$repo/target/release/iouring-mcp-redis" | awk '{print $1}')" == \
      "$(jq -r .gateway_sha256 "$pilot_receipt/platform.json")" ]] || {
    echo 'Gateway binary differs from pilot; stop and review before measurement.' >&2; exit 2;
  }
fi
npm ci --prefix "$repo/tests/fixtures/mcp-everything" --no-audit --no-fund \
  >"$out/npm-install.log" 2>&1 || { tail -80 "$out/npm-install.log" >&2; exit 1; }
upstream_entry="$repo/tests/fixtures/mcp-everything/node_modules/@modelcontextprotocol/server-everything/dist/index.js"
[[ -f "$upstream_entry" ]] || { echo 'Pinned upstream entry point missing.' >&2; exit 2; }
upstream_version=$(node -p "require('$repo/tests/fixtures/mcp-everything/node_modules/@modelcontextprotocol/server-everything/package.json').version")
[[ "$upstream_version" == 2026.7.4 ]] || { echo "Unexpected Everything version: $upstream_version" >&2; exit 2; }

python3 - "$out/platform.json" "$repo" "$source_sha" "$protocol_sha" "$protocol_tag" \
  "$fixture_lock_sha" "$bench_sha" "$upstream_entry" "$upstream_version" <<'PY'
import hashlib, json, os, pathlib, platform, subprocess, sys, time
path, repo, source_sha, protocol_sha, protocol_tag, lock_sha, bench_sha, entry, upstream_version = sys.argv[1:]
def command(*argv):
    try: return subprocess.check_output(argv, text=True, stderr=subprocess.STDOUT).strip()
    except Exception as e: return f"unavailable: {e}"
try:
    mem_bytes = int(command("sysctl", "-n", "hw.memsize"))
except ValueError:
    mem_bytes = None
power = command("pmset", "-g", "batt")
low_power = command("pmset", "-g", "custom")
try:
    load = os.getloadavg()
except AttributeError:
    load = None
manifest = {
 "schema_version": 1,
 "scope": "exploratory W2 macOS legacy-runtime result; does not score Linux gate",
 "provider": "local laptop", "host_label": "macOS local laptop, shared OS workload",
 "os": command("sw_vers", "-productVersion"), "kernel": platform.release(),
 "architecture": platform.machine(), "cpu_model": command("sysctl", "-n", "machdep.cpu.brand_string"),
 "logical_cpus": os.cpu_count(), "memory_bytes": mem_bytes, "affinity_mode": "none",
 "cpu_pinning": False, "low_power_mode_probe": low_power,
 "power_source_probe": power, "load_average_at_start": load,
 "recorded_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
 "source_sha": source_sha, "protocol_sha": protocol_sha, "protocol_commit": protocol_sha,
 "protocol_tag": protocol_tag or None,
 "source_worktree_dirty": bool(command("git", "-C", repo, "status", "--porcelain")),
 "benchmark_client_sha256": bench_sha, "fixture_lock_sha256": lock_sha,
 "upstream_entry_sha256": hashlib.sha256(pathlib.Path(entry).read_bytes()).hexdigest(),
 "everything_version": upstream_version,
 "gateway_sha256": hashlib.sha256(pathlib.Path(repo, "target/release/iouring-mcp-redis").read_bytes()).hexdigest(),
 "condition": {"tool":"echo", "payload_ascii_chars":256, "cache":"disabled",
              "outstanding_requests":1, "warmup_per_arm":1000,
              "affinity":"none; platform cannot provide Linux taskset affinity"}}
pathlib.Path(path).write_text(json.dumps(manifest, indent=2)+"\n")
PY
if [[ "$mode" == full ]]; then
  python3 - "$out/platform.json" "$pilot_receipt/pilot-estimate.json" <<'PY'
import json, pathlib, sys
path=pathlib.Path(sys.argv[1]); doc=json.loads(path.read_text())
pilot=json.loads(pathlib.Path(sys.argv[2]).read_text())
doc["condition"]["discarded_full_warmup"]={
    "per_stage": "one trial per arm before each A/A repetition and before W2",
    "order": ["direct", "gateway"], "warmup_per_arm":1000,
    "calls_per_arm":300000, "included_in_analysis":False,
    "outputs":"discarded-warmup/", "fresh_child_per_arm_trial":True}
doc["scheduling_projection"]={
    "original_pilot_projection_hours":pilot["pilot_projection_hours"],
    "with_discarded_warmup_hours":pilot["pilot_projection_hours"]*1.1,
    "scope":"linear scheduling estimate only; not a new measurement"}
path.write_text(json.dumps(doc,indent=2)+"\n")
print(json.dumps(doc["scheduling_projection"],indent=2))
PY
fi
bash "$repo/scripts/w2-macos-readiness.sh" --manifest "$out/platform.json" \
  >"$out/readiness-before-measurement.log" || { cat "$out/readiness-before-measurement.log" >&2; exit 2; }

run_pairset() {
  local folder=$1 index=$2 trials=$3 measured=$4
  mkdir -p "$folder"
  python3 "$repo/scripts/t9-gateway-bench.py" --out "$folder" \
    --upstream-json "$(jq -cn --arg entry "$upstream_entry" '["node",$entry]')" \
    --gateway "$repo/target/release/iouring-mcp-redis" \
    --upstream-cpu unpinned --driver-cpu unpinned --affinity-mode none \
    --platform-json "$out/platform.json" --run-index "$index" \
    --trials "$trials" --warmup 1000 --measured "$measured" \
    >"$folder/client.log" 2>&1 || { tail -80 "$folder/client.log" >&2; return 1; }
  for csv in "$folder"/*.csv; do
    "$repo/target/release/t9-hdr-summary" "$csv" "${csv%.csv}.hdr.json"
  done
  (cd "$folder" && shasum -a 256 *.csv *.stderr *.json >SHA256SUMS)
}

run_warmed_pairset() {
  local stage=$1 index=$2
  echo "Discarded full-length warm-up pair before $stage (excluded from analysis)."
  run_pairset "$out/discarded-warmup/$stage" "$index" 1 300000
  run_pairset "$out/$stage" "$index" 10 300000
}

write_root_checksums() {
  (cd "$out" && find . -type f ! -path './SHA256SUMS' -print | LC_ALL=C sort \
    | while IFS= read -r file; do shasum -a 256 "$file"; done) >"$out/SHA256SUMS"
}

attempt_started=false
caffeinate_pid=
cleanup() {
  local rc=$?
  trap - EXIT
  if [[ -n "$caffeinate_pid" ]]; then kill "$caffeinate_pid" 2>/dev/null || true; fi
  if [[ "$attempt_started" == true ]]; then
    if ((rc)); then python3 "$repo/scripts/w2-macos-attempts.py" interrupt --state "$state_file" --attempt "$attempt"; fi
    cp "$state_file" "$out/attempts-manifest.json"
  fi
  write_root_checksums
  exit "$rc"
}
trap cleanup EXIT
caffeinate -dimsu &
caffeinate_pid=$!

if [[ "$mode" == pilot ]]; then
  echo 'PILOT: two A/A repetitions, 3 paired trials × 20,000 calls per arm; exploratory only.'
  started=$(date +%s)
  run_pairset "$out/gateway-aa-1" 1 3 20000
  run_pairset "$out/gateway-aa-2" 2 3 20000
  elapsed=$(( $(date +%s) - started ))
  python3 - "$out" "$elapsed" <<'PY'
import json, pathlib, sys
root=pathlib.Path(sys.argv[1]); seconds=int(sys.argv[2])
# Two full A/A runs plus one W2 run, divided by the two-run pilot sample count.
ratio=((2*10*300000)+(10*300000))/(2*3*20000)
projection=seconds*ratio
doc={"scope":"scheduling projection only; no full-run measurement",
     "pilot_aa_wall_seconds":seconds,"pilot_measured_calls":2*2*3*20000,
     "full_aa_measured_calls":2*2*10*300000,
     "full_w2_measured_calls":2*10*300000,
     "pilot_projection_hours":projection/3600,
     "projection_assumption":"linear by measured call count; fixed setup/launch time and system-load variation are not separated"}
(root/"pilot-estimate.json").write_text(json.dumps(doc,indent=2)+"\n")
print(json.dumps(doc,indent=2))
PY
  cp "$out/platform.json" "$out/pilot-platform.json"
  write_root_checksums
  echo "Pilot complete: $out. Review pilot-estimate.json and A/A trial summaries before --full."
  exit 0
fi

echo 'FULL exploratory condition: two registered-size A/A repetitions first.'
python3 "$repo/scripts/w2-macos-attempts.py" begin --state "$state_file" --attempt "$attempt" --evidence "$out"
attempt_started=true
run_warmed_pairset gateway-aa-1 1
run_warmed_pairset gateway-aa-2 2
python3 "$repo/scripts/w2-macos-noise-check.py" "$out" | tee "$out/aa-noise-check.json" || {
  python3 "$repo/scripts/w2-macos-attempts.py" noise-fail --state "$state_file" --attempt "$attempt"
  write_root_checksums
  echo 'Mac A/A CV gate failed; W2 stage not started. Preserve A/A outputs.' >&2; exit 3;
}
python3 "$repo/scripts/w2-macos-attempts.py" gate-pass --state "$state_file" --attempt "$attempt"
python3 "$repo/scripts/w2-macos-attempts.py" reserve-w2 --state "$state_file" --attempt "$attempt"
mkdir -p "$out/w2"
run_warmed_pairset w2 3
python3 "$repo/scripts/t9-w2-paired-summary.py" "$out" "$out/w2-paired-summary.json" \
  | tee "$out/w2-paired-summary.log"
python3 "$repo/scripts/w2-macos-attempts.py" complete --state "$state_file" --attempt "$attempt"
write_root_checksums
echo "Exploratory W2 complete: $out. Linux registered gate remains pending."
