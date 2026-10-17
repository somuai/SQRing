#!/usr/bin/env bash
# Offline qualification of pasted Linux host diagnostics. No host changes.
set -euo pipefail
if (( $# != 1 )); then
  echo 'usage: bash scripts/friend-host-check.sh DIAGNOSTICS_DIR' >&2
  echo 'Required files: lscpu.txt lscpu-p.txt uname.txt io-uring.txt meminfo.txt df.txt' >&2
  exit 2
fi
python3 - "$1" <<'PY'
import pathlib
import re
import sys

root = pathlib.Path(sys.argv[1])
required = ('lscpu.txt', 'lscpu-p.txt', 'uname.txt', 'io-uring.txt', 'meminfo.txt', 'df.txt')
missing = [name for name in required if not (root / name).is_file()]
if missing:
    raise SystemExit('UNQUALIFIED: missing diagnostics: ' + ', '.join(missing))
data = {name: (root / name).read_text(errors='replace') for name in required}
failures = []
def check(label, passed, detail):
    print(f'{"PASS" if passed else "FAIL"} {label}: {detail}')
    if not passed:
        failures.append(label)

summary = {}
for line in data['lscpu.txt'].splitlines():
    if ':' in line:
        key, value = line.split(':', 1)
        summary[key.strip()] = value.strip()
arch = summary.get('Architecture', '')
check('architecture', arch in ('x86_64', 'aarch64'), arch or 'missing')
threads_raw = summary.get('Thread(s) per core', '')
threads = int(threads_raw) if threads_raw.isdigit() else None
check('SMT declaration', threads is not None and threads >= 1,
      f'threads/core={threads_raw or "missing"}')

uname = data['uname.txt'].strip()
uname_fields = uname.split()
release = uname_fields[2] if len(uname_fields) >= 3 and uname_fields[0] == 'Linux' else ''
version = re.match(r'^(\d+)\.(\d+)(?:\.[0-9]+)?(?:[-+._][^\s]*)?', release)
kernel = tuple(map(int, version.groups())) if version else None
check('kernel >= 6.1', kernel is not None and kernel >= (6, 1),
      f'parsed={kernel or "missing"}; release={release!r}')

io = data['io-uring.txt'].strip()
check('io_uring sysctl', io == '0', f'raw={io!r}; 0 required')

mem = re.search(r'^MemTotal:\s*(\d+)\s+kB\s*$', data['meminfo.txt'], re.M)
mem_kib = int(mem.group(1)) if mem else None
check('physical RAM >= 8 GiB', mem_kib is not None and mem_kib >= 8 * 1024 * 1024,
      f'MemTotal={mem_kib if mem_kib is not None else "missing"} KiB')

disk_lines = [line for line in data['df.txt'].splitlines() if line.strip()]
disk_avail = None
if len(disk_lines) >= 2 and 'Available' in disk_lines[0].split():
    values = disk_lines[-1].split()
    if len(values) >= 4 and values[3].isdigit():
        disk_avail = int(values[3])
check('free disk >= 20 GiB', disk_avail is not None and disk_avail >= 20 * 1024 * 1024,
      f'available={disk_avail if disk_avail is not None else "missing"} KiB (df -Pk)')

cores = {}
bad_rows = []
for line in data['lscpu-p.txt'].splitlines():
    if not line or line.startswith('#'):
        continue
    fields = line.split(',')
    if len(fields) != 4 or not all(field.strip().isdigit() for field in fields[:3]) or fields[3] not in ('Y','N'):
        bad_rows.append(line)
        continue
    cpu, core, socket = map(int, fields[:3])
    cores.setdefault((socket, core), []).append((cpu, fields[3] == 'Y'))
online_cores = {key: sorted(cpu for cpu, online in siblings if online)
                for key, siblings in cores.items()}
online_cores = {key: cpus for key, cpus in online_cores.items() if cpus}
check('CPU topology parse', bool(cores) and not bad_rows,
      f'{len(cores)} physical core IDs; malformed rows={len(bad_rows)}')
check('four distinct online physical cores', len(online_cores) >= 4,
      f'{len(online_cores)} distinct online socket/core pairs')

picked = list(sorted(online_cores.items()))[:4]
pin = [cpus[0] for _, cpus in picked]
online_siblings = [cpu for _, cpus in picked for cpu in cpus[1:]]
if pin:
    print('Candidate pins (Redis, driver, load, upstream): ' + ','.join(map(str, pin)))
print('Online SMT siblings of candidate pins: ' +
      (','.join(map(str, online_siblings)) if online_siblings else 'none'))
check('pinned-core SMT isolation', len(pin) == 4 and not online_siblings,
      'offline these siblings and rerun diagnostics, or prove an equivalent exclusive isolation' if online_siblings
      else 'no online siblings on candidate cores')
print('Verdict: ' + ('QUALIFIED (offline evidence only; live preflight still required)'
                     if not failures else 'UNQUALIFIED: ' + ', '.join(failures)))
raise SystemExit(0 if not failures else 2)
PY
