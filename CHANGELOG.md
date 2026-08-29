# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project does not yet publish versioned releases. Each completed goal
below names its verified repository commit.

## [Unreleased]

### In progress

- Goal 12. No completion or benchmark result is recorded here while its work is
  in progress.

### Upcoming

- Goals 13–15.

## Goal 11 — Full-system benchmark, conformance, and soak - 2026-08-26

Commit: [`715bdf318dce7239e54ffb6ab17208939701447d`](https://github.com/somuai/SQRing/commit/715bdf318dce7239e54ffb6ab17208939701447d)

### Added

- Added a reproducible full-system harness for Redis and Dragonfly RESP2,
  native memory, persistence, official MCP Inspector conformance, and a
  15-minute production soak.

### Evidence

- The accepted RESP p99.9 rows were 203.889 us for SQRing versus 144.859 us for
  the Tokio baseline on Redis, and 236.592 us versus 229.032 us on Dragonfly.
- After a 60-second warmup, the 900-second soak completed 89,874 HTTP and 89,363
  native operations with zero errors and zero file-descriptor delta; HTTP
  p99.9 rose from 0.388 ms to 1.259 ms, retained as a negative drift result.

## Goal 10 — Measured vector-index decision - 2026-08-26

Commit: [`a4448d11da167615273243e110222c2ac8ba9f1a`](https://github.com/somuai/SQRing/commit/a4448d11da167615273243e110222c2ac8ba9f1a)

### Added

- Added a USearch HNSW accelerator with exact reranking above the exact-search
  tier and a safe brute-force fallback if the derived index fails.

### Evidence

- On the declared 1,536-dimensional workload, the final ANN path passed at
  5,000 records with recall@10 0.990, p99 4.639 ms, and 230.2 queries/s, then
  failed the recall gate at 10,000 records with recall@10 0.855.

## Goal 9 — Evidence-gated advanced `io_uring` - 2026-08-24

Commit: [`322ab9ad24197828d2e54d98c74a2541317ff382`](https://github.com/somuai/SQRing/commit/322ab9ad24197828d2e54d98c74a2541317ff382)

### Changed

- Kept the ordinary restricted-ring implementation after measurements did not
  justify SQPOLL, multishot receive, or zero-copy send for the declared
  production-shaped workloads.

### Evidence

- SQPOLL reduced throughput per reserved CPU by 50.942%; each measured Goal 3
  connection carried one MCP message; and `SEND_ZC` increased mean latency by
  181.283% for WAL frames and 81.201% for snapshot images.

## Goal 8 — Observability and production hardening - 2026-08-21

Commit: [`ac5505c2a55a4fe6509ca4d5c765d28d1c3cb15e`](https://github.com/somuai/SQRing/commit/ac5505c2a55a4fe6509ca4d5c765d28d1c3cb15e)

### Added

- Added bounded connection/request admission, per-agent token buckets,
  Prometheus and health endpoints, correlation tracing, graceful shutdown, and
  a non-root container deployment path.

### Evidence

- The shutdown path passed 50/50 SIGTERM drain-and-recovery runs, and the
  admission/shard-restart intersection passed 100/100 runs without retries.

## Goal 7 — Restricted `io_uring` policy and seccomp fallback - 2026-08-20

Commit: [`4de8611c6ae646e354adf7221bfb3dc7f9d4e4f0`](https://github.com/somuai/SQRing/commit/4de8611c6ae646e354adf7221bfb3dc7f9d4e4f0)

### Security

- Added a closed, build-specific operation policy enforced before application
  submission and again by kernel `IORING_REGISTER_RESTRICTIONS`, with a tested
  legacy-driver fallback when seccomp blocks `io_uring_setup`.

### Evidence

- The corrected macOS legacy concurrency harness passed 10/10 consecutive
  sweeps, including 80,000/80,000 requests at its 8,000-request level; Linux
  CI separately forced the restricted `io_uring` path.

## Goal 6 — Crash-safe native-memory persistence - 2026-08-13

Commit: [`3508b98d451f65543350e0137fbca57d195b2182`](https://github.com/somuai/SQRing/commit/3508b98d451f65543350e0137fbca57d195b2182)

### Added

- Added per-shard checksummed WAL recovery, acknowledged-write `fdatasync`,
  atomic bounded snapshots, topology validation, and an opt-in registered-
  buffer path through the reviewed Monoio patch.

### Evidence

- Forced-driver crash recovery used 50 predeclared SIGKILL cases per backend;
  registered buffers were slower in all three isolated benchmark rows, so
  ordinary buffers remain the production default.

## Goal 5 — Transparent MCP gateway - 2026-08-13

Commit: [`a9f8e3bb186ab28b285c10003738ba5f379ed5ab`](https://github.com/somuai/SQRing/commit/a9f8e3bb186ab28b285c10003738ba5f379ed5ab)

### Added

- Added transparent stdio and Streamable HTTP upstream connectors, native
  memory-tool injection, notification relay, and exact-name opt-in result
  caching against an independently built MCP Everything server.

### Evidence

- In the documented fixture, the cache miss took 207.359792 ms and the
  identical hit took 166.250 us; shard counters separately proved the hit.

## Goal 4 — Thread-per-core native-memory sharding - 2026-08-13

Commit: [`39aca8721bd6da251d45029fd4bf2c2cf9c70401`](https://github.com/somuai/SQRing/commit/39aca8721bd6da251d45029fd4bf2c2cf9c70401)

### Added

- Added single-owner shard runtimes, rendezvous routing, bounded queues,
  isolated runtime-generation restart, and explicit cross-shard rejection.

### Evidence

- The finalized injected-panic run completed 100/100 iterations without retry;
  the measured eight-shard uniform distribution kept every shard within the
  declared 5% tolerance.

## Goal 3 — Stdio and Streamable HTTP transport - 2026-08-13

Commit: [`c54647b3299ebef79ed3a39b26556acff8e54d93`](https://github.com/somuai/SQRing/commit/c54647b3299ebef79ed3a39b26556acff8e54d93)

### Added

- Added session-aware Streamable HTTP while preserving the default stdio
  transport and shared MCP tool surface.

### Evidence

- The documented debug-build loopback sweep completed all levels through 8,000
  sessions with zero transport errors; p99 first crossed the declared one-
  second degradation threshold at 8,000.

## Goal 2 — Bounded native-memory hot tier - 2026-08-11

Commit: [`2aeeefbfc15402826a0b3ebc7314484c4005b12b`](https://github.com/somuai/SQRing/commit/2aeeefbfc15402826a0b3ebc7314484c4005b12b)

### Added

- Added an optional `mini-moka` single-owner hot tier for record and tool-cache
  copies while retaining the existing maps as authoritative state.

### Evidence

- The deterministic single-agent sequence measured a 97.647% hit rate at both
  capacities 4 and 8; the design note explicitly does not treat that as a
  production optimum.

## Goal 1 — Native agent-memory data model - 2026-08-11

Commit: [`8eafe863e12603003d1a63c1b4cc0546e971f985`](https://github.com/somuai/SQRing/commit/8eafe863e12603003d1a63c1b4cc0546e971f985)

### Added

- Added bounded per-agent episodic records, atomic optional embedding indexing,
  exact cosine retrieval, and a canonicalized TTL-aware tool-result cache.

### Evidence

- The documented verification passed 16 unit/property tests with 97.00% line
  coverage (776 of 800 executable lines).

[Unreleased]: https://github.com/somuai/SQRing/compare/715bdf318dce7239e54ffb6ab17208939701447d...HEAD
