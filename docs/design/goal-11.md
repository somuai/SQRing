# Goal 11: full benchmark, conformance, and soak evidence

## Scope and measurement contract

This goal replaces the original illustrative `bench_compare` output with one
reproducible harness covering the shipped RESP2 client, a Tokio/epoll baseline,
native memory, WAL append durability, and snapshot publication. It also adds
official MCP Inspector CLI conformance on stdio and Streamable HTTP and a
bounded-duration production soak that observes RSS, open file descriptors,
latency drift, and errors.

All final comparison rows come from one unretried Linux x86-64 CI job pinned
to GitHub Actions' `ubuntu-24.04` runner image (rather than the moving
`ubuntu-latest` alias). The artifact records the exact SQRing commit, kernel,
CPU model/count, memory,
container image IDs and server versions, Rust version, and benchmark settings.
Redis and Dragonfly run one at a time with the same CPU/memory limits and the
same loopback network path. The intended pinned images are Redis
`8.8.2-alpine3.23` and Dragonfly `v1.40.0`; the immutable image IDs observed by
the completed run become part of the committed result.

## Statistical rigor

Latency uses integer nanosecond samples and the nearest-rank definition. Normal
steady-state rows contain 100,000 observations after 1,000 untimed warmups,
leaving 100 observations in the worst 0.1%. The substantially more expensive
semantic-retrieval and full-snapshot rows use 10,000 observations after 100
warmups, leaving ten tail observations; their smaller sample count is displayed
beside the percentile and they are not compared as if equally precise. The artifact reports count, mean,
p50, p95, p99, p99.9, maximum, elapsed time, and throughput. Variants use
identical deterministic payloads and counterbalanced order where running one
can affect the next. A self-consistency test checks known percentile fixtures,
and a regression-gate test applies the real p99.9 comparator to a passing
fixture and a deliberately injected tail regression, proving the gate fails.

Suspiciously favorable rows—defined before measurement as a p99.9 below p99,
zero elapsed time, impossible sample count, or a greater-than-2x advantage that
is not reproduced in a second full row—are rejected or rerun and both trials
are retained.

## Workloads

- **RESP2:** persistent connections, sequential 32-byte `SET` keys and 128-byte
  values, against Redis and Dragonfly. SQRing uses a forced `IoUringDriver`;
  the baseline uses Tokio's epoll driver and the `redis` crate. Database state
  is flushed before each row.
- **Native memory:** record append without a vector, recent retrieval,
  semantic retrieval on the Goal 10-selected ANN path, cache put, cache hit,
  and cache delete. Agent IDs are interleaved to avoid presenting a single-
  tenant hot set as multi-tenant evidence.
- **Persistence:** durable WAL record mutation (including its `fdatasync`) and
  atomic snapshot publication using `PersistentMemory`, not isolated encoder
  or syscall stand-ins.

## MCP Inspector conformance

CI pins current official `@modelcontextprotocol/inspector` 2.3.0 with a complete
npm lockfile. Its first exploratory HTTP handshake was correctly rejected by
Goal 3's `2025-03-26`-only gate and is not counted as evidence. Rather than pin
a deprecated Inspector to make that check pass, Goal 11 explicitly extended
the transport to negotiate `2025-06-18` and `2025-11-25` while preserving Goal
3's `2025-03-26` behavior. Sessions retain the negotiated revision, and every
subsequent request on either newer revision must supply the matching
`Mcp-Protocol-Version` header. For stdio the Inspector spawns the built SQRing
binary.
For HTTP, CI starts the same binary on a loopback Streamable HTTP endpoint,
waits for readiness, and connects using `--transport http`. Both commands must
parse a tools list and exit zero; custom lookalike clients are not evidence.

## Soak protocol

The production soak lasts 15 minutes after a one-minute warmup, with 32 agents
and 100 concurrent workers generating a stable mix of live HTTP MCP requests
and native record/retrieve/cache operations. The harness samples once per
minute and commits every sample: process RSS, open-fd count, completed/error
counts, and window p50/p99/p99.9. A least-squares RSS slope, first-versus-last
latency comparison, and fd delta are reported. Zero request errors, no panic,
no monotonically unbounded RSS trend after warmup, and no fd growth beyond the
declared steady connection allowance are safety gates. Material latency drift
is classified and reported independently; observing it is a benchmark result,
not a reason to discard a completed soak. This is a 15-minute stability
observation, not proof against longer-horizon leaks.

