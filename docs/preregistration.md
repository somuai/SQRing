# Revised demonstration and measurement pre-registration

Protocol dated 2026-10-14 IST. **Execution gate: this file must be committed
before any new W2/W3 measurement.** Record that commit SHA in every raw
artifact.
Historical Goal 1–13/Phase A data remain historical and must not be recast as
tests of these new hypotheses. Amendments are dated append-only entries before
the affected measurement, with rationale; preserve the original decision.

For every retrieval or scenario harness, set the process record, agent, and
accounted-byte caps explicitly before the run. Record those values, the shard
count, and the resulting per-shard quotas in the raw artifact. A run is invalid
if any operation is rejected by a capacity limit or if retention evicts a
record; fail the run and retain its raw errors rather than treating a shortened
corpus or altered scenario as a valid sample. These are kill criteria for W3
and E, including each direct/gateway arm where SQRing memory is used.

Freeze: 2026-10-20 23:59 IST. Submission: Oct 29, time unspecified. No features
after freeze. Dedicated Linux results require actual host access; otherwise
mark pending and omit any io_uring advantage claim.

## W2: one direct/gateway overhead condition

Hypothesis: an uncached, legitimate MCP call through SQRing adds acceptable
latency while preserving the response. Acceptance targets: median paired p50
added latency <=250 us, median paired p99 added latency <=1 ms, zero malformed
or mismatched successful results. These are proposed product targets, not
observed results. Failure is a valid outcome and removes a low-overhead claim.

One declared condition: scripted stdio client, release SQRing, the pinned
independently built Everything server `2026.7.4`, its `echo` tool, a 256-ASCII-
character input, one outstanding request, caching disabled. Initialization/
discovery/process startup excluded and measured separately if recorded. Each
operation starts just before serialization/write and stops at the correlated
complete response; both paths construct input at the same timing boundary.
Verify the real tool's argument schema before execution; record the exact JSON
fixture and executable/version/hash. Unexpected schema changes require an
amendment before measurement. No injected upstream delay in this condition.

Ten paired trials, each path 1,000 excluded warmups and 300,000 measured calls;
odd trials direct then gateway, even trials gateway then direct. Fixed values,
no adaptive load/parameter search, no retries replacing failed trials. Retain
all errors and incomplete trials. Record raw per-call durations, IDs, outcomes,
host/kernel/CPU/arch/driver, toolchain, source/protocol SHA and CPU affinity.
Use HdrHistogram plus raw samples; p50/p95/p99/p99.9, paired added-latency
differences, median/IQR/CV across trials and paired bootstrap 95% CI (10,000
resamples, seed 20261014). Investigate CV>5%; do not name a stable winner until
the cause is resolved. Sequential latency cannot establish saturation capacity,
an open-loop SLO, or end-to-end agent speedup. Profiling changes preserve this
condition and all original trials; compare source revisions explicitly.

Kill criteria: real echo semantics differ, correlation fails, upstream is not
the pinned independent build, source differs mid-trial, host is not recorded,
or errors are discarded. Stop/report rather than adjust targets. Commands and
artifact names will be added by dated amendment once the harness exists; no
imagined executable/flags are specified here.

## W3: minimal retrieval comparison

Use the same official LongMemEval release and existing Goal 12 v3 embedding
cache/model/provenance, without re-answering or re-judging. Evaluate all 500
questions; session relevance metrics apply to questions with annotated relevant
sessions (historical manifest reports 470). Explicitly report the other 30
unanswerable cases; do not count them as retrieval successes. If that actual
denominator differs, stop and reconcile the release/provenance before running.
No fact extraction, consolidation, semantic deduplication, graph, or reranker.

Baselines: exact cosine over cached dense vectors and BM25 over the same
authoritative raw session text. Candidate session rankings must contain each
session once; retain all raw records and relevance labels. BM25 fixed k1=1.2,
b=0.75; Unicode lowercase/whitespace tokenization, no stemming or answer-based
features. Hybrid uses reciprocal-rank fusion with constant 60 and equal weights,
top 100 candidates from each baseline, deterministic session-ID tie break.
No tuning against evaluation labels. This experiment needs no new ANN tuning.

