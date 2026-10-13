# SQRing master plan

Updated 2026-10-14 IST from the user's merged sequence and deadline revision.
Code freeze: **2026-10-20 23:59 IST**. Final submission: **2026-10-29**;
submission time is unspecified. After freeze: final measurements, recording,
and writing only; no new features. Report after each day's work and flag slips
with a proposed cut. The user separately authorized the two S0 commits,
preregistration tag, and branch push; no product publishing is authorized.

Customer: a developer using Codex CLI or OpenCode with MCP servers. Demonstrate
the same task direct to an upstream and through SQRing, with claims traceable to
`../claims-ledger.md`. MCP traffic is the visibility boundary. Customer-facing
performance and security claims require measured evidence.

| Stage | Revised scope | Gate | Current state |
|---|---|---|---|
| S0 | Inventory, reviewed checkpoint commits, Linux handoff | Exact-SHA branch push and CI result | First checkpoint `d47271d`; preregistration commit and exact-SHA CI pending |
| S1 | Zero timebox: retain v1 and synchronous ANN; publish measured limits; conservative server cap; full-cap recovery test | Limits disclosed, default test passes; Linux remains separately pending | Narrowed local gate passes: dense full-cap test and fmt/build/tests/clippy/clean coverage 95.66%; Linux pending |
| S2 | W1 pre-registration before new win-plan measurements | Protocol committed and exact SHA recorded before measurement | Protocol prepared for the authorized preregistration commit; no new measurements yet |
| S3 | Compatibility installed clients need; Codex then OpenCode init/integration | Record installed versions; real clients handshake/list through gateway | Started: Codex 0.147.0 and isolated official OpenCode 1.1.25 sent 2025-06-18 / 2025-11-25; gateway echoed both, tool discovery succeeded. Installed OpenCode binary/config need repair; init generator and live demo remain. |
| S4 | One direct/gateway overhead condition; profiling fixes; minimal hybrid retrieval; BM25/dense/hybrid Recall@k/NDCG; demo scenarios/token metrics | Compare to pre-registered thresholds; raw artifacts | Not started |
| S5 | Linux evidence, reproducible commands, one-hour persistent soak | Recorded platform/driver, clean-checkout reproduction | Scripts prepared; dedicated host and run pending |
| S6 | Demo scripts, small offline dashboard, storyboard, fallback recording | Ledger-backed statements; reproducible `make demo` | Existing demo runbook only; revised package pending |
| S7 | README/mentor materials; W5 and publish readiness as a written roadmap | Honest pass/fail/pending table | Not started; no launch checks or publishing execution authorized |

## Calendar and daily gates

- Oct 14: S1 limits-only follow-up, S0 and S2. Two commits, tag and branch push explicitly authorized by the user.
- Oct 15: C1 scoped to installed clients; Codex integration.
- Oct 16: OpenCode integration; upstream fixture and scenario scripts.
- Oct 17: scenario runs, token metrics, minimal dashboard.
- Oct 18: Linux overhead/retrieval evaluation; start one-hour soak.
- Oct 19: fixes, ledger, README draft.
- Oct 20: code freeze, `make demo`, fallback recording by 23:59 IST.
- Oct 21–29: final measurements, recording and writing; submission time pending.

## Cuts already accepted

- Snapshot v2 and background ANN recovery: cut; measured stalls/recovery disclosed.
- Soak: one hour; no 24-hour reliability claim.
- Competitor installation: one-hour limit; skip unavailable systems and record why.
- Reranker and directory submissions: deferred under explicit user scope revision.
- W5/G: roadmap and commands only, not executed in this deadline sequence.
- C1: actual installed client compatibility; broad spec migration is outside scope.

Never cut pre-registration, the claims ledger, or Linux evidence for an io_uring
claim. Drop an unsupported claim rather than borrowing Mac evidence. Preserve
registered-buffer, SQPOLL, zero-copy, Redis/epoll, Dragonfly variance and local
judge negative/limited results. The earlier goal-12 dataset run is preserved.

## Checklist

- [x] Read AGENTS.md and claims ledger.
- [x] Verify remote slug `somuai/SQRing`, default branch `main` live.
- [x] Verify dedicated manual workflow is absent on main; add a branch-scoped push trigger alongside existing standard push CI.
- [x] Exact local inventory and explicit two-group staging commands prepared.
- [x] Server default cap/limits/full-cap recovery behavior verified locally.
- [x] S2 protocol draft with fixed conditions/thresholds/kill criteria prepared.
- [x] First checkpoint staged only SQRing paths; portfolio and OS files are excluded locally.
- [ ] Human commits pre-registration before new measurements and records SHA.
- [ ] Human pushes and records exact-commit CI URL and conclusion.
- [ ] Linux forced io_uring, fallback, registered-buffer and security jobs green.
- [ ] Installed OpenCode executable/config repaired, init generator built, and the complete real-client compatibility suite passes.
- [x] Installed-client stdio protocol versions captured through a metadata-only relay; gateway returned both requested versions and tool discovery succeeded (OpenCode used a verified, isolated copy of the installed release).
- [ ] Statistical/demo results and one-hour soak recorded.
- [ ] Freeze respected; video and writing use only ledger-backed evidence.

The archived phase prompts in this directory describe the earlier broader scope;
the dated revision in this file and `WIN-PLAN.md` takes precedence.

## Oct 14 report and exit criteria

Local output: `../benchmarks/deadline-quality-macos-2026-10-14.txt`. No new W2/W3
experiment ran. The before-code cap decision is in
`../design/deadline-cap-defaults.md`; source and limits are in checkpoint
`d47271d`.

Blockers for S3/D: human review/commit of the protocol, an exact-SHA push CI run
dispatched for S0, installed Codex/OpenCode availability/version inspection,
and whatever handshake/config compatibility those real clients require. Fix
actual correctness/test failures before moving on. The final Linux quality
conclusion remains required before formal reliability/security closeout.

Disclosed scale limitations that do not block the small-store harness demo:
format-v1 JSON cost, same-shard checkpoint queueing, synchronous ANN recovery,
no universal RTO, and logical-byte accounting not being a hard RSS bound. Keep
them in the limits table; do not present the cut implementations as complete.
S5 io_uring claims remain blocked on Linux evidence; if unavailable, drop the
claim and label the demo's actual legacy driver. W5/G remains a written roadmap.