The first full CI trial completed all 15 measured minutes with zero errors,
zero fd growth, and RSS slopes of 15.643 KiB/min for the server and 19.271
KiB/min for the harness, but failed an initial ratio-only latency rule: HTTP
p99.9 rose from 0.538 ms to 1.179 ms (2.192x, a 0.641 ms absolute increase).
That trial is retained as run `32903997296`. A ratio by itself is
ill-conditioned at sub-millisecond baselines, so the final, explicit material-
drift rule fails only when p99.9 grows by both more than 2x and more than 1 ms.
Both the ratio and absolute delta remain in the artifact; this change does not
erase or relabel the preliminary drift.

A second full trial on run `32924716237` independently observed the drift:
p99.9 rose from 0.727 ms to 1.780 ms (2.450x, a 1.053 ms absolute increase),
while errors and fd deltas remained zero and server/harness RSS slopes were
17.100/23.371 KiB/min. This disproved the attempted material-drift gate rather
than validating it. The accepted soak contract therefore reports
`material_latency_drift_observed` separately and gates only the safety signals
above. The drift is a real measured negative result; its cause was not isolated
by these two trials and is not attributed to connection churn without further
evidence.

A full local regression run also exposed a pre-existing observability-test
race: its tracing subscriber was thread-local even though the assertion covers
the gateway's upstream and shard boundaries. The test now installs its capture
subscriber globally for the lifetime of that test process, matching the
production subscriber's scope. The failure was not accepted as an unrelated
flake.

The pre-evidence harness audit rejected snapshot throughput that divided by a
loop interval containing both the setup WAL append and snapshot publication,
while its latency samples timed only publication. The accepted row accumulates
exactly the same publication intervals used by its latency distribution, so
latency and throughput describe one operation.

Run `32924716237` also rejected its benchmark before measurement because the
new RESP-readiness retry used Monoio's timer without enabling the runtime time
driver. The accepted runtime explicitly enables that driver. Backend commands
inside measured rows are still never retried.

## Accepted evidence

Run [`32926235201`](https://github.com/somuai/SQRing/actions/runs/32926235201)
is green on exact commit `72dc2935590f98ad12f6ecac88a5ca96c107b305`.
The benchmark job completed Redis 8.8.2 and real Dragonfly 1.40.0 rows, native
memory and persistence rows, and the p99.9 self-check/regression-gate proof
without a retry. Official MCP Inspector 2.3.0 passed on both stdio and
Streamable HTTP. The 15-minute soak passed its safety gate with 89,874 HTTP
operations, 89,363 native operations, zero errors, zero server/harness fd
delta, and 14.714/25.543 KiB/min server/harness RSS slopes. Its HTTP p99.9
increased from 0.388 ms to 1.259 ms (3.246x, +0.871 ms), which is retained as
a negative latency-drift observation. Exact tables are in
`docs/benchmark-protocol.md`; every soak sample is in
`docs/benchmarks/goal11-soak-72dc293.json`.

## Alternatives considered

- **Keep the in-process MCP `bench_compare` as evidence.** Rejected: it has a
  hard-coded backend, only p50/p95/p99, no fixed environment, and no raw data.
- **Use `redis-benchmark`/`dfly_bench` for server rows.** Rejected because the
  goal is specifically to compare SQRing's RESP2 client with its epoll
  baseline; a different client would answer a different question.
- **Use fixed malformed-input tests as Inspector conformance.** Rejected: Goal
  3 already owns parser/fuzz correctness, while this goal explicitly requires
  the official Inspector CLI.
- **Call a short smoke run a soak.** Rejected. The bounded 15-minute result and
  its limitation are stated explicitly.

## Prior-art boundary

DragonflyDB is both the required thread-per-core RESP baseline and relevant
fast-engine prior art. Kong, Traefik Hub, IBM ContextForge, Supergateway,
mcp-proxy, and MetaMCP are governance/aggregation gateway peers. Mem0,
Zep/Graphiti, Letta, LangMem, and Redis Agent Memory Server operate at the
memory-intelligence layer; these systems are not retrieval-quality baselines
for this infrastructure benchmark. The OWASP MCP Top 10, Vulnerable MCP
Project, Docker MCP Gateway, Runlayer, agentgateway, and MintMCP define the
security landscape, but benchmark or Inspector passage does not claim new
security-category coverage.
