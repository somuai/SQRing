# Submission integration plan (2026-10-16; plan only)

No merge, cherry-pick, rebase, commit, tag, or push was performed for this plan.
The main checkout is dirty; its untracked files and unrelated portfolio
material must not be swept into a submission commit.

## Current graph and first gate

- `origin/codex/phase-a-recovery-checkpoint` is at `0a0f95f6`.
- The local branch is ahead by `e0c01f7` (T9 kit) and `4de77fd9`
  (committed W3 evaluator and design).
- `codex/ci-closeout-20261016` contains `44e0812f`, based on `0a0f95f6`.
  It changes only `.github/workflows/ci.yml`, Goal 11's benchmark harness,
  a small ledger caveat, and its design note.
- The exact-commit standard run is
  [38875479742](https://github.com/somuai/SQRing/actions/runs/38875479742).
  Its coverage, benchmark, container and inspector jobs passed, but the Rust
  checks job failed at Clippy: two test assertions on compile-time constants
  in `goal11-benchmark.rs` (`assertions_on_constants`, lines 933–934 in the
  CI checkout). The soak was still in progress at this plan's last check.
  **Do not integrate `44e0812f` as a green fix.** Repair on the isolated
  branch, rerun fmt/test/clippy, then require a new exact-commit CI run.

## Reviewable units before the final line

1. CI repair in the isolated worktree: move the two constant-invariant
   assertions into a `const` block or replace them with a test of a runtime
   fixture property. Do not weaken the 90% coverage threshold. Review the
   diff and run local `cargo fmt --all -- --check`, the Goal 11 benchmark
   tests, and `cargo clippy --workspace --all-targets -- -D warnings` before
   a new CI push is considered.
2. W3 compact result, report and ledger update, citing evaluator source
   `4de77fd9`. Licensed raw rows remain outside Git.
3. Demo config regression test, reviewed config, transcript note and
   scripted fallback. Do not commit temporary `/tmp` transcripts or tokens.
4. Report draft, claims checker and only the verified ledger updates.
5. T9 kit and Azure documentation already committed as `e0c01f7`; do not
   mistake the kit for measured T9 results.

The `.github/workflows/ci.yml` diff in the dirty main checkout overlaps the
isolated CI-fix branch. `docs/claims-ledger.md` contains multiple unrelated
uncommitted evidence rows. `Cargo.toml`, `README.md`, `src/main.rs` and demo
files are also dirty. Review and commit these as separate scoped units before
any cherry-pick. Never use `git add .`, `git add -A`, or a broad wildcard.

## Exact integration sequence to run only after review and a green isolated CI

The commands below are a future procedure, **not** executed here. Replace
`<reviewed-ci-repair-sha>` with the actual green isolated-branch HEAD; do not
use `44e0812f` if its Clippy failure is still present. **Use merge commits,
not cherry-pick or rebase**, because the ledger cites immutable source SHAs.

```sh
cd /Users/soumyajitghosh/Downloads/SQRing
git status --short --untracked-files=all
git diff -- .github/workflows/ci.yml docs/claims-ledger.md Cargo.toml README.md src/main.rs
git log --oneline origin/codex/phase-a-recovery-checkpoint..HEAD
```

Review and commit each intended dirty unit with explicit file paths or a
verified cached patch, then confirm a clean main checkout. The suggested
order is W3 result/ledger, demo, report, other project code/docs; keep
portfolio files and `.DS_Store` outside all staged sets. Immediately before
each commit inspect `git diff --cached --name-status` and
`git diff --cached`; abort the commit if an unrelated path appears.

Before integrating, publish the already committed W3 evaluator source on an
independent, user-approved branch. This gives reviewers a stable remote path
to `4de77fd9` even if the submission branch is not yet ready. Do not run this
until the user authorizes a push:

```sh
git branch codex/w3-evaluator-20261016 4de77fd9b1c381fa273f82e9e831cc0b70cde7ca
git push -u origin codex/w3-evaluator-20261016
git rev-parse prereg-2026-10-14^{commit}
```

The preregistration tag must remain on `35f3bc7` (check the full SHA before
publication); do not move or recreate it.

```sh
git status --porcelain --untracked-files=all
git fetch origin
git merge-base HEAD <reviewed-ci-repair-sha>
git merge --no-ff --no-edit codex/ci-closeout-20261016
git diff --check
cargo fmt --all -- --check
cargo build --locked --workspace --all-targets
cargo test --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets -- -D warnings
```

The expected merge base is `0a0f95f6`; the merged branch carries both the initial
CI-fix commit and its reviewed repair without rewriting their SHAs. If merge conflicts in the
workflow or ledger, stop and resolve only after comparing the **three**
versions (`git show :1:PATH`, `:2:PATH`, `:3:PATH`) and the intended final
behavior. Preserve all reviewed ledger rows; do not choose an entire side
blindly. If the worktree cannot first be made clean without bundling
unrelated files, use a new isolated worktree from the reviewed local HEAD
and merge the reviewed branches there. Do not port commits by cherry-picking.

After the merge, enumerate **every** commit SHA cited in the ledger and report,
then verify reachability, including at least `35f3bc7`, `d47271d`,
`4de77fd`, `44e0812f`, and the reviewed Clippy-repair SHA:

```sh
git branch --contains 35f3bc7
git branch --contains d47271d
git branch --contains 4de77fd
git branch --contains 44e0812f
git branch --contains <reviewed-ci-repair-sha>
git merge-base --is-ancestor 4de77fd HEAD
git merge-base --is-ancestor <reviewed-ci-repair-sha> HEAD
```

If any cited SHA is unreachable, do not rewrite the manifest to a new SHA as
a workaround; restore the original commit's ancestry before submission.

After the final line is assembled and reviewed, a **user-authorized** push
of `codex/phase-a-recovery-checkpoint` triggers both standard CI and the
dedicated Linux workflow (`preflight-linux-verify.yml` has a push trigger
limited to that branch). Record the exact final SHA and require both final
conclusions to be success on that **same SHA**. A green run on the isolated
CI branch or an older preregistration commit cannot close Goals 12 and 13
for the submitted line. If either run fails, stop closeout, repair in a new
reviewed commit, and rerun both; never describe an in-progress run as green.

No `git push`, tag, release, `cargo publish`, or registry command is part of
this plan's execution.

## 2026-10-17 local repair update

The current dirty checkout contains a compile-time-assertion repair for the
Goal 11 Clippy failure and a type-alias-only repair for an additional W3
Clippy lint exposed by the newer local evaluator. Local `cargo fmt --all
--check`, `cargo build --locked --workspace --all-targets`, `cargo test
--locked --workspace --all-targets`, and strict workspace Clippy passed. A
fresh local memory-library coverage run passed at 95.66% lines. These are
Mac/local results, **not** a green exact-commit Linux CI run. Review and
commit the two repair files plus
`docs/design/ci-clippy-constant-assertions.md` as a narrow unit before
merging branches; do not stage the entire dirty checkout.

The previously reported W3 numbers still identify evaluator commit
`4de77fd`. The type alias does not change its algorithm, but those historical
numbers must not be relabelled as a measurement of a later submission SHA.
The 46-second video is a provisional review cut. Strict export rejects its
currently uncommitted evidence and ledger, so do not treat it as the final
submission recording. T9 remains pending a qualified friend-host run.

## 2026-10-17 trigger and branch correction

The actual committed workflow headers are:

```yaml
# .github/workflows/ci.yml
on:
  push:
  pull_request:

# .github/workflows/preflight-linux-verify.yml
on:
  push:
    branches:
      - codex/phase-a-recovery-checkpoint
  workflow_dispatch:
```

Thus an isolated push to `codex/ci-closeout-20261016` starts **standard CI
only**. The final submission SHA should be on
`codex/phase-a-recovery-checkpoint`: pushing that existing branch triggers
both workflows without changing either workflow's branch list. No trigger
edit is needed. Do not call Goals 12/13 closed from the isolated branch run.

The isolated CI worktree at `44e0812` has only two unstaged paths:
`crates/sqring-bench/src/bin/goal11-benchmark.rs` (compile-time assertions)
and `docs/claims-ledger.md` (soak observation). The W3 evaluator was added
later by `4de77fd` on `codex/phase-a-recovery-checkpoint`; it is absent from
the isolated branch. Consequently the W3 type-alias Clippy repair cannot be
part of a three-file isolated CI repair without importing the whole W3
evaluator. Keep the two-file CI repair pushable alone; commit the W3 repair
with W3 evidence on the branch that contains `4de77fd`.

After the isolated branch's user-operated push and standard CI result, review
and commit the later groups in
[`PENDING-COMMIT-ORDER-2026-10-17.md`](PENDING-COMMIT-ORDER-2026-10-17.md).
The main checkout currently also has the *same* Goal 11 assertion hunk as an
unstaged edit. Preserve it until a reviewed main-line commit or a reviewed
merge resolution; do not discard it silently. Once the main checkout is
clean, the merge-commit sequence is:

```sh
cd /Users/soumyajitghosh/Downloads/SQRing
git status --short --untracked-files=all
git fetch origin
git merge-base HEAD codex/ci-closeout-20261016
git merge --no-ff --no-edit codex/ci-closeout-20261016
git status --short
git diff --check
cargo fmt --all -- --check
cargo build --locked --workspace --all-targets
cargo test --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets -- -D warnings
python3 scripts/check-report-claims.py
git rev-parse HEAD
```

The expected merge base is `0a0f95f6`. If the ledger or Goal 11 file
conflicts, stop and inspect `git show :1:PATH`, `:2:PATH`, and `:3:PATH` for
that path before choosing a resolution. This is a plan only, not an executed
merge. Use merge commits rather than cherry-picks/rebases so referenced
commits retain identity. For at least the known source commits, run:

```sh
git branch --contains 35f3bc7
git branch --contains d47271d
git branch --contains ea94ca0
git branch --contains e0c01f7
git branch --contains 4de77fd
git branch --contains 44e0812
git branch --contains <reviewed-ci-repair-sha>
git merge-base --is-ancestor 4de77fd HEAD
git merge-base --is-ancestor <reviewed-ci-repair-sha> HEAD
```

Enumerate any **additional** commit SHA cited in the final ledger/report and
run the same reachability check; a 40-hex artifact digest is not a commit.
Finally, a user-operated push of `codex/phase-a-recovery-checkpoint` must
produce **both** workflow runs on the exact `git rev-parse HEAD` SHA. Record
each job's final conclusion. Only full success on that same SHA can close
Goals 12/13 for submission. The current CI branch has not been pushed with
the repair, and none of these commands was executed by this note.