Report session Recall@5/10/20 (fraction of relevant sessions retrieved),
RecallAny/RecallAll separately, and binary-relevance nDCG@5/10/20 with one
documented ideal ranking. Primary gate at k=20: hybrid Recall and nDCG no worse
than the stronger baseline by more than 0.01 absolute. A quality-improvement
claim additionally needs nDCG improvement >=0.02 and a paired-query bootstrap
95% CI above zero (10,000 resamples, seed 20261014). Otherwise report neutral or
negative results. Report per-question paired differences and denominators.

Index/build time and per-query runtime are recorded separately, with all three
methods on the same platform/input. No comparison to Mem0/Zep published scores;
the historical local Qwen judge caveat stays. Do not publish licensed source
conversations or per-query text; commit compact metrics/hash-bound manifests
and reproduction commands, keeping restricted raw artifacts on the SSD.

A coding-memory fixture, if included, must be committed with queries/relevance
labels before its first run. Without that fixture there is no coding-task
retrieval-quality claim. No model-provider spend is assumed or authorized.

## E: scenarios and agent metrics

S1 cross-session exact fact recall; S2 shared fact access Codex→OpenCode and the
reverse; S3 repeated explicitly cacheable idempotent calls; S4 description and
annotation changes; S5 first uncached-call overhead. Fixed scripts/fixtures
committed before runs; same task/repo/prompt/model settings in direct/gateway
paths. A direct server missing native memory tools is an unavailable-capability
result, not a quantitative retrieval failure. Non-idempotent tools stay uncached.
Run each scripted scenario 30 times without replacement retries; alternate
direct/gateway order by trial. For S4, use 15 description and 15 annotation
changes plus 100 unchanged catalog refreshes. One live-agent recording per
available path/scenario is anecdotal and does not replace those scripted trials.

Functional gates: all scripted stored facts survive the intended restart;
both sharing directions return exact expected facts; unchanged upstream tools
retain their raw fields; all declared tamper cases blocked and unchanged tools
allowed. Cache gate: first call reaches upstream, second identical opted-in
call is a hit, an unmarked tool always reaches upstream. Record authoritative
upstream counters/audit statuses. No speed claim based only on injected delay.

Live-agent recordings are anecdotal. Record actual installed client versions,
model IDs, prompts, tool calls, reported input/output/cache tokens, total
elapsed time, session-two first useful action and calls avoided. Record costs
only from actual usage and verified pricing; unavailable token/cost data is
`not measured`. Check whether the harness already defers tool definitions;
do not attribute that existing behavior to SQRing. Only MCP traffic is visible.

## W4: Linux and one-hour soak

Record kernel/CPU/arch/driver/source SHA, fixed affinity and frequency/turbo
controls where available. Dedicated Linux host required for publishable
io_uring-performance claims; a shared VM is labeled explicitly. Forced
io_uring must fail if unavailable rather than silently recording fallback.
The Mac measurements remain legacy-only evidence.

One-hour measured soak plus the existing 60-second warmup; retain tools/list,
volatile native and persistent HTTP writes as separate lanes. Record raw
latencies, errors, RSS/FD/CPU, queue depth and allocator counters once per
window. Targets: zero corrupted/lost acknowledged writes, zero unexpected
server errors/panics, bounded queue/admission/state, and final-window p99.9 no
more than 1.5x the first window. If exceeded, disclose drift and evidence for
its cause; do not remove the earlier 0.388→1.259 ms negative observation.
The script duration must be explicitly one hour before this measurement.

## Exit and publication rules

Score each gate pass/fail/pending. No result is inferred from local success on
another platform. W5/G are written readiness roadmaps in this deadline scope.
No publishing, registry submission, or signed release. The preregistration
tag and branch push are separately authorized by the user; they are not a
product release.
Keep prior negative results: Redis favors epoll in recorded rows; Dragonfly is
unstable; registered buffers, SQPOLL and zero-copy did not justify defaults.

