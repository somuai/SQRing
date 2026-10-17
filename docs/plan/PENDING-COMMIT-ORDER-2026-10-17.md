# Pending commit order — review commands, not executed

No file is staged by this plan. Never use `git add .` or include `.DS_Store`,
portfolio material, the private Goal 12 vector cache, or unreviewed raw captures.
Before **each** commit run `git diff --cached --name-status` and
`git diff --cached`; stop if the staged content exceeds the named group.

## 1. CI repair first, isolated and pushable alone

The CI worktree is `/private/tmp/sqring-ci-closeout-20261016`, on
`codex/ci-closeout-20261016` at failing CI SHA `44e0812`. It already has the
compile-time assertion repair and the later soak ledger observation as
unstaged changes. **Only these two paths belong in group 1.** The W3
evaluator was first added in `4de77fd` on the main project branch; it does
not exist on this isolated branch (`git ls-files` confirms this). Moving its
Clippy fix into group 1 would add the entire evaluator and break isolation.
The user instruction naming three group-1 paths is therefore not achievable
on the current graph without broadening the commit. Review before running:

```sh
cd /private/tmp/sqring-ci-closeout-20261016
git status --short --untracked-files=all
git diff -- crates/sqring-bench/src/bin/goal11-benchmark.rs docs/claims-ledger.md
git add -- crates/sqring-bench/src/bin/goal11-benchmark.rs docs/claims-ledger.md
git diff --cached --name-status
git diff --cached
cargo fmt --all -- --check
cargo test --locked -p sqring-bench --bin goal11-benchmark
cargo clippy --locked --workspace --all-targets -- -D warnings
git commit -m "fix: make Goal 11 capacity invariants compile-time checks"
git rev-parse HEAD
git push origin codex/ci-closeout-20261016
```

This plan has not copied, staged, committed, or pushed anything. The CI push
tests that isolated branch. A green
run there does **not** close submission Goals 12/13; the final merged SHA must
pass both standard CI and the dedicated Linux workflow.

## 2. Dated pre-registration amendment, before any Mac W2 measurement

In the main checkout, first verify the amendment is append-only against
`prereg-2026-10-14` and review every added line. Do not run W2 beforehand.

```sh
cd /Users/soumyajitghosh/Downloads/SQRing
git diff prereg-2026-10-14 -- docs/preregistration.md | grep '^-' | grep -v '^---'
git diff prereg-2026-10-14 -- docs/preregistration.md
git add -- docs/preregistration.md
git diff --cached --name-status
git diff --cached
git commit -m "prereg: disclose exploratory Mac W2 condition"
git rev-parse HEAD
```

The first command must print nothing. Record this new SHA in every Mac W2
manifest. No measurement may be presented as pre-registered if it predates
this commit.

## 3. T9 kit and friend handoff (no measured T9 result)

The core T9 runner was already committed in `e0c01f7`; do not duplicate it.
Review and stage only its later revisions and the friend-host package:

```sh
git add -- docs/benchmarks/t9-linux-runbook.md docs/benchmarks/T9-FRIEND-RUNBOOK.md \
  docs/design/t9-linux-diagnosis.md docs/design/t9-friend-handoff.md \
  docs/design/t9-friend-handoff-hardening.md docs/design/azure-t9-provisioning.md \
  scripts/bench-host-preflight.sh scripts/setup-linux-bench-host.sh \
  scripts/t9-pilot-estimate.py scripts/t9-run.sh scripts/t9-run-azure.sh \
  scripts/t9-run-local-linux.sh scripts/t9-stage-disk.sh scripts/t9-smt-isolation.sh \
  scripts/friend-host-check.sh scripts/make-t9-bundle.sh scripts/pull-results.sh \
  scripts/verify-t9-return.sh scripts/azure-create-t9-vm.sh \
  scripts/azure-delete-t9.sh scripts/t9-azure-quota.py \
  scripts/fixtures/t9-azure-quota-sample.json \
  scripts/test-t9-azure-quota.py scripts/test-t9-friend-handoff.py \
  scripts/test-friend-host-check.py
git diff --cached --name-status
git diff --cached
git commit -m "test: prepare guarded T9 friend-host handoff"
```

Run the relevant local script tests before this commit. The kit is not a
latency result; keep A/A, sweep, profiling, and QPS marked pending.

## 4. W3/HNSW artifacts, report figures, and checker

