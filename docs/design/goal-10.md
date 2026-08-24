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
  latency, throughput, build time, and memory. Brute force remains the small-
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
