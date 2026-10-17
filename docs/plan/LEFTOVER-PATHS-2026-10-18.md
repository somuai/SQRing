# Main-checkout leftover-path inventory (2026-10-18)

Read-only status snapshot before integration. Recommendations are not staging decisions. The four local commits remain unpushed; no merge exists. `portfolio/` and `.DS_Store` do not appear in this status; both are present in the local `.git/info/exclude` (lines 9 and 7 respectively).

| Status | Path | Recommendation |
|---|---|---|
| M | `.github/workflows/ci.yml` | Leave unstaged: overlaps green CI branch; compare/resolve during clean integration, not a duplicate commit. |
| M | `README.md` | Review, then commit in docs/ledger group; ledger includes the new soak row. |
| M | `crates/sqring-bench/src/bin/goal11-benchmark.rs` | Leave unstaged: overlaps green CI branch; compare/resolve during clean integration, not a duplicate commit. |
| M | `docs/claims-ledger.md` | Review, then commit in docs/ledger group; ledger includes the new soak row. |
| M | `docs/plan/MASTER-PLAN.md` | Review, then commit in docs/ledger group; ledger includes the new soak row. |
| ?? | `docs/benchmarks/ci-local-verification-2026-10-17.md` | Review, then commit in CI evidence/docs group. |
| ?? | `docs/benchmarks/goal11-soak-44e0812-2026-10-16.json` | Verify artifact hash, then commit in soak evidence group. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/README.md` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/after-s3-codex-protocol.jsonl` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-1-events.jsonl` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-1-final.txt` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-2-events.jsonl` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-2-final.txt` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-3-events.jsonl` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/fresh-after-3-final.txt` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/manifest.json` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/PRIVACY-REVIEW.md` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/README.md` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/manifest.json` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-after-audit-1.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-after-audit-2.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-after-audit-3.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-before-1b.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-before-2.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-before-3.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s3-gateway-audit-clean.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-after-1.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-after-2.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-after-3.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-after-1.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-after-2.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-after-3.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-before-1.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-before-2.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-annotations-before-3.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-before-1.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-before-2.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/s4-before-3.jsonl` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/summary.json` | Leave untracked until human privacy review; if approved, separate demo-evidence commit. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/transcript.jsonl` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/transcript2.jsonl` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/upstream-direct-process.txt` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/phase-d-live-codex-2026-10-16/upstream-direct-protocol.jsonl` | Leave untracked; raw/private capture, do not stage without redaction review. |
| ?? | `docs/benchmarks/t9-hnsw-macos-exploratory-2026-10-15-goal12-v3-rerun.json` | Review raw data/claims, then commit in exploratory HNSW evidence group. |
| ?? | `docs/benchmarks/t9-hnsw-macos-exploratory-2026-10-15-goal12-v3.json` | Review raw data/claims, then commit in exploratory HNSW evidence group. |
| ?? | `docs/benchmarks/t9-hnsw-macos-exploratory-2026-10-15-synthetic-rerun.json` | Review raw data/claims, then commit in exploratory HNSW evidence group. |
| ?? | `docs/benchmarks/t9-hnsw-macos-exploratory-2026-10-15-synthetic.json` | Review raw data/claims, then commit in exploratory HNSW evidence group. |
| ?? | `docs/design/benchmark-claim-reconciliation.md` | Review, then commit with corresponding CI, T9, W2, or demo group. |
| ?? | `docs/design/ci-clippy-constant-assertions.md` | Review, then commit with corresponding CI, T9, W2, or demo group. |
| ?? | `docs/design/codex-after-stdio-demo-reliability.md` | Review, then commit with corresponding CI, T9, W2, or demo group. |
| ?? | `docs/design/linux-vm-correctness-fallback.md` | Review, then commit with corresponding CI, T9, W2, or demo group. |
| ?? | `docs/design/rea-compatibility-spike.md` | Leave alone; exploratory/out-of-scope note unless explicitly included in report. |
| ?? | `docs/design/s3-installed-stdio-compatibility.md` | Review, then commit with corresponding CI, T9, W2, or demo group. |
| ?? | `docs/design/submission-merge-gate.md` | Review, then commit with corresponding CI, T9, W2, or demo group. |
| ?? | `docs/design/w2-macos-readiness.md` | Review, then commit with corresponding CI, T9, W2, or demo group. |
| ?? | `docs/plan/PENDING-COMMIT-ORDER-2026-10-17.md` | Review/update, then commit in integration-plan/docs group. |
| ?? | `docs/plan/S0-INVENTORY.md` | Review/update, then commit in integration-plan/docs group. |
| ?? | `docs/plan/SUBMISSION-INTEGRATION.md` | Review/update, then commit in integration-plan/docs group. |
| ?? | `docs/plan/ci-fix-only.patch` | Add to local .git/info/exclude after review; temporary index patch, never commit. |
| ?? | `docs/report/MANUAL-NUMERIC-REVIEW.md` | Review, then commit in report group. |
| ?? | `scripts/lima-guest-correctness.sh` | Review, then commit in Linux correctness/T9 kit group. |
| ?? | `scripts/lima-linux-correctness.sh` | Review, then commit in Linux correctness/T9 kit group. |
| ?? | `scripts/probe-mcp-stdio.py` | Review, then commit in Phase D demo group. |
| ?? | `scripts/submission-merge-gate.sh` | Leave alone pending explicit review. |
| ?? | `scripts/t9-w2-paired-summary.py` | Review, then commit in W2/T9 tooling group. |
| ?? | `scripts/w2-macos-readiness.sh` | Review, then commit in W2/T9 tooling group. |
| ?? | `video/data.json` | Leave untracked until regenerated from committed ledger and verified; then decide demo-data commit. |
| ?? | `video/out/sqring-before-after-preview.mp4` | Add to local .git/info/exclude after review; generated preview, never commit. |
| ?? | `video/remotion/README.md` | Review, then commit in demo/video group. |

Do not run the merge gate until the checkout is clean by reviewed, scoped commits or an explicitly chosen clean worktree. Do not stash, reset, or discard these paths automatically.
