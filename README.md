# SQRing

SQRing is an MCP-native Rust infrastructure layer for AI agent memory: it combines a `monoio`/`io_uring` transport and RESP2 client with a thread-per-core native store for episodic memory, embeddings, and tool-call caching, and it can transparently wrap an existing MCP server. It is not a competitor to Mem0, Zep, or Letta on fact extraction, deduplication, retrieval accuracy, or other memory-intelligence capabilities; SQRing is the systems layer underneath them.

## Quick start

SQRing requires a Rust toolchain. Redis or Dragonfly must be reachable at
`127.0.0.1:6379` when using the RESP2 key-value tools.

```sh
git clone https://github.com/somuai/SQRing.git
cd SQRing
cargo build --release --locked
```

Run the default line-delimited JSON-RPC stdio transport:

```sh
./target/release/iouring-mcp-redis
```

Run Streamable HTTP on `http://127.0.0.1:3000/mcp`:

```sh
./target/release/iouring-mcp-redis \
  --transport http \
  --listen 127.0.0.1:3000
```

Linux uses native `io_uring` when the required capabilities and policy can be
installed. SQRing otherwise falls back to its tested legacy epoll path; macOS
uses the kqueue fallback.

## Architecture

SQRing has two kinds of state with deliberately different ownership rules:

- Plain key-value state remains in Redis or Dragonfly and is accessed through
  SQRing's RESP2 passthrough client. SQRing does not reimplement or manage that
  backend's persistence.
- Episodic records, embeddings, and the explicitly enabled tool-call cache are
  SQRing-owned native state. They live in single-owner, thread-per-core shards;
  SQRing's WAL and snapshots apply only to this state.

```text
┌───────────────────────────────────────────────────────────────────┐
│                         AI agent / MCP client                     │
└───────────────────────────────┬───────────────────────────────────┘
                                │ stdio or Streamable HTTP
                                ▼
┌───────────────────────────────────────────────────────────────────┐
│                              SQRing                              │
│  MCP server / transparent gateway / bounded opt-in tool cache    │
│                                                                   │
│  ┌──────────────────────────┐  ┌───────────────────────────────┐  │
│  │ RESP2 passthrough        │  │ Native thread-per-core store  │  │
│  │ plain key-value state    │  │ episodic / embedding / cache  │  │
│  └─────────────┬────────────┘  └──────────────┬────────────────┘  │
│                │                              │ WAL + snapshots   │
└────────────────┼──────────────────────────────┼───────────────────┘
                 ▼                              ▼
       ┌──────────────────┐           ┌──────────────────────┐
       │ Redis/Dragonfly  │           │ SQRing-owned files   │
       └──────────────────┘           └──────────────────────┘
```

## Measured operational limits

The server deployment and available-core constructors default to **1,000 total
records per process**, partitioned across shards. The deployment example uses
the same cap. Explicit library/deployment budgets can be larger; the reference
store's library default remains 100,000. Set an explicit reviewed budget when
reopening an existing larger persistent store: recovery fails closed if its
state exceeds the configured quota, and does not silently discard records.

| Boundary | Current behavior and evidence |
|---|---|
| Recovery target | Under 10 seconds is a small-store target, not a universal guarantee. Recorded conditions and their differing outcomes are in the [claims ledger](docs/claims-ledger.md). |
| Larger recovery | Repeated diagnostic conditions at larger record counts gave materially different readiness times between invocations. Recovery still rebuilds ANN synchronously. The side-by-side observations, fixtures, and commands are in the [claims ledger](docs/claims-ledger.md); no stable recovery figure or worst-case bound is established. |
| Checkpoint stall | Ten 10,000-record dense trials gave same-shard read median/max waits of 756 / 882 ms; other-shard reads were 40.5 / 68 us. Checkpointing still holds its shard owner. |
| Snapshot format | Version 1 JSON, 512 MiB payload per shard file; exact pre-WAL size checks reject state exceeding it. Binary v2 is outside the current deadline scope. |
| ANN readiness | Recovery rebuilds the derived index synchronously before readiness. Background recovery is outside the current deadline scope. The 1,000-record server cap is below the per-agent ANN activation threshold. |
| Memory budget | Default 1 GiB of accounted logical bytes plus count limits; the calibrated 3x record charge is not a hard RSS or transient-allocation limit. |
| Platform | All recovery/stall figures above are macOS 27 / Apple M4 Pro / aarch64 / Monoio legacy measurements. Linux io_uring verification remains pending for these edits. |

