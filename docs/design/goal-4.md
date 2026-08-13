# Goal 4 — thread-per-core native-memory sharding

## Decision

SQRing will add a `sqring-shard` crate whose production constructor creates one
logical shard for every available logical CPU. Each shard owns one named
operating-system supervisor thread, at most one monoio `FusionDriver` runtime
generation on that thread, and exactly one non-`Send`, non-`Sync`
`MemoryStore` generation at a time. Tests may request fewer shards so routing
and failure cases remain deterministic on small CI hosts.

CPU affinity is capability-dependent and observable in each shard snapshot.
Linux workers are pinned when `core_affinity` permits it. On this macOS host,
logical-core enumeration succeeds but the platform affinity call returns
false; the architecture still creates one owning thread/runtime per configured
logical core, and reports `affinity_pinned = false` rather than claiming a pin
the operating system did not provide.

All native-memory operations route by `agent_id`. Records, embedding-dimension
state, and tool-cache entries for an agent therefore remain co-located. Only
owned request and response values cross threads; `MemoryStore` is constructed,
used, dropped, and reconstructed solely on its owning shard thread.

The router uses fixed-seed rendezvous consistent hashing over `agent_id` and
the immutable logical shard IDs. This avoids Rust's process-randomized
`DefaultHasher`, requires no virtual-node table, and has the relevant
consistent-hash property: adding a shard leaves a key on its prior shard or
moves it only to the new shard. Logical shard IDs do not change when a shard
restarts.

The public async facade mirrors Goal 1's operations, including the deterministic
`record_at`, `cache_put_at`, and `cache_get_at` seams. A bounded queue per shard
provides backpressure and prevents an overload-driven unbounded-memory path.
An explicit multi-agent routing check returns `CrossShardUnsupported` before
dispatch when its keys do not co-locate. This is a routing guard, not a new
multi-key transaction API. Every current public memory operation takes exactly
one `agent_id`, so no current MCP tool reaches this branch. It is nevertheless
tested directly at the routing boundary with distinct cross-shard agents,
distinct co-located agents, and empty input, so a future multi-key operation
cannot silently change the contract.

## Runtime ownership and supervision

Monoio's cross-thread wake support is not a default feature, so
`sqring-shard` enables monoio's `sync` feature and uses bounded flume channels.
Each shard supervisor thread builds one `FusionDriver` runtime generation at a
time. On Linux that selects io_uring when available and otherwise uses the
legacy driver; on macOS and other supported Unix hosts it uses the legacy
kqueue/epoll path.

The outer shard-thread supervisor owns a stable queue receiver across runtime
and store generations. Every request is tagged with the generation observed
before it is enqueued. Dispatch deliberately has no inner panic catcher. The
outer supervisor places `catch_unwind` around `runtime.block_on(...)`, so a
dispatch panic unwinds the entire runtime future and its store. The supervisor
then:

1. drops the in-flight reply sender, so the caller receives a generation-tagged
   `ShardPanicked` error and never silently retries an ambiguously applied write;
2. marks only that logical shard unavailable;
3. increments the restart counter and generation;
4. drops the entire possibly inconsistent Monoio runtime and `MemoryStore`
   generation before the next loop iteration constructs a replacement;
5. constructs a fresh runtime and `MemoryStore`; and
6. publishes readiness and resumes the stable bounded queue.

Queued requests bearing the failed generation are rejected as
`ShardRestarted`, rather than being silently applied to the clean store. A
caller may deliberately retry only after observing the new generation. Other
shard threads, queues, runtimes, generations, and stores are untouched.

This is a real runtime-generation restart, not merely an in-place store reset.
The same logical shard retains the same owning OS thread and core; no second
runtime overlaps it. Monoio 0.2.4 uses `Box::leak` for small pieces of its
io_uring wake state, so runtime reconstruction on that version inherits a small
upstream allocation leak on Linux. The same reconstruction path handles real
production panics, not only the test hook. SQRing therefore fails the affected
shard closed after 100 runtime restarts per process, bounding that upstream
leak; it never retries an ambiguous request. A replacement-runtime build error
is retried with bounded 10 ms backoff while the shard stays unavailable, and
shutdown terminates that retry loop. This goal requires unwind panic semantics—
`panic=abort` cannot provide shard isolation.

Until Goal 6 adds persistence, a restarted shard is intentionally empty. That
is the meaning of a clean restart here: no possibly corrupted pre-panic state
survives. The records on every unaffected shard must survive. Since each fresh
`MemoryStore` starts record IDs at one, each shard supervisor retains a public
record-ID high-water mark and translates the new generation's local IDs by that
offset. Public IDs therefore remain monotonic across clean restarts, and a
delayed delete for a pre-crash ID cannot delete a newly created record.
Every record command reserves its public ID before entering `MemoryStore`; an
ordinary validation error rolls the reservation back, while a panic retains it
to fence an ambiguously applied mutation. Exhaustion is detected before store
mutation. A direct regression test sends an invalid record through the sharded
facade, asserts the high-water mark returns exactly to its prior value, then
asserts the next valid record receives the immediately following public ID.
Different shards may still issue the same numeric ID; deletion remains
agent-scoped and routes to the owning shard. Generation one uses offset zero,
which preserves exact Goal 1 behavior in the single-shard differential test.

## Alternatives rejected

- **One shared concurrent store:** rejected because it breaks the single-owner
  model and would require making Goal 1's deliberately `!Send`/`!Sync` store
  concurrent.
- **A Tokio executor or Tokio/monoio bridge:** rejected because it adds a
  second managed runtime and repeats the ownership problem resolved in Goal 3.
