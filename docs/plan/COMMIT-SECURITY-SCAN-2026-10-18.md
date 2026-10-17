# Focused committed-history and private-artifact scan (2026-10-18)

Read-only scan; no `gitleaks` or `trufflehog` was installed. Fallback `git grep -IlE` on all 79 reachable commits searched high-confidence OpenAI/GitHub/AWS token, PEM private-key, and long Bearer-token patterns, printing filenames only; it found no matches. This is not a complete secret-audit guarantee. A filename scan over all reachable commit trees found no raw Phase D capture directory, `video/out/` preview, project-local `sqring-*.config.toml`, Goal 12 cache/dataset, `portfolio/`, or `.DS_Store`. The final merge result does not yet exist, so its scan is pending; `scripts/submission-merge-gate.sh` repeats the checks on that tree.

## Four new local commits: changed file list and Git blob size

| Commit | Path | Blob bytes |
|---|---|---:|
| `452f8e6` | `docs/preregistration.md` | 13233 |
| `34aba5f` | `docs/benchmarks/T9-FRIEND-RUNBOOK.md` | 16777 |
| `34aba5f` | `docs/benchmarks/t9-linux-runbook.md` | 34874 |
| `34aba5f` | `docs/design/azure-t9-provisioning.md` | 2483 |
| `34aba5f` | `docs/design/t9-friend-handoff-hardening.md` | 2280 |
| `34aba5f` | `docs/design/t9-friend-handoff.md` | 2249 |
| `34aba5f` | `docs/design/t9-linux-diagnosis.md` | 10719 |
| `34aba5f` | `scripts/azure-create-t9-vm.sh` | 5264 |
| `34aba5f` | `scripts/azure-delete-t9.sh` | 756 |
| `34aba5f` | `scripts/bench-host-preflight.sh` | 5609 |
| `34aba5f` | `scripts/fixtures/t9-azure-quota-sample.json` | 607 |
| `34aba5f` | `scripts/friend-host-check.sh` | 4379 |
| `34aba5f` | `scripts/make-t9-bundle.sh` | 7060 |
| `34aba5f` | `scripts/pull-results.sh` | 1731 |
| `34aba5f` | `scripts/setup-linux-bench-host.sh` | 2758 |
| `34aba5f` | `scripts/t9-azure-quota.py` | 2984 |
| `34aba5f` | `scripts/t9-pilot-estimate.py` | 4295 |
| `34aba5f` | `scripts/t9-run-azure.sh` | 678 |
| `34aba5f` | `scripts/t9-run-local-linux.sh` | 21710 |
| `34aba5f` | `scripts/t9-run.sh` | 22407 |
| `34aba5f` | `scripts/t9-smt-isolation.sh` | 4194 |
| `34aba5f` | `scripts/t9-stage-disk.sh` | 1743 |
| `34aba5f` | `scripts/test-friend-host-check.py` | 3563 |
| `34aba5f` | `scripts/test-t9-azure-quota.py` | 1303 |
| `34aba5f` | `scripts/test-t9-friend-handoff.py` | 1639 |
| `34aba5f` | `scripts/verify-t9-return.sh` | 7706 |
| `0afb94c` | `crates/sqring-bench/src/bin/w3-longmemeval-retrieval.rs` | 22876 |
| `0afb94c` | `crates/sqring-memory/src/bin/t9-hnsw-sweep.rs` | 18344 |
| `0afb94c` | `docs/benchmarks/t9-hnsw-macos-exploratory-2026-10-15-goal12-round2.json` | 3058 |
| `0afb94c` | `docs/benchmarks/t9-hnsw-macos-exploratory-2026-10-15-synthetic-round2.json` | 1980 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/goal12-1024-m16-efc256-efs512.json` | 2469 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/goal12-1024-m16-efc512-efs1024.json` | 2451 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/goal12-1024-m32-efc256-efs512.json` | 2469 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/goal12-1024-m32-efc512-efs1024.json` | 2451 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/summary.json` | 6996 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/synthetic-1024-m16-efc256-efs512.json` | 1306 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/synthetic-1024-m16-efc512-efs1024.json` | 1334 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/synthetic-1024-m32-efc256-efs512.json` | 1320 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/synthetic-1024-m32-efc512-efs1024.json` | 1289 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/synthetic-1536-m16-efc256-efs512.json` | 1314 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/synthetic-1536-m16-efc512-efs1024.json` | 1302 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/synthetic-1536-m32-efc256-efs512.json` | 1314 |
| `0afb94c` | `docs/benchmarks/t9-recall-round3-macos-2026-10-15/synthetic-1536-m32-efc512-efs1024.json` | 1287 |
| `0afb94c` | `docs/benchmarks/w3-longmemeval-macos-2026-10-15.json` | 13925 |
| `0afb94c` | `docs/benchmarks/w3-longmemeval-macos-2026-10-16.json` | 13926 |
| `0afb94c` | `docs/benchmarks/w3-longmemeval-report-2026-10-15.md` | 6457 |
| `0afb94c` | `docs/benchmarks/w3-longmemeval-report-2026-10-16.md` | 3060 |
| `0afb94c` | `docs/design/goal-14-report-skeleton.md` | 806 |
| `0afb94c` | `docs/design/report-figures.md` | 921 |
| `0afb94c` | `docs/design/t9-recall-round2.md` | 2248 |
| `0afb94c` | `docs/design/t9-recall-round3.md` | 1476 |
| `0afb94c` | `docs/report/PROJECT-REPORT-DRAFT.md` | 35009 |
| `0afb94c` | `docs/report/figures/architecture.mmd` | 481 |
| `0afb94c` | `docs/report/figures/hnsw-recall-PROVISIONAL.png` | 76078 |
| `0afb94c` | `docs/report/figures/preflight-scaling.png` | 60335 |
| `0afb94c` | `docs/report/figures/recovery-stage-breakdown.png` | 50174 |
| `0afb94c` | `scripts/check-report-claims.py` | 7635 |
| `0afb94c` | `scripts/generate-report-figures.py` | 4755 |
| `0afb94c` | `scripts/t9-recall-round2-input.py` | 5770 |
| `0afb94c` | `scripts/t9-recall-round3.py` | 3154 |
| `0afb94c` | `scripts/test-t9-recall-round2-input.py` | 2901 |
| `a63ded3` | `Cargo.toml` | 1898 |
| `a63ded3` | `demo/RUNBOOK.md` | 5187 |
| `a63ded3` | `demo/codex-config-after.toml` | 703 |
| `a63ded3` | `demo/dashboard.html` | 4620 |
| `a63ded3` | `demo/mock_rug_pull.py` | 2291 |
| `a63ded3` | `demo/run_scripted_scenarios.py` | 12092 |
| `a63ded3` | `demo/scripted-scenarios-2026-10-15.json` | 2672 |
| `a63ded3` | `demo/test_codex_config.py` | 1126 |
| `a63ded3` | `docs/benchmarks/phase-d-codex-e2e-2026-10-15.md` | 8356 |
| `a63ded3` | `docs/design/demo-before-after-video.md` | 3929 |
| `a63ded3` | `docs/design/harness-init.md` | 2665 |
| `a63ded3` | `docs/design/phase-d-before-after.md` | 1518 |
| `a63ded3` | `docs/design/video-data-export.md` | 927 |
| `a63ded3` | `scripts/export-video-data.py` | 6431 |
| `a63ded3` | `scripts/preserve-phase-d-capture.py` | 5140 |
| `a63ded3` | `scripts/summarize-live-s3-s4.py` | 3862 |
| `a63ded3` | `scripts/test-export-video-data.py` | 1045 |
| `a63ded3` | `scripts/test-preserve-phase-d-capture.py` | 992 |
| `a63ded3` | `src/bin/sqring.rs` | 175 |
| `a63ded3` | `src/init.rs` | 10417 |
| `a63ded3` | `src/main.rs` | 30072 |
| `a63ded3` | `video/CAPTURE-PRIVACY-CHECKLIST.md` | 2987 |
| `a63ded3` | `video/README.md` | 1803 |
| `a63ded3` | `video/RECORDING-RUNBOOK.md` | 7806 |
| `a63ded3` | `video/STORYBOARD.md` | 4788 |
| `a63ded3` | `video/remotion/.gitignore` | 110 |
| `a63ded3` | `video/remotion/.prettierrc` | 66 |
| `a63ded3` | `video/remotion/eslint.config.mjs` | 79 |
| `a63ded3` | `video/remotion/package-lock.json` | 190877 |
| `a63ded3` | `video/remotion/package.json` | 753 |
| `a63ded3` | `video/remotion/remotion.config.ts` | 371 |
| `a63ded3` | `video/remotion/src/Composition.tsx` | 7336 |
| `a63ded3` | `video/remotion/src/Root.tsx` | 152 |
| `a63ded3` | `video/remotion/src/index.ts` | 109 |
| `a63ded3` | `video/remotion/tsconfig.json` | 368 |

