# Goal 2 — bounded hot-tier cache

## Decision

`sqring-memory` will add an optional, bounded hot tier in front of the Goal 1
authoritative record map and tool-result cache. It uses
[`mini-moka` 0.10.3's `unsync::Cache`](https://docs.rs/mini-moka/0.10.3/mini_moka/unsync/struct.Cache.html)
with the crate's default `sync` feature disabled.

The full [`moka`](https://docs.rs/moka/0.12.16/moka/) sync cache is concurrent
and maintains policy state through bounded read/write channels. Although it has
no unmanaged runtime or dedicated draining thread, its thread-safe machinery and
possible write-channel blocking are the wrong footprint for Goal 1's single-owner
native store. `mini-moka::unsync` is explicitly non-thread-safe, bounds entries,
and performs expiry/maintenance on the owning caller. It therefore preserves
`MemoryStore`'s non-`Send`/non-`Sync` ownership without a second executor.

## Design

`MemoryStoreConfig` gains an optional `HotTierConfig`:

- `max_record_entries`: bound for cached `MemoryRecord` values;
- `max_tool_entries`: bound for cached tool-call results; and
- `time_to_live`: a positive hot-tier TTL.

The hot tier holds copies only. The existing maps remain authoritative:

- `memory_retrieve` resolves each record ID through the record hot cache, then
  the record map on a miss. Record writes populate the tier; record eviction and
  `memory_record_delete` invalidate the corresponding hot entry.
- Tool-cache reads check the hot result cache first. A hot result additionally
  carries the authoritative entry expiry, so a per-tool TTL can never be
  extended by the tier's shared TTL. Writes populate both tiers; delete and
  expiry invalidate or bypass the hot value.

The tier exposes per-kind hit/miss counters. It is not a source of truth and
does not change returned values, errors, record order, tenant boundaries, or
expiry semantics.

## Verification and tuning

The correctness test will replay the same record and tool-cache reads through a
hot-tier store and a cache-disabled store, asserting identical outputs after
hits, misses, eviction, expiry, and explicit deletion.

The hit-rate test will use a fixed agent-memory-shaped sequence: repeated recent
recall plus a small working set of tool calls, interleaved with colder historical
records and calls. It measures multiple entry capacities against that fixed
sequence; it is not a production-representative tuning workload.

On 2026-08-11, the deterministic test measured 63.529% at capacity 2 and
97.647% at both capacities 4 and 8. Its hot working set is constructed with
exactly four distinct records and four distinct tool keys, so capacity 4 fitting
that set follows from the construction rather than demonstrating a diminishing-
returns point on a longer-tailed access distribution. **4 entries per hot cache**
is therefore a reasonable starting default, not an empirically discovered
optimum. These are deterministic cache-hit counts from the test, not general
throughput claims.

This tuning uses a single-agent access sequence. The hot tier's capacity is
global, not per-agent, so this result characterizes single-tenant behavior
only. Goal 11's full benchmarking, which exercises real multi-agent concurrent
load with a genuine head/tail access distribution, is the point at which this
default should be decided, not assumed to hold as-is.

## Alternatives rejected

- **Full Moka sync/future caches:** rejected for this single-owner native store
  because their concurrency machinery adds no value before Goal 4 sharding.
- **A handwritten `HashMap` cache:** rejected because it would duplicate bounded
  admission, eviction, and TTL behavior already provided by `mini-moka`.
- **Caching complete retrieval response lists:** rejected because individual
  record entries naturally invalidate on record removal and avoid vector-query
  key canonicalization.

## Verification

`hot_and_uncached_reads_return_identical_data` replays record writes, recent
and semantic retrieval, tool-cache read, TTL expiry, and explicit deletion
through hot-tier and cache-disabled stores and compares every result. The hot
store records hits while preserving the uncached outputs.

On 2026-08-11, `cargo test --workspace --all-targets` passed 18 tests,
including both Goal 2 tests and all preserved Goal 1 tests. The coverage gate
reported 97.08% line coverage (964 of 993 executable lines) for
`sqring-memory`.
