# Phase 0 open-gate design

## 2026-10-14 deadline revision

Code freezes Oct 20 at 23:59 IST. The user cut binary snapshot v2 and background
ANN recovery and set S1's performance timebox to zero. Keep synchronous recovery
and checkpoint stall as measured limits. The server's default process record
cap is 1,000; explicit larger budgets are retained. The dense full-cap snapshot/
recover/WAL-replay test passed locally; it asserts recovered state, not an RTO.
The sub-10-second target is workload-scoped and Linux remains unverified.
See `deadline-cap-defaults.md`, `../plan/MASTER-PLAN.md` and the new raw diagnostic
artifact. S0 requires a human git push for Linux CI; S2 requires a human protocol
commit before new measurements. Those gates have not been executed by the agent.

## Scope

This note covers only the release/evidence gates in Mission Phase 0. It does
not authorize publishing, pushing, tagging, changing the completed Goal 12
dataset/model/protocol, or changing benchmark acceptance thresholds.

## Persistent ANN timing

The ignored snapshot-seeded diagnostic in `crates/sqring-persist/src/lib.rs`
measures five persistent writes at 100, 1,000, and 5,000 pre-existing records.
Each line separates total call time, preflight reconstruction, WAL write/sync,
authoritative apply, and ANN maintenance. The fixture is encoded as the normal
snapshot format and recovered through `PersistentMemory`; fixture construction
and recovery are outside each timed mutation. The measured 1,000-record row
includes the one-time 1,001st-record ANN activation and prints it separately
from the following incremental inserts. This is a local diagnostic, not a
cross-platform performance claim or an acceptance threshold.

The earlier 20-call run at a fixed 1,001--1,021-record range was insufficient
to establish scaling. The 2026-10-13 snapshot-seeded run found that the
approximately 30 ms steady persistent write at a 1,000-record baseline was
dominated by the correctness preflight's whole-image export/reconstruction,
not by WAL sync or incremental ANN insertion. At 5,000 records, preflight
dominates at a still higher cost. Therefore the persistent write path is
was O(N) in retained state. That historical diagnostic explains the anomaly;
the subsequent incremental-preview fix and current measurements are documented
in [`preflight-incremental.md`](preflight-incremental.md). See the pre-fix raw rows in
[`phase-a-local-2026-10-13.json`](../benchmarks/phase-a-local-2026-10-13.json).

## Untrusted rate-limit identity

`x-sqring-agent-id` is client-selected and is not authentication. Apply three
independent ceilings: a bounded process-global bucket, a high per-peer-IP
bucket, and a bounded per-agent bucket keyed by the client agent ID (or by
authenticated-principal plus agent ID if a future outer authentication layer
supplies a validated principal). The per-agent bucket gives Codex and OpenCode
separate fairness budgets on one laptop; peer/global ceilings prevent rotating
IDs from bypassing aggregate admission. Both peer and agent maps have idle TTL
and cardinality caps with oldest-entry eviction; this bounds memory but means
an attacker rotating IDs may churn agent buckets, so the peer/global budgets
remain the abuse ceilings. SQRing does not currently validate bearer tokens and
must not treat raw Authorization text as a principal. Callers behind a NAT or
reverse proxy share the peer-IP budget. Forwarded headers are not trusted.

## Bounded native tenant state

The rate-limiter map already has a configured cardinality cap and idle TTL.
The native memory layer now combines the per-agent record cap with
deterministically partitioned per-shard limits for agent count, total record
count, and accounted logical bytes. The byte estimate includes record struct,
agent/content strings, serialized metadata, two copies of each embedding, and
a conservative ANN-node overhead estimate. A subsequent single-agent RSS
calibration found original charges under-counted observed growth; record charges
now multiply that estimate by three. It is not an RSS ceiling: allocator,
map/vector capacity, fragmentation, runtime, and operating-system overhead are
not measured or fully charged. At 1,536 dimensions, the embedding plus ANN
estimate alone is 12,672 bytes per vector record, before record/content/metadata
charges. A shard enforces only its assigned local quota and returns a typed,
documented capacity error on exhaustion; it does not borrow unused capacity
from another shard. This avoids a shared mutable reservation service and its
rollback/restart races. The tradeoff is early rejection under skew, even while
another shard has spare quota. Never evict another agent's records to satisfy
the cap; Goal 1 requires tenancy isolation. Existing per-agent oldest-record
rollover remains intact, and explicit deletion releases that agent/record/byte
charge.