## Sensitive untracked file sizes (not in any reachable commit)

These remain local. Do not stage them without the documented human privacy review. The `s3-s4-review` directory contains 19 JSONL capture files; other raw protocol/transcript files are separate.

| Path | Local bytes |
|---|---:|
| `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-1-final.txt` | 36 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/upstream-direct-process.txt` | 60 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/transcript.jsonl` | 17484 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-2-events.jsonl` | 2157 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-3-events.jsonl` | 2309 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-3-final.txt` | 36 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/README.md` | 1507 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/summary.json` | 8867 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-after-2.jsonl` | 1218 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-after-audit-2.jsonl` | 2054 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/PRIVACY-REVIEW.md` | 3075 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-before-1.jsonl` | 2006 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-before-3.jsonl` | 1847 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-after-1.jsonl` | 1386 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-after-audit-3.jsonl` | 2084 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-after-audit-1.jsonl` | 2023 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-after-3.jsonl` | 1611 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-before-2.jsonl` | 1700 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-before-1b.jsonl` | 2023 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-before-2.jsonl` | 1828 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/README.md` | 2195 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-after-1.jsonl` | 1384 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-before-2.jsonl` | 1673 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-after-3.jsonl` | 1438 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/manifest.json` | 8047 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-before-3.jsonl` | 1703 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-after-2.jsonl` | 1405 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-gateway-audit-clean.jsonl` | 1668 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-before-3.jsonl` | 2038 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-before-1.jsonl` | 1978 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-1-events.jsonl` | 2443 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/manifest.json` | 4713 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/after-s3-codex-protocol.jsonl` | 17450 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-2-final.txt` | 36 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/transcript2.jsonl` | 16590 |
| `docs/benchmarks/phase-d-live-codex-2026-10-16/upstream-direct-protocol.jsonl` | 13687 |
| `video/out/sqring-before-after-preview.mp4` | 1214782 |

