# S0 review and human git/CI commands

2026-10-14 IST. Verified live remote: https://github.com/somuai/SQRing.git.
Default branch: main. Local branch: codex/phase-a-recovery-checkpoint at ea94ca0.
Live setup branch: ce7c35e495b6e270f983862a9fefc45a8a51654a. The recovery branch
has no live remote ref. Unpushed commits relative to the setup branch:

```text
ea94ca0 Checkpoint Phase A preflight and capacity evidence
2fc3dd2 fix: avoid ANN rebuild during persistent preflight
71ca079 demo: add Codex gateway comparison runbook
```

No git mutation or Actions dispatch was performed for S0. `S0-INVENTORY.md`
lists all modified/untracked paths and classifies unrelated portfolio/OS files.
It is a local review inventory; the staging lists below intentionally omit it.
Do not use `git add .`, `git add -A`, or broad docs/crates directory staging.

## Suggested commit groups

1. Recovery single-build/diagnostics, bounded server defaults, queue/soak metrics,
   Linux verification preparation and measured limits. Some source files contain
   both measurement and operational edits; keep this as one reviewed checkpoint
   rather than implying the paths are already separately staged.
2. The archived plans, revised calendar and pre-registration. This second commit
   must precede all new W2/W3 measurements. Record its SHA in the raw manifests.
3. S3's metadata-only client probe and observed compatibility note, after
   reviewing the temporary-client caveat. This is not part of the two
   commit groups authorized for the preregistration branch push.

Inspect the exact staged diff before each commit; leave unrelated files intact.
Run from `/Users/soumyajitghosh/Downloads/SQRing` on the existing branch:

```sh
git -c core.fsmonitor=false -c core.untrackedCache=false status --short --untracked-files=all
git branch --show-current
git add -- \
  .github/workflows/preflight-linux-verify.yml \
  crates/sqring-bench/src/bin/goal11-soak.rs \
  crates/sqring-memory/src/lib.rs \
  crates/sqring-persist/src/lib.rs \
  crates/sqring-shard/src/lib.rs \
  deploy/config.json README.md \
  src/http.rs src/main.rs src/production.rs \
  tests/default_capacity_recovery.rs \
  scripts/linux-verify.sh scripts/phase-a-soak-linux.sh \
  docs/claims-ledger.md docs/design/phase-0-open-gates.md \
  docs/design/preflight-linux-verification.md \
  docs/design/recovery-checkpoint-followup.md \
  docs/design/deadline-cap-defaults.md \
  docs/benchmarks/binary-vector-prototype-macos-2026-10-13.txt \
  docs/benchmarks/checkpoint-highwater-macos-2026-10-13.txt \
  docs/benchmarks/checkpoint-queue-10k-macos-2026-10-13.txt \
  docs/benchmarks/checkpoint-queue-macos-2026-10-13.txt \
  docs/benchmarks/recovery-single-build-macos-2026-10-13.txt \
  docs/benchmarks/recovery-stage-macos-2026-10-13.txt \
  docs/benchmarks/recovery-hypotheses-macos-2026-10-14.txt \
  docs/benchmarks/default-cap-test-macos-2026-10-14.txt \
  docs/benchmarks/deadline-quality-macos-2026-10-14.txt
git diff --cached --check
git diff --cached --stat
git diff --cached
git commit -m "Bound server defaults and document recovery limits"

git add -- docs/preregistration.md \
  docs/plan/MASTER-PLAN.md docs/plan/PHASES-A-H.md \
  docs/plan/RECOVERY-FOLLOWUP.md docs/plan/WIN-PLAN.md \
  docs/plan/S0-HANDOFF.md
git diff --cached --check
git diff --cached
git commit -m "Preregister deadline-scoped gateway and retrieval evaluation"

git add -- docs/design/s3-installed-stdio-compatibility.md scripts/probe-mcp-stdio.py
git diff --cached --check
git diff --cached
git commit -m "Record installed-client stdio compatibility evidence"
git rev-parse HEAD
```

Copy the second commit SHA into measurement manifests as `protocol_commit`.
The protocol remains unregistered until the human makes this commit.

## Push and exact-commit standard CI

After reviewing both commits, the human can push once:

```sh
git push -u origin codex/phase-a-recovery-checkpoint
sqring_reviewed_sha=$(git rev-parse HEAD)
gh run list --repo somuai/SQRing --workflow ci.yml \
  --branch codex/phase-a-recovery-checkpoint --commit "$sqring_reviewed_sha" \
  --json databaseId,headSha,status,conclusion,url
gh run watch <RUN_ID> --repo somuai/SQRing --exit-status
gh run view <RUN_ID> --repo somuai/SQRing \
  --json headSha,status,conclusion,url,jobs
```

Replace `<RUN_ID>` with the returned numeric ID and check headSha equals the
reviewed SHA. Standard `ci.yml` triggers on push without a branch filter.
Its six jobs include benchmarks/soak as well as quality checks; review Actions
budget before choosing to push. No pre-registration results should be inferred
from those existing historical-condition jobs.

Required standard jobs: `rust` (Rust checks, gateway, restricted op sets,
forced io_uring/epoll, ordinary/fixed buffers, SIGKILL and clean coverage),
`goal6-kqueue`, `goal8-container`, and `goal11-inspector`. Record actual outcomes
of the existing `goal11-benchmark` and `goal11-soak` jobs as well; they are not
the new one-hour or preregistered experiments.

## Dedicated Phase A branch push trigger

Live GitHub API returned HTTP 404 for
`.github/workflows/preflight-linux-verify.yml?ref=main`. The local file now
declares `push` restricted to `codex/phase-a-recovery-checkpoint` in addition
to `workflow_dispatch`. [GitHub's push-event documentation](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#push)
states that branch push workflows can run without the workflow on the default
branch. On the first human push, look for **both** standard and dedicated runs
at the exact reviewed SHA:

```sh
gh run list --repo somuai/SQRing --workflow preflight-linux-verify.yml \
  --branch codex/phase-a-recovery-checkpoint --commit "$sqring_reviewed_sha" \
  --json databaseId,headSha,status,conclusion,url
gh run watch <DEDICATED_RUN_ID> --repo somuai/SQRing --exit-status
```

`workflow_dispatch` stays available, but manual dispatch still requires the
workflow on `main` first:
[GitHub's manual-run requirement](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow).
The branch push is the active path until that happens. Do not claim a job ran
or passed before GitHub reports the exact-SHA conclusion.

Required dedicated jobs: linux-drivers for io-uring-runtime and legacy-runtime,
plus kernel-policy for both buffer builds/setup-denied fallback. Alternatively
run `bash scripts/linux-verify.sh` on the recorded Linux host and preserve the
output. The instructions must not turn a fallback into an io_uring pass.

`phase-a-soak-linux.sh` now declares 3,600 measured seconds plus 60-second warmup,
revised before execution to match the Oct 18 plan. Its 512-record per-agent
retention exercises WAL/checkpoint rollover without ANN activation; do not call
it an ANN soak. Record its reviewed source SHA. No soak has been run by this handoff.

## Approval and pending gates

Local tests cannot close Linux CI. S0's exact-SHA run gate and S2's committed-
protocol gate remain pending human action. S3 has begun: installed-client
stdio versions and successful gateway handshakes/tool discovery are recorded
in `../design/s3-installed-stdio-compatibility.md`. The installed OpenCode
binary/config and `sqring init` remain to be resolved.
Keep snapshot v1, synchronous ANN and measured stall limits disclosed; these
scale limits do not block the small-store demo once functional/client gates pass.
