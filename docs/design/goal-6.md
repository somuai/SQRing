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

The forced-io_uring 50-run SIGKILL evidence for Goal 6 was compiled against
SQRing's checked-in Monoio 0.2.4 patch, not stock upstream Monoio. That run
reported `io_uring-fixed`, proving its WAL used the patch's registered-buffer
and `WriteFixed` path. The durability algorithm does not depend on fixed
buffers, and CI also runs the same 50 cases with ordinary io_uring buffers and
with the legacy drivers.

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

For direct `PersistentMemory` callers, an I/O error returned by WAL append or
`sync_data` is an outcome-unknown result: the caller must reopen and recover
before issuing another mutation. The sharded production path does this
automatically by fencing and restarting that shard before accepting more work.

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
then retires WAL data at or below the cutoff. Snapshot plans are opaque,
single-use, and bound to the `PersistentMemory` instance that captured them;
stale, duplicate, future, or previous-instance publication is rejected. The
library seam permits suffix writes after capture and before publication. At the
shard API, capture and publication are one serialized command while concurrent
callers queue on the bounded shard input.

The active WAL is checkpointed before the next mutation once it reaches 64
MiB, so its steady-state bound is that threshold plus one bounded 8 MiB frame.
Snapshots have an explicit 512 MiB serialized per-shard limit. Recovery and
every mutation count the complete resulting snapshot encoding without
allocating it; `SnapshotCapacityExceeded` is returned before WAL append if the
mutation would cross the limit. This is the persistence path's explicit input
bound for otherwise-valid Goal 1 state, and prevents a later automatic
checkpoint failure from turning an already-durable mutation into an error.
Snapshots are currently one bounded in-memory JSON frame, not a streaming
format. WAL and snapshot recovery reject an oversized local file from metadata
before allocating its body. The shard topology manifest records the shard
count, routing algorithm/version, and hash seed; startup refuses existing state
under a different topology or shard files with no manifest. Gateway production
mode enables this path with `--native-memory-dir PATH`; omission keeps the
previous volatile behavior.

## Driver selection and registered buffers

The native path is eligible only on Linux 5.11 or newer because atomic snapshot
publication uses `IORING_OP_RENAMEAT`; it then probes every required opcode.
The registered-buffer opt-in additionally performs a real 64-by-16-KiB
fixed-buffer registration matching the largest production table; the ordinary
default does not request buffer registration. Failure of the version, opcode,
`io_uring_setup`, seccomp, or applicable preflight registration checks selects Monoio's legacy driver (`epoll` plus
`pread`/`pwrite` on Linux, `kqueue` on macOS/other Unix). A later per-runtime
registration failure retains the owned slab and submits ordinary io_uring I/O;
it does not make the RESP client or WAL writer unavailable. A forced native
mode fails instead of silently falling back. Both forced modes run the same
recovery suite in Linux CI, and macOS CI runs it on kqueue.

Stock Monoio 0.2.4 does not expose `IORING_REGISTER_BUFFERS`,
`IORING_OP_READ_FIXED`, or `IORING_OP_WRITE_FIXED` (the upstream fixed-buffer
request remains open as monoio-rs/monoio#38). Reusing a `Vec` would therefore be
a false implementation. SQRing pins a narrowly scoped, reviewed Monoio patch
that exposes driver-ID-bound registration and fixed file operations while
retaining the existing owned-buffer API. A buffer from runtime generation A
cannot submit or unregister against generation B. When the opt-in is enabled,
every shard generation and the RESP client obtain their own slab; pool pressure
falls back to an ordinary owned buffer instead of failing a command. WAL file
writes use `WriteFixed`. RESP response reads use `ReadFixed`, while socket
writes deliberately retain `SEND | MSG_NOSIGNAL`: `WriteFixed` on sockets
cannot preserve Monoio's SIGPIPE suppression across the supported kernel range.
Legacy mode uses the same slabs through ordinary operations. Counters
distinguish fixed from ordinary submissions so allocation reuse cannot be
mislabeled as registration.

The patch is a workspace-wide Cargo path override, not a moving git
dependency: `[patch.crates-io] monoio = { path = "third_party/monoio" }` and
the `Cargo.lock` entry has no registry or git source. CI checks out one exact
SQRing commit before both crash recovery and benchmarking, and both commands
use `--locked`, so those jobs cannot resolve different Monoio revisions. The
vendored base is crates.io Monoio
0.2.4 (crate SHA-256
`3bd0f8bcde87b1949f95338b547543fcab187bc7e7a5024247e359a5e828ba6a`,
upstream source commit `f7827ddd54e0a6c7e9d1805109df041fd101994b`); the exact patch is therefore
pinned by the checked-out SQRing tree, with its changes described in
`third_party/monoio/SQRING_PATCH.md`.

Registered buffers are **not the production default**. The three Goal 6 rows
measured higher mean latency with fixed buffers, while the implementation also
depends on an API absent upstream. Ordinary buffers are used unless the build
explicitly enables `registered-buffers`; that opt-in is retained for the
reproducible evidence harness and for a later workload that demonstrates a
benefit. Because Cargo cannot conditionally apply a `[patch.crates-io]`
override, default builds still compile the checked-in Monoio tree even though
they do not register buffers or submit fixed opcodes. Thus the default removes
the fork-dependent *runtime behavior*, but this repository cannot honestly
claim zero fork source dependency while keeping the opt-in path in the same
workspace.

The registered-buffer benchmark warms both variants, counterbalances
ordinary-first/fixed-first 100-operation batches, and uses identical
preallocated 1,024-byte payloads, read capacity, operation counts, driver, and
durability policy. Registration cost is reported separately and outside the
steady-state loop. WAL (with and without `fdatasync`) and RESP2 are separate
rows with per-row fixed-op counter deltas; negligible or negative results are
recorded unchanged.

The io_uring inventory added by this goal is: `OpenAt`, `Close`, `Read`,
`Write`, `Fsync`, `RenameAt`, `ReadFixed`, and `WriteFixed`, plus the buffer
register/unregister commands and Goal 4's eventfd wake `Read`. Goal 7's
whole-ring audit also identified the already-existing `Statx` length check and
transport/timer/cancellation operations; its finalized policy is authoritative
for the complete process inventory rather than this Goal 6 delta alone.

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
  interior frames, sequence/version/size errors, cache put/delete (including an
  expired delete), terminal sequence handling, bounded file reads, and replay
  diffs against the Goal 1 reference model.
- Snapshot tests apply later writes after capture, prove snapshot-only recovery
  equals the prefix and snapshot-plus-WAL equals final state, reject stale or
  cross-instance plans, and deterministically force automatic checkpointing.
- A helper process runs two independent shard runtimes with vector/plain
  records, per-agent retention eviction, record deletion, and cache put/delete.
  A controller uses one declared seed and 50 predeclared kill delays per forced
  backend, sends `SIGKILL` to the exact PID, verifies signal 9, independently
  parses magic/version/shard/sequence/length/CRC32C, replays into a reference
  `MemoryStore`, and compares the complete recovered image. Startup, kill, and
  recovery have bounded watchdogs. There are no retries; the seed, delay,
  backend, acknowledged sequence, recovered sequence, and state digest are
  emitted for every run.
- A persistent two-shard panic test proves the victim recovers its durable
  after-apply mutation while the other shard accepts work during the fault and
  retains it across a full process-level reopen.
- A production CLI test records through gateway mode with
  `--native-memory-dir`, terminates that server, starts a new server against the
  same directory, and retrieves the exact record.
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
