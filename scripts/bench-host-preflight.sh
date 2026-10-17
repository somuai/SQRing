#!/usr/bin/env bash
# Sourceable: defines T9_REDIS_CPU, T9_DRIVER_CPU, T9_LOAD_CPU, T9_UPSTREAM_CPU.
set -euo pipefail
if [[ "$(uname -s)" != Linux ]]; then echo 'T9 requires Linux.' >&2; exit 2; fi
arch=$(uname -m)
case "$arch" in
  aarch64|x86_64) ;;
  *) echo "Unsupported architecture for T9: $arch" >&2; exit 2 ;;
esac
kernel=$(uname -r)
major=${kernel%%.*}; rest=${kernel#*.}; minor=${rest%%.*}
if (( major < 6 || (major == 6 && minor < 1) )); then
  echo "Kernel $kernel is older than 6.1." >&2; exit 2
fi
if [[ ! -r /proc/sys/kernel/io_uring_disabled ]] || [[ "$(cat /proc/sys/kernel/io_uring_disabled)" != 0 ]]; then
  echo 'io_uring is disabled or restricted; no fallback permitted.' >&2; exit 2
fi
if (( $(nproc) < 4 )); then echo 'At least four available CPUs are required.' >&2; exit 2; fi
memory_kib=$(awk '$1=="MemTotal:" {print $2}' /proc/meminfo)
if [[ ! "$memory_kib" =~ ^[0-9]+$ ]] || (( memory_kib < 8 * 1024 * 1024 )); then
  echo "T9 requires at least 8 GiB physical RAM; MemTotal=${memory_kib:-missing} KiB." >&2; exit 2
fi
threads_per_core=$(lscpu -p=CPU,CORE,SOCKET | awk -F, '!/^#/ {key=$2 ":" $3; count[key]++} END {max=0; for (key in count) if (count[key]>max) max=count[key]; print max+0}')
# SMT siblings are acceptable on bare metal only when the four pinned CPUs
# below are from four distinct (socket, core) pairs. Do not count vCPUs alone.
if (( $(ulimit -n) < 4096 )); then
  echo 'Raise the open-file limit to at least 4096 for the 1000-connection A/A row.' >&2; exit 2
fi
# Disk is checked on the actual build/output filesystems before every stage.
# A whole-run 20-GiB check here would reject a host without identifying the
# stage that needs space; scripts/t9-stage-disk.sh records each stage floor.
for tool in cargo rustc redis-server redis-cli strace perf flamegraph taskset python3 jq lscpu; do
  command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 2; }
done
cpu_assignment=$(python3 - <<'PY'
import os, subprocess
allowed = os.sched_getaffinity(0)
rows = subprocess.check_output(['lscpu', '-p=CPU,CORE,SOCKET'], text=True)
picked = {}
for row in rows.splitlines():
    if row.startswith('#') or not row:
        continue
    cpu, core, socket = map(int, row.split(','))
    if cpu in allowed:
        picked.setdefault((socket, core), cpu)
if len(picked) < 4:
    raise SystemExit('Need four distinct allowed physical cores for Redis, driver, generator and upstream.')
values = list(picked.values())[:4]
print(*values)
PY
)
read -r T9_REDIS_CPU T9_DRIVER_CPU T9_LOAD_CPU T9_UPSTREAM_CPU <<<"$cpu_assignment"
export T9_REDIS_CPU T9_DRIVER_CPU T9_LOAD_CPU T9_UPSTREAM_CPU
printf 'Pinned physical-core CPUs: Redis=%s driver=%s load-generator=%s upstream=%s\n' "$T9_REDIS_CPU" "$T9_DRIVER_CPU" "$T9_LOAD_CPU" "$T9_UPSTREAM_CPU"
python3 - "$T9_REDIS_CPU" "$T9_DRIVER_CPU" "$T9_LOAD_CPU" "$T9_UPSTREAM_CPU" <<'PY'
import pathlib, sys
pins = {int(value) for value in sys.argv[1:]}
def expand(value):
    result = set()
    for chunk in value.strip().split(','):
        if '-' in chunk:
            start, end = map(int, chunk.split('-', 1)); result.update(range(start, end + 1))
        else:
            result.add(int(chunk))
    return result
online = set()
for pin in sorted(pins):
    path = pathlib.Path(f'/sys/devices/system/cpu/cpu{pin}/topology/thread_siblings_list')
    for sibling in expand(path.read_text()) - pins:
        state = pathlib.Path(f'/sys/devices/system/cpu/cpu{sibling}/online')
        if not state.exists() or state.read_text().strip() != '0':
            online.add(sibling)
if online:
    raise SystemExit('Pinned cores have online SMT siblings: ' + ','.join(map(str, sorted(online))) +
                     '. Human-approved offlining or proven exclusive isolation is required before T9.')
print('Pinned-core SMT siblings: none online (sysfs verified).')
PY
governor_files=(/sys/devices/system/cpu/cpu*/cpufreq/scaling_governor)
T9_GOVERNOR_STATUS=unavailable
if [[ -e "${governor_files[0]}" ]]; then
  sudo -n true || { echo 'Passwordless sudo is needed to set the governor.' >&2; exit 2; }
  for file in "${governor_files[@]}"; do
    echo performance | sudo tee "$file" >/dev/null || { echo "Cannot set $file" >&2; exit 2; }
    [[ "$(cat "$file")" == performance ]] || { echo "Governor did not hold at $file" >&2; exit 2; }
  done
  T9_GOVERNOR_STATUS=performance
else
  echo 'CPU governor controls unavailable in this VM; recording limitation and relying on A/A noise gate.' >&2
fi
export T9_GOVERNOR_STATUS

# Probe each event in this VM. Hardware PMU counters can be hidden by a cloud hypervisor;
# profiling then degrades to available software events and strace.
perf_events=()
for event in task-clock cpu-clock context-switches cpu-migrations cycles instructions; do
  if perf stat -e "$event" -- true >/dev/null 2>&1; then
    perf_events+=("$event")
    printf 'perf event available: %s\n' "$event"
  else
    printf 'perf event unavailable: %s\n' "$event"
  fi
done
T9_PERF_EVENTS=$(IFS=,; echo "${perf_events[*]}")
export T9_PERF_EVENTS
printf 'Arch=%s kernel=%s io_uring_disabled=0 threads_per_core=%s governor=%s perf_events=%s\n' \
  "$arch" "$kernel" "$threads_per_core" "$T9_GOVERNOR_STATUS" "${T9_PERF_EVENTS:-none}"
if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  cat <<EOF
Example Redis startup (persistence and background maintenance disabled for this diagnostic):
  taskset -c $T9_REDIS_CPU redis-server --bind 127.0.0.1 --port 6379 --save '' --appendonly no --daemonize no
Run the SQRing or Tokio client with: taskset -c $T9_DRIVER_CPU ...
Run the load generator with: taskset -c $T9_LOAD_CPU ...
EOF
fi
