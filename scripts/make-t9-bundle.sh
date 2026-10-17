#!/usr/bin/env bash
# Offline source handoff. Refuses a dirty checkout or unsafe reachable history.
set -euo pipefail
if (( $# < 2 || $# > 3 )) || { (( $# == 3 )) && [[ "$3" != --single-commit-archive ]]; }; then
  echo 'usage: bash scripts/make-t9-bundle.sh COMMIT_SHA EMPTY_OUTPUT_DIRECTORY [--single-commit-archive]' >&2
  exit 2
fi
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
sha=$1
out=$2
archive_option=${3:-}
cd "$repo"
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || { echo 'Pass an exact 40-character commit SHA.' >&2; exit 2; }
[[ "$(git cat-file -t "$sha" 2>/dev/null)" == commit ]] || { echo 'SHA is not a commit.' >&2; exit 2; }
[[ -z "$(git status --porcelain --untracked-files=all)" ]] || { echo 'Dirty worktree: commit/review relevant files and use a clean checkout.' >&2; exit 2; }
[[ -n "$(git branch --contains "$sha" --format='%(refname)' | head -1)" ]] || {
  echo 'Commit is not reachable from a local committed branch.' >&2; exit 2;
}
tag_sha=$(git rev-parse 'prereg-2026-10-14^{commit}')
git merge-base --is-ancestor "$tag_sha" "$sha" || {
  echo 'Preregistration tag is not an ancestor of the requested commit.' >&2; exit 2;
}
[[ -d "$out" && -z "$(find "$out" -mindepth 1 -maxdepth 1 -print -quit)" ]] || {
  echo 'Output must be an existing empty directory.' >&2; exit 2;
}
out=$(cd "$out" && pwd)
python3 - "$repo" "$sha" "$tag_sha" "$out" <<'PY'
import hashlib
import json
import pathlib
import re
import subprocess
import sys

repo, sha, tag_sha, output = sys.argv[1:]
out = pathlib.Path(output)
git = lambda *a: subprocess.check_output(['git', '-C', repo, *a])
reachable = git('rev-list', '--objects', sha, tag_sha).decode().splitlines()
deny = re.compile(r'(^|/)(portfolio|\.portfolio-source-captures|datasets?|cache|raw-?data)(/|$)|'
                  r'(^|/)\.env($|\.)|\.(pem|p12|pfx|key|kdbx|age)$|'
                  r'(^|/)(id_rsa|id_ed25519|azurecredentials|credentials\.json)$|'
                  r'(longmemeval|locomo|goal.?12).*(cache|dataset|raw|vectors?|embeddings?)', re.I)
bad = []
seen = set()
history_paths = []
for line in reachable:
    oid, sep, path = line.partition(' ')
    if not sep:
        continue
    seen.add(oid)
    kind = git('cat-file', '-t', oid).decode().strip()
    if kind != 'blob':
        continue
    history_paths.append(f'{oid}  {path}')
    size = int(git('cat-file', '-s', oid).decode().strip())
    if deny.search(path) or size > 20 * 1024 * 1024:
        bad.append({'path': path, 'reason': 'excluded path or blob over 20 MiB'})
        continue
    data = git('cat-file', 'blob', oid)
    if b'-----BEGIN ' in data and b'PRIVATE KEY-----' in data:
        bad.append({'path': path, 'reason': 'private-key marker'})
if bad:
    print('Refusing bundle: unsafe reachable Git objects:', file=sys.stderr)
    for item in bad:
        print(f"  {item['path']}: {item['reason']}", file=sys.stderr)
    raise SystemExit(2)
tree = git('ls-tree', '-r', '-z', '--name-only', sha).split(b'\0')
paths = [p.decode('utf-8', 'surrogateescape') for p in tree if p]
history_names = [p for p in git('log', '--format=', '--name-only', sha).decode('utf-8', 'surrogateescape').splitlines() if p]
unsafe_names = sorted({p for p in paths + history_names if deny.search(p)})
if unsafe_names:
    print('Refusing bundle: excluded path existed in reachable commit history:', file=sys.stderr)
    for path in unsafe_names: print(f'  {path}', file=sys.stderr)
    raise SystemExit(2)
(out / 'INCLUDED-PATHS.txt').write_text('BUNDLE REACHABLE HISTORY BLOBS (OID and path)\n'
    + '\n'.join(history_paths) + '\n\nCHECKOUT PATHS AT SOURCE SHA\n' + '\n'.join(paths) + '\n')
(out / 'source.json').write_text(json.dumps({'source_sha': sha, 'prereg_tag': 'prereg-2026-10-14',
    'prereg_sha': tag_sha, 'tracked_path_count': len(paths), 'history_blobs_checked': len(seen)}, indent=2) + '\n')
print(f'Safety scan passed: {len(seen)} reachable Git objects checked; {len(paths)} checkout paths.')
PY
cat >"$out/SCAN-INSTRUCTIONS.txt" <<EOF
Reachable-history secret scan for source commit $sha

The bundle builder already refused excluded paths, large blobs, and private-key
markers in reachable history. That is not proof of absence of secrets.
Before sharing, run ONE installed scanner on the reachable history and review
its report privately: use 'gitleaks git --help' or 'trufflehog git --help' to
confirm the installed version's syntax, then scope it to commit $sha.
Do not upload a report or paste matched secret values into chat.

If neither scanner is installed, the following is a high-confidence fallback
candidate search across every reachable commit. It prints path names only;
inspect every match locally and review INCLUDED-PATHS.txt manually:

  git rev-list $sha | while read -r commit; do
    git grep -lI -E 'AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9_]{20,}|sk-[A-Za-z0-9_-]{20,}|PRIVATE KEY|xox[baprs]-[A-Za-z0-9-]{20,}' "\$commit" -- . || true
  done | sort -u

This pattern list is intentionally narrow and cannot find every credential.
Do not send the bundle before the owner has reviewed both the scan and paths.
EOF
temp_ref='refs/heads/t9-friend-handoff'
[[ -z "$(git show-ref --verify --hash "$temp_ref" 2>/dev/null || true)" ]] || {
  echo 'Temporary t9-friend-handoff branch already exists; refusing to replace it.' >&2; exit 2;
}
cleanup() { git update-ref -d "$temp_ref" >/dev/null 2>&1 || true; }
trap cleanup EXIT
git update-ref "$temp_ref" "$sha"
git bundle create "$out/sqring-t9.bundle" "$temp_ref" refs/tags/prereg-2026-10-14
git bundle verify "$out/sqring-t9.bundle" >/dev/null
cp -- docs/benchmarks/T9-FRIEND-RUNBOOK.md "$out/T9-FRIEND-RUNBOOK.md"
if [[ "$archive_option" == --single-commit-archive ]]; then
  git archive --format=tar --output="$out/sqring-t9-source.tar" "$sha"
  python3 - "$out" "$sha" <<'PY'
import hashlib, pathlib, sys
out, sha = pathlib.Path(sys.argv[1]), sys.argv[2]
archive = out / 'sqring-t9-source.tar'
(out / 'SOURCE-ARCHIVE-SHA.txt').write_text(
    f'source_commit_sha={sha}\narchive_sha256={hashlib.sha256(archive.read_bytes()).hexdigest()}\n'
    'Single-commit source inspection only: no prereg tag or Git history. Do not run T9 from this archive.\n')
PY
fi
python3 - "$out" <<'PY'
import hashlib, pathlib, sys
out = pathlib.Path(sys.argv[1])
files = ['sqring-t9.bundle', 'T9-FRIEND-RUNBOOK.md', 'source.json',
         'INCLUDED-PATHS.txt', 'SCAN-INSTRUCTIONS.txt']
if (out / 'sqring-t9-source.tar').exists():
    files += ['sqring-t9-source.tar', 'SOURCE-ARCHIVE-SHA.txt']
with (out / 'SHA256SUMS').open('w') as sink:
    for name in files:
        digest = hashlib.sha256((out / name).read_bytes()).hexdigest()
        sink.write(f'{digest}  {name}\n')
print('Included checkout paths:')
print((out / 'INCLUDED-PATHS.txt').read_text(), end='')
print('Handoff files and hashes:')
print((out / 'SHA256SUMS').read_text(), end='')
print('File list and sizes (bytes):')
for name in files:
    print(f'{name}\t{(out / name).stat().st_size}')
print('Review scan instructions before sharing:')
print((out / 'SCAN-INSTRUCTIONS.txt').read_text(), end='')
PY
