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
| S0 | Inventory, reviewed checkpoint commits, Linux handoff | Exact-SHA branch push and CI result | `d47271d` and preregistration `35f3bc7` pushed/tagged. Later isolated repair commit `7b4d7f5` passed all seven standard CI jobs; the final integration SHA still needs both standard and dedicated Linux workflows green. |
| S1 | Zero timebox: retain v1 and synchronous ANN; publish measured limits; conservative server cap; full-cap recovery test | Limits disclosed, default test passes; Linux remains separately pending | Narrowed local gate passes: dense full-cap test and fmt/build/tests/clippy/clean coverage 95.66%; Linux pending |
| S2 | W1 pre-registration before new win-plan measurements | Protocol committed and exact SHA recorded before measurement | Protocol committed/tagged at `35f3bc7`; later amendments were committed locally. W3 labelled retrieval was measured; registered Linux W2 remains unmeasured. |
| S3 | Compatibility installed clients need; Codex then OpenCode init/integration | Record installed versions; real clients handshake/list through gateway | Codex 0.147.0 and isolated OpenCode 1.1.25 probe sent 2025-06-18 / 2025-11-25; gateway echoed both and tools/list succeeded. `sqring init` print-only snippets and distinct IDs now pass local unit tests, uncommitted. Installed and clean npm OpenCode arm64 binaries fail code-signature verification (exit 137); no 20-trial model-tool-call result. Generated configs have not been exercised by both real clients. |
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
- [x] Human committed pre-registration before new measurements and recorded SHA `35f3bc7`.
- [x] Human pushed and recorded exact-commit [standard](https://github.com/somuai/SQRing/actions/runs/38481957507) and [dedicated Linux](https://github.com/somuai/SQRing/actions/runs/38481957463) CI conclusions: both failed.
- [ ] Linux forced io_uring, fallback, registered-buffer and security jobs green.
- [ ] Installed OpenCode executable/config repaired and the complete generated-config real-client compatibility suite passes. `sqring init` unit tests and a local CLI smoke pass; Linux/CI and real-client end-to-end remain.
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

## 2026-10-17 readiness amendment (append-only status, not a protocol change)

The latest verified standard CI on `44e0812f` failed `Rust checks` at two
constant-valued Goal 11 fixture assertions. Coverage, fixed-environment
benchmark, conformance, container smoke, kqueue parity, and soak jobs passed
on that SHA. A local compile-time-assertion repair and a separate W3 type-alias
lint repair have not yet been pushed or verified by Linux CI. Goals 12/13
therefore remain open on the eventual submission SHA.

T9 A/A, Redis concurrency sweep, per-request profiling, and registered W2
overhead remain unmeasured on a qualifying Linux host. The Azure for Students
quota request was denied; the friend-host handoff is prepared but has not
returned a qualified preflight or measurements. No io_uring-versus-epoll
performance claim is authorized.

The 46-second side-by-side Remotion review cut is local and provisional.
Its memory scene is scripted MCP behavior, while cache and integrity scenes
derive from uncommitted, redacted local Codex captures. A literal live
before/after recording, privacy review, committed raw evidence, and final
render remain the S6 gate. The report draft and claims checker exist, but
some raw sources and the approved pitch are still uncommitted/missing.

Priority now is (1) exact-SHA full CI, (2) privacy-reviewed live demo and
clean-checkout recording, (3) committed evidence and report, then (4) T9
only if a host passes its unchanged preflight and A/A gates. The Oct 20
internal code freeze and Oct 29 submission date remain in force until the
user supplies replacement dates; this amendment changes priority, not
pre-registration or thresholds.

## 2026-10-17 evidence checkpoint and sequencing update

This addendum updates execution order without changing the recorded
2026-10-20 code freeze or 2026-10-29 submission date; any date extension
requires an explicit new deadline. T9 is **not** the sole remaining item.

| Item | Verified state | Next gate |
|---|---|---|
| CI closeout | Standard run `38875479742` at `44e0812f` failed Rust checks. Repair commit `7b4d7f5` then passed all seven standard CI jobs in [run 39060895240](https://github.com/somuai/SQRing/actions/runs/39060895240), but remains on an isolated branch without a same-SHA dedicated Linux run. | Both full CI workflows green on the **same final submission SHA**. |
| T9 and W2 Linux | Prepared runner, no qualified-host A/A, sweep, syscall/profile or gateway-overhead data. Azure student Dpsv6 request failed `ResourceNotAvailableForOffer`. | A qualifying four-core Linux host, pilot-first run and unchanged pre-registered gates; otherwise mark unmeasured. |
| Retrieval evidence | W3 evaluator source is committed at `4de77fd`; compact result and raw-backed report rows remain uncommitted. | Reviewed evidence commit, rerun claims checker and exact-SHA CI. |
| Demo | A 46-second evidence-labelled Remotion review cut exists locally. S1 is scripted MCP; S3/S4 local Codex captures remain uncommitted pending privacy review. | Literal live split-screen footage where available, approved capture hashes, final render and SHA-256. |
| Report | Draft and generated figures exist; checker currently resolves 76 source tags and selected raw-backed tables, with manual checks explicitly listed. | Approved-pitch comparison, manual raw-number review, final CI/T9 status, bibliography and final source SHA. |

Priority through the existing freeze: repair/integrate CI; review and commit
W3/demo evidence; capture the professor's literal before/after terminal shot;
then finalize figures, claims and video. T9 may run in parallel only on a
qualified host and must not delay a truthful demo/report. The REA note is a
bounded developer investigation, not a release feature or new claim.