Raw outputs, commands, run counts and condition differences are in the
[claims ledger](docs/claims-ledger.md). The 50,000-record two-decimal vector
fixture is a separate condition. No time-to-ready claim is made for maximum
payloads, cache-filled stores, other dimensions or hardware.

## What's built

Goals 1–11 are complete. The SHAs below are verified repository commits; links
open their exact revisions.

- **Goal 1 — Native memory model** ([`8eafe86`](https://github.com/somuai/SQRing/commit/8eafe863e12603003d1a63c1b4cc0546e971f985)): added bounded per-agent episodic records, exact cosine retrieval, and a TTL-aware tool-result cache.
- **Goal 2 — Bounded hot tier** ([`2aeeefb`](https://github.com/somuai/SQRing/commit/2aeeefbfc15402826a0b3ebc7314484c4005b12b)): added an optional single-owner `mini-moka` hot tier without changing authoritative memory semantics.
- **Goal 3 — Dual MCP transport** ([`c54647b`](https://github.com/somuai/SQRing/commit/c54647b3299ebef79ed3a39b26556acff8e54d93)): added Streamable HTTP alongside the existing stdio JSON-RPC transport.
- **Goal 4 — Thread-per-core sharding** ([`39aca87`](https://github.com/somuai/SQRing/commit/39aca8721bd6da251d45029fd4bf2c2cf9c70401)): added bounded, consistently routed native-memory shards with runtime-generation supervision.
- **Goal 5 — Transparent MCP gateway** ([`a9f8e3b`](https://github.com/somuai/SQRing/commit/a9f8e3bb186ab28b285c10003738ba5f379ed5ab)): added stdio and HTTP upstream passthrough, native memory-tool injection, and explicit opt-in result caching.
- **Goal 6 — Native persistence** ([`3508b98`](https://github.com/somuai/SQRing/commit/3508b98d451f65543350e0137fbca57d195b2182)): added per-shard crash-safe WAL recovery, atomic snapshots, and measured opt-in registered buffers.
- **Goal 7 — Restricted `io_uring` policy** ([`4de8611`](https://github.com/somuai/SQRing/commit/4de8611c6ae646e354adf7221bfb3dc7f9d4e4f0)): added application and kernel enforcement of a closed operation policy plus explicit seccomp fallback.
- **Goal 8 — Production hardening** ([`ac5505c`](https://github.com/somuai/SQRing/commit/ac5505c2a55a4fe6509ca4d5c765d28d1c3cb15e)): added bounded admission, health and Prometheus endpoints, tracing, graceful shutdown, and container deployment artifacts.
- **Goal 9 — Evidence-gated `io_uring` tuning** ([`322ab9a`](https://github.com/somuai/SQRing/commit/322ab9ad24197828d2e54d98c74a2541317ff382)): measured and rejected SQPOLL, multishot receive, and zero-copy send for the declared workloads.
- **Goal 10 — Measured vector-index decision** ([`a4448d1`](https://github.com/somuai/SQRing/commit/a4448d11da167615273243e110222c2ac8ba9f1a)): kept exact search for small indexes and added a measured USearch HNSW accelerator with exact reranking and safe fallback.
- **Goal 11 — Full-system evidence** ([`715bdf3`](https://github.com/somuai/SQRing/commit/715bdf318dce7239e54ffb6ab17208939701447d)): committed reproducible Redis/Dragonfly, native-memory, persistence, MCP Inspector, and 15-minute soak results.

**Goal 12's full benchmark computation is complete:** 2,486 question rows
passed through retrieval, answering, and local-model judging; the hash-bound
summary and methodology are in the [benchmark protocol](docs/benchmark-protocol.md).
Its formal closeout still requires both workflows green on the final submitted
commit. All seven [standard CI jobs](https://github.com/somuai/SQRing/actions/runs/39060895240)
passed on the isolated repair commit `7b4d7f5`, but that branch does not yet
contain the later work or a same-SHA dedicated Linux run. **Goal 13's gateway
controls are implemented and locally tested**, but their final Linux CI closeout
is likewise not established. **Goals 14
and 15 are not complete**; documentation,
demo, and release preparation must not be presented as shipped work.

## Benchmark results

The complete methodology, raw sources, and native-operation tables are in the
[`benchmark protocol`](docs/benchmark-protocol.md) and
[`claims ledger`](docs/claims-ledger.md). The p99.9 pairs below are **SQRing
RESP client / Tokio-epoll client**, with 100,000 observations per client row;
they are not backend-only server capacity figures.

| Date and condition | Platform | Backend | SQRing p99.9 | Tokio p99.9 |
|---|---|---|---:|---:|
| 2026-08-26, historical sequential, **asymmetric timer** | Azure Linux x86-64 | Redis 8.8.2 | 203.889 µs | 144.859 µs |
| 2026-08-26, historical sequential, **asymmetric timer** | Azure Linux x86-64 | Dragonfly 1.40.0 | 236.592 µs | 229.032 µs |
| 2026-09-14, corrected sequential, depth one | Docker Desktop LinuxKit ARM64 | Redis 8.8.2 | 179.750 µs | 145.584 µs |
| 2026-09-14, corrected sequential, depth one | Docker Desktop LinuxKit ARM64 | Dragonfly 1.40.0 | 223.292 µs | 433.083 µs |
| 2026-09-14, 1,000 connections, depth one each | Docker Desktop LinuxKit ARM64 | Redis 8.8.2 | 11,223.584 µs | 6,561.125 µs |
| 2026-09-14, 1,000 connections, depth one each | Docker Desktop LinuxKit ARM64 | Dragonfly 1.40.0 | 6,319.459 µs | 9,102.417 µs |
| 2026-09-14, Dragonfly sequential stability repeat | Docker Desktop LinuxKit ARM64 | Dragonfly 1.40.0 | 286.166 µs | 258.125 µs |

The historical timer boundary was unfair and is retained only as historical
evidence. The corrected Redis rows favor epoll at p99.9 in both measured
regimes. The 1,000-connection condition is **not pipelining** (one request
outstanding per connection). Dragonfly's corrected sequential apparent winner
reversed on its repeat; the Tokio p99.9 changed 40.4% on the shared VM, so
there is no stable winner claim. Separately, a three-trial virtualized
[`memtier_benchmark` server characterization](docs/benchmark-protocol.md)
reported Redis p99.9 of 9.535/10.367/9.343 ms and Dragonfly p99.9 of
9.407/9.407/9.215 ms; those are backend/load-generator results, **not**
SQRing-vs-Tokio comparisons.

The same accepted run completed a 60-second warmup and 900 measured seconds
with 100 HTTP workers, 32 agents, and a separate native-memory worker. It
completed 89,874 HTTP and 89,363 native operations with zero errors and zero
server or harness file-descriptor delta. Server and harness RSS slopes were
14.714 and 25.543 KiB/min. HTTP p99.9 increased from 0.388 ms in minute 1 to
1.259 ms in minute 15 (3.246x, +0.871 ms); the protocol retains this as a
negative latency-drift observation whose cause was not isolated.

These measurements are infrastructure results for the declared environment and
workloads. They do not establish retrieval-quality superiority.

**T9 diagnosis is pending: the required Azure for Students Arm-family quota
was not granted.** The four-vCPU UAE North request failed with
`ResourceNotAvailableForOffer`; the checked eligible families had zero quota
across all five allowed regions. No T9 VM or performance run was started.
Its unchanged-build A/A noise floor,
1/16/64/256-connection Redis sweep, per-request syscall/context-switch
profiling, flamegraph attribution, and recall-versus-QPS curve have not been
measured on a qualifying host. The earlier forced-`io_uring` Linux CI pass is
correctness evidence only. The historical rows above do not establish a
general `io_uring`-versus-epoll performance winner.
The dated [preregistration amendment](docs/preregistration.md) permits only
an exploratory macOS/legacy-runtime W2 condition for context; it does not
close the registered Linux gate. All three permitted macOS A/A qualification
attempts failed the unchanged noise gate; W2 therefore never started and is
**not measurable on this host under this procedure**. The final attempt used
SSD output and failed direct/gateway p99 CVs at 7.26%/6.77%; no stable overhead
claim is supported. See the [three-attempt results](docs/benchmarks/w2-macos-exploratory-2026-10-24-attempt3/RESULTS.md).
An exploratory macOS HNSW check now uses 300 disjoint queries against 10,000
indexed vectors in each of two different conditions. At production index
settings, recall@10 versus exact cosine was 0.8753 on synthetic 1,536-d
vectors and 0.9973 on Goal 12 cached 1,024-d memory vectors queried with
distinct LongMemEval question embeddings. The historical Goal 10 synthetic
failure remains in the protocol; the different dimensions and distributions
do not identify its cause by themselves. Query-bootstrap intervals, all four
settings, index-build times and index-allocation measurements are in the
[claims ledger](docs/claims-ledger.md). This is not labelled retrieval quality,
Linux T9 throughput, or a QPS result; production defaults were not changed.
An exploratory 1,024-d synthetic control scored 0.9010 at the same settings,
versus 0.9973 for 1,024-d real embeddings; dimension alone does not explain
the observed difference. Fresh-process RSS deltas were inconsistent (including
a negative delta), so no index-memory claim is made from them.

The local W3 labelled-session evaluation used 470 answerable LongMemEval
questions and separately reported 30 with no annotated relevant session.
Answerable haystacks contained 38–62 candidate sessions per question (median
47); the unanswerable cases had 43–53 (median 49). At the registered k=20
gate, dense Recall/nDCG were 0.9876/0.9237, BM25 0.9615/0.8556, and equal-
weight RRF hybrid 0.9938/0.9195. **The hybrid non-inferiority gate passes**:
its Recall is 0.0062 higher and nDCG 0.0042 lower than dense, within the 0.01
margin. **The separate improvement claim fails**: hybrid nDCG is not >=0.02
above dense and its paired 95% interval crosses zero. Do not call hybrid
better than dense. Dense exceeds BM25 on Recall and nDCG at k=5/10/20 with
paired intervals above zero. All method and pairwise intervals for Recall,
RecallAny, RecallAll and nDCG, at k=5/10/20, are in the [W3 report](docs/benchmarks/w3-longmemeval-report-2026-10-15.md)
and [compact result](docs/benchmarks/w3-longmemeval-macos-2026-10-15.json).
These are offline labelled-session rankings on macOS with explicit caps and
zero rejections/evictions, not generated-answer scores or an end-to-end agent
comparison. Licensed raw rows remain on the external SSD; the evaluator
source was uncommitted when measured, so rerun from a committed SHA before
release evidence.

## Security

Goal 7 enforces one build-specific `io_uring` policy in two layers. First, the
patched Monoio driver rejects an SQE outside SQRing's closed allowlist before it
is made visible to the kernel. Second, when supported, SQRing creates the ring
with `IORING_SETUP_R_DISABLED`, installs the same kernel restrictions with
`IORING_REGISTER_RESTRICTIONS`, and enables the ring only after installation
succeeds. The optional registered-buffer build adds only its documented fixed
I/O operations and register commands.

For untrusted or general-purpose containers, the recommended posture is the
container runtime's maintained default seccomp profile; blocked `io_uring`
setup causes a logged fallback to the tested legacy driver. If native
`io_uring` is an explicit requirement, add only `io_uring_setup`,
`io_uring_enter`, and `io_uring_register` to that exact runtime profile. Do not
use `seccomp=unconfined`, and do not treat the three-syscall overlay as a
standalone profile. See [`docs/security/seccomp.md`](docs/security/seccomp.md)
and [`docs/design/goal-7.md`](docs/design/goal-7.md).

## Prior art

- **Dragonfly** is the relevant thread-per-core, `io_uring`-oriented in-memory
  engine prior art. SQRing's RESP2 path can use Redis or Dragonfly rather than
  replacing their key-value engines.
- **The MCP gateway landscape** includes Kong, Traefik Hub, IBM ContextForge,
  Supergateway, `mcp-proxy`, and MetaMCP. Their emphasis is generally
  aggregation or governance; SQRing's narrower delta is raw-protocol
  passthrough plus native thread-per-core memory tools and explicitly
  configured local result caching.
- **Mem0, Zep, and Letta** provide richer memory intelligence, including
  capabilities SQRing does not claim. **Redis Agent Memory Server** is the
  closest existing system on paper because it is Redis-backed and MCP-native
  with working and long-term memory tiers. SQRing's delta is its Rust,
  `monoio`/`io_uring`, thread-per-core infrastructure and its ability to wrap
  another MCP server. Goal 12 ran LoCoMo and LongMemEval with a local
  non-comparable answerer/judge, and W3 now measures labelled LongMemEval
  session retrieval against local BM25, dense, and hybrid baselines; neither
  result establishes superiority over those memory frameworks.

## License

SQRing is distributed under the [MIT License](LICENSE).

## Contributing

Before opening a pull request, read [`AGENTS.md`](AGENTS.md), add or update the
relevant design evidence, and run the locked workspace tests, Clippy, and
format checks. Performance statements must be reproducible measurements, not
estimates.

## Vulnerability reporting

Please follow [`SECURITY.md`](SECURITY.md). Do not publish exploit details in a
public issue when private GitHub vulnerability reporting is available.
