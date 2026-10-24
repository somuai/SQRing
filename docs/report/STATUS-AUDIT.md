# SQRing report Stage A — evidence/status audit

Audit performed 2026-10-20 against the repository, Git history, the claims ledger, benchmark artifacts, and GitHub Actions metadata. No report DOCX/PDF has been drafted in this stage. No commit or push was made.

## Evidence boundary

- Frozen CI candidate: `224e3262aa8fa383e7169bd293b2c3b8699af3c8`, tag `submission-candidate-1`.
- Verified with `gh run view`: standard CI run [39180186860](https://github.com/somuai/SQRing/actions/runs/39180186860) and dedicated Linux run [39180186855](https://github.com/somuai/SQRing/actions/runs/39180186855) both have that exact `headSha` and `success` conclusion. Standard CI's seven jobs and dedicated workflow's three jobs all succeeded. This is correctness, security-policy, conformance, coverage, and benchmark/soak workflow evidence; it is not a T9 or W2 performance result.
- Current checkout is `submission-docs` at `9d1355d6254cf12d244b6e1a5ff4ca7dbfbd69bb`, with `224e326` as ancestor. The only commits after the candidate are documentation/evidence commits `6693e2b` and `9d1355d`; the latter includes a committed raw soak artifact. The current worktree was clean at audit. The remote candidate branch remains at `224e326`. Later documentation commits have not been CI-verified; do not extend the CI claim to them.
- Main evidence index: [`docs/claims-ledger.md`](../claims-ledger.md). Source/design trail: [`docs/design/`](../design/), [`docs/benchmarks/`](../benchmarks/), and [`docs/preregistration.md`](../preregistration.md). The claims checker previously passed 83 source tags and selected W3/HNSW/preflight table checks; its known limits are listed below.

## Goal-by-goal status

“Done” means the scoped implementation or evaluation has evidence; it does not imply product superiority or a performance win. Commits are short IDs in the reachable repository history.

| Item | Status | Evidence and commit anchor | Audit qualification |
|---|---|---|---|
| Goal 1 — native memory model | Done | [`docs/design/goal-1.md`](../design/goal-1.md), `8eafe86` | Bounded episodic memory, exact retrieval, and opt-in tool-result cache. |
| Goal 2 — bounded hot tier | Done | [`docs/design/goal-2.md`](../design/goal-2.md), `2aeeefb` | Optional hot tier; authoritative memory semantics remain separately defined. |
| Goal 3 — MCP transports | Partial | [`docs/design/goal-3.md`](../design/goal-3.md), `c54647b` | stdio and Streamable HTTP exist, but the design note documents a compatibility gap for the newer stateless/MRTR protocol revision. Do not claim universal current-spec compatibility. |
| Goal 4 — thread-per-core sharding | Done | [`docs/design/goal-4.md`](../design/goal-4.md), `39aca87` | Single-owner shard routing and generation supervision are implemented and tested. |
| Goal 5 — transparent gateway | Done | [`docs/design/goal-5.md`](../design/goal-5.md), `a9f8e3b` | Gateway wrapping and explicit opt-in cache are implemented; caching is not enabled by default. |
| Goal 6 — persistence | Done, with limits | [`docs/design/goal-6.md`](../design/goal-6.md), `3508b98` | WAL/snapshot, atomic publication, replay, and driver parity are covered. Current snapshot is JSON v1; synchronous recovery/index rebuild and shard-owner checkpoint stalls remain documented limitations. |
| Goal 7 — restricted io_uring policy | Done | [`docs/design/goal-7.md`](../design/goal-7.md), `4de8611`; run 39180186855 | Exact candidate's io_uring and kernel-policy jobs passed; legacy parity also passed. No performance comparison follows. |
| Goal 8 — production hardening | Done | [`docs/design/goal-8.md`](../design/goal-8.md), `ac5505c`; standard run 39180186860 | Admission/health/metrics/shutdown/container smoke evidence exists. |
| Goal 9 — io_uring tuning | Done as a negative decision | [`docs/design/goal-9.md`](../design/goal-9.md), `322ab9a` | Measured options were rejected for declared workloads; this does not support a broad io_uring advantage claim. |
| Goal 10 — vector index | Done, with caveats | [`docs/design/goal-10.md`](../design/goal-10.md), `a4448d1`; round-3 artifacts in [`docs/benchmarks/t9-recall-round3-macos-2026-10-15/`](../benchmarks/t9-recall-round3-macos-2026-10-15/) at `0afb94c` | HNSW accelerator and exact fallback exist. Historical low synthetic recall remains; later recall-only checks are Mac exploratory and not labelled retrieval quality. Defaults were not changed. |
| Goal 11 — system evaluation | Done for recorded scope | [`docs/design/goal-11.md`](../design/goal-11.md), `715bdf3`; soak JSONs in ledger/artifacts | Redis/Dragonfly/native/persistence/Inspector/soak observations exist. Historical conditions have comparability and instability caveats; the 15-minute CI soak does not satisfy the registered one-hour W4 gate. |
| Goal 12 — answer-quality computation and closeout | Done for recorded local evaluation and CI closeout | [`docs/design/goal-12.md`](../design/goal-12.md), [`goal12-v3-summary.json`](../benchmarks/goal12-v3-summary.json), `41fa04c`; exact CI at `224e326` | 2,486 computed rows; licensed raw rows and cache remain external. Local Qwen answerer/judge scores are not comparable to published model-judged results. |
| Goal 13 — gateway security hardening | Done for documented controls and CI closeout | [`docs/design/goal-13.md`](../design/goal-13.md), `aa42b40`; exact CI at `224e326` | TOFU tool-integrity/quarantine, audit, and response-boundary controls have tests. Controls are bounded in scope, not complete prompt-injection defense or full authz. Its status text is stale (“verification in progress”). |
| Goal 14 — report/documentation | Partial | [`docs/design/goal-14-report-skeleton.md`](../design/goal-14-report-skeleton.md), [`PROJECT-REPORT-DRAFT.md`](PROJECT-REPORT-DRAFT.md), `0afb94c` | Draft, figures, and this audit exist; the KIIT-format report, approved-pitch comparison, final numeric review, and presentation are not complete. |
| Goal 15 — release | Pending | `docs/plan/MASTER-PLAN.md`; design/status trail at `0afb94c` | No publication/release execution is evidenced. Roadmap/preparation is not a release. |
| Phase A — persistence engineering follow-up | Partial | [`phase-a-local-2026-10-13.json`](../benchmarks/phase-a-local-2026-10-13.json), [`recovery-stage-macos-2026-10-13.txt`](../benchmarks/recovery-stage-macos-2026-10-13.txt), [`checkpoint-cost-macos-2026-10-13.txt`](../benchmarks/checkpoint-cost-macos-2026-10-13.txt), `ea94ca0` | O(N) preflight was replaced by incremental state and local diagnostics show the intended scaling shape. Snapshot v2/background ANN were explicitly skipped; recovery/checkpoint limits remain. macOS only. |
| W2 — paired gateway overhead | Not measurable on this Mac under the three-attempt exploratory procedure; registered Linux gate pending | [`docs/preregistration.md`](../preregistration.md), [attempt-1](../benchmarks/w2-macos-exploratory-2026-10-23/RESULTS.md), [attempt-2](../benchmarks/w2-macos-exploratory-2026-10-24-attempt2/RESULTS.md), [attempt-3](../benchmarks/w2-macos-exploratory-2026-10-24-attempt3/RESULTS.md) | Three full Mac A/A attempts completed and all failed the eight-CV gate. W2 never started; there is no paired overhead estimate. No qualifying-host W2 result exists. |
| W3 — labelled-session retrieval | Done as a local/macOS evaluation | [`w3-longmemeval-report-2026-10-16.md`](../benchmarks/w3-longmemeval-report-2026-10-16.md), [`w3-longmemeval-macos-2026-10-16.json`](../benchmarks/w3-longmemeval-macos-2026-10-16.json), evaluator SHA `4de77fd9b1c381fa273f82e9e831cc0b70cde7ca`, results committed at `0afb94c` | Registered local gate: hybrid non-inferiority passes; improvement claim fails. This is session retrieval, not answer quality or latency. |
| T9 — Linux diagnosis/performance | Pending | [`t9-linux-runbook.md`](../benchmarks/t9-linux-runbook.md), [`t9-linux-diagnosis.md`](../design/t9-linux-diagnosis.md), kit commit `e0c01f7`; quota-failure evidence recorded in ledger | No qualifying Linux host or verified measured T9 artifact. A/A, 1/16/64/256 sweep, gateway overhead, syscall/context-switch counts, flamegraphs, HNSW-vs-QPS are unmeasured. Linux forced-io_uring CI is correctness only. Azure request `70c3bd8a-cb9d-4177-9cad-748e3866abe2` failed `ResourceNotAvailableForOffer`; no VM was created. |
| Friend-host handoff | Pending execution | [`T9-FRIEND-RUNBOOK.md`](../benchmarks/T9-FRIEND-RUNBOOK.md), [`t9-friend-handoff.md`](../design/t9-friend-handoff.md), kit commit `34aba5f` | Scripts and runbook are prepared. No friend hardware qualification output, bundle, pilot, returned manifest, or result is present in the repository evidence checked. |
| Demo / Phase D | Partial | [`phase-d-codex-e2e-2026-10-15.md`](../benchmarks/phase-d-codex-e2e-2026-10-15.md), [`s3-s4-review/`](../benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/), [`demo/`](../../demo/), commits `02f8322`, `e0d1d2d`, `a63ded3` | There is a real local Codex CLI 0.147.0 cross-session smoke and committed, redacted live S3/S4 captures (three sessions per arm). Scripted scenarios are separate and must be labelled scripted. No final screen-recorded before/after video or final Remotion render is evidenced. Raw original protocol captures remain local/ignored. |

## Linux T9/W2 artifact check

No measured Linux T9 or W2 run is present in the audited paths. The three Mac A/A attempts are exploratory legacy-runtime qualification measurements; none passed the eight-CV gate and W2 did not run. Their compact manifests and raw checksums are linked above, while raw samples remain outside Git. The prepared Linux runbooks/scripts are not run results. Linux CI evidence is limited to forced-driver/security correctness and does not establish A/A, overhead, throughput, concurrency, or profiling results. Exploratory HNSW round-3 JSONs are macOS recall-only. No one-hour dedicated-host soak exists; the five available soak observations below are 15-minute GitHub-hosted runs.

## Recorded Goal 11 soak observations

Values are HTTP p99.9 from first and final one-minute windows; these are five separate 15-minute hosted-runner observations, not W4 qualification.

| Run/source | First → last p99.9 (ms) | Raw evidence availability |
|---|---:|---|
| Original / `72dc293` | 0.388 → 1.259 | Committed JSON `docs/benchmarks/goal11-soak-72dc293.json`. |
| `38875479742` / `44e0812` | 1.285 → 1.201 | GitHub Actions artifact linked from ledger; hash recorded there, raw JSON not in the repo. |
| `39060895240` / `7b4d7f5` | 0.672 → 1.950 | GitHub Actions artifact linked from ledger; hash recorded there, raw JSON not in the repo. |
| `39089445757` / `f12a258` | 1.148 → 1.781 | Committed JSON `crates/sqring-bench/results/goal11-soak-2026-10-18-run39089445757.json`. |
| `39180186860` / `224e326` | 0.822 → 1.547 | Committed JSON `crates/sqring-bench/results/goal11-soak-2026-10-19-run39180186860.json`, SHA-256 recorded in ledger. |

Four runs rose and one fell. The cause is unresolved. The first-window spread versus final-window spread may motivate a warmup/host-variability hypothesis, but these observations do not establish it. All five are shorter and differently hosted than preregistered W4's one-hour dedicated Linux run; W4 remains pending. RSS changes of a few hundred KiB are evidence against a large leak in these samples, not proof that no accumulation exists.

## Demo evidence classification

- Real Codex CLI captures: redacted S3 and S4 capture sets under [`phase-d-live-codex-2026-10-16/s3-s4-review/`](../benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/), committed at `e0d1d2d`. Capture metadata reports Codex CLI 0.147.0; see its summary/manifest and privacy review. Treat these as local functional demonstration evidence, not W2 latency or efficiency measurements.
- Earlier real Codex cross-session smoke: [`phase-d-codex-e2e-2026-10-15.md`](../benchmarks/phase-d-codex-e2e-2026-10-15.md), `02f8322`.
- Scripted: `demo/run_scripted_scenarios.py` and associated demo artifacts, `a63ded3`; these are scripted MCP-client scenarios, not live Codex. Any use must be labelled on screen and in narration.
- Not evidenced: final real screen capture / final video. `video/README.md` identifies the available composition as a reconstruction/review cut; do not present it as a real terminal recording.
- Privacy-state nuance: the redacted review set is committed, but its README says it has not been approved for publication/human review. That is distinct from “uncommitted.” Raw originals are intentionally retained locally and excluded.

## Contradictions and stale status text to reconcile before final report

1. **README closeout (around lines 108–117):** still says Goals 12/13 need final same-SHA CI, despite ledger row “Final exact-commit CI at 224e326,” the report's registered-gate row, tag `submission-candidate-1`, and verified successful runs 39180186860/39180186855. Update only after approval; distinguish CI correctness from pending performance work.
2. **Claims ledger trailing CI paragraph (around lines 129–136):** says neither Goal 12 nor Goal 13 is formally closed until a same-final-SHA run, contradicting ledger row 21 and the verified exact-candidate runs. This is stale text.
3. **Project report draft §7.2–7.5:** says Goal 12 still requires green exact commit; W3 compact result/report are uncommitted; HNSW JSON is untracked/provisional; live captures are uncommitted. These contradict committed files and the CI closeout. The draft also has older “isolated CI branch currently fails” text around its verification narrative, which is superseded by the `224e326` runs.
4. **Manual numeric review:** says W3 compact JSON and HNSW round-3 summary are untracked; both are in Git history at `0afb94c`.
5. **Live-capture README and ledger Phase D row:** say captures are not committed / remain uncommitted. The redacted set is committed at `e0d1d2d`; the remaining question is human/publication approval, not Git status.
6. **Goal 13 design note:** begins “Verification is in progress” and later presents its evidence plan as not completion evidence, although exact candidate CI is green. It needs a dated status clarification while preserving the documented limitations.
7. **Master plan:** last status is older than the final CI closeout; update its checklist before final submission.
8. **README soak coverage:** it foregrounds the original soak observation while the ledger/report have five. This is incomplete rather than a contradictory number; final report should use the full five-row table.
9. **Scope wording:** README says Linux io_uring verification remains pending “for these edits,” which can be read as contradicting the dedicated Linux CI pass. Clarify that correctness passed on the tagged SHA while T9 performance remains pending.

## Numbers the claims checker does not fully verify

The last recorded checker result passed 83 source tags and selected W3/HNSW/preflight table values. Manual review remains necessary for: recovery stage percentages/timings and checkpoint stall decomposition (different diagnostic runs); Goal 11 historical rows and all five soak values/ratios (two raw JSONs are remote artifacts only); Goal 12 exact-match aggregate and dataset split/judge caveats; W3 paired deltas, confidence intervals and gate arithmetic beyond selected table cells; HNSW all tuples/build-time/RSS interpretation; Phase D call counts, token counters and fixture/cache caveats; Goal 11 Redis/Dragonfly historical conditions; and narrative/platform/version claims. [`MANUAL-NUMERIC-REVIEW.md`](MANUAL-NUMERIC-REVIEW.md) has the existing checklist, but itself contains a stale “untracked” statement. Claims checker success is not a substitute for the manual numeric pass.

## Inputs required from the owner before final report generation

- Approved pitch/slides/message shown to the professor, for the “what changed since pitch” comparison. Until supplied, keep that section provisional and do not infer pitch contents.
- Each co-author's exact name and roll number, plus contribution allocation. Do not invent or infer identities.
- Project guide/supervisor's preferred name/title for the certificate and acknowledgements.
- Evaluator access route to the private repository/evidence: e.g. institution-approved private access, or a sanitized shareable archive. Do not make the repository public by assumption.
- KIIT/university policy on AI-assisted coding and writing and required disclosure text. Until confirmed, retain the prescribed marked placeholder.
- Confirm which report sample is authoritative. The request specifies `docs/report/sample/Project_Report_A4_1.pdf`, which is absent in this checkout; the user-provided `/Downloads/Project Report A4.pdf` exists but has not yet been rendered or inspected. Stage B should use the supplied sample for format only after approval, without copying its content/signatures.

## Stage A stop

Stage A is complete. No Stage B format work, report DOCX/PDF generation, edits to the report draft, commits, or pushes have been performed. Await owner approval and the missing inputs before proceeding.
