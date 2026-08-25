# Goal 10: measured vector-index decision

## Decision to make

Goal 1 deliberately uses exact brute-force cosine KNN. This goal measures the
point at which that implementation no longer meets SQRing's target workload,
then either keeps it as the sole index or adds an ANN implementation behind the
unchanged `MemoryStore::retrieve` interface. No ANN code or dependency is
introduced before the exact baseline has produced a ceiling.

The predeclared target is one shard serving one agent with 1,536-dimensional
finite vectors and `k = 10`. A size is acceptable only when a sustained serial
query stream reaches at least 100 queries/s and p99 query latency is at most
10 ms after warmup. The target reserves most of an interactive tool-call budget
for transport, persistence, scheduling, and model work. It is a SQRing project
criterion, not an assertion that every agent-memory workload has this SLO.

The ceiling sweep uses deterministic normalized vectors, deterministic queries,
a release build, one single-owner `MemoryStore`, and index sizes of 1,000,
5,000, 10,000, 25,000, 50,000, and 100,000 records. Each row warms the exact
retrieval path, records at least 100 queries, reports p50/p95/p99 and
throughput, and verifies that every result has `k` entries in non-increasing
similarity order. The first failing row brackets the ceiling; if 100,000 still
passes, the measured ceiling is reported as greater than or equal to 100,000
rather than extrapolated.

## Evidence-gated branches

- If brute force remains acceptable through 100,000 records, it stays the sole
  implementation. The result does not imply adequacy above the measured range.
- If it fails earlier, evaluate a maintained Rust ANN library using the same
  vectors and queries. Report recall@10 against exact brute-force ground truth,
  latency, throughput, build time, and memory. ANN must retain recall@10 of at
  least 0.95 as well as the latency and throughput bounds. Brute force remains the small-
  index fallback and correctness oracle; the external retrieve interface does
  not change.
- If ANN measurements do not provide a worthwhile speed/recall tradeoff, keep
  brute force and document the negative result rather than shipping complexity.

## Alternatives considered

- **Choose ANN from asymptotic complexity alone.** Rejected because the goal
  requires the actual ceiling on the target hardware and workload.
- **Benchmark a standalone dot-product loop.** Rejected because it would omit
  `MemoryStore` lookup, cloning, sorting, and result construction costs that
  callers actually pay.
- **Use reduced dimensions or a synthetic top-k shortcut.** Rejected because
  either would silently narrow the declared workload.
- **Change the public embedding-index interface.** Rejected by the goal; any
  implementation selection remains internal to `sqring-memory`.

## Prior-art boundary

DragonflyDB is relevant thread-per-core infrastructure prior art. MCP gateways
such as Kong, Traefik Hub, IBM ContextForge, Supergateway, mcp-proxy, and
MetaMCP focus on aggregation or governance rather than retrieval quality.
Mem0, Zep/Graphiti, Letta, LangMem, and Redis Agent Memory Server provide
memory-intelligence layers that include capabilities SQRing does not claim here,
including extraction, consolidation, deduplication, or richer retrieval. The
OWASP MCP Top 10, Vulnerable MCP Project, Docker MCP Gateway, Runlayer,
agentgateway, and MintMCP remain the relevant MCP security landscape; changing
an index implementation would not itself add coverage of those threats.

## Required artifacts

The release harness emits a machine-readable artifact containing the hardware,
kernel, exact commit, predeclared workload, per-size latency distribution,
throughput, and pass/fail decision. `docs/benchmark-protocol.md` records the
measured ceiling before any ANN implementation commit. A deterministic harness
self-check guards percentile calculation and exact-result ordering.

## Measured branch and implementation

The pre-ANN Linux artifact from CI run `32738350707`, commit `5573e0e`, used
two x86-64 logical CPUs on kernel `6.17.0-1022-azure`. Exact brute force passed
at 1,000 records (p99 2.160 ms, 507.1 queries/s) and failed at 5,000 records
(p99 11.528 ms, 94.0 queries/s). Its measured ceiling is therefore at least
1,000 and less than 5,000 records for the declared workload.

That result justified evaluating USearch 2.26.1's HNSW implementation. It was
selected over `instant-distance` because USearch supports incremental removal,
F32 cosine distance, explicit graph/search expansion, and memory accounting;
`instant-distance` exposes a compact pure-Rust static HNSW but no deletion API
suited to Goal 1's eviction and explicit-delete contract. USearch is pinned
exactly and its OpenMP feature is not enabled, preserving the shard's
single-owner execution model.

The first ANN trial (`connectivity=16`, add/search expansion 128, 64 reranked
candidates) was rejected despite faster queries: its local 5,000-record
recall@10 was only 0.62. The accepted configuration keeps connectivity 16,
uses add expansion 256 and search expansion 512, and exactly reranks up to 512
ANN candidates with Goal 1's cosine function. The local decision run reached
recall@10 0.99, p99 8.053 ms, and 135.4 queries/s at 5,000 records. At 10,000
records it fell to recall 0.845, p99 12.492 ms, and 90.6 queries/s; that row is
an explicit failure, not an extrapolated success. The authoritative Linux
post-implementation run is
[`32741907802`](https://github.com/somuai/SQRing/actions/runs/32741907802)
at exact commit `1af852cfb7175f282d91ecd23310319cadac07df`; all three jobs
completed successfully. Its artifact measured 5,000 records at recall@10 0.99,
p99 4.639 ms, and 230.2 queries/s, then rejected 10,000 at recall@10 0.855
despite p99 6.855 ms and 154.0 queries/s. The accepted implementation ceiling
is therefore at least 5,000 and less than 10,000 records for the declared
workload. The complete comparison is recorded in `docs/benchmark-protocol.md`.

Brute force remains active for up to 1,000 indexed records. Above that point,
each agent owns a derived USearch index. Authoritative vectors remain in the
existing maps; ANN candidates are reranked with the exact implementation.
Index add/remove/search failure drops the derived accelerator and safely falls
back to brute force rather than failing or corrupting a memory mutation. Image
restore rebuilds ANN from authoritative vectors. Per-agent eviction and
explicit deletion remove the corresponding ANN key, with unit and property
tests covering fallback activation, eviction, deletion, restore, ordering, and
recall against exact ground truth. `MemoryStore::retrieve` is unchanged.

The same exact-commit CI run caught an existing completion-counter ordering
defect in the Goal 5 cache evidence. A shard previously sent its command reply
inside `dispatch`, waking the caller, and incremented `processed` only after
`dispatch` returned. A caller could therefore receive a successful cache reply
and immediately observe a zero delta. The fix increments with Release before
sending the reply; snapshots load the counter with Acquire. The direct
100-command regression requires every delivered reply to have published the
exact next count. This is a correctness fix to prior observability evidence,
not an ANN performance change.
