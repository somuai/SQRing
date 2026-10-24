# SQRing: measured MCP gateway and memory substrate — project report draft

Status: evidence-backed draft for review, 2026-10-19. Code freeze: 2026-10-20 23:59 IST.
Final submission: 2026-10-29. Bracketed items require verified evidence
before finalization. Standard and dedicated Linux CI are green for tagged
candidate `224e326`; W2/T9 performance and Goals 14–15 remain incomplete.

## Executive summary

SQRing implements native episodic memory and an optional MCP gateway with
opt-in caching, tool-integrity checks, and audit logging. The strongest
engineering result so far is removal of a size-dependent persistent-write
preflight: the measured preflight mean was about 28.5 ms at 1,000 records and
145 ms at 5,000 before the change, while a later local diagnostic found
86.9–94.6 µs across 100–10,000 records. These are differently sampled Mac
diagnostics, not a Linux throughput claim. [ledger: Historical pre-fix persistent vector-write breakdown] [ledger: Current incremental preflight means]

The completed local answer-quality benchmark has 2,486 retrieval, answer,
and judgement rows. A separate committed-evaluator retrieval experiment found
dense session Recall@20 of 0.9876 on the answerable LongMemEval cases, but
its hybrid method did not meet the pre-registered improvement bar. These
measure different stages; they do not establish end-to-end agent superiority.
[ledger: Goal 12 processed all 2,486 benchmark questions] [ledger: W3 committed-evaluator rerun]

The direct-versus-gateway overhead experiment did not start after three
exploratory Mac A/A attempts failed the eight-CV gate; it is not measurable
on this host under this procedure. The registered Linux W2 gate and T9
latency diagnosis remain unmeasured under their registered protocols. Historical
Redis p99.9 comparisons favor the Tokio/epoll client in the recorded
conditions, and Dragonfly repeated measurements reversed the apparent
winner. The report preserves those results rather than making an
`io_uring`-faster claim. [ledger: T9 is pending] [ledger: Goal 11 RESP client p99.9 observations]

## Abstract

SQRing is a Rust MCP gateway and native agent-memory substrate. It sits
between an agent harness and an upstream MCP server, adding persistent memory,
opt-in caching, tool-integrity checks, and audit logging. This project tests
whether those features can be provided with measured overhead on a
thread-per-core architecture. [Insert only ledger-backed before/after,
retrieval, and Linux results after verification.] The system does not perform
fact extraction or claim superiority over memory-intelligence frameworks.

## 1. Problem and objectives — estimated 2–3 pages

- State the professor's before/after requirement: same agent task directly
  against an MCP server and through SQRing.
- Define the scope SQRing can observe: MCP traffic, not a harness's built-in
  shell/file tools or model calls.
- Define success criteria from [pre-registration](../preregistration.md),
  including the failure and invalid-run rules. Do not change those thresholds
  after seeing results.

Architecture diagram source: [Mermaid source](figures/architecture.mmd). It
shows MCP-client, gateway, upstream, native memory, WAL and RESP2 boundaries;
review the rendered diagram before submission.

## 2. Related work — estimated 3–4 pages

