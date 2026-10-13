# Snapshot capacity and configured limits

## Existing contract

Each persistent shard has a format-v1, JSON-encoded snapshot. Its payload is
limited to 512 MiB per shard; the frame header and checksum are outside that
payload limit. Record count, agent count, accounted memory bytes, and snapshot
payload bytes are independent upper bounds. A configured record cap is not a
promise that every valid record shape can fill it. A 1,536-dimensional vector
serializes as decimal JSON numbers; even raw fp32 at 100,000 records is about
586 MiB before record metadata and framing.

The mutation preview computes the exact resulting JSON snapshot length and
rejects a mutation before its WAL append when that length would exceed the
format bound. Recovery rejects an oversized imported snapshot or WAL result.
Thus an admitted state can be snapshotted, subject to ordinary I/O failure.
This is a capacity rejection, not WAL corruption. The test must prove the
boundary and recovery at the boundary using the real snapshot encoder.

On the declared one-agent dense 1,536-dimensional fixture, the exact JSON
payload is 115,090,323 bytes at 10,000 records, 575,540,074 at 50,000, and
1,151,102,250 at 100,000. The last fitting count is 46,640; record 46,641
requires 536,873,792 bytes. These figures come from the per-entry production
serializer plus the exact snapshot envelope, with a separate check that
100,000 small records form a 15,277,915-byte snapshot file and recover.
See the [local raw output](../benchmarks/snapshot-capacity-macos-2026-10-13.txt).

## Decision

Keep the explicit per-shard snapshot-byte admission limit and expose it as a
first-class capacity rule in configuration documentation and errors. Do not
silently lower the record cap: small records can legitimately use more of it,
while large vectors hit the byte bound first. Keep the production 512 MiB
format limit until a versioned replacement is measured and crash-tested on
both Linux drivers. A full-capacity dense-vector config therefore has an
effective maximum below its nominal count cap, with a clear pre-WAL error.

## Alternatives

- Binary fp32 vectors reduce text size, but 100,000 x 1,536 x 4 bytes already
  exceeds 512 MiB; a versioned format migration and mixed-version recovery
  would still be required.
- Per-shard chunked or streaming snapshots can raise the size ceiling and
  reduce peak allocation, but need a new atomic manifest, checksums for every
  chunk, and kill-at-every-publication-step tests. This is a separate format
  change; it cannot be treated as a safe patch to format v1.
- Lowering the count cap does not bound snapshot bytes because content,
  metadata, and numeric JSON lengths vary. It would reject valid small-record
  workloads without proving the durability invariant.
- Quantization changes embeddings and retrieval scores. It needs a separate
  quality and format decision.

## Verification boundary

The existing pre-WAL exact-length check proves a successful mutation does not
create an unsnapshotable state. A direct test exercises the exact boundary and
snapshot/recovery, plus an over-bound rejection with unchanged sequence and
record count. Large dense-fixture capacity is measured separately; record and
snapshot limits must never be described as simultaneously attainable for all
payloads. Checkpoint stall, recovery time, and Linux io_uring behavior require
their own measurements before performance or RTO claims.

## Checkpoint measurement plan

Use production format-v1 fixtures at 1,000, 10,000, and 50,000 records. The
50,000 condition must use a separately labeled two-decimal vector fixture to
fit format v1; its times cannot be placed on the dense-input curve. Time
snapshot capture, publication, and recovery separately. Sample process RSS
around publication and report the observation method. Because the shard owns
the store on one runtime thread, synchronous export and JSON encoding block
other commands for at least those measured intervals. A queued-read test is
needed for an actual stall distribution; do not substitute total checkpoint
time for a measured read latency. A versioned streaming format would be the
smallest credible fix if the measured stall violates the service target;
copy-on-write alone does not remove synchronous serialization.

The first local legacy-runtime run measured capture/publication/recovery at
1,000 dense records as 0.489/75.661/953.305 ms, at 10,000 dense records as
6.932/603.140/12,701.457 ms, and at 50,000 two-decimal records as
28.180/2,004.001/83,347.290 ms. The last row is a different vector input.
These are single observations, with no WAL tail, queued-read distribution, or
peak-memory trace. The measured publication duration is already a shard
availability limitation: the owner does not dispatch a second command until
publication returns. We are retaining this limitation with its numbers rather
than introducing an unverified format or runtime change. A separate gated
same-shard read test and memory trace remain needed to quantify client impact.
See [the raw local output](../benchmarks/checkpoint-cost-macos-2026-10-13.txt).

A second invocation sampled RSS every roughly 10 ms during capture and
publication. At 1,000 dense records it rose from 58,146,816 to a sampled
76,791,808 bytes; at 10,000 dense from 289,374,208 to 582,352,896; at
50,000 two-decimal from 1,142,292,480 to 2,293,039,104. These are process
RSS values, not per-shard allocator usage, and the sampled maximum may miss a
shorter peak. Publication in that second run took 70.049/608.345/2,174.101 ms
respectively. Keep both runs visible rather than selecting a faster one.
See [the sampled RSS output](../benchmarks/checkpoint-rss-macos-2026-10-13.txt).

## Soak interpretation

The existing Goal 11 soak fixture sends HTTP `tools/list` requests and runs
its native write/read worker against a separate, in-process `MemoryStore` in
the benchmark harness. Its server config has no persistence directory.
Therefore the historical HTTP p99.9 drift cannot be attributed to persistent
preflight, and repeating that exact soak tests a different path. A 30-minute
same-shape Linux rerun is still useful to check whether the drift persists,
but it does not validate the preflight fix or checkpoint stalls. Those need a
separate persistent shard workload.

For that rerun, preserve the same 100 HTTP workers, one request per second,
32 agents, and one-minute windows. Extend the benchmark artifact with the
individual latency samples and process CPU ticks per window, leaving its
existing summary fields unchanged. The server currently exposes an in-flight
request gauge but no shard queue-depth or allocator telemetry; mark both as
unavailable rather than treating RSS or in-flight counts as their equivalents.
No local macOS run can produce an authoritative io_uring soak result.
