# Incremental persistent-write preflight and non-blocking ANN activation

## Guarantees and invariants

The existing persistence contract is preserved: **a write is not acknowledged
unless the resulting state is recoverable and valid**. Before its WAL frame is
appended and synchronized, preflight must reject any mutation that violates
record/cache input rules, record-ID sequencing, per-agent or per-shard quotas,
embedding-dimension consistency, retention/deletion semantics, or the maximum
recoverable snapshot size. A failed WAL append must not change the authoritative
in-memory state. Recovery and snapshots continue to use full image validation.

Today, each mutation exports the entire image, reconstructs a validation copy,
applies the operation, and serializes the candidate image to recheck snapshot
capacity. This validates image-wide invariants (unique/ordered IDs, coherent
agent ownership and dimensions, canonical cache keys, quotas, next ID, and
snapshot encodability), but repeats work proportional to all retained state.

## Decision

Keep one authoritative store and move preflight to an immutable, operation-level
validation/preview API in `sqring-memory`. Each mutation validates only fields
and affected tenant/cache state, predicts the same mutation result and
retention/eviction effects, and returns the exact serialized-image size after
that operation. The owner is single-threaded, so no other mutation can
interleave between preview, WAL synchronization, and authoritative apply.
The authoritative operation is run only after WAL sync, and its result is
compared with the preview exactly as before.

Track exact serialized sizes for individual stored records and cache entries
inside `MemoryStore`, updating the counters on insert, eviction, deletion,
replacement, and expiry purge. Preflight computes the full snapshot payload
length in O(1) from those counters plus the small sequence/ID envelope. Snapshot
creation still serializes and validates a full image at startup/checkpoint; the
ordinary acknowledged write path does not. Keep full-image reconstruction as
the recovery and differential-test oracle.

The preview performs no mutation, so checkpoint or WAL failure cannot leave a
second validation state out of sync. This retains reject-before-durability
behavior and ensures an acknowledged state remains within the recoverable
snapshot bound.

## ANN activation

Build a private index incrementally from the first vector, with exactly one
`Index::add` per vector insertion. Queries use exact search until the index is
complete and its live size reaches the activation threshold. Deletion/retention
removes the same ID from the private or active index. Index failures discard the
derived state and preserve exact search; a subsequent write does not rebuild
all historical vectors. Full reconstruction is permitted at recovery, outside
the request path. Crossing the threshold is thus a normal incremental insert.
This uses some ANN memory below the threshold; existing byte estimates already
charge a second vector copy plus ANN overhead at all sizes. No background
worker or second runtime is introduced. Queries below the activation threshold
continue to produce exact results, and incomplete/failed indexes are never used.

## Equivalence and failure handling

Keep full-image reconstruction as a test-only differential oracle. Property
tests compare acceptance/rejection, errors, mutation results, and exported
images after operation sequences involving duplicates, per-agent retention,
deletes, quotas, oversized values, expiry, cache replacement, and embedding
dimension mismatches. Snapshot size counters are checked against actual
serialization after every generated operation. WAL replay, snapshots, crash
recovery, and legacy/io_uring fallback suites must remain green.

If WAL append or checkpoint publication fails, the preview has not mutated any
authoritative record. A process crash discards in-memory state; recovery
reconstructs it from the same snapshot/WAL cut as before.

The first local RSS calibration on 100/1,000/5,000 records with 1,536-dimensional
embeddings measured growth/old-accounting ratios 1.9954/1.1665/1.0678. The record
charge now applies a factor of three to the previous logical estimate, leaving
headroom beyond those observations. Cache payload charges remain unchanged.
This factor is empirical headroom for this platform/workload, not proof of a
hard RSS bound for every payload, allocator, index configuration, or tenant mix.
Quota users must budget for process baseline, hot-tier copies, and snapshot/WAL
temporary allocations separately. A fresh-subprocess RSS diagnostic records
before/after resident bytes and reported ANN memory independently.

## Alternatives considered

- **Validate only the incoming delta against live state:** selected as a
  centralized `MemoryStore` preview API, not as duplicated checks in the
  persistence crate. It preserves full reconstruction at recovery/checkpoint
  and as a differential-test oracle while making successful writes depend on
  the affected tenant/cache state, not all retained records.
- **Maintain a second full validation store incrementally:** rejected because
  it duplicates all records and embeddings, undermines the bounded-memory
  budget, and requires resynchronization on I/O failures.
- **Run full validation only at snapshot/startup or in debug mode:** rejected
  because it does not independently validate each proposed durable mutation.