Three categories matter and must not be conflated. Dragonfly describes a
multi-threaded shared-nothing in-memory engine; its own performance figures
are **vendor claims**, not SQRing comparative evidence. Redis is the RESP
backend in some SQRing tests, not a component SQRing replaces. [Dragonfly
documentation](https://www.dragonflydb.io/docs) and [Redis Agent Memory
source](https://github.com/redis/agent-memory-server) are primary sources.

Kong, Traefik Hub, IBM ContextForge, Docker MCP Gateway, Runlayer,
agentgateway, MintMCP, Supergateway, mcp-proxy, and MetaMCP document MCP
traffic mediation, aggregation, transport bridging, governance, or security.
These are product/project descriptions, not measured relative performance.
The exact primary sources for each appear in the bibliography. `mcp-proxy`
is a non-unique project name; this draft identifies the particular
`joshrotenberg/mcp-proxy` repository rather than implying there is only one.

Redis Agent Memory Server, Mem0, Zep/Graphiti, Letta, and LangMem address
memory extraction, organization, and retrieval at a higher layer. Redis's
current repository distinguishes its older V0 MCP Agent Memory Server from
its newer Agent Memory service; do not imply the former is the current
production endpoint. SQRing has not demonstrated superiority over any of
these products on fact extraction or answer accuracy. Their published
performance or quality figures, if mentioned later, must be labelled
**vendor-reported** and not directly comparable with SQRing's local protocol.

## 3. Architecture and implementation — estimated 3–4 pages

- Show harness → SQRing gateway → upstream MCP server, alongside native
  memory and RESP-backed plain key-value paths. [Insert reviewed diagram.]
- Summarize shard routing, `io_uring` restricted op-set, legacy fallback,
  native WAL/snapshots, ANN activation, and gateway cache opt-in. Cite the
  relevant design notes under `docs/design/`. A consolidated architecture
  document is not yet present; do not cite one as if it existed.
- Record known limits: no cross-shard transaction, no distributed clustering,
  no Windows support, no full authz system, and gateway observability limited
  to MCP traffic.

## 4. Security and failure model — estimated 3–4 pages

- Map tool fingerprinting, audit logging, and upstream-result validation to
  the exact OWASP MCP categories documented in
  [Goal 13](../design/goal-13.md). State uncovered categories explicitly.
- Describe malformed-upstream and cache-poisoning tests, restricted SQEs,
  fallback parity, and crash-recovery evidence. On exact SHA
  [`224e326`](https://github.com/somuai/SQRing/commit/224e3262aa8fa383e7169bd293b2c3b8699af3c8),
  standard CI passed all seven jobs
  ([run 39180186860](https://github.com/somuai/SQRing/actions/runs/39180186860))
  and dedicated Linux verification passed all three jobs
  ([run 39180186855](https://github.com/somuai/SQRing/actions/runs/39180186855)).
  These are correctness, coverage, conformance and driver-policy results, not
  an io_uring performance comparison. [ledger: Final exact-commit CI at 224e326]
- Distinguish a security control from a complete defense against prompt
  injection or an authenticated authorization system.

The annotated tag [`submission-candidate-1`](https://github.com/somuai/SQRing/tree/submission-candidate-1)
points at `224e326`. Both workflow conclusions above apply to that exact
commit; later commits are documentation only. Earlier failed runs remain part
of the engineering history, but do not describe the current candidate status.

| Goal 11 soak observation | First measured minute HTTP p99.9 | Last measured minute HTTP p99.9 | Last ÷ first | Sampled in-flight / queue-depth evidence | RSS and allocator evidence |
|---|---:|---:|---:|---|---|
| Original | 0.388 ms | 1.259 ms | 3.2× | Queue depth and in-flight not recorded. | Server RSS 9,532→9,752 KiB; harness RSS 7,492→8,096 KiB; allocator gauges absent. [ledger: Goal 11 soak completed 900 measured seconds] |
| `44e0812f` | 1.285 ms | 1.201 ms | 0.9× | In-flight gauge was 0 at every minute sample; queue depth not recorded. | Server RSS 9,972→10,120 KiB; harness RSS 7,924→10,248 KiB; allocator gauges absent. [ledger: A separate Goal 11 15-minute soak] |
| `7b4d7f5` | 0.672 ms | 1.950 ms | 2.9× | In-flight gauge was 0 at every minute sample; queue depth not recorded. | Server RSS 9,828→10,112 KiB; harness RSS 8,076→10,592 KiB; allocator gauges absent. [ledger: A third Goal 11 15-minute soak] |
| `f12a258` | 1.148 ms | 1.781 ms | 1.6× | In-flight gauge was 0 at every minute sample; queue depth not recorded. | Server RSS 9,852→10,096 KiB; harness RSS and allocator gauges are in the raw JSON. [ledger: A fourth Goal 11 15-minute soak] |
| `224e326` | 0.822 ms | 1.547 ms | 1.9× | In-flight gauge was 0 at every minute sample; queue depth not recorded. | Server RSS 9,772→9,988 KiB; allocator gauges absent; server/harness RSS slopes 11.100/143.543 KiB/min. [ledger: A fifth Goal 11 15-minute soak] |

These are five observations, not a stability claim. Four drift upward and one
does not. Only one of five meets the registered 1.5× first-to-last ratio, but
these 15-minute hosted-runner observations do not score W4: its gate requires a
one-hour run on a dedicated Linux host. First windows range from 0.388 to
1.285 ms while last windows range from 1.201 to 1.950 ms. That pattern suggests
the first minute may vary more (for example, from warmup or runner conditions),
but this is a hypothesis, not a finding. Server RSS changes by only a few
hundred KiB in each run, evidence against a large memory leak in these runs but
not proof against other accumulation. Hosted-runner noise, SQRing accumulation,
and harness effects remain competing hypotheses. Minute-sampled in-flight
values cannot exclude short queues, and RSS alone cannot attribute allocator
fragmentation or histogram behavior.

On 2026-10-17, a local compile-time-assertion repair cleared that Clippy
failure. Full local fmt, build, workspace tests, strict Clippy, and the clean
memory-library coverage gate then passed; line coverage was 95.66%.
This is macOS validation of uncommitted changes, not a Linux CI conclusion
or the basis for closing Goals 12/13; the later exact-commit CI evidence above
is that basis. The separate W3 evaluator needed a type-alias-only Clippy repair
on the newer local source. [ledger: A 2026-10-17 local quality rerun passed fmt]

## 5. Evaluation methodology — estimated 3–4 pages

- [Benchmark protocol](../benchmark-protocol.md): hardware, driver,
  workload, timed boundary, warm-up, samples, raw-data location, and
  reproducibility command per result.
- [Pre-registration](../preregistration.md): W2 direct/gateway overhead,
  W3 session-level LongMemEval retrieval, and invalid-run criteria.
- Show two tiers separately: scripted/replayed comparisons for measurement,
  live Codex sessions for demonstration only. Do not treat LLM-dominated live
  elapsed times as infrastructure latency measurements.

## 6. Phase A engineering: persistent-write preflight, recovery and limits — estimated 5–6 pages

### 6.1 The size-dependent preflight defect

The persistent write path reconstructed a complete candidate image before
acknowledging a write. A per-stage diagnostic separated that reconstruction
from WAL write/sync and ANN insertion. The resulting size trend implicated
whole-image preflight, not repeated ANN rebuild or fsync, as the dominant
steady-write cost. The old observations are historical Mac legacy-runtime
measurements; they are not a Linux driver comparison.

<!-- quantitative-claims:begin -->
| Baseline records | Historical total mean, five writes | Historical preflight mean | Qualification |
|---:|---:|---:|---|
| 100 | 3.290 ms | 3.067 ms | ANN inactive. [ledger: Historical pre-fix persistent vector-write breakdown] |
| 1,000 | 30.303 ms | 28.533 ms | Four steady calls; activating first call excluded. [ledger: Historical pre-fix persistent vector-write breakdown] |
| 5,000 | 149.713 ms | 145.400 ms | Five calls. [ledger: Historical pre-fix persistent vector-write breakdown] |
<!-- quantitative-claims:end -->

The replacement incrementally validates the proposed change against live
state while retaining a test-only full-reconstruction oracle. It must preserve
the guarantee that an acknowledged write leaves recoverable valid state;
the [design note](../design/preflight-incremental.md) lists the invariants and
rejected alternatives. The diagnostic below is a separate later run with
twenty writes per size; its total column is a median, not directly the same
statistic as the historical means. The raw test field named `p99` is the
**maximum of twenty**, not a reliable tail percentile. [ledger: Current incremental preflight means]

<!-- quantitative-claims:begin -->
| Dense baseline records | Current preflight mean | Current total median | Qualification |
|---:|---:|---:|---|
| 100 | 94.606 µs | 547.125 µs | Mac legacy, dense vectors. [ledger: Current incremental preflight means] |
| 1,000 | 90.221 µs | 900.458 µs | Mac legacy, dense vectors. [ledger: Current incremental preflight means] |
| 5,000 | 86.869 µs | 904.916 µs | Mac legacy, dense vectors. [ledger: Current incremental preflight means] |
| 10,000 | 90.733 µs | 925.500 µs | Mac legacy, dense vectors. [ledger: Current incremental preflight means] |
<!-- quantitative-claims:end -->

![Historical and incremental preflight mean by record count](figures/preflight-scaling.png)

The figure is generated from the committed historical JSON and post-fix
diagnostic. These are differently sampled Mac runs, not a controlled speedup
estimate.

The shape supports removal of the previous O(N) preflight cost over the
tested dense range; it does not establish a flat overall write cost at all
sizes. A separate compact-vector condition at larger N is not comparable
to these dense rows. The first write crossing the ANN activation threshold
had a separate one-time stall in the old diagnostic; it should not be hidden
inside a steady-write summary. [ledger: Current incremental preflight means] [ledger: Additional diagnostic condition]

### 6.2 Recovery is still synchronous and variable

Removing a duplicate ANN build improved the observed recovery path, but
later stage timing still found ANN construction dominant. The fresh recovery
with a WAL tail attributed 16.981 s of 19.047 s, about 89%, to ANN rebuilding
at the ten-thousand-record condition. These are one-run Mac observations,
not a production RTO guarantee. [ledger: Recovery originally built ANN twice] [ledger: The fresh-process recovery and checkpoint stage evidence]

![Measured components of fresh-process recovery](figures/recovery-stage-breakdown.png)

The figure parses the committed recovery-stage trace. Selected components
do not sum to total elapsed time; ANN construction remains synchronous.

<!-- quantitative-claims:begin -->
| Recovery input | Earlier single-build observation | Later stage observation | Interpretation |
|---|---:|---:|---|
| 10,000 dense records + 1,000-frame WAL tail | 11.526 s | 19.047 s | Different process/fixture conditions; unstable. [ledger: Recovery with a 1,000-frame WAL tail] |
| 50,000 rounded-vector records + 1,000-frame WAL tail | 49.306 s | 78.344 s | Separate compact fixture; not a dense-store extrapolation. [ledger: Recovery with a 1,000-frame WAL tail] |
<!-- quantitative-claims:end -->

The default convenience/server process cap was conservatively set to one
thousand records. The full-cap dense snapshot/recovery behavior test passed
locally, but it does not prove a sub-ten-second RTO or hard RSS bound. The
accounted-byte charge deliberately overestimates a single-agent local RSS
calibration; Linux and multi-agent calibration remain open. [ledger: 2026-10-14 deadline revision] [ledger: Fresh-process RSS growth/original-accounting ratios]

### 6.3 Checkpoint stalls its shard

At ten thousand dense records, the publication-stage breakdown attributed
70.754% to JSON serialization and 24.048% to file sync/close. A separate
queueing diagnostic showed a same-shard read waiting a median 756.272 ms,
versus 40.5 µs on another shard. Different runs mean the serialization
timing supports an explanation, not a proven causal decomposition of that
specific queued-read sample. Binary-vector encoding was only an in-memory
feasibility prototype; a reader, atomic publication, and migration were not
built. Do not call it a checkpoint fix. [ledger: The fresh-process recovery and checkpoint stage evidence] [ledger: At 10,000 dense records] [ledger: A 10,000-vector binary feasibility prototype]

## 7. Results and registered decision gates — estimated 4–5 pages

The pre-registration was committed before W3; historical goals were not
retroactively scored against it. “Pass” means only the named registered
condition passed. “Pending” is not failure or success. [protocol: Historical Goal 1–13/Phase A data remain historical]

<!-- quantitative-claims:begin -->
| Gate | Registered threshold or decision rule | Observed result | Status and evidence |
|---|---|---|---|
| W2 direct/gateway uncached overhead | Median paired p50 added latency ≤250 µs; median paired p99 ≤1 ms; no mismatched successful results. [protocol: Acceptance targets: median paired p50] | Three exploratory Mac A/A attempts failed the eight-CV gate; W2 never started. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] | **Not measurable on this host under this procedure**; registered Linux gate pending; no overhead claim. [ledger: T9 is pending] |
| W3 hybrid non-inferiority, k=20 | Recall and nDCG each no worse than the stronger baseline by >0.01 absolute. [protocol: Primary gate at k=20] | Hybrid−dense Recall +0.0062; nDCG −0.0042. [ledger: W3 committed-evaluator rerun] | **Pass** for this local retrieval corpus only. [ledger: W3 committed-evaluator rerun] |
| W3 improvement claim, k=20 | nDCG gain ≥0.02 and paired bootstrap CI above zero. [protocol: 95% CI above zero] | Hybrid−dense nDCG −0.0042, CI [−0.0170,+0.0083]. [ledger: W3 LongMemEval session retrieval] | **Fail**; do not say hybrid improves quality. [ledger: W3 committed-evaluator rerun] |
| E scripted scenarios | All prescribed restart, cache, tamper and unchanged-tool checks. [protocol: Functional gates: all scripted stored facts] | One scripted smoke artifact exists; registered 30-trial scenario suite is not complete. [ledger: Scripted local MCP scenario smoke] | **Pending** for the registered gate. [ledger: Scripted local MCP scenario smoke] |
| W4 one-hour soak | No corruption/unexpected errors; bounded resources; final-window p99.9 ≤1.5× first window. [protocol: One-hour measured soak] | No registered one-hour run. [ledger: T9 is pending] | **Pending**. [ledger: T9 is pending] |
| T9 A/A and Linux diagnosis | Qualified host; investigate CV>5% before interpreting comparisons. [protocol: Investigate CV above 5%] | No qualifying-host A/A, sweep, syscall profile or flamegraph. [ledger: T9 is pending] | **Pending**; forced-driver CI is correctness only. [ledger: T9 is pending] |
| Exact-commit CI for Goals 12/13 closeout | Standard CI and dedicated Linux workflow green on the same candidate SHA. | All 7 standard jobs and all 3 dedicated jobs passed on `224e326`, tag `submission-candidate-1`. [ledger: Final exact-commit CI at 224e326] | **Pass for CI correctness/conformance evidence only**; W2 and T9 performance remain unmeasured. |
<!-- quantitative-claims:end -->

### 7.1 Earlier engineering goals

Use the [claims ledger](../claims-ledger.md) and
[benchmark protocol](../benchmark-protocol.md) for each historical number.
Preserve the negative registered-buffer and SQPOLL/zero-copy results. State
that the historical Redis p99.9 rows favored Tokio/epoll and the Dragonfly
comparison varied substantially on the shared host; neither establishes a
universal winner.

### 7.2 Goal 12 answer-quality baseline

The full local computation is documented in the [Goal 12
summary](../benchmarks/goal12-v3-summary.json). It used the local Qwen3-8B
answerer and judge and did not include fact extraction, deduplication,
consolidation or reranking. This is a within-project infrastructure baseline,
not a direct comparison with published Mem0 or Zep results.

<!-- quantitative-claims:begin -->
| Dataset / scope | Rows | Exact match | Qualification |
|---|---:|---:|---|
| LongMemEval-S cleaned | 500 | 0.086 | Local answerer and judge. [ledger: Goal 12 processed all 2,486 benchmark questions] |
| LoCoMo, all categories | 1,986 | 0.0398 | Different question set and scoring context; do not average with LongMemEval. [ledger: Goal 12 processed all 2,486 benchmark questions] |
<!-- quantitative-claims:end -->

The computation and hash-bound aggregate exist, but formal closeout still
requires green verification on the exact submitted commit. The isolated
CI-fix branch currently fails Clippy as noted in the security/failure-model
section. [ledger: Goal 12 processed all 2,486 benchmark questions]

### 7.3 W3 retrieval quality and the answer-stage hypothesis

The [committed-evaluator rerun](../benchmarks/w3-longmemeval-report-2026-10-16.md)
uses source commit `4de77fd9b1c381fa273f82e9e831cc0b70cde7ca` and
reports the raw-row hash, 470-answerable/30-unanswerable split,
Recall@5/10/20 and nDCG@5/10/20, and paired bootstrap intervals. At k=20,
the registered hybrid non-inferiority gate passes; the stronger improvement
claim fails. Do not call hybrid better than dense. The compact result and
report are uncommitted pending review. The direct comparison is at the
session-ranking stage, not the answer-generation stage.

<!-- quantitative-claims:begin -->
| LongMemEval answerable cases, k=20 | Recall | nDCG | Evidence |
|---|---:|---:|---|
| Exact dense | 0.9876 | 0.9237 | [ledger: W3 committed-evaluator rerun] |
| BM25 | 0.9615 | 0.8556 | [ledger: W3 committed-evaluator rerun] |
| RRF hybrid | 0.9938 | 0.9195 | [ledger: W3 committed-evaluator rerun] |
<!-- quantitative-claims:end -->

LongMemEval exact match in Goal 12 was much lower than W3's session
retrieval recall. A plausible hypothesis is that answer generation,
context use, or strict exact-match scoring—not merely failure to retrieve
a relevant session—accounts for much of the gap. These experiments use
different metrics and do not isolate a causal weak component; a controlled
answerer ablation would be needed. [ledger: Goal 12 processed all 2,486 benchmark questions] [ledger: W3 committed-evaluator rerun]

### 7.4 Exploratory HNSW geometric recall

The production index tuple is M=16, efConstruction=256 and efSearch=512.
Exploratory Mac tests at ten thousand indexed vectors reproduced a low
synthetic recall pattern resembling the historical Goal 10 result, while
real cached text embeddings achieved much higher geometric recall. A
matched-dimension synthetic control narrows, but does not isolate, the role
of dimension versus corpus structure. These are Recall@10 against exact
cosine with held-out queries, **not** labelled retrieval relevance, QPS,
memory consumption or a reason to alter production defaults.
[ledger: Exploratory round-3 dimension control]

<!-- quantitative-claims:begin -->
| Production tuple, 10,000 indexed vectors | Dimensions | Recall@10, 300 queries and bootstrap interval | Qualification |
|---|---:|---:|---|
| Synthetic random | 1,536 | 0.8753 [0.8623, 0.8877] | Mac exploratory. [ledger: Exploratory round-3 dimension control] |
| Synthetic random control | 1,024 | 0.9010 [0.8900, 0.9117] | Same dimensions as real; distribution still differs. [ledger: Exploratory round-3 dimension control] |
| Goal 12 cached real vectors | 1,024 | 0.9973 [0.9950, 0.9990] | Query IDs/hashes excluded from index; possible contextual similarity remains. [ledger: Exploratory round-3 dimension control] |
| Synthetic with tuned tuple M=32/efC=512/efS=1024 | 1,536 | 0.9997 [0.9990, 1.0000] | Longer build in this exploratory run; not production default. [ledger: Exploratory round-2 synthetic HNSW recall@10] |
<!-- quantitative-claims:end -->

![Exploratory HNSW recall across predeclared tuples](figures/hnsw-recall-PROVISIONAL.png)

This figure is **provisional**: its round-3 source JSON is currently untracked.
Review and commit the JSON before citing the figure in a submission. The
generator reads plotted values from the JSON, not from the report table.

Goal 10's historical 0.855 recall remains a valid observation under its
original synthetic workload. The new data suggest that workload shape
matters, but do not prove the HNSW parameters are universally adequate or
that real-question retrieval quality is 0.997. [ledger: Exploratory round-2 synthetic HNSW recall@10] [ledger: Exploratory round-2 Goal 12 v3 HNSW recall@10]

### 7.5 W2 gateway overhead and live before/after

Three permitted Mac A/A attempts completed, but each failed the eight-CV
repeatability gate before W2. W2 is not measurable on this host under this
procedure; its registered Linux gate is pending. We report no measured
gateway overhead and make no `io_uring`-versus-epoll performance claim.
The first attempt used the original procedure with Spotlight enabled. The
second used a disclosed discarded full-length warm-up pair with Spotlight
disabled; the third followed a restart and wrote raw output to an external
SSD. Runner/client and unrelated edits remained uncommitted in attempt 3.
Neither change isolates a noise cause. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure]

| Attempt | Direct CV p50 / p95 / p99 / p99.9 | Gateway CV p50 / p95 / p99 / p99.9 | Gate result |
|---|---|---|---|
| 1 | 1.13% / 0.73% / 3.10% / 1.20% | 0.66% / 6.04% / 8.49% / 3.67% | Fail; gateway p95 and p99. [ledger: W2 macOS exploratory A/A attempt 1 failed its noise gate] |
| 2 | 1.46% / 11.92% / 20.00% / 10.71% | 2.48% / 14.26% / 20.05% / 32.61% | Fail; six CVs. [ledger: W2 macOS exploratory A/A attempt 2 failed six of eight noise gates] |
| 3 | 1.47% / 1.54% / 7.26% / 2.72% | 0.44% / 1.27% / 6.77% / 3.73% | Fail; direct and gateway p99. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] |

For S1/S3/S4 live sessions, distinguish real Codex from
scripted-client transcripts and mark unavailable token counts "not measured."

A [local live-client investigation](../benchmarks/phase-d-codex-e2e-2026-10-15.md)
traced the failed AFTER memory write to a misplaced Codex demo-profile
approval setting: Codex canceled the call when the setting was top-level;
scoping it under the selected MCP server allowed a later session to write
and a separate session to retrieve the fact. The “upstream closed before
responding” message occurred at shutdown in the successful follow-up, not
during the proxied calls. This is a local smoke, not the registered scenario
suite or a measured gateway-overhead result. Privacy-redacted copies and
SHA-256 manifests are now in the workspace; they remain uncommitted and
require human review before staging. The [design
note](../design/codex-after-stdio-demo-reliability.md) explains why generated
production configs must not automatically approve arbitrary tools.

A later [live S3/S4 local repeat](../benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/README.md)
used three fresh Codex sessions per arm. Each S3 session completed two tool
calls. The gateway audit recorded one upstream success and five cache hits
across its six calls, with cache state warm across sessions; this is not six
independent cold-cache trials. For both S4 description- and annotation-change
mocks, direct Codex called `mutable` and `stable` in three sessions per
condition; through SQRing only `stable` was callable. The [derived summary](../benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/summary.json)
holds Codex-reported token totals, which include harness/model overhead and
are not a token-efficiency result. These provisional local observations are
demonstration evidence, not the registered W2 latency benchmark or complete
tool-poisoning protection. [ledger: Provisional live Codex S3/S4 local observations]

### 7.6 T9 Linux latency diagnosis

Prepared wording if no qualifying host is granted by the deadline:

> Linux latency diagnosis (A/A noise floor, concurrency sweep, profiling,
> gateway overhead) was prepared and pre-registered but could not be run:
> no qualifying four-core host was available under the student-credit
> constraint. We make no new io_uring-versus-epoll performance claim from T9.

If a qualifying host runs the full protocol, replace this paragraph only
with the measured outcomes and raw manifests. Forced-`io_uring` Linux CI is
correctness evidence, not a substitute for T9 performance evidence.

## 8. Negative results and engineering lessons — estimated 3–4 pages

Registered-buffer operation did not beat ordinary buffers in the tested
Goal 6 rows. Goal 9's SQPOLL, multishot receive and zero-copy send options
were measured and rejected for their declared workloads; the decision to
retain simpler defaults is a measured outcome, not missing implementation.
[ledger: Goal 6 registered buffers were slower] [ledger: Goal 9 rejected SQPOLL]

The earlier Goal 11 Redis sequential p99.9 comparison was asymmetric in
input construction, so its numbers are historical, not a fair driver
comparison. The corrected depth-one sequential row and the high-connection
depth-one row still favored the Tokio/epoll client. Dragonfly's repeated
sequential row reversed the apparent winner. These tests compare complete
client implementations on virtualized hosts; they do not isolate the kernel
interface or establish a universal faster driver. [ledger: Goal 11 RESP client p99.9 observations]

<!-- quantitative-claims:begin -->
| Condition and host | SQRing p99.9 | Tokio p99.9 | Reading |
|---|---:|---:|---|
| Redis, historical asymmetric sequential | 203.889 µs | 144.859 µs | Historical timer bug; do not cite as corrected. [ledger: 2026-08-26 historical sequential] |
| Redis, corrected depth-one sequential | 179.750 µs | 145.584 µs | Single shared LinuxKit VM run, SQRing slower. [ledger: 2026-09-14 corrected sequential] |
| Redis, 1,000 connections, depth one each | 11,223.584 µs | 6,561.125 µs | Not pipelined; SQRing slower. [ledger: 2026-09-14 high concurrency] |
| Dragonfly, corrected sequential | 223.292 µs | 433.083 µs | Initial apparent SQRing win, unstable. [ledger: 2026-09-14 corrected sequential] |
| Dragonfly, sequential repeat | 286.166 µs | 258.125 µs | Winner reversed; no stable winner. [ledger: 2026-09-14 Dragonfly sequential stability repeat] |
<!-- quantitative-claims:end -->

A depth-one sequential request/response workload offers no per-connection
batch to amortize submission/completion work. The high-connection condition
still kept depth one **per connection** and did not test pipelining.
The [liburing manual](https://kernel.googlesource.com/pub/scm/linux/kernel/git/axboe/liburing/+/refs/heads/master/man/io_uring.7)
explains submission/completion batching; its potential benefit is a rationale
for a separate batched test, not evidence that SQRing would win one. No
post-hoc tuning or T9 crossover claim is made. [ledger: Goal 11 RESP client p99.9 observations]

## 9. Limitations and threats to validity — estimated 2–3 pages

- Shared-host noise, single-host measurements, and missing dedicated Linux
  performance evidence where applicable.
- Goal 12 local judge and no fact-extraction/consolidation layer.
- Per-shard checkpoint stalls, recovery-time variability, and byte-accounting
  scope from the [claims ledger](../claims-ledger.md).
- Exact dense/HNSW geometric recall is not labelled retrieval relevance or
  end-to-end answer correctness.
- CI is green on tagged `224e326`; final demo recording and submission packaging remain to be completed.
- The live Codex config repair and local S3/S4 fixture repetitions have
  privacy-redacted captures with SHA-256 manifests in the workspace, but
  remain uncommitted and require human privacy review; scripted S4 remains
  the deterministic fallback.

## 10. What changed since the approved pitch — estimated 1–2 pages

The approved pitch document is not present in this checkout. This section is
therefore a **provisional change log**, not a verified quotation or diff
against that approval; obtain the approved version before finalizing it.
The repository's [project brief](../../AGENTS.md) describes an
`io_uring`-native, thread-per-core memory substrate with an optional MCP
gateway. The implemented system includes the gateway, opt-in cache,
tool-integrity checking and audit logging. Those mechanisms are real;
their presence does not establish lower latency than epoll or higher
retrieval quality than specialist memory frameworks. The evaluation plan
therefore shifted from a “faster driver” headline to measured overhead,
functional before/after scenarios, and openly reported negative results.
[ledger: Goal 11 RESP client p99.9 observations] [ledger: Goal 6 registered buffers were slower] [ledger: W3 committed-evaluator rerun]

The persistence work exposed a size-dependent write defect that was fixed,
and synchronous recovery/checkpoint costs that remain disclosed. Scope was
cut before the deadline: snapshot-v2 and background ANN recovery were not
implemented, while Linux T9 remains conditional on a qualifying host.
Do not present a planned feature or a prepared benchmark kit as a completed
measurement. [ledger: Historical pre-fix persistent vector-write breakdown] [ledger: Recovery with a 1,000-frame WAL tail] [ledger: T9 is pending]

## 11. Reproducibility and demonstration — estimated 2–3 pages

- Record source and protocol SHAs, pinned dependencies, license boundaries,
  commands, hardware, kernel, runtime driver, and raw-artifact hashes.
- Show direct-before and SQRing-after configs and transcripts. [Insert the
  reviewed live-demo runbook and a video link only after recording.]
- Explain why licensed LoCoMo data and Goal 12 raw rows stay on the external
  SSD rather than in the public repository.

A local [side-by-side review cut](../../video/out/sqring-before-after-preview.mp4)
reconstructs the recorded S1 scripted memory outcome and S3/S4 local Codex
outcomes in terminal-style panels. It is deliberately labelled by evidence
tier and carries no speed claim. Its live capture summary, scripted scenario
artifact, and ledger changes are uncommitted, so the strict video exporter
currently rejects a final render. This review cut is **not** literal live
terminal footage or the submission video. The final plan requires real
Codex 0.147.0 before/after screen recordings, raw terminal logs, per-take
privacy review, and visibly labelled scripted fallbacks. Remotion will supply
only layout, captions, and ledger-derived overlays; see the
[recording runbook](../../video/RECORDING-RUNBOOK.md) and
[storyboard](../../video/STORYBOARD.md). No final video has been recorded or
approved in this checkout.

## 12. Conclusion — estimated 1 page

CI correctness and conformance passed on the tagged candidate and local W3
retrieval met its non-inferiority gate without showing the registered hybrid
improvement. The three Mac A/A attempts failed the eight-CV repeatability
gate; W2 never ran and is not measurable on this host under this procedure.
The Linux W2 and T9 performance gates remain pending. We make no gateway-
overhead or `io_uring`-versus-epoll performance claim from them.
[ledger: Final exact-commit CI at 224e326] [ledger: W3 committed-evaluator rerun] [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] [ledger: T9 is pending]

## Bibliography and primary-source check

These links establish what each project or vendor says it provides; they
do **not** establish comparative performance. Product capabilities and
benchmarks on vendor pages are vendor claims unless independently measured
under SQRing's protocol. Checked for this draft on 2026-10-16.

| Subject | Primary source | Use in this report |
|---|---|---|
| MCP specification | [Official specification repository](https://github.com/modelcontextprotocol/modelcontextprotocol) | Protocol terminology and revision context. |
| Dragonfly DB | [Dragonfly documentation](https://www.dragonflydb.io/docs) | Vendor description of its in-memory shared-nothing architecture; no vendor throughput figure adopted. |
| Redis Agent Memory Server | [Redis source repository](https://github.com/redis/agent-memory-server) and [V0 MCP quick start](https://github.com/redis/agent-memory-server/blob/main/V0/docs/quick-start.md) | Distinguish historical MCP server from newer Redis Agent Memory service. |
| Kong | [Kong MCP documentation](https://developer.konghq.com/mcp/) | MCP gateway/governance product description. |
| Traefik Hub | [Traefik MCP gateway documentation](https://doc.traefik.io/traefik-hub/mcp-gateway/mcp) | MCP gateway product description. |
| IBM ContextForge | [IBM project repository](https://github.com/IBM/mcp-context-forge) | MCP aggregation and governance project description. |
| Supergateway | [Project repository](https://github.com/supercorp-ai/supergateway) | MCP transport bridge description. |
| mcp-proxy (specific project) | [joshrotenberg/mcp-proxy repository](https://github.com/joshrotenberg/mcp-proxy) | A named Rust MCP proxy; the name is not unique. |
| MetaMCP | [Project repository](https://github.com/metatool-ai/metamcp) | MCP aggregation/gateway description. |
| Docker MCP Gateway | [Docker documentation](https://docs.docker.com/ai/mcp-catalog-and-toolkit/mcp-gateway/) | Container-mediated MCP gateway description. |
| Runlayer | [Runlayer MCP gateway page](https://www.runlayer.com/mcp-gateway) | Vendor security/governance description. |
| agentgateway | [Project documentation](https://agentgateway.dev/docs/standalone/latest/documentation/) | MCP connectivity/observability description. |
| MintMCP | [MintMCP security page](https://www.mintmcp.com/for-security) | Vendor gateway/security description. |
| Mem0 | [Mem0 source and design documentation](https://github.com/mem0ai/mem0/blob/main/docs/core-concepts/how-it-works.mdx) | Higher-layer memory system description; no vendor score adopted. |
| Zep/Graphiti | [Zep Graphiti documentation](https://help.getzep.com/graphiti/getting-started/welcome) | Temporal context-graph memory description. |
| Letta/MemGPT | [Letta documentation](https://docs.letta.com/) | Stateful agent-memory framework description. |
| LangMem | [LangMem source documentation](https://github.com/langchain-ai/langmem/blob/main/README.md) | Memory extraction/consolidation tooling description. |
| MCP security categories | [OWASP MCP Top 10 project](https://owasp.org/www-project-mcp-top-10/) | Category names only; implemented scope is in Goal 13. |
| `io_uring` operation model | [Upstream liburing manual](https://kernel.googlesource.com/pub/scm/linux/kernel/git/axboe/liburing/+/refs/heads/master/man/io_uring.7) | Mechanistic batching rationale, not a performance result. |

## Page and figure plan

The chapter estimates sum to roughly 32–43 pages **before** bibliography
and appendices; this is a layout estimate, not an achieved page count.
Use a reviewed architecture diagram, a preflight before/after chart with
separate metric labels, a recovery-stage breakdown, a direct/gateway
sequence diagram, and the registered-gates table if each adds clarity.
Include configuration excerpts and the claims ledger as an appendix or
linked artifact. If verified material fills fewer than the professor's
expected pages, ask whether a shorter evidence-dense report is acceptable
instead of padding it.

## Appendix: evidence checklist

- [ ] Every number maps to a row in [claims-ledger.md](../claims-ledger.md).
- [ ] Exact source SHA and protocol tag are recorded for every new run.
- [x] Goal 12/13 CI closeout evidence is final on `224e326`; both required workflows passed on the same SHA.
- [ ] W3 raw-row hash and compact summary correspond to committed evaluator.
- [ ] W2 and T9 are either measured under the registered gates or marked pending.
- [ ] The live demo is labelled real versus scripted, with failures disclosed.
- [ ] Each primary bibliography link still resolves near submission.
- [ ] Run `python3 scripts/check-report-claims.py`, then manually review every
      rounded number against the cited raw artifact; the script is a
      traceability check, not a numerical proof.