The evaluator source commit `4de77fd` is already on this local branch; its
small type-alias Clippy repair belongs in this W3 group, not group 1. Review
the W3 and HNSW JSON for private payloads; do **not** add the external vector
cache or raw licensed LongMemEval rows. Stage exact evidence directories and
report tooling only after that review:

```sh
git add -- crates/sqring-bench/src/bin/w3-longmemeval-retrieval.rs \
  crates/sqring-memory/src/bin/t9-hnsw-sweep.rs \
  docs/benchmarks/w3-longmemeval-macos-2026-10-15.json \
  docs/benchmarks/w3-longmemeval-macos-2026-10-16.json \
  docs/benchmarks/w3-longmemeval-report-2026-10-15.md \
  docs/benchmarks/w3-longmemeval-report-2026-10-16.md \
  docs/benchmarks/t9-recall-round3-macos-2026-10-15 \
  docs/benchmarks/t9-hnsw-macos-exploratory-2026-10-15-goal12-round2.json \
  docs/benchmarks/t9-hnsw-macos-exploratory-2026-10-15-synthetic-round2.json \
  docs/design/t9-recall-round2.md docs/design/t9-recall-round3.md \
  docs/design/report-figures.md docs/design/goal-14-report-skeleton.md \
  docs/report/PROJECT-REPORT-DRAFT.md docs/report/figures \
  scripts/check-report-claims.py scripts/generate-report-figures.py \
  scripts/t9-recall-round2-input.py scripts/t9-recall-round3.py \
  scripts/test-t9-recall-round2-input.py
git diff --cached --name-status
git diff --cached
python3 scripts/check-report-claims.py
git commit -m "docs: preserve W3 and exploratory HNSW evidence"
```

`README.md` and `docs/claims-ledger.md` contain mixed, multi-goal edits. Read
their complete diffs, then stage them as a separate reviewed documentation
commit after reconciling every row; do not hunk-pick blindly. The report and
figure commit may need a follow-up once ledger links resolve from a committed
source. Do not rewrite the evaluator source SHA in the measured manifest.

## 5. Demo and video source (privacy review required)

The 19 redacted S3/S4 JSONL captures require manual human review before
staging. Keep original unredacted captures and temporary files out of Git.
The existing 46-second reconstructed preview is **not** final evidence and
must not be staged as the professor's before/after recording. After review:

```sh
git add -- Cargo.toml src/main.rs src/bin/sqring.rs src/init.rs \
  demo/RUNBOOK.md demo/codex-config-before.toml demo/codex-config-after.toml \
  demo/dashboard.html demo/mock_rug_pull.py demo/run_scripted_scenarios.py \
  demo/scripted-scenarios-2026-10-15.json demo/test_codex_config.py \
  docs/design/harness-init.md docs/design/phase-d-before-after.md \
  docs/design/demo-before-after-video.md docs/design/video-data-export.md \
  docs/benchmarks/phase-d-codex-e2e-2026-10-15.md \
  docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review \
  scripts/export-video-data.py scripts/test-export-video-data.py \
  scripts/preserve-phase-d-capture.py scripts/test-preserve-phase-d-capture.py \
  scripts/summarize-live-s3-s4.py video/README.md video/STORYBOARD.md \
  video/RECORDING-RUNBOOK.md video/CAPTURE-PRIVACY-CHECKLIST.md \
  video/remotion/package.json video/remotion/package-lock.json \
  video/remotion/remotion.config.ts video/remotion/src video/remotion/tsconfig.json \
  video/remotion/eslint.config.mjs video/remotion/.prettierrc video/remotion/.gitignore
git diff --cached --name-status
git diff --cached
git commit -m "demo: prepare evidence-gated live Codex video"
```

The strict export will intentionally fail until its evidence **and ledger**
are committed. Run `python3 scripts/export-video-data.py --require-committed`
**after** the reviewed docs/ledger and demo commits, not while those files
remain staged/uncommitted; do not bypass its failure.
Record real Codex footage separately, redact it, audit it, and only then make
a final capture commit. The scripted S1 fallback must be visibly labelled.

## Final integration and closeout

Once these groups are reviewed and the working tree is clean, merge (do not
cherry-pick or rebase) the CI branch into the main submission line, resolving
the known `docs/claims-ledger.md` overlap by inspecting all three stages.
Verify every cited SHA remains an ancestor. Only after the user pushes that
final merged SHA, inspect both workflow runs on exactly that SHA. Goals 12 and
13 remain open if either workflow fails or is still running.