The same topology and process budgets must be passed into every memory-store
construction, including persistent recovery and generation restart. Recovery
must fail closed if the snapshot/WAL state exceeds its shard's quota, before
readiness is published. Tests must establish that the sum of shard quotas is
exactly the process budget, no concurrent sharded sequence exceeds either
aggregate limit, delete frees capacity, and skew fails safely. A centralized
dynamic allocator could improve utilization, but would need durable reservation
transfer and exact replay semantics; it is rejected for this bounded first
implementation.

## Tool fingerprint annotations

The TOFU fingerprint must include optional `annotations`, recursively
canonicalized like schemas. This detects post-baseline annotation changes but
does not authenticate the first observed catalog. Fingerprints are currently
instance-local, not persisted; a process restart creates a new baseline, so
operators must validate the catalog before a deployment/restart. No stored
fingerprint migration is needed, but operational re-baselining is required.

## Soak latency drift

The committed Goal 11 soak data shows a broad latency-distribution shift, not
only a single extreme-tail change. From minute 1 to minute 15, HTTP mean rose
from 123.1 us to 405.2 us, p50 from 106.6 us to 386.6 us, p99 from 320.6 us to
946.1 us, and p99.9 from 387.9 us to 1,259.1 us. Server RSS rose 220 KiB,
harness RSS 604 KiB, and both FD counts stayed at 12. These aggregate samples
do not identify allocator fragmentation, CPU/event-loop contention, queueing,
or another cause; the current evidence cannot distinguish them. Preserve the
negative drift and mark its cause unisolated. Any follow-up diagnosis needs
per-interval CPU, scheduler/event-loop lag, queue depth, allocation/RSS detail,
and raw latency samples, with no post-hoc threshold changes.

## Protocol compatibility scope

As checked against the official specification pages on 2026-10-13, the latest
released MCP version is `2026-07-28`, not `2025-11-25`. The project implements
the earlier initialize/session protocol described in Goal 11 and does not
currently claim conformance to the current release. In particular, its HTTP
path requires initialize plus `Mcp-Session-Id`, while `2026-07-28` retires that
handshake/session, carries per-request protocol/client/capability metadata in
`_meta`, uses `Mcp-Method`/`Mcp-Name` routing headers, and defines optional
`server/discover` and Multi Round-Trip Requests. The release also adds
cache-hint metadata to list/read results. These are migration/conformance gaps,
not an assertion that all are mandatory for every minimal server. The release
announcement says it has a formal twelve-month minimum deprecation window, but
it describes the initialize and session exchange as **retired**; it specifically
applies the twelve-month statement to Roots, Sampling, and Logging, and describes
legacy HTTP+SSE as deprecated. Do not represent that policy as a twelve-month
compatibility promise for SQRing's old initialize/session behavior. Migration to
the stateless request model, header routing, and MRTR is tracked as a protocol
compatibility item and is not a prerequisite for Goal 15 preparation in this
plan; that does not make the current-version conformance gap disappear. Verify
each feature against its normative requirement before implementation.

