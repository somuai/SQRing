#!/usr/bin/env bash
set -euo pipefail

target_branch=codex/phase-a-recovery-checkpoint
source_branch=codex/ci-closeout-20261016
expected_ci_commit=7b4d7f5478140ed10a342bdd874aec60c8f2ab07

usage() {
  printf 'Usage: %s [--dry-run]\n' "$0"
}

case "${1:-}" in
  --dry-run) dry_run=1 ;;
  '') dry_run=0 ;;
  *) usage >&2; exit 2 ;;
esac
if (( $# > 1 )); then usage >&2; exit 2; fi

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

if (( dry_run )); then
  printf 'DRY RUN ONLY; no merge, tests, files, commits, or pushes.\n'
  printf 'Target branch: %s\nSource branch: %s\nRequired source commit: %s\n' \
    "$target_branch" "$source_branch" "$expected_ci_commit"
  printf '%s\n' \
    '1. Require current branch is target, source contains required green CI SHA, and checkout/index are clean (including untracked files).' \
    '2. git merge --no-ff --no-edit codex/ci-closeout-20261016' \
    '3. Scan merged tree for high-confidence credentials and forbidden raw/private paths (filenames only).' \
    '4. git diff --check HEAD^1 HEAD' \
    '5. cargo fmt --all -- --check' \
    '6. cargo build --locked --workspace --all-targets' \
    '7. cargo test --locked --workspace --all-targets' \
    '8. cargo clippy --locked --workspace --all-targets -- -D warnings' \
    '9. python3 scripts/check-report-claims.py' \
    '10. Extract cited commit-shaped hashes from docs/claims-ledger.md and docs/report/PROJECT-REPORT-DRAFT.md, then run git branch --contains and git merge-base --is-ancestor for each resolved commit.' \
    '11. Print git rev-parse HEAD; no push is performed.'
  exit 0
fi

current_branch="$(git branch --show-current)"
if [[ "$current_branch" != "$target_branch" ]]; then
  printf 'Wrong branch: %s (expected %s)\n' "$current_branch" "$target_branch" >&2
  exit 1
fi
git rev-parse --verify "$source_branch^{commit}" >/dev/null
git merge-base --is-ancestor "$expected_ci_commit" "$source_branch"
if [[ -n "$(git status --porcelain --untracked-files=all)" ]]; then
  printf 'Checkout/index is not clean; review every path before merging:\n' >&2
  git status --short --untracked-files=all >&2
  exit 1
fi

git merge --no-ff --no-edit "$source_branch"
forbidden_paths="$(git ls-tree -r --name-only HEAD | grep -Ei '(^|/)(\.ds_store|portfolio|sqring-(before|after)\.config\.toml)(/|$)|^docs/benchmarks/phase-d-live-codex-2026-10-16/|^video/out/|longmemeval.*(cache|dataset)|goal12.*(cache|dataset)' | grep -Ev '^docs/benchmarks/phase-d-live-codex-2026-10-16/(s3-s4-review/|manifest\.json$)' || true)"
if [[ -n "$forbidden_paths" ]]; then
  printf 'Forbidden committed paths:\n%s\n' "$forbidden_paths" >&2
  exit 1
fi
credential_paths="$(git grep -IlE '(sk-[A-Za-z0-9]{20,}|gh[pousr]_[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16}|-----BEGIN ((RSA|OPENSSH|EC) )?PRIVATE KEY-----|Bearer [A-Za-z0-9._-]{20,})' HEAD -- ':!Cargo.lock' || true)"
if [[ -n "$credential_paths" ]]; then
  printf 'Possible credentials in merged tree (filenames only):\n%s\n' "$credential_paths" >&2
  exit 1
fi
git diff --check HEAD^1 HEAD
cargo fmt --all -- --check
cargo build --locked --workspace --all-targets
cargo test --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets -- -D warnings
python3 scripts/check-report-claims.py

head_sha="$(git rev-parse HEAD)"
printf 'Merged HEAD: %s\n' "$head_sha"

# The documentation contains run IDs and UUID fragments too. Print them as skipped;
# check every hash that resolves to an actual commit, never silently assume a number
# is a commit. This list is extracted afresh from the merged tree.
python3 - docs/claims-ledger.md docs/report/PROJECT-REPORT-DRAFT.md <<'PY' |
import re
import sys
from pathlib import Path

found = set()
for filename in sys.argv[1:]:
    content = Path(filename).read_text(encoding='utf-8')
    found.update(value for value in re.findall(r'(?<![0-9A-Za-z])[0-9a-f]{7,40}(?![0-9A-Za-z])', content)
                 if not value.isdigit())
for value in sorted(found):
    print(value)
PY
while IFS= read -r candidate; do
  if ! full_sha="$(git rev-parse --verify --quiet "$candidate^{commit}")"; then
    printf 'Non-commit reference skipped: %s\n' "$candidate"
    continue
  fi
  printf 'Checking cited commit %s (%s)\n' "$candidate" "$full_sha"
  git branch --contains "$full_sha"
  git merge-base --is-ancestor "$full_sha" "$head_sha"
done

git merge-base --is-ancestor "$expected_ci_commit" "$head_sha"
printf 'Local merge gates passed at %s. Push and both exact-SHA CI workflows remain pending.\n' "$head_sha"