- **Background full validation:** rejected for write admission; an asynchronous
  result cannot safely authorize a WAL append without versioning and replaying
  intervening mutations.
- **Mutate authoritative state before WAL and roll back on failure:** rejected
  because rollback across records, cache, retention, quotas, and derived ANN is
  harder to prove than keeping a separate preflight mirror.

## Verification status

This note was written before the implementation change and revised as the
chosen design was implemented. Local evidence on 2026-10-13: macOS 27.0,
Darwin 27.0.0 (xnu-13432.1.9~3), Apple M4 Pro, aarch64, Rust 1.99.0, Monoio
legacy runtime. No forced Linux io_uring result has been produced in this pass.

The persistent diagnostic seeds a production-format snapshot outside the
timer, recovers through `PersistentMemory`, then measures 20 real durable
writes at each N. It uses 1,536-dimensional vectors and a declared 4 GiB
accounted-byte quota for this diagnostic, while retaining the production
512 MiB snapshot bound. Production defaults were not raised. The middle value
uses nearest-rank p50; the largest of 20 samples is labeled as a maximum,
not a p99 estimate.

| Dense-vector N | Total p50 us | Total max of 20 us | Mean preflight us | Mean WAL write/sync us | Mean ANN update us |
|---:|---:|---:|---:|---:|---:|
| 100 | 547.125 | 776.084 | 94.606 | 135.240 | 233.740 |
| 1,000 | 900.458 | 1,057.541 | 90.221 | 142.885 | 583.033 |
| 5,000 | 904.916 | 1,413.834 | 86.869 | 130.133 | 638.452 |
| 10,000 | 925.500 | 1,238.750 | 90.733 | 165.479 | 615.240 |
| 50,000 | infeasible | infeasible | — | — | — |

At 50,000, the dense fixture exceeds the existing serialized snapshot bound;
its exact error is preserved in the raw output. No dense-fixture 50,000 write
or extrapolated 100,000 timing is claimed. The recovered threshold-crossing write at
record 1,001 took 844.666 us total, with 513.375 us ANN maintenance. The
separate four-dimensional structural/timing test observed 46 us activation
versus 47 us nearby median; that is a different workload from these rows.
The successful preflight work no longer walks all records. Total write time
still includes HNSW insert/search complexity, allocations, fsync, and scheduling;
no strict constant-time total-write promise is made.

To measure the requested 50,000-record size within the unchanged serialized
snapshot limit, an additional diagnostic-only compact-vector condition rounds
the same seeded vector values to two decimals. It is selected explicitly with
`SQRING_ANN_DIAGNOSTIC_COMPACT=1`; all vectors remain 1,536-dimensional and all
timed operations remain real persistent writes. It must be labeled separately
from the original dense-vector condition. No recall/quality conclusion is
drawn from that condition, and no snapshot limit is relaxed. The 100,000-row
fixture is attempted once under that same predetermined condition to record
whether it is feasible.

| Compact-vector N (two decimal places) | Total p50 us | Total max of 20 us | Mean preflight us | Mean WAL write/sync us | Mean ANN update us |
|---:|---:|---:|---:|---:|---:|
| 50,000 | 1,230.625 | 1,690.208 | 62.904 | 112.519 | 1,020.438 |
| 100,000 | infeasible | infeasible | — | — | — |

This separate condition completed 20 writes at 50,000 and rejected the
100,000-record fixture at the same snapshot bound. The smaller preflight
time reflects shorter serialized float values as well as host variation;
do not present it as a same-input comparison with the dense smaller-N rows.
HNSW insertion still grows with graph/search work. The observation supports
removal of the full-store preflight scan, not perfectly flat total latency.
Raw output: [`preflight-compact-macos-2026-10-13.txt`](../benchmarks/preflight-compact-macos-2026-10-13.txt).

Raw final table and every write:
[`preflight-incremental-macos-2026-10-13-verified.txt`](../benchmarks/preflight-incremental-macos-2026-10-13-verified.txt).
Two earlier invocations are retained separately (`preflight-incremental-macos-2026-10-13.txt`
and `preflight-incremental-macos-2026-10-13-final.txt`); the last invocation
after the final snapshot-limit test seam is the reported table, not the fastest
selected result. Snapshot/recovery fixture time is outside the per-write timer.

`same_shard_read_delay_during_persistent_write` queues a real `Retrieve`
command behind an entered/gated write on the existing persistent shard.
Five paired trials per N reintroduce the former full preflight in test-only
code and then measure the incremental path. It uses a different generated
fixture from the table above, and the full-preflight path still executes the
new preview before its actual WAL append: this is a controlled emulation of
the former cost, not an old-binary benchmark. The table describes an emulated
old path throughout.