Sources: [2026-07-28 release announcement](https://blog.modelcontextprotocol.io/posts/2026-07-28/),
[versioned specification](https://modelcontextprotocol.io/specification/2026-07-28),
and [transport requirements](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports).

## Observability conventions

The live OpenTelemetry GenAI MCP semantic conventions specify MCP attributes
such as `mcp.method.name` and `mcp.protocol.version`, and a span name such as
`tools/call <tool>`. SQRing's tracing/correlation and Prometheus metrics are not
evidence of an OTLP exporter or conformance to those conventions. Mission
Phase 3 must treat standardized MCP spans/attributes, W3C context propagation,
and OTLP export as unverified gaps until independently tested. Tool arguments
and results are sensitive; any telemetry capture must remain opt-in/redacted.

Source: [OpenTelemetry GenAI MCP semantic conventions](https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/mcp.md).

## Phase A gate status (local evidence, 2026-10-13)

| Gate | Status | Evidence and limitation |
|---|---|---|
| A1 rate-limit integration flake | 200/200 passes after replacing fixed sleeps around the incomplete-body overload phase with waits on the exported in-flight gauge; no response-code assertion was loosened. The earlier single 429-vs-503 report was not reproduced. | [`phase-a-local-2026-10-13.json`](../benchmarks/phase-a-local-2026-10-13.json), test `metrics_health_rate_limits_connection_backpressure_and_sigterm`, command `bash scripts/phase-a-rate-limit-stress.sh 200`. Local macOS only. |
| A2 limiter layering | Global, peer-IP, and bounded per-agent token buckets are checked in one locked decision; deterministic tests cover same-peer fairness, ID rotation, global limits, TTL/cap behavior, and authenticated-principal separation. No raw bearer token is trusted. | [`goal-8.md`](goal-8.md) and `src/production.rs` tests. HTTP callers behind NAT/reverse proxies share a peer bucket. |
| A3 memory budget | Agent/record/byte quotas are enforced; single-agent RSS calibration at 100/1,000/5,000 1,536-d records found under-counting, prompting a 3x record safety factor. This is empirical headroom, not a hard RSS bound. | [`preflight-incremental.md`](preflight-incremental.md), raw RSS logs and capacity/recovery tests. Multi-agent/Linux RSS calibration remains unverified. |
| A4 persistent ANN scaling | Whole-image preflight was replaced with immutable delta previews and exact snapshot-size counters. Local dense-fixture preflight is about 87–95 us at 100/1,000/5,000/10,000; threshold activation is incremental. A separately labeled two-decimal 50,000-vector condition passed 20 writes (mean preflight 62.904 us). | [`preflight-incremental.md`](preflight-incremental.md), raw scaling/shard-delay logs. Local pass only; dense 50,000 and compact 100,000 fixtures exceed snapshot capacity. Linux/CI still required. Automatic checkpoints and ordered retention/deletion retain separate O(N) costs. |
| A5 toolchain/dead field | `rust-toolchain.toml` pins Rust 1.99.0. `HttpControl` has no `default_agent_id`; the retained `DeploymentConfig.local_agent_id` is a legacy config field with validation and is not used as request identity. The vendored `fetch_update` deprecation was changed to `try_update`. | Local configuration/source inspection; rerun full verification after all edits. |
| A6 Linux io_uring | Expanded `scripts/linux-verify.sh` and `.github/workflows/preflight-linux-verify.yml` cover forced io_uring, legacy parity, security in both buffer builds, crash recovery, and the diagnostics. | [`preflight-linux-verification.md`](preflight-linux-verification.md). Not run on this macOS host or dispatched to Actions. |
| Snapshot format and capacity follow-up | Format-v1 JSON has a 512 MiB payload limit per shard. An exact dense 1,536-d fixture fits 46,640 records and rejects 46,641; 100,000 small records snapshot and recover. Every admitted persistent mutation checks its resulting snapshot length before WAL append. | [`snapshot-capacity-reconciliation.md`](snapshot-capacity-reconciliation.md) and [`snapshot-capacity-macos-2026-10-13.txt`](../benchmarks/snapshot-capacity-macos-2026-10-13.txt). Limits are independent; a count cap is not a guarantee that maximal vectors fit. Linux recovery still pending. |
| Checkpoint and recovery follow-up | First local publication run measured 75.661 ms at 1,000 dense, 603.140 ms at 10,000 dense, and 2,004.001 ms at 50,000 two-decimal records. Recovery measured 953.305 ms, 12.701 s, and 83.347 s respectively. A second run sampled process RSS during publication and retained both timing sets. This is a recorded shard availability limitation. | [`checkpoint-cost-macos-2026-10-13.txt`](../benchmarks/checkpoint-cost-macos-2026-10-13.txt), [`checkpoint-rss-macos-2026-10-13.txt`](../benchmarks/checkpoint-rss-macos-2026-10-13.txt). The 50,000 input differs; no queued-read distribution, allocator peak, or WAL-tail RTO was measured. |

After the local edits in this note, the pinned macOS toolchain passed
`cargo fmt --all -- --check`, `cargo build --locked --offline --workspace
--all-targets`, `cargo test --locked --offline --workspace --all-targets`, and
`cargo clippy --locked --offline --workspace --all-targets -- -D warnings`.
After `cargo llvm-cov clean --workspace`, the memory-library coverage gate
passed at 97.46% lines (96.58% functions, 97.32% regions). The raw command and
summary record is [`phase-a-local-2026-10-13.json`](../benchmarks/phase-a-local-2026-10-13.json).
These results are local macOS legacy-runtime evidence only; the forced Linux
io_uring jobs have not been run in this pass.

After the incremental-preflight edits, the same ordered quality sequence passed
again at 96.08% memory-library lines; registered-buffer feature workspace tests
also passed on the macOS legacy driver. Explicit SIGKILL recovery reported
50/50 without retries; an additional current-binary admission series reported
30/30. These newer raw logs and diagnostic commands are linked from
[`preflight-incremental.md`](preflight-incremental.md). The earlier 97.46% and
230 admission repetitions remain historical evidence, not the current coverage
percentage or a reproduction of the original unexplained flake.

After this follow-up, the differential oracle also passed one local run with
`SQRING_PERSIST_DIFF_CASES=2000` (2,000 generated sequences). The Linux workflow
and script now request the same count on both forced drivers, but neither job
has run. The full quality sequence above predates the follow-up edits and must
be distinguished from the fresh follow-up quality sequence: fmt, build, full
workspace tests, clippy, and clean memory coverage all passed locally after
the snapshot-capacity and diagnostic edits, with 95.90% memory-library line
coverage. Its compact record is
[`preflight-followup-quality-macos-2026-10-13.txt`](../benchmarks/preflight-followup-quality-macos-2026-10-13.txt).
The prior Goal 11 soak sends HTTP
`tools/list` and uses a separate in-memory native worker; its drift cannot be
caused directly by persistent preflight. A 30-minute same-shape Linux rerun
has not occurred, so the drift status remains unresolved.

## Recovery/checkpoint follow-up after local checkpoint `ea94ca0`

The additional stage diagnostic with 1,000 post-snapshot WAL writes confirmed
that recovery rebuilt the same derived ANN graph twice. The first graph was
discarded by the final time-cut import. Replaying the WAL into a
validation-only store removed that rebuild and its per-write ANN maintenance.
On this macOS legacy run, 50,000 compact-vector snapshot-only recovery fell
from 82.7 s to 44.2 s, and the 1,000-frame-tail condition from 92.7 s to
49.3 s. It remains above a proposed 10 s target and does **not** serve exact
search during the remaining synchronous rebuild. Background ANN construction
and its write-reconciliation rule remain open, not verified.

At 1,000 dense records, 10/10 checkpoint queue trials showed same-shard read
completion at 54–87 ms and other-shard reads at 24–64 us. A separate
50,000-record process `ru_maxrss` run reached 2,202,304,512 bytes during
publication versus 2,021,310,464 bytes before it; the latter already includes
recovery's own peak, so this is not the entire checkpoint allocation. The
configured 100,000-small-record cap now has an explicit local test of
snapshot publication and subsequent WAL replay, which passed. Dense records
remain constrained by the exact pre-WAL per-shard 512 MiB format check.

The follow-up exposes a per-shard queue-depth gauge and, on GNU/Linux builds,
glibc `mallinfo2` in-use/reserved gauges. The Phase A Linux soak script now
configures persistence and an additional 1,536-d `memory_record` writer while
retaining the original `tools/list` lane. No Linux soak has run, so no drift
or allocator result may be claimed. Streaming/cooperative checkpoints, binary
vector measurement, a recovery-time-based default cap, Linux forced-driver
and 50/50 crash evidence on this source, and the exact-commit CI gates remain
open. Do not start Phase B on this local-only result.

Raw macOS evidence: [`recovery-stage`](../benchmarks/recovery-stage-macos-2026-10-13.txt),
[`single-build recovery`](../benchmarks/recovery-single-build-macos-2026-10-13.txt),
[`checkpoint queue`](../benchmarks/checkpoint-queue-macos-2026-10-13.txt), and
[`process high-water`](../benchmarks/checkpoint-highwater-macos-2026-10-13.txt).