## Dated amendments

- 2026-10-14: initial protocol based on user deadline revision. No new W2/W3
  measurements have run under this protocol before its commit.
- 2026-10-14: added explicit process/per-shard cap provenance and rejection or
  eviction kill criteria for retrieval and scenario harnesses before execution.
- 2026-10-14: clarified shard-topology provenance before new W2/W3 or scenario
  measurements. Every SQRing demo and measured run must set `shard_count`
  explicitly in the deployment config, alongside the process record, agent,
  and accounted-byte caps. Record the effective per-shard quotas, including
  quotient/remainder differences, in each raw artifact. A run with an omitted
  shard count, an unrecorded quota, a capacity rejection, or a retention
  eviction is invalid. The server's omitted-value default is currently one;
  the available-core library constructor is not a reproducible measurement
  setting. This amendment changes no earlier measured condition or threshold.
- 2026-10-14: T9 diagnostic conditions declared before any dedicated-host
  execution. Repeat the unchanged W2 protocol and existing Goal 11 Redis
  comparison twice on one dedicated Ubuntu 24.04 host; compute sample CV and
  signed run-to-run difference for p50/p99/p99.9 and throughput where present.
  Investigate CV above 5%; do not name a stable winner. Then run a separate
  closed-loop, depth-one RESP2 SET diagnostic at 1/16/64/256 connections with
  at least 300,000 measured calls per driver/point, 100 warmups per connection,
  a 128-byte value, bounded 1,024-key set, balanced driver order, and input
  construction inside both timed regions. This is not an open-loop or batched
  condition. Run `strace -c` and `perf stat` on separate 10,000-call,
  one-driver profiler passes, and a separate gateway flamegraph pass; never
  substitute profiled timings for the uninstrumented rows. Sweep HNSW at
  10,000 Goal 10 deterministic 1,536-d records and 20 fixed queries with
  predeclared (M, expansion_add, expansion_search) tuples (16,256,512),
  (16,512,1024), and (32,512,1024). No production parameter changes or
  adaptive tuning. Raw manifests include provider, plan, dedicated/shared
  status, vCPUs, kernel, architecture, pinned cores, and source/protocol SHA.
- 2026-10-14: T9 is an exploratory diagnosis, not a change to any
  pre-registered hypothesis, workload, threshold, or pass/fail rule. T9
  results may motivate fixes, but every such fix must be re-measured under
  the original registered conditions before a claim changes. In addition
  to the unchanged synthetic HNSW diagnostic above, run the same fixed
  parameter tuples on 10,000 distinct vectors from the external Goal 12 v3
  embedding cache, with 20 disjoint cache vectors as queries and recall@10
  against exact cosine search. Record cache and manifest SHA-256s, model,
  dimensions, selection rule, M, efConstruction, and efSearch for every row.
  This is a separate geometric diagnostic, not a W3 retrieval-quality result;
  keep the cache and dataset-derived vectors outside Git.
- 2026-10-17: No qualifying four-physical-core Linux host was available under
  the credits-only constraint before this amendment. The Azure for Students
  request for four Dpsv6-family vCPUs in UAE North (request
  `70c3bd8a-cb9d-4177-9cad-748e3866abe2`) failed with
  `ResourceNotAvailableForOffer`; all five allowed regions still had zero
  eligible Arm-family vCPU quota at the last check. One W2 run may therefore
  be performed on the local Mac as an **exploratory, legacy-runtime** condition
  without dedicated-core isolation. Keep the original W2 fixture, trial and
  sample counts, timing boundaries, analysis, thresholds, and kill criteria
  unchanged; record the source and protocol SHAs, platform, power state,
  background load, A/A coefficient of variation, and any deviations. Compare
  its observations with the original thresholds only for context. This does
  not score or replace the registered Linux-host gate, which remains pending,
  and cannot support an `io_uring`-versus-epoll performance claim. Do not run
  this exploratory condition before review of this dated amendment.
