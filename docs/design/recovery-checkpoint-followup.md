# Recovery and checkpoint follow-up (measurement plan)

The authoritative state is the validated snapshot plus WAL tail. ANN is derived
acceleration and may be discarded only if every vector query falls back to exact
search until a complete, current index is available. A checkpoint must retain
the existing atomic-publish and WAL-cut guarantees.

Before changing either path, measure snapshot read and decode, image import,
ANN rebuild, WAL replay, same-shard queueing, and process high-water memory at
1,000, 10,000, and 50,000 records. Use an explicit 1,000-write WAL tail rather
than inferring replay cost from snapshot-only recovery. The 50,000-record case
uses the already documented compact-vector fixture because the dense JSON image
exceeds the per-shard 512 MiB format-v1 limit; do not compare it as an
identical workload to dense smaller cases.

Candidate recovery designs: persist the HNSW graph (fast load but adds graph
format/version and crash consistency), build it on a background thread while
serving exact search (keeps the snapshot/WAL format but needs a generation
barrier for concurrent writes), or retain synchronous rebuild (simple but
measured recovery delay). Candidate checkpoint designs: stream JSON into an
atomic temp file with bounded buffers, or copy an immutable image then
serialize it asynchronously. The former has lower peak memory but requires
incremental CRC/length framing and a cooperative shard scheduling strategy;
the latter avoids owner stalls after capture but still duplicates the image.
Choose after the staged measurements, without weakening acknowledged-write
recovery. Binary vectors are an evaluation only, not a format change here.

## Measured diagnosis and first safe step

The macOS legacy diagnostic with a 1,000-frame WAL tail found two ANN rebuilds
per recovery: at 50,000 compact-vector records they consumed 39.3 and 44.0
seconds, while WAL application consumed 4.6 seconds. The first rebuilt graph
is thrown away by the post-replay image export and re-import. Remove that
redundant derived-state work first: import the snapshot into a validation-only
store, replay the WAL, then materialize ANN only in the final serving store.
This preserves the existing readiness boundary and recovery result. It is not
the requested background-index design; readiness will still wait for the
remaining rebuild, which must be treated as an open gate until separately
implemented and tested.

At 1,000 dense records, ten queued checkpoint trials showed same-shard reads
waiting 54–87 ms, while other-shard reads completed in 24–64 us. The exact
per-shard publication duration and process high-water evidence are in the
corresponding `docs/benchmarks/` artifacts. Checkpoint streaming must keep the
format-v1 header, CRC, atomic rename, WAL cutoff, and post-crash replay
semantics. A plain `await` inside the current serial shard handler does not
allow queued commands to run; any cooperative design must move publication
progress into the shard's event loop or an independently owned writer.

For the Linux soak, queue depth should be observed from each bounded shard
sender rather than inferred from total request concurrency. A per-shard gauge
can be refreshed by the existing health/metrics sampling path. Allocator
statistics require a platform-specific, independently verified source; a
process RSS sample is not an allocator statistic and must not be labeled one.
For the GNU/Linux soak only, export glibc `mallinfo2` in-use and arena/mapped
byte gauges. These are process allocator counters, not a hard-RSS limit and
not portable to macOS or a non-glibc allocator; absence on those builds must
not be represented as a zero allocation.
The existing Goal 11 soak uses `tools/list` against the HTTP server and a
separate volatile native worker; it does not exercise the production WAL. The
Phase A Linux soak will enable an additional, explicitly labeled HTTP
`memory_record` writer against a persistent server configuration, retaining
the original `tools/list` lane for comparability. Its write samples and
server queue depth must be recorded separately from the historical lane.

At 10,000 dense vectors, an isolated in-memory prototype produced 115,090,353
bytes for current framed JSON versus 62,857,799 bytes for a JSON metadata
skeleton plus length-prefixed fp32 vectors; serialization took 707,677 versus
17,640 us in one Mac run. The prototype is not a valid recoverable snapshot:
it omits the reader, framing/CRC, atomic publication, and migration rules.
This is feasibility evidence only, not a durable-format speed comparison.

## October 13 staged decision gate

The process high-water measurements do not attribute the process memory peak
to checkpointing: recovery ran before the checkpoint in the same process.
Measure recovery and publication separately before choosing a memory fix.
For publication, report image capture, encoding, CRC, file write, sync, rename,
and WAL compaction as separate wall-clock stages at 10,000 dense records.
For recovery, report bounded read, format/CRC/JSON decode, validation import,
WAL decode and apply, image export, and final ANN import at 10,000 dense and
50,000 compact records. Capture process high-water after each stage in a fresh
process per condition; because a high-water mark is monotonic, zero stage delta
does not prove a stage allocated nothing. These measurements test, rather than
assume, whether JSON encoding causes the shard stall or whether parse/duplicate
images cause recovery memory pressure.

If encoding dominates, consider format v2: a versioned header, bounded length,
CRC, JSON metadata skeleton and length-prefixed little-endian fp32 vectors.
The reader must accept v1 and v2, while the writer emits v2 only after migration,
corruption, crash and WAL-cut tests pass on both drivers. Alternatives are
retaining v1 (simple but potentially slow) and asynchronously serializing an
immutable image (avoids owner stall but duplicates state); neither is selected
solely from the one-run prototype. A v2 encoding could reduce encode time but
cannot by itself make the serial shard handler cooperative. An independent
writer or event-loop continuation may still be needed if file I/O or encoding
keeps the shard occupied.

For background ANN recovery, the authoritative, validated snapshot and WAL
tail must be ready first. Serve exact search while a complete ANN candidate is
built from an immutable generation; collect all intervening vector mutations
in a bounded ordered delta or restart the candidate when the delta bound is
exceeded. Atomically install only when its generation equals the live store's
generation. Shutdown or a crash may discard this derived candidate without
affecting recovery. This design is not implemented by the single-build fix.
