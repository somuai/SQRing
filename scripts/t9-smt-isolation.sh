#!/usr/bin/env bash
# Optional, human-approved SMT sibling offlining on the borrowed Linux host.
set -euo pipefail
if (( $# != 3 )) || [[ "$1" != plan && "$1" != offline && "$1" != restore ]]; then
  echo 'usage: bash scripts/t9-smt-isolation.sh plan|offline PIN_CSV STATE_JSON' >&2
  echo 'For restore, PIN_CSV is still required but the saved state is authoritative.' >&2
  exit 2
fi
python3 - "$@" <<'PY'
import json
import os
import pathlib
import subprocess
import sys

mode, pins_raw, state_raw = sys.argv[1:]
if sys.platform != 'linux':
    raise SystemExit('Linux only; no CPU state changed')
try:
    pins = [int(part) for part in pins_raw.split(',')]
except ValueError:
    raise SystemExit('PIN_CSV must contain four numeric CPU IDs')
if len(pins) != 4 or len(set(pins)) != 4:
    raise SystemExit('Exactly four distinct pinned CPU IDs are required')
physical = set()
for cpu in pins:
    base = pathlib.Path(f'/sys/devices/system/cpu/cpu{cpu}/topology')
    physical.add((int((base / 'physical_package_id').read_text()),
                  int((base / 'core_id').read_text())))
if len(physical) != 4:
    raise SystemExit('Pins do not map to four distinct physical cores; no state changed')
state = pathlib.Path(state_raw)

def expand(text):
    values = set()
    for part in text.strip().split(','):
        if '-' in part:
            lo, hi = map(int, part.split('-', 1))
            values.update(range(lo, hi + 1))
        else:
            values.add(int(part))
    return values

def online(cpu):
    path = pathlib.Path(f'/sys/devices/system/cpu/cpu{cpu}/online')
    return path.read_text().strip() if path.exists() else '1'  # CPU0 often has no online file.

def sudo_write(path, value):
    subprocess.run(['sudo', '-n', 'tee', str(path)], input=value + '\n', text=True,
                   stdout=subprocess.DEVNULL, check=True)

if mode == 'restore':
    saved = json.loads(state.read_text())
    if saved.get('pins') != pins:
        raise SystemExit('Pins do not match saved state; refusing restore')
    for entry in saved['siblings']:
        print(f"RESTORE PLAN sudo -n tee {entry['path']} <= {entry['before']}")
    subprocess.run(['sudo', '-n', 'true'], check=True)
    for entry in saved['siblings']:
        path = pathlib.Path(entry['path'])
        if online(entry['cpu']) != entry['before']:
            sudo_write(path, entry['before'])
        print(f"RESTORED cpu{entry['cpu']} online={entry['before']}")
    print('Keep the saved state until the human verifies every CPU online state.')
    raise SystemExit(0)

siblings = set()
for cpu in pins:
    path = pathlib.Path(f'/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list')
    siblings.update(expand(path.read_text()) - set(pins))
records = []
for cpu in sorted(siblings):
    path = pathlib.Path(f'/sys/devices/system/cpu/cpu{cpu}/online')
    if not path.exists():
        raise SystemExit(f'cpu{cpu} has no online control; cannot guarantee isolation')
    records.append({'cpu': cpu, 'path': str(path), 'before': online(cpu)})
print('Pins:', ','.join(map(str, pins)))
print('Sibling states:', ', '.join(f"cpu{e['cpu']}={e['before']}" for e in records) or 'none')
for entry in records:
    if entry['before'] == '1':
        print(f"OFFLINE PLAN sudo -n tee {entry['path']} <= 0")
if mode == 'plan':
    print('PLAN ONLY: no CPU state changed. Human must approve --offline.')
    raise SystemExit(0)
if state.exists():
    raise SystemExit(f'State file already exists: {state}; restore/review it first')
subprocess.run(['sudo', '-n', 'true'], check=True)
payload = {'pins': pins, 'siblings': records}
with state.open('x') as file:
    json.dump(payload, file, indent=2)
    file.write('\n')
    file.flush()
    os.fsync(file.fileno())
print(f'Saved original state before mutation: {state}')
for entry in records:
    if entry['before'] == '1':
        sudo_write(pathlib.Path(entry['path']), '0')
        if online(entry['cpu']) != '0':
            raise SystemExit(f"cpu{entry['cpu']} did not stay offline; restore using {state}")
        print(f"OFFLINED cpu{entry['cpu']}")
print('Restore after the run with: bash scripts/t9-smt-isolation.sh restore '
      f'{pins_raw} {state}')
PY