- 2026-10-23: macOS exploratory A/A attempt 1 completed two repetitions,
  each ten paired trials with 1,000 excluded warmups and 300,000 measured
  calls per arm. CV across the twenty trial percentile values was, in
  p50/p95/p99/p99.9 order: direct 1.13%/0.73%/3.10%/1.20%; gateway
  0.66%/6.04%/8.49%/3.67%. Attempt 1 failed the runner's existing hard
  gate (gateway p95 and p99); W2 did not execute. The original rule says
  to investigate CV above 5% and withhold a stable-winner claim, whereas
  the runner blocks W2 on any of these eight CVs above 5%. Preserve this
  stricter operational gate; no product threshold or hypothesis changes.
  Before another attempt, we report Spotlight indexing disabled,
  Low Power Mode off, applications closed and backups paused. Read-only
  probes on 2026-10-23 verify root Spotlight indexing disabled, AC power
  with a charged battery, nominal thermal state and no active Time Machine
  backup; Low Power Mode is user-attested because the available pmset
  output does not expose lowpowermode. The complete running-application
  list remains in the readiness manifest; user confirmation is not treated
  as evidence that every application process exited. Attempt 1 used AC
  power and caffeinate, but still had indexing enabled and unverified Low
  Power Mode. No scheduling-priority change is applied.
  Limit this host to three A/A attempts total, including attempt 1. Each
  attempt repeats both full-size A/A repetitions with unchanged fixture,
  measured sample counts, timing and alternating measured arm order.
  Before each future A/A repetition and before W2, add one discarded
  full-length trial per arm (direct then gateway): 1,000 excluded warmups
  followed by 300,000 calls per arm. Apply this identically to all future
  attempts and W2. Retain these trials separately under discarded-warmup,
  outside Git, and exclude them from CVs and the paired W2 analysis.
  This procedure change is motivated by already observed attempt-1 data:
  gateway repetition 1, trial 1 accounted for 80.9% of gateway p99 variance.
  A startup explanation remains a hypothesis; excluded warmups were not
  retained in attempt 1. Each arm/trial launches fresh child processes,
  so an extra discarded trial does not prove measured children are warmed.
  Attempt 1 remains reported as failed under the original procedure.
  Thresholds, measured trial counts and analysis remain unchanged.
  Record every attempt,
  including failures and interruptions; never replace a failed trial.
  Start W2 only when every p50/p95/p99/p99.9 CV for both arms is finite and
  <=5%. Execute W2 at most once on this host, using the original ten paired
  trials, HdrHistogram/raw samples and paired bootstrap (10,000 resamples,
  seed 20261014). Stop at a failed gate; a new attempt requires confirmed
  preparation and must remain within the three-attempt limit. If no
  attempt qualifies after three attempts, report W2 as "not measurable on this host". Keep all
  raw samples outside Git and report every attempt in compact summaries.
  The registered Linux gate remains pending; this condition is exploratory
  and supports no io_uring-versus-epoll claim.
- 2026-10-24: The third and final permitted A/A attempt on the local Mac
  completed two full repetitions and failed the existing eight-CV gate.
  In p50/p95/p99/p99.9 order, direct CVs were
  1.47%/1.54%/7.26%/2.72%; gateway CVs were
  0.44%/1.27%/6.77%/3.73%. Both p99 CVs exceeded 5%, so W2 did not start.
  Attempts 1 and 2 remain recorded as failures under their respective
  disclosed procedures; all three allowed attempts on this host are now
  exhausted. We report W2 as "not measurable on this host under this
  procedure". Attempt 3 followed a Mac restart and placed raw output on
  the external T7 Shield SSD; runner/client and unrelated report edits
  remained uncommitted. These conditions are recorded, not isolated causes
  of the observed variation. No trial was replaced, no threshold or
  hypothesis changed, and no gateway-overhead or io_uring-versus-epoll
  performance result is inferred. The registered Linux W2 gate remains
  pending. Compact manifests, all eight exact CVs, and raw-file hashes are
  recorded in the attempt-3 results directory; raw samples remain outside Git.