`~/.codex/sqring-*.config.toml` is outside this repository; the repository-tree scan does not inspect or alter those local profiles. The Git path scan confirms no matching profiles are committed under the repository.

## Personal-path/email filename scan across reachable history

A second read-only `git grep -IlEi` scan across reachable commit trees searched
for the local home-path prefix, `@gmail`, and `@kiit`, printing filenames only.
It found the home-path prefix in **21** distinct files, `@gmail` in **2**
vendored Monoio manifest files, and `@kiit` in **0** files (23 distinct files
in total). These are pattern hits, not verified credentials or a claim that
the Gmail strings identify the user. The hits are:

- `demo/RESULTS.md`
- `demo/RUNBOOK.md`
- `demo/codex-config-after.toml`
- `demo/codex-config-before.toml`
- `demo/test_codex_config.py`
- `docs/benchmarks/deadline-quality-macos-2026-10-14.txt`
- `docs/benchmarks/preflight-build-macos-2026-10-13.txt`
- `docs/benchmarks/preflight-clippy-macos-2026-10-13.txt`
- `docs/benchmarks/preflight-compact-macos-2026-10-13.txt`
- `docs/benchmarks/preflight-coverage-macos-2026-10-13.txt`
- `docs/benchmarks/preflight-differential-2000-macos-2026-10-13.txt`
- `docs/benchmarks/preflight-incremental-macos-2026-10-13-final.txt`
- `docs/benchmarks/preflight-incremental-macos-2026-10-13-verified.txt`
- `docs/benchmarks/preflight-incremental-macos-2026-10-13.txt`
- `docs/benchmarks/preflight-registered-build-macos-2026-10-13.txt`
- `docs/benchmarks/preflight-rss-macos-2026-10-13.txt`
- `docs/benchmarks/preflight-shard-delay-macos-2026-10-13.txt`
- `docs/benchmarks/preflight-sigkill-macos-2026-10-13.txt`
- `docs/benchmarks/t9-linux-runbook.md`
- `docs/plan/S0-HANDOFF.md`
- `video/RECORDING-RUNBOOK.md`
- `third_party/monoio/Cargo.toml`
- `third_party/monoio/Cargo.toml.orig`

No such absolute path currently occurs in `docs/report/*.md`; the dry-run
report-path converter therefore proposed zero edits. Existing history is not
rewritten: changing present-day prose would not remove a path from old commits.