- **Catching dispatch panics inside a long-lived runtime:** rejected after
  review because it proves only store-generation replacement. It does not test
  destruction and replacement of a panicked Monoio runtime, which is the
  failure boundary required by this goal. Runtime reconstruction is therefore
  used with the explicit 100-restart production bound noted above.
- **Automatically retrying requests after a panic:** rejected because the
  injected failure occurs after mutation and before reply. Completion is
  ambiguous, so automatic retry could duplicate a write.
- **Moving keys away from a hot shard:** rejected because it breaks stable
  agent ownership. Goal 4 measures and documents skew; it does not conceal it
  with cross-shard state movement.

## Evidence plan

Routing tests include fixed golden vectors and property tests for determinism,
range, and the add-one-shard consistency property. A 100,000-key uniform input
and an 80/20 hot-key distribution record per-shard counts. The uniform test
uses a declared tolerance; the skew test documents the resulting hot shard
rather than "fixing" intentional key affinity.

The single-shard differential property test executes generated deterministic
record, delete, retrieve, and cache sequences against both `MemoryStore` and
`ShardedMemory`, comparing every result. It uses deliberately small retention
and cache limits and generates valid and invalid vector dimensions and retrieve
limits so eviction, expiry, dimension reset/mismatch, and validation errors are
exercised. With one shard, IDs and ordering must match the Goal 1 reference
exactly.

The chaos test declares `RUNS = 100` before execution and performs no retries.
In each run a test-only command applies a real record mutation, reports that it
has entered the after-apply/before-reply point, waits on an explicit release
gate, and then panics. While the victim shard is paused, the test writes and
reads every unaffected shard. After release it asserts:

- the in-flight caller gets `ShardPanicked` for the old generation;
- the victim becomes ready at exactly generation + 1 and restart count + 1;
- every unaffected shard's generation and restart count are unchanged;
- unaffected records and tool-cache entries remain readable after restart;
- the victim record/index/cache state is empty and accepts a new vector
  dimension;
- the first new public record ID exceeds the ambiguous pre-crash ID, a stale
  delete cannot remove it, and the record remains readable; and
- the completed-run counter increments only after every assertion.

Two preliminary 100/100 runs used an inner dispatch panic catcher and therefore
proved only logical store replacement. Review correctly rejected those runs as
Goal 4 evidence: they did not kill the runtime generation, and the earlier
implementation could reuse a public record ID after restart. They remain
recorded here so a later green result cannot conceal the structural correction.
The first outer-runtime version completed **100/100** on its first actual
invocation; an independent re-audit reproduced **100/100**. Review then found
the `u64::MAX` failure-atomicity edge and the unbounded runtime-rebuild policy.
After adding pre-mutation public-ID reservation, the direct exhaustion
regression, replacement-build retry, and the 100-restart production bound, the
first final invocation again completed **100/100**, with no failed iteration,
retry, or change to `CHAOS_RUNS`. An initially mistyped exact-name filter
matched zero tests, executed no chaos iteration, and is not counted as evidence.
The successful runs used four shard runtimes on this 12-logical-core host. Every
iteration checked all three unaffected shards while shard zero was paused and
again after its runtime restart, including record and cache state; it also
checked exact generation/restart deltas, the fenced queued request, empty victim
state, fresh embedding-dimension acceptance, monotonic public IDs, and stale-
delete safety.

Synchronization uses entered/release channels and a condition variable;
timeouts are hang watchdogs, never timing-based success conditions. Failed
attempts and their specific causes remain documented rather than being replaced
by a later green summary.

The measured 100,000-key uniform distribution across eight logical shards was
`[12508, 12475, 12536, 12451, 12656, 12536, 12280, 12558]`; every shard was
within the declared 5% tolerance around 12,500. The measured 80,000-hot-key plus
20,000-distinct-tail sequence was
`[2507, 2484, 2455, 2551, 82468, 2513, 2518, 2504]`. The hot agent routed to
shard four, which therefore received 82.468% of requests. This is the expected
and documented consequence of stable agent affinity, not a fairness claim.

## Security and fallback check

This crate adds no direct io_uring operation. Enabling monoio `sync` does make
the runtime use an eventfd `Read` wake operation on the io_uring path; that
operation must remain in the op inventory carried into Goal 7. The default
production feature uses `FusionDriver`. CI additionally compiles and runs the
entire `sqring-shard` suite twice on Linux: once with only `IoUringDriver`
enabled (so fallback cannot hide an io_uring failure), and once with only
`LegacyDriver` enabled for epoll parity. This macOS host independently exercises
the default legacy/kqueue selection. Goal 4 does not claim that Goal 7's
restricted op set already exists.

## Prior-art context

[DragonflyDB](https://www.dragonflydb.io/) is the relevant thread-per-core,
io_uring-oriented in-memory engine reference; this design does not claim its
throughput, migration, or distributed behavior. MCP gateways and proxies such
as [Kong](https://konghq.com/), [Traefik Hub](https://traefik.io/traefik-hub/),
[IBM ContextForge](https://github.com/IBM/mcp-context-forge), Supergateway,
mcp-proxy, and MetaMCP operate at aggregation or governance boundaries rather
than owning this native-memory shard model. Agent-memory systems including
Mem0, Zep/Graphiti, Letta, LangMem, and Redis Agent Memory Server address
memory intelligence or higher-level memory tiers; SQRing makes no retrieval-
quality claim against them. The OWASP MCP Top 10, Vulnerable MCP disclosures,
and security gateways such as Docker MCP Gateway, Runlayer, agentgateway, and
MintMCP motivate later gateway controls; this goal's security scope is shard
failure isolation and bounded ingress only.
