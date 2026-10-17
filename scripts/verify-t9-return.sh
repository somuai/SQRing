#!/usr/bin/env bash
# Owner-side verification; consumes only a returned archive and the exact bundle.
set -euo pipefail
if (( $# != 5 )); then
  echo 'usage: bash scripts/verify-t9-return.sh RESULTS.tar.gz EXPECTED_ARCHIVE_SHA256 SOURCE.bundle EXPECTED_SOURCE_SHA EXPECTED_PREREG_SHA' >&2
  exit 2
fi
archive=$1 expected_hash=$2 bundle=$3 expected_sha=$4 expected_protocol=$5
[[ "$expected_hash" =~ ^[0-9a-f]{64}$ && "$expected_sha" =~ ^[0-9a-f]{40}$ && "$expected_protocol" =~ ^[0-9a-f]{40}$ ]] || {
  echo 'Expected hashes must be full lowercase hexadecimal values from the separate trusted message.' >&2; exit 2;
}
[[ -f "$archive" && -f "$bundle" ]] || { echo 'Archive or bundle missing.' >&2; exit 2; }
actual=$(python3 - "$archive" <<'PY'
import hashlib, sys
h=hashlib.sha256()
with open(sys.argv[1], 'rb') as f:
    for chunk in iter(lambda:f.read(1024*1024), b''): h.update(chunk)
print(h.hexdigest())
PY
)
[[ "$actual" == "$expected_hash" ]] || { echo "Archive SHA-256 mismatch: $actual" >&2; exit 2; }
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
python3 - "$archive" "$scratch" "$expected_sha" "$expected_protocol" <<'PY'
import hashlib, json, pathlib, posixpath, sys, tarfile
archive, scratch, sha, protocol = sys.argv[1:]
base = pathlib.Path(scratch)
with tarfile.open(archive, 'r:gz') as tar:
    members = tar.getmembers()
    roots = {pathlib.PurePosixPath(m.name).parts[0] for m in members}
    if len(roots) != 1:
        raise SystemExit('Archive must have exactly one top-level results directory')
    for m in members:
        path = pathlib.PurePosixPath(m.name)
        if path.is_absolute() or '..' in path.parts or m.isdev() or m.islnk():
            raise SystemExit(f'Unsafe archive member: {m.name}')
        if m.issym():
            resolved = posixpath.normpath(posixpath.join(posixpath.dirname(m.name), m.linkname))
            if m.linkname.startswith('/') or not (resolved == next(iter(roots)) or resolved.startswith(next(iter(roots))+'/')):
                raise SystemExit(f'Unsafe archive symlink: {m.name} -> {m.linkname}')
    tar.extractall(base, filter='data')
root = base / next(iter(roots))
manifest = json.loads((root / 'platform.json').read_text())
if manifest.get('source_sha') != sha or manifest.get('protocol_sha') != protocol:
    raise SystemExit('Source SHA or preregistration tag does not match expected values')
for field in ('hostname','machine_id_sha256','kernel','architecture','cpu_model','cpus','io_uring_disabled'):
    if not manifest.get(field): raise SystemExit(f'Missing host field: {field}')
if manifest.get('io_uring_disabled') != '0' or manifest.get('provider') != 'friend-bare-metal-linux':
    raise SystemExit('Return is not a qualified forced-io_uring bare-metal condition')
if (root / 'final-status.txt').read_text().splitlines()[0] != 'exit_code=0':
    raise SystemExit('Returned run did not complete successfully')
listed = {}
for line in (root / 'SHA256SUMS').read_text().splitlines():
    digest, name = line.split('  ', 1)
    if not (len(digest) == 64 and all(c in '0123456789abcdef' for c in digest)):
        raise SystemExit('Invalid inner checksum')
    listed[name] = digest
actual_files = {str(p.relative_to(root)) for p in root.rglob('*') if p.is_file() and not p.is_symlink() and p.name != 'SHA256SUMS'}
if set(listed) != actual_files:
    raise SystemExit(f'Checksum inventory mismatch: missing={actual_files-set(listed)}, extra={set(listed)-actual_files}')
for name, digest in listed.items():
    p = root / name
    if hashlib.sha256(p.read_bytes()).hexdigest() != digest:
        raise SystemExit(f'Inner checksum mismatch: {name}')
for path in root.rglob('*.json'):
    data = json.loads(path.read_text())
    if path.name == 'platform.json': continue
    if 'platform' in data:
        p = data['platform']
        if p.get('source_sha') != sha or p.get('protocol_sha') != protocol or p.get('machine_id_sha256') != manifest['machine_id_sha256']:
            raise SystemExit(f'Artifact platform mismatch: {path}')
for n in (1, 16, 64, 256):
    data = json.loads((root / f'redis-sweep-{n}.json').read_text())
    if data.get('connections') != n or data.get('warmup_per_connection') != 100 or len(data.get('arms', [])) != 2:
        raise SystemExit(f'Redis sweep shape mismatch at {n} connections')
    if {a['driver'] for a in data['arms']} != {'monoio-forced-io_uring','redis-crate-Tokio-epoll'}:
        raise SystemExit(f'Redis sweep driver mismatch at {n} connections')
    for arm in data['arms']:
        values = sorted(arm['samples_ns'])
        expected = n * data['measured_per_connection']
        if len(values) != expected or expected < 300_000:
            raise SystemExit(f'Redis sweep raw sample count too small at {n} connections')
        summary = arm['summary']
        if summary['samples'] != expected or summary['max_ns'] != values[-1]:
            raise SystemExit(f'Redis sweep raw/summary mismatch at {n} connections')
        for key, permille in (('p50_ns',500),('p95_ns',950),('p99_ns',990),('p99_9_ns',999)):
            if summary[key] != values[(len(values)*permille+999)//1000-1]:
                raise SystemExit(f'Redis sweep {key} mismatch at {n} connections')
print(f'archive_root={root}')
print(f'checksums_verified={len(listed)}')
print(f'host={manifest["hostname"]} kernel={manifest["kernel"]} arch={manifest["architecture"]}')
PY
git clone -q -b t9-friend-handoff "$bundle" "$scratch/source"
[[ "$(git -C "$scratch/source" rev-parse HEAD)" == "$expected_sha" ]] || { echo 'Bundle source SHA mismatch.' >&2; exit 2; }
[[ "$(git -C "$scratch/source" rev-parse 'prereg-2026-10-14^{commit}')" == "$expected_protocol" ]] || {
  echo 'Bundle preregistration tag mismatch.' >&2; exit 2;
}
root=$(find "$scratch" -mindepth 1 -maxdepth 1 -type d ! -name source -print -quit)
[[ -n "$root" ]] || { echo 'Extracted result directory missing.' >&2; exit 2; }
cd "$scratch/source"
cargo build --locked --release -p sqring-bench --bin t9-hdr-summary
for csv in "$root"/gateway-aa-{1,2}/*.csv "$root"/w2/*.csv; do
  [[ -f "$csv" ]] || { echo 'Missing W2 raw CSV.' >&2; exit 2; }
  target/release/t9-hdr-summary "$csv" "$csv.verified.json"
  python3 - "$csv.verified.json" "${csv%.csv}.hdr.json" <<'PY'
import json, sys
a, b = (json.load(open(p)) for p in sys.argv[1:])
for key in ('samples','p50_ns','p95_ns','p99_ns','p99_9_ns','max_ns'):
    if a[key] != b[key]: raise SystemExit(f'Hdr/raw mismatch {sys.argv[2]}: {key}')
PY
done
python3 scripts/t9-w2-paired-summary.py "$root" "$scratch/w2-recomputed.json"
for name in aa-noise-summary.json redis-sweep-summary.json profile-summary.json; do
  cp -- "$root/$name" "$scratch/original-$name"
done
python3 scripts/t9-noise-check.py "$root" >"$scratch/noise-recomputed.log"
python3 scripts/t9-sweep-report.py "$root" >"$scratch/sweep-recomputed.log"
python3 scripts/t9-profile-summary.py "$root" >"$scratch/profile-recomputed.log"
python3 - "$root" "$scratch" <<'PY'
import json, pathlib, sys
root, scratch = map(pathlib.Path, sys.argv[1:])
for name in ('aa-noise-summary.json','redis-sweep-summary.json','profile-summary.json'):
    reported = json.loads((scratch/('original-'+name)).read_text())
    recomputed = json.loads((root/name).read_text())
    if reported != recomputed:
        raise SystemExit(f'Friend summary differs from local recomputation: {name}')
print('Recomputed W2, noise, sweep and profile summaries from raw artifacts.')
print((scratch/'w2-recomputed.json').read_text())
PY
report="$archive.recomputed.json"
[[ ! -e "$report" ]] || { echo "Refusing to overwrite existing local report: $report" >&2; exit 2; }
cp -- "$scratch/w2-recomputed.json" "$report"
echo "Saved owner-side W2 recomputation: $report"