| N | Queued read with emulated old full-preflight path, range us | Queued read with incremental preflight, range us |
|---:|---:|---:|
| 1,000 | 83,951.125–93,493.250 | 1,054.291–2,437.792 |
| 5,000 | 412,939.208–495,194.417 | 1,000.000–2,218.750 |

Raw paired output:
[`preflight-shard-delay-macos-2026-10-13.txt`](../benchmarks/preflight-shard-delay-macos-2026-10-13.txt).

After the threefold safety factor, fresh subprocess RSS-growth/accounted ratios
were 0.6651 at 100 records, 0.3880 at 1,000, and 0.3525 at 5,000. Record
accounting was 38,427 bytes per record for this fixture; measured RSS growth
per record was 25,559.0 / 14,909.4 / 13,546.3 bytes. These include single-agent
allocator/index effects, not a multi-agent RSS calibration. Raw output:
[`preflight-rss-macos-2026-10-13.txt`](../benchmarks/preflight-rss-macos-2026-10-13.txt).
The captured pre-headroom diagnostic rows are in
[`preflight-rss-before-headroom-macos-2026-10-13.txt`](../benchmarks/preflight-rss-before-headroom-macos-2026-10-13.txt).

A separate 50,000-record Mac holdout measured 659,472,384 bytes of RSS growth
against 1,921,350,000 accounted bytes (ratio 0.3432). Its diagnostic quota
was 4 GiB and it did not use a persistent snapshot. A line fitted through the
1,000 and 5,000 Mac RSS points has an intercept of 1,703,936 bytes and slope
13,205.504 bytes/record; it predicts 661,979,136 bytes at 50,000, just 0.38%
above the measured 659,472,384. That margin is too narrow to justify replacing
the existing safety factor across Linux allocators, multi-agent layouts, or
other payloads. The model is descriptive, not enforced. Raw holdout output:
[`preflight-rss-50k-macos-2026-10-13.txt`](../benchmarks/preflight-rss-50k-macos-2026-10-13.txt).

The 256-case local differential proptest retains the old full reconstruction
algorithm as a test-only oracle and compares errors, results, canonical images,
and exact snapshot lengths after generated operation sequences. The record
oracle independently constructs the candidate image, checks input/dimension
rules before retention, and imports the full result without calling the new
preview. Cache/delete operations use existing mutation methods independent of
their preview methods. Existing corrupt-image/duplicate-ID tests
remain in the memory crate. An exact-bound snapshot test proves one-byte-over
rejection occurs before WAL sequence/state advances and exact-bound acceptance
recovers the predicted serialized size. CI still needs at least 2,000 generated
sequences and both Linux drivers need at least 50 SIGKILL trials each.

Full local fmt/build/workspace-test/clippy/clean-coverage gates passed. Memory
library line coverage is 96.08% (not gateway or whole-workspace coverage).
The 50-run SIGKILL recovery test reported 50/50 with no retries, and the
existing 100-run shard chaos test passed. Admission was repeated 30/30 again
on the current binary after these edits. See the matching raw `preflight-*`
logs in `docs/benchmarks/` and the claims ledger.

Automatic checkpoints still export/serialize a full image and may stall the
owner thread when the WAL reaches its checkpoint threshold. Per-agent
retention/deletion still updates the ordered agent-ID vector and dimension
state with scans. Those are separate costs; this change removes the repeated
whole-image preflight on ordinary writes and the threshold ANN rebuild. The
soak-latency drift remains unexplained, and no causal link is claimed.
Linux/CI verification is required before Phase B; exact commands and job names
are in [`preflight-linux-verification.md`](preflight-linux-verification.md).

## Prior art and claim boundary

Dragonfly is the relevant thread-per-core/io_uring engine prior art. Kong,
Traefik Hub, IBM ContextForge, Supergateway, mcp-proxy, and MetaMCP establish the
gateway/proxy landscape. Mem0, Zep/Graphiti, Letta, LangMem, and Redis Agent
Memory Server address agent-facing memory; this persistence change does not
claim retrieval-quality superiority over them. The OWASP MCP Top 10,
Vulnerable MCP Project, Docker MCP Gateway, Runlayer, agentgateway, and MintMCP
remain the security context; these changes make no new gateway-defense claim.

Prior-art source links and positioning are collected in
[`docs/related-work.md`](../related-work.md).
