# Goal 6: native-memory persistence and registered I/O buffers

## Scope and durability contract

This goal persists only SQRing-owned episodic records, embeddings, and tool-call
cache entries. Redis and Dragonfly remain external RESP2 backends and their
persistence is deliberately unchanged.

**Once SQRing acknowledges a native-memory mutation, its per-shard WAL frame
has completed `fdatasync` and the mutation will be recovered after process
`SIGKILL`, subject to the original absolute expiry of cache entries; recovery
may additionally apply one complete unacknowledged tail frame and discards an
incomplete final frame.**

This is a process-crash guarantee, not a claim about storage hardware surviving
power loss. Snapshots are atomic per shard. A multi-shard snapshot is a vector
of independently consistent shard cuts, not a cross-shard transaction.

## Design

Each existing shard thread keeps sole ownership of its `MemoryStore`, Monoio
runtime, WAL, and snapshot writer. The command loop is still the serialization
point. A mutation is handled in this order:

1. validate and, for a record, reserve its public ID;
2. append one checksummed, sequence-numbered WAL frame;
3. complete `sync_data`;
4. apply the same operation to `MemoryStore`;
5. return the result.

A WAL frame contains a magic value, format version, shard ID, sequence number,
bounded payload length, operation payload, and CRC32C. Recovery accepts the
maximal complete, checksum-valid prefix. A torn or bad final frame is truncated;
an interior checksum error, sequence gap, unknown version, wrong shard, or
oversized payload fails closed. Record operations carry their expected ID, so
replay checks allocator lockstep rather than silently renumbering records.

`sqring-memory` exposes a persistence-neutral image DTO plus validated
export/import methods. The image contains the next record ID, records with
their optional vectors, and unexpired authoritative tool-cache entries. It
does not persist hot-tier copies or hit counters. Import rebuilds agent record
ordering and vector-dimension indexes and starts the hot tier empty.

A snapshot command captures an immutable image and WAL cutoff in the owning
shard's serial command stream. The writer stores a checksummed temporary file,
calls `sync_all`, atomically renames it, syncs the parent directory, and only
then retires WAL data at or below the cutoff. Writes may continue after image
capture; recovery loads the snapshot and replays later WAL frames.

## Driver selection and registered buffers

The native path is eligible only on Linux 5.11 or newer because atomic snapshot
publication uses `IORING_OP_RENAMEAT`; it then probes every required opcode and
performs a real fixed-buffer registration. Failure of the version, opcode,
seccomp, resource-limit, or registration checks selects Monoio's legacy driver
(`epoll` plus `pread`/`pwrite` on Linux, `kqueue` on macOS/other Unix). A forced
native mode fails instead of silently falling back. Both forced modes run the
same recovery and correctness suite in Linux CI.

Stock Monoio 0.2.4 does not expose `IORING_REGISTER_BUFFERS`,
`IORING_OP_READ_FIXED`, or `IORING_OP_WRITE_FIXED` (the upstream fixed-buffer
request remains open as monoio-rs/monoio#38). Reusing a `Vec` would therefore be
a false implementation. SQRing pins a narrowly scoped, reviewed Monoio patch
that exposes ring-local registration and fixed read/write operations while
retaining the existing owned-buffer API. Registration lifetime belongs to one
runtime/ring; every shard generation and the RESP client register their own
slab. Legacy mode uses the identical slab through ordinary reads/writes.
Counters distinguish fixed from ordinary operations so tests and benchmarks
cannot mistake allocation reuse for kernel registration.

The registered-buffer benchmark alternates ordinary and fixed-buffer variants
with identical preallocated payloads, operation counts, driver, and durability
policy. Registration cost is reported separately and outside the steady-state
loop. WAL (with and without `fdatasync`) and RESP2 are separate rows; negligible
or negative results are recorded unchanged.

The io_uring inventory added by this goal is: `OpenAt`, `Close`, `Read`,
`Write`, `Fsync`, `RenameAt`, `ReadFixed`, and `WriteFixed`, plus the buffer
register/unregister commands and Goal 4's eventfd wake `Read`. Goal 7 must apply
the restricted-op policy to this exact inventory.

## Alternatives rejected

- **Snapshotting by replaying the entire WAL:** reconstructible but unbounded;
  it is not compaction or a bounded snapshot.
- **A persistence runtime outside shard ownership:** creates a second unmanaged
  runtime and loses the atomic command-stream barrier.
- **A separate raw `io_uring` ring:** can expose fixed buffers but violates the
  required Monoio file path and one-runtime-per-core ownership model.
- **Calling a reusable `Vec` “registered”:** does not issue kernel buffer
  registration or fixed opcodes and cannot support the required measurement.
- **Acknowledging before `fdatasync`:** improves apparent latency but does not
  satisfy the stated crash guarantee.

## Verification plan

- Unit/property tests cover WAL round trips, every torn-tail boundary, bad
  interior frames, sequence/version/size errors, and replay diffs against the
  Goal 1 reference model.
- A snapshot barrier test holds publication after image capture, applies later
  writes, and proves snapshot-only recovery equals the prefix while
  snapshot-plus-WAL equals the final state.
- A helper process runs a mixed multi-agent/multi-shard write burst. A
  controller uses one declared seed and 50 predeclared kill delays per forced
  backend, sends `SIGKILL` to the exact PID, verifies signal 9, independently
  parses the durable WAL prefix, and compares recovered state. There are no
  retries; the seed, delay, backend, acknowledged sequence, recovered sequence,
  and state digest are emitted for every run.
- The same persistence tests run with forced `IoUringDriver` and forced
  `LegacyDriver` in Linux CI; macOS additionally covers the kqueue path.
- Benchmarks assert nonzero fixed-op counters before publishing any registered-
  buffer comparison.

## Positioning

Dragonfly demonstrates thread-per-core, io_uring-backed in-memory infrastructure.
MCP gateways such as Kong, Traefik Hub, IBM ContextForge, Supergateway,
`mcp-proxy`, and MetaMCP focus primarily on aggregation and governance. Agent
memory systems including Mem0, Zep/Graphiti, Letta/MemGPT, LangMem, and Redis
Agent Memory Server provide substantially richer memory intelligence; this
storage goal does not claim their extraction, consolidation, or retrieval
quality. Security gateways including Docker MCP Gateway, Runlayer,
agentgateway, and MintMCP, together with the OWASP MCP Top 10 and Vulnerable MCP
Project, motivate treating kernel fallback and bounded external input as
explicit controls; this goal does not claim the gateway threat controls of
Goal 13.
