# SQRing: An MCP Memory Layer and Gateway

## Abstract

SQRing is a Rust implementation of an MCP memory layer and optional gateway. It routes native episodic records, embeddings, and an explicitly enabled tool-result cache through single-owner shards; plain key-value operations remain in Redis or Dragonfly. The system implements stdio and Streamable HTTP transport, persistent WAL and snapshots for native state, a constrained `io_uring` path, and tested fallback drivers. The project examines what can be built and measured at this infrastructure layer without implying that it solves higher-level memory extraction or answer generation.

The clearest engineering result was an incremental fix for a persistent-write preflight that had scanned the growing store. Historical Mac diagnostics attributed about 28.5 ms of a 30.3 ms write at 1,000 records and 145.4 ms of a 149.7 ms write at 5,000 records to preflight. A separate post-fix diagnostic measured about 87–95 microseconds of preflight from 100 to 10,000 dense records. These are differently sampled local conditions, not a Linux speed comparison. [ledger: Historical pre-fix persistent vector-write breakdown] [ledger: Current incremental preflight means]

The local labelled retrieval evaluation on LongMemEval sessions processed 470 answerable questions and 30 without annotated relevant sessions. At k=20, hybrid rank fusion met the registered non-inferiority rule against the stronger baseline but failed the separate improvement rule. A distinct answer-quality computation processed 2,486 rows with a local answerer and judge; these scores are not directly comparable with published results using different models and judges. [ledger: W3 committed-evaluator rerun] [ledger: Goal 12 processed all 2,486 benchmark questions]

Standard CI and dedicated Linux verification passed on tagged source commit `224e3262aa8fa383e7169bd293b2c3b8699af3c8`. Three exploratory Mac A/A attempts failed the eight-CV repeatability gate; W2 never started and is not measurable on this host under this procedure. The registered Linux W2 gate and T9 diagnosis remain pending. We make no measured gateway-overhead or new `io_uring`-versus-epoll performance claim. [ledger: Final exact-commit CI at 224e326] [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] [ledger: T9 is pending]

Keywords: Model Context Protocol, episodic memory, gateway, `io_uring`, WAL, HNSW, reproducibility.

## 1 Introduction

### 1.1 Problem and motivation

AI coding agents increasingly call external tools through the Model Context Protocol (MCP), but tool invocation and durable agent memory have different ownership and failure properties. A gateway may forward a tool definition and call to an upstream server while also offering native memory; those operations must remain bounded and observable. SQRing explores whether this infrastructure can be packaged as a single Rust service whose native path uses one owner per shard and whose gateway can wrap an existing MCP server. It observes MCP traffic only: an agent's private model state, shell invocations, or built-in file tools remain outside its view.

We began with a before/after demonstration objective: the same agent task should run directly against a third-party MCP server and through SQRing. That comparison has a functional form (does the task and policy behavior work?) and a measurement form (what overhead does the gateway add?). They require separate evidence. Local real Codex captures show functional S3 cache and S4 tool-definition quarantine behavior. Three exploratory Mac A/A attempts failed their repeatability gate, so W2 did not run; its registered Linux gate remains pending. [ledger: Provisional live Codex S3/S4 local observations] [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure]

![MCP client-to-SQRing gateway and native-memory flow](../figures/conceptual-system-flow.png)

The diagram summarizes the implemented ownership boundaries; it is not a measured performance result. Our idea-submission email used epoll/`io_uring` and thread-per-core diagrams to motivate the proposal. The lower-overhead hypothesis remains unverified by the registered comparison.

### 1.2 Objectives and boundaries

The implementation objectives are native episodic records and vector retrieval, a bounded optional cache, stdio and HTTP MCP transports, single-owner sharding, crash recovery for SQRing-owned state, a transparent gateway, restricted Linux `io_uring`, and a tested fallback. Redis/Dragonfly already own ordinary key-value persistence; SQRing neither replaces that storage contract nor introduces cross-shard atomic transactions. Security claims are limited to the named checks implemented and tested. [ledger: Final exact-commit CI at 224e326]

The evaluation objectives are to measure engineering costs honestly, to preserve negative results, and to test retrieval separately from answer generation. Pre-registration sets the paired gateway-overhead, retrieval, scenario, and soak decision rules. Historical Goal 11 observations predate that protocol and retain their original fixtures and timing caveats. [protocol: Acceptance targets: median paired p50] [ledger: Goal 11 RESP client p99.9 observations]

### 1.3 Contributions and report map

The original systems work includes a thread-per-core native store, a WAL/snapshot boundary for SQRing-owned state, an incremental preflight that removes a size-dependent write cost, explicit gateway cache admission, and bounded tool-definition integrity checks. The strongest measured result is the preflight defect/fix under Mac diagnostics; the strongest completed evaluation is labelled-session retrieval with an explicitly failed improvement hypothesis. Correctness and security-policy checks passed on the tagged CI candidate. [ledger: Current incremental preflight means] [ledger: W3 committed-evaluator rerun] [ledger: Final exact-commit CI at 224e326]

This report first places SQRing among in-memory engines, gateways, and agent-memory systems. It then states requirements and architectural constraints, describes implementation and tests, presents positive and negative measurements, and ends with limitations, reproducibility information, and pending experiments.

## 2 Basic Concepts and Literature Review

### 2.1 MCP and the gateway boundary

MCP standardizes discovery and invocation of tools over JSON-RPC 2.0 transports [1, 25]. SQRing implements stdio and Streamable HTTP for the protocol revisions exercised by its fixtures and clients. It can inject its own memory tools while forwarding third-party discovery and calls. The gateway cannot infer a model's internal reasoning or observe tools that bypass MCP. The Goal 3 design records a gap for the later stateless protocol revision, so compatibility must be described by tested revision and client rather than as universal support. [ledger: Final exact-commit CI at 224e326]

The official MCP specification is the primary protocol reference. The project also used the official MCP Inspector in CI against both transports. Inspector success establishes tested conformance for those exercised paths, not a proof that every current and future MCP revision is implemented. [ledger: Final exact-commit CI at 224e326]

### 2.2 Fast in-memory engines

Dragonfly [2] describes a shared-nothing, multi-threaded in-memory database design; Redis provides the key-value backend used in SQRing comparisons. Those engines manage their own data and persistence. SQRing's RESP2 path delegates plain key-value operations to them and applies its WAL only to its own native episodic/vector/cache state. Dragonfly's public throughput figures are vendor claims under its own workload, and this report does not compare them with SQRing's agent-memory path. The source references are the Dragonfly documentation and Redis product/source documentation.

### 2.3 MCP gateway and security landscape

Kong [4], Traefik Hub [5], IBM ContextForge [6], Supergateway [7], mcp-proxy [8], MetaMCP [9], Docker MCP Gateway [10], Runlayer [11], agentgateway [12], and MintMCP [13] describe gateway, aggregation, transport-bridge, governance, or security capabilities. Their vendor or project pages are used here to establish their stated scope. No cross-product latency test was completed under SQRing's registered protocol, so no relative speed ranking is claimed. The named `mcp-proxy` citation refers to the `joshrotenberg/mcp-proxy` repository because several projects use that name. [ledger: T9 is pending]

The OWASP MCP Top 10 project provide a vocabulary for MCP-specific threats. SQRing's Goal 13 covers concrete surfaces: a tool definition can change after discovery, a malformed upstream response must not poison cache state or crash the proxy, and security-relevant actions need an audit record. Tool trust is scoped to a bounded trust-on-first-use baseline and quarantine of changed tools. This is not general prompt-injection detection, authentication, or a full authorization system. [ledger: Final exact-commit CI at 224e326]

### 2.4 Agent-memory frameworks

Mem0 [14], Zep/Graphiti [15], Letta/MemGPT [16], LangMem [17], and Redis Agent Memory Server [3] work at the memory-intelligence layer: extracting, organizing, consolidating, and retrieving facts or managing an agent's working and long-term context. Redis Agent Memory Server is especially close in product framing because its historical V0 server was MCP-native and Redis-backed. Its newer service must not be conflated with the older V0 repository. SQRing targets the systems layer underneath these frameworks and has not measured superiority on their answer-quality tasks. Its Goal 12 local answer baseline has a different answerer/judge setup from published comparisons. [ledger: Goal 12 processed all 2,486 benchmark questions]

### 2.5 Position and prior-art limits

The design's distinguishing combination is Rust, a native Linux `io_uring` path with fallbacks, one-owner shards, and an optional gateway wrapping arbitrary MCP upstreams. This is an implementation description, not a verified uniqueness claim or a performance result. The earlier Redis/Dragonfly comparisons were sequential or depth-one workloads and do not isolate scheduler, kernel, backend, and client costs. The registered T9 diagnosis was designed to address those questions but remains unmeasured. [ledger: Goal 11 RESP client p99.9 observations] [ledger: T9 is pending]

## 3 Problem Statement and Requirement Specifications

### 3.1 Project Planning

| Project stage | Status at tagged candidate | Evidence |
|---|---|---|
| Phase A reliability and caps | Implemented; checkpoint stall and large-store recovery disclosed | Claims ledger: incremental preflight and WAL-tail recovery. [ledger: Current incremental preflight means] [ledger: Recovery with a 1,000-frame WAL tail] |
| C1 / Phase D client path | Functional local Codex captures; registered scenario repetition incomplete | Redacted S3/S4 capture set and claims ledger. [ledger: Provisional live Codex S3/S4 local observations] |
| W3 labelled retrieval | Evaluated; non-inferiority pass, improvement fail | W3 compact result and claims ledger. [ledger: W3 committed-evaluator rerun] |
| Exact-commit correctness | Standard and dedicated Linux CI pass | GitHub Actions runs 39180186860 and 39180186855 on commit 224e326. [ledger: Final exact-commit CI at 224e326] |
| W2, W4 and T9 performance | W2 not measurable on this Mac under the three-attempt exploratory procedure; registered Linux W2, W4 and T9 gates pending | Three Mac A/A reports, pre-registration and T9 runbook; no qualifying-host performance result. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] [ledger: T9 is pending] |
| Final live video | No verified final screen recording in the repository | Redacted client captures; recording remains pending. [ledger: Provisional live Codex S3/S4 local observations] |

The engineering goals were grouped by native memory, transport and sharding, gateway, persistence, security/hardening, optimization decisions, and evaluation. Later work added a pre-registered win protocol and a demonstration track. The source-control tag for the protocol and the exact CI candidate provide fixed references, while the claims ledger identifies what each number actually measures. The report treats a measured negative decision as a result and a missing experiment as pending. [ledger: Final exact-commit CI at 224e326]

![Conceptual implementation and evaluation stack](../figures/conceptual-stack.png)

The stack groups components for explanation; it is not a complete dependency manifest or an evaluation result.

The code-freeze plan placed snapshot binary v2 and background ANN recovery outside the immediate implementation scope after measured readiness and stall costs were disclosed. The default server cap was reduced for small-store readiness, with larger library budgets requiring explicit configuration. This operational limit is not a hard process-RSS bound. [ledger: 2026-10-14 deadline revision] [ledger: Fresh-process RSS growth/original-accounting ratios]

### 3.2 Requirements Analysis

| Class | Requirement | Implemented boundary | Verification |
|---|---|---|---|
| Functional | Native episodic records and vector retrieval | Per-agent records, exact search, guarded ANN, and explicit caps | Memory unit/property tests and exploratory HNSW recall against exact cosine. [ledger: Final exact-commit CI at 224e326] [ledger: Exploratory round-3 dimension control] |
| Functional | Persistent native state | Per-shard WAL and snapshots cover SQRing-owned records, vectors, and authoritative cache entries; Redis/Dragonfly persistence remains external | Corruption and replay tests; 50/50 SIGKILL trials per Linux driver. [ledger: Final exact-commit CI at 224e326] |
| Functional | MCP server and gateway | stdio and Streamable HTTP transports; gateway forwards upstream tools and exposes native memory tools | Inspector, gateway tests, and Codex 0.147.0 captures. [ledger: Final exact-commit CI at 224e326] [ledger: Provisional live Codex S3/S4 local observations] |
| Functional | Safe opt-in result caching | Cache only tools explicitly configured cacheable; validate upstream results before admission and on cache hits | Gateway cache tests and live S3 audit events. [ledger: Final exact-commit CI at 224e326] [ledger: Provisional live Codex S3/S4 local observations] |
| Functional | Tool-definition integrity | Per-tool trust-on-first-use digest; quarantine changed descriptions, schemas, annotations, or membership while retaining unchanged tools | Goal 13 tests and live mock-fixture S4 captures. [ledger: Final exact-commit CI at 224e326] [ledger: Provisional live Codex S3/S4 local observations] |
| Functional | Explicit unsupported cross-shard behavior | Cross-shard atomic multi-key transactions return a typed unsupported error | Core and shard tests. [ledger: Final exact-commit CI at 224e326] |
| Non-functional | Bounded admission and overload behavior | Per-agent retention, per-shard agent/record/byte budgets, bounded queues, request permits, and rate buckets | Admission stress and W3 run with zero rejection or eviction. [ledger: Goal 8 admission test repeated 200/200] [ledger: W3 committed-evaluator rerun] |
| Non-functional | Crash consistency | Checksummed, sequenced WAL frames; atomic per-shard snapshot publication; fail-closed recovery for interior corruption | Repeated SIGKILL tests on forced io_uring and fallback. [ledger: Final exact-commit CI at 224e326] |
| Non-functional | Restricted native I/O with fallback parity | Enumerated io_uring operations and capability-based fallback; forced mode fails instead of silently switching | Dedicated Linux forced-driver and kernel-policy jobs plus macOS kqueue parity. [ledger: Final exact-commit CI at 224e326] |
| Non-functional | Reproducible performance claims | Paired workload, pre-registration, explicit caps, host manifest, and A/A gate | All three exploratory Mac A/A attempts failed the eight-CV gate before W2; registered Linux W2/T9 gates remain pending. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] [ledger: T9 is pending] |

| Threat | Boundary / consequence | Mitigation and residual limit |
|---|---|---|
| Changed or poisoned tool definition after discovery (MCP03:2025, Tool Poisoning) | Upstream tool catalog can alter the name, description, schema, annotations, or membership presented to an agent | Canonical per-tool TOFU digest quarantines changed tools and retains unchanged tools. It does not authenticate the first definition or detect malicious behavior behind an unchanged definition; this is a partial control in the named category. [ledger: Final exact-commit CI at 224e326] |
| Malformed, oversized, or uncorrelated upstream response | Parser or result can crash the gateway, misroute a response, or inject invalid content into the client/cache | Correlation, shape, type, framing, size, and cache-hit validation reject invalid responses. Unknown extension-specific semantics and valid malicious text are not detected. [ledger: Final exact-commit CI at 224e326] |
| Missing audit telemetry or sensitive arguments in audit records (MCP08:2025, Lack of Audit and Telemetry) | Tool arguments may contain credentials or personal data, while omitted events reduce traceability | Every call attempt is independently audited and recursive key-based redaction is applied before sink delivery. It does not discover secrets in arbitrary free text; stderr is not durable or tamper-evident by itself. [ledger: Final exact-commit CI at 224e326] |
| Torn, corrupt, or replayed native persistence data | Crash can leave a partial tail or damaged snapshot/WAL | Sequence, shard, version, length, and CRC32C checks accept only a complete valid prefix; interior faults fail closed. Process-crash behavior is tested, not power-loss behavior. [ledger: Final exact-commit CI at 224e326] |
| Capacity exhaustion or abusive request load | Unbounded records, queues, connections, or in-flight work can exhaust memory or availability | Per-shard quotas, bounded queues, connection/in-flight caps, and token buckets reject excess work. Limits are not a hard process-RSS ceiling; peer-IP limits can aggregate clients behind NAT. [ledger: Fresh-process RSS growth/original-accounting ratios] |
| Restricted-ring setup denied or unsupported | Startup could fail or silently use a different driver than the experiment expects | Normal mode records capability-based fallback; forced io_uring fails rather than falling back; both paths are tested. CI correctness is not performance evidence. [ledger: Final exact-commit CI at 224e326] |
| Invalid or excessive tool result entering model context (MCP10:2025, Context Injection and Over-Sharing) | Malformed or oversized upstream output can reach the client or be replayed from cache | Results are validated for correlation, shape, and size before forwarding/cache admission and on cache hits. This does not provide semantic prompt-injection filtering or detect secrets inside valid text. [ledger: Final exact-commit CI at 224e326] |

Functional requirements are: bounded per-agent episodic writes and reads; exact vector search with a guarded ANN accelerator; explicit opt-in tool-result caching; stdio/HTTP MCP routing; transparent upstream calls; structured errors for unsupported cross-shard operations; and replay from durable native-state WAL/snapshots. Failure requirements are: reject invalid or oversized state before WAL append, fail closed on corrupted snapshots, preserve write ordering, and recover across both Linux driver paths. [ledger: Final exact-commit CI at 224e326]

Nonfunctional requirements are bounded queues and memory accounting, per-shard ownership, controlled cancellation, restricted ring operations, fallback parity, and auditability. Performance requirements are empirical gates rather than architecture slogans: a paired direct/gateway workload is required for overhead, and a qualifying host/A/A test is required before interpreting Linux driver measurements. The exploratory Mac A/A gate failed three times before W2, and the registered Linux gates remain pending. [protocol: Acceptance targets: median paired p50] [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] [ledger: T9 is pending]

Threats include malformed MCP JSON-RPC, untrusted upstream discovery, a post-baseline tool description or schema change, a callback dropped while an upstream call is pending, WAL or snapshot damage, capacity exhaustion, and a failed restricted-ring setup. Goal 13's TOFU/quarantine and audit controls cover selected gateway threats. The fallback is deliberately tested as a first-class execution path. [ledger: Final exact-commit CI at 224e326]

### 3.3 System Design

#### 3.3.1 Architectural Constraints

Each native shard has one owner; routing chooses the owner and messages carry bounded work. Ordinary key-value state remains in Redis/Dragonfly, whereas episodic records, embedding index metadata, and the tool-call cache are SQRing-owned and can appear in its WAL/snapshots. Cross-shard atomic multi-key transactions are outside the design and return an explicit unsupported error. Gateway caching requires an explicit cacheable-tool declaration. These constraints prevent silently changing upstream or durability semantics. [ledger: Final exact-commit CI at 224e326]

`io_uring` restrictions are checked in application code and, when supported, installed as a closed kernel operation policy before the ring is enabled. Environments that deny native setup take the tested legacy path. This is a security and correctness arrangement; benchmark conditions would be required to infer a performance advantage from it. [ledger: Final exact-commit CI at 224e326] [ledger: T9 is pending]

#### 3.3.2 System Architecture Paradigm

An MCP client calls either the native server or gateway. The gateway first resolves its own memory tools, then forwards eligible calls to an upstream MCP server. Native memory requests route to a single-owner shard. That shard updates bounded in-memory state and, for durable mutations, appends to WAL under the persistence policy; snapshots checkpoint the native state. Plain Redis commands follow the RESP2 client and are outside that snapshot. The architecture diagram makes those ownership paths explicit. [ledger: Final exact-commit CI at 224e326]

![Conceptual SQRing gateway and native-memory architecture](../figures/conceptual-architecture.png)

The architecture diagram shows ownership and transport relationships. It is not a benchmark result or a substitute for the implementation description above. [ledger: Final exact-commit CI at 224e326]

## 4 Implementation

### 4.1 Methodology

| Component | Recorded version/environment | Source |
|---|---|---|
| Rust toolchain | 1.99.0 | `rust-toolchain.toml` |
| Monoio | 0.2.4, vendored/locked | `Cargo.lock`; `third_party/monoio` |
| USearch | 2.26.1 | `Cargo.lock` |
| Tokio benchmark baseline | 1.53.1 | `Cargo.lock` |
| Serde | 1.0.229 | `Cargo.lock` |
| Local diagnostics | macOS 27.0, Apple M4 Pro, legacy runtime | [ledger: Current incremental preflight means] |
| Exact-commit verification | Linux hosted runners, SHA `224e326`; forced io_uring and fallback | [ledger: Final exact-commit CI at 224e326] |

The implementation uses a Rust workspace whose crates separate core memory, sharding, MCP transport, gateway, persistence, benchmark harness, and server wiring. Unit and property tests cover data structures and operations; fault tests exercise crash recovery; Linux CI forces native and fallback paths. Benchmarks state timed boundaries, warmups, sample counts, fixtures, platform, and source SHA. The dated pre-registration preserves decision thresholds, invalid-run criteria, and amendments made before new measurements. [ledger: Final exact-commit CI at 224e326]

#### 4.1.1 Native memory model and hot tier

The native memory model stores episodic records, embeddings and tool-call cache entries in SQRing-owned structures. Each record carries an agent identity, public record ID, content, timestamps, and optional vector data; vector dimensions are tracked per agent. Exact cosine search is the correctness reference. HNSW is an optional accelerator that activates only at its configured threshold and does not replace the exact result model. Ordinary key-value data remains in Redis or Dragonfly through RESP2 and is outside SQRing's native persistence boundary. [26] [ledger: Final exact-commit CI at 224e326] [ledger: Exploratory round-3 dimension control]

The optional hot tier keeps bounded copies of recent records and tool results; authoritative maps remain the source of truth. Cache misses resolve from the authoritative store, while writes, deletes, expiry, and invalidation keep the copy tier coherent. Hot-tier capacity is configured separately for records and tool results. Persistence does not serialize these copies or hit counters, so recovery reconstructs the authoritative maps and starts the hot tier empty. [27] [ledger: Final exact-commit CI at 224e326]

#### 4.1.2 Thread-per-core sharding, routing, supervision, and quotas

At startup the shard layer creates one logical shard per available logical CPU unless an explicit topology is configured. Each shard owns one supervisor thread, one Monoio runtime generation, one `MemoryStore`, and—when persistence is enabled—its WAL and snapshot writer. Agent IDs are routed by fixed-seed rendezvous hashing over stable shard IDs, keeping each agent's records, vector-dimension state, and tool cache co-located. The shard's bounded input queue serializes access to its single-owner state. [ledger: Final exact-commit CI at 224e326]

The outer supervisor retains the queue receiver across runtime generations. A runtime panic marks only that shard unavailable, fences that generation, and restarts it with bounded backoff; other shards remain live. Process-wide agent, record, accounted-byte, and per-agent retention limits are partitioned deterministically into shard quotas. Quotas are not borrowed across shards, so skew can reject work while another shard has spare room. Persistent startup replays the same limits and fails closed if recovered state exceeds them. [28] [ledger: Final exact-commit CI at 224e326] [ledger: W3 committed-evaluator rerun]

#### 4.1.3 Persistence, WAL framing, snapshots, and recovery

Durability applies to native episodic records, vectors, and authoritative cache entries, not Redis/Dragonfly state or hot-tier copies. Each acknowledged mutation is validated, assigned its expected record ID where relevant, appended as a sequence-numbered per-shard WAL frame, synchronized, applied to memory, and then returned. Frames include a magic value, format version, shard ID, sequence number, bounded payload length, operation payload, and CRC32C. Recovery accepts the complete checksum-valid prefix, truncates an incomplete or invalid final frame, and fails closed for interior corruption, sequence gaps, wrong shard, unknown version, or oversized payload. [ledger: Final exact-commit CI at 224e326]

Snapshots capture an immutable state image and WAL cutoff inside the shard's serialized command stream. A checksummed temporary file is synchronized, atomically renamed, and followed by parent-directory synchronization before WAL frames at or below the cutoff are retired. The JSON snapshot is bounded to 512 MiB per shard; WAL checkpointing starts at 64 MiB plus one bounded frame. Recovery imports the snapshot, replays the valid WAL suffix, and synchronously rebuilds the ANN index before readiness. These guarantees concern process crashes and atomic per-shard cuts, not power-loss survival or a cross-shard transaction. [29] [ledger: Final exact-commit CI at 224e326] [ledger: Recovery with a 1,000-frame WAL tail]

#### 4.1.4 Restricted io_uring operations and fallback

The Linux native path checks kernel version and required opcode availability before ring activation. Its restricted operation inventory covers `ACCEPT`, `CONNECT`, `RECV`, `SEND`, file open/close, ordinary and optional fixed-buffer reads/writes, `FSYNC`, `RENAMEAT`, `STATX`, `TIMEOUT`, and `ASYNC_CANCEL`; the register-command allowlist is separately constrained. Application-side guards and the kernel restricted-ring policy constrain submitted operations. If native setup or a required capability is unavailable, normal mode selects the tested legacy driver; forced io_uring reports failure instead of silently falling back. Linux tests force both paths, while macOS exercises kqueue parity. These are security/correctness controls, not evidence of a performance advantage. [30] [ledger: Final exact-commit CI at 224e326] [ledger: T9 is pending]

#### 4.1.5 MCP transports and admission control

The server exposes stdio and Streamable HTTP as exclusive transport modes through the shared request handler. HTTP maintains protocol-versioned sessions and bounded request framing; stdio uses line-delimited JSON-RPC and emits explicit parse/invalid-request errors. Gateway upstream adapters support the configured transports and preserve the ordinary downstream MCP boundary. The current tested HTTP/session model does not claim support for the newer stateless transport revision. [31] [ledger: Final exact-commit CI at 224e326]

Admission is enforced before expensive request parsing or dispatch: HTTP connections and in-flight requests are capped, bounded queues remain the final work limit, and peer-IP plus process-wide token buckets limit ingress. Memory quotas independently bound agents, records, accounted bytes, and serialized snapshots. Client-selected agent IDs are application data rather than authenticated identities; the rate limiter does not treat them as trusted principals. [32] [ledger: Final exact-commit CI at 224e326] [ledger: W3 committed-evaluator rerun]

#### 4.1.6 Persistent write preflight

The original persistent ANN write preflight rebuilt or serialized state to check capacity before each WAL append. As the record count grew, this check dominated the write. The fix maintains incremental accounted state and exact snapshot-size checks at the admitted mutation boundary, so a store is not allowed to accept a write that it later cannot snapshot under the current format limit. A full-image operation still occurs at checkpoint. The diagnostic before/after values are from different Mac invocations and sample counts; they establish scaling shape, not a paired latency percentile. [ledger: Historical pre-fix persistent vector-write breakdown] [ledger: Current incremental preflight means]

Historical pre-fix persistent vector-write breakdown (Mac legacy; means): [ledger: Historical pre-fix persistent vector-write breakdown]

| Baseline records | Historical total mean | Historical preflight mean | Qualification |
|---:|---:|---:|---|
| 100 | 3.290 ms | 3.067 ms | ANN inactive; historical diagnostic. [ledger: Historical pre-fix persistent vector-write breakdown] |
| 1,000 | 30.303 ms | 28.533 ms | Four steady calls; activating call excluded. [ledger: Historical pre-fix persistent vector-write breakdown] |
| 5,000 | 149.713 ms | 145.400 ms | Five calls; historical diagnostic. [ledger: Historical pre-fix persistent vector-write breakdown] |

Current incremental preflight mean (separate Mac diagnostic; 20 writes per size): [ledger: Current incremental preflight means]

| Baseline records | Current preflight mean | Total write p50 | Qualification |
|---:|---:|---:|---|
| 100 | 94.606 µs | 547.125 µs | Dense vectors, macOS legacy. [ledger: Current incremental preflight means] |
| 1,000 | 90.221 µs | 900.458 µs | Dense vectors, macOS legacy. [ledger: Current incremental preflight means] |
| 5,000 | 86.869 µs | 904.916 µs | Dense vectors, macOS legacy. [ledger: Current incremental preflight means] |
| 10,000 | 90.733 µs | 925.500 µs | Dense vectors, macOS legacy. [ledger: Current incremental preflight means] |

The source diagnostic's field named `total_p99_us` is merely the maximum of twenty writes, so this report does not call it a p99. A separate 50,000-record compact fixture rounded vector coordinates to two decimals; it is excluded from the dense-row table because the input changes HNSW behavior. There is no Linux write-latency claim from these measurements. [ledger: Current incremental preflight means] [ledger: Additional diagnostic condition]

![Preflight scaling from historical and current local diagnostics](../figures/preflight-scaling.png)

#### 4.1.7 Recovery and snapshot limits

WAL and snapshots apply only to SQRing-owned native state. A previous recovery path built the ANN index twice; removing the duplicate build was a clear engineering correction. Recovery still imports records, replays the WAL tail, and rebuilds ANN synchronously before readiness. Two later diagnostic conditions at larger sizes differ substantially, so no single large-store readiness number is given as a general RTO. The current server default is a small-store cap; a library client can request a larger budget explicitly. [ledger: Recovery originally built ANN twice] [ledger: Recovery with a 1,000-frame WAL tail] [ledger: 2026-10-14 deadline revision]

| Recovery input | Earlier single-build observation | Later fresh/stage observation | Interpretation |
|---|---:|---:|---|
| 10,000 dense records plus 1,000 WAL frames | 11.526 s | 19.047 s | Different process/fixture conditions; unstable. [ledger: Recovery with a 1,000-frame WAL tail] |
| 50,000 rounded-vector records plus 1,000 WAL frames | 49.306 s | 78.344 s | Compact fixture; not a dense-store extrapolation. [ledger: Recovery with a 1,000-frame WAL tail] |

The format-v1 snapshot is JSON with a 512 MiB payload limit per shard. Count caps and payload caps are independent: very large dense vectors may hit the byte limit before a record-count limit. Admitted persistent mutations check the resulting snapshot size before WAL append, and a cap-filled small default store has a snapshot/recover/replay test. Binary-vector v2 and background index recovery were prototyped or designed but not shipped under the current timebox. [ledger: 2026-10-14 deadline revision] [ledger: A 10,000-vector binary feasibility prototype]

Our byte charge uses a conservative factor learned from Mac RSS measurements, but it is not a hard RSS ceiling. Multi-agent and Linux calibration remain unverified. The checkpointer still holds the shard owner while serializing a full image, which matters for same-shard tail latency even when the checkpoint's incremental RSS rise is smaller than recovery's high-water mark. [ledger: Fresh-process RSS growth/original-accounting ratios] [ledger: The fresh-process recovery and checkpoint stage evidence]

#### 4.1.8 Gateway safety and cache behavior

The gateway's result cache is enabled only for tools explicitly marked cacheable. For tool discovery, Goal 13 stores a canonicalized, per-tool trust-on-first-use definition including name, description, schema, and annotations. A changed tool is removed from forwarded discovery and rejected on call, while unchanged tools stay available. Audit records distinguish forwarded successes, cache hits, integrity quarantine, and selected failures. These mechanisms protect the named boundary they test; they do not authenticate all callers or detect arbitrary malicious natural-language content. [33] [34] [ledger: Final exact-commit CI at 224e326] [ledger: Provisional live Codex S3/S4 local observations]

### 4.2 Test Automation and Verification Paradigms

| Verification | Observed outcome | Scope |
|---|---|---|
| Shard restart chaos | 100/100 in local test output | Runtime restart fixture; not performance. [ledger: Final exact-commit CI at 224e326] |
| SIGKILL recovery | 50/50 forced io_uring and 50/50 forced fallback | Linux CI on `224e326`. [ledger: Final exact-commit CI at 224e326] |
| SIGTERM drain | 50/50 in Goal 8 test record | Production shutdown fixture. [ledger: Final exact-commit CI at 224e326] |
| Admission stress | 200/200 local, plus 30/30 later repetition | Mac legacy run; no Linux latency claim. [ledger: Goal 8 admission test repeated 200/200] |
| Differential preview oracle | 2,000 generated sequences | Local Mac; compare incremental/full reconstruction. [ledger: Follow-up local fmt/build/full-tests/clippy] |
| Memory-library line coverage | 95.66% local rerun; 90% CI floor | Only `sqring-memory`, not workspace-wide. [ledger: Final exact-commit CI at 224e326] |
| Exact-commit CI | 7 standard jobs; 3 dedicated Linux jobs | Both successful on `224e326`. [ledger: Final exact-commit CI at 224e326] |

At the tagged candidate, standard CI passed Rust format/build/test/strict Clippy, `sqring-memory`'s 90% line-coverage gate, the fixed-environment benchmark job, the production 15-minute soak, official MCP Inspector checks, container smoke, and macOS kqueue parity. The dedicated Linux workflow passed forced `io_uring`, forced legacy, and kernel-policy jobs on that same SHA. The CI conclusion applies to the tagged candidate and is evidence of those executed checks, not a performance verdict. [ledger: Final exact-commit CI at 224e326]

The persistence tests include fifty repeated SIGKILL/recovery trials on the forced Linux `io_uring` path and fifty on the fallback, plus kqueue parity in the standard workflow. Those repetitions check crash behavior in the exercised fixtures. They do not establish a recovery-time bound for a large store. [ledger: Final exact-commit CI at 224e326]

For parsing and gateway handling, the design includes malformed upstream response handling, bounded discovery, and cancellation cleanup so a dropped call does not leave a permanently occupied pending slot. The test interpretation is scoped to the specific cases in the design and CI. An audit trail is independently written; an upstream description change is handled as a quarantine event. [ledger: Final exact-commit CI at 224e326]

### 4.3 Empirical Result Analysis

#### 4.3.1 Registered decision gates

The table distinguishes completion of a test from passing the hypothesis. Historical engineering data predates pre-registration; a prepared script does not count as a measurement. [protocol: Primary gate at k=20] [ledger: T9 is pending]

| Gate | Registered rule or required condition | Measured state | Decision |
|---|---|---|---|
| W2 direct/gateway overhead | Median paired p50 added latency at most 250 µs, median paired p99 at most 1 ms, matching successful results. [protocol: Acceptance targets: median paired p50] | Three Mac A/A attempts failed the eight-CV gate; W2 never started. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] | Not measurable on this host under this procedure; registered Linux gate pending. [ledger: T9 is pending] |
| W3 hybrid non-inferiority at k=20 | Recall and nDCG each within 0.01 of the stronger baseline. [protocol: Primary gate at k=20] | Hybrid minus dense Recall +0.0062 and nDCG −0.0042. [ledger: W3 committed-evaluator rerun] | Pass for this local corpus. [ledger: W3 committed-evaluator rerun] |
| W3 improvement at k=20 | nDCG gain at least 0.02 with paired CI above zero. [protocol: 95% CI above zero] | Hybrid minus dense nDCG −0.0042, CI [−0.0170,+0.0083]. [ledger: W3 LongMemEval session retrieval] | Fail. [ledger: W3 committed-evaluator rerun] |
| Scripted scenario suite | Registered multi-trial functional conditions. [protocol: Functional gates: all scripted stored facts] | Local smoke exists; full registered suite incomplete. [ledger: Scripted local MCP scenario smoke] | Pending. [ledger: Scripted local MCP scenario smoke] |
| W4 soak | One-hour dedicated Linux run with bounded resources and final p99.9 no more than 1.5 times first window. [protocol: One-hour measured soak] | Only shorter hosted CI observations. [ledger: T9 is pending] | Pending. [ledger: T9 is pending] |
| T9 Linux diagnosis | Qualified host and A/A CV no more than 5% before interpreting timing. [protocol: Investigate CV above 5%] | No qualified-host A/A or sweep. [ledger: T9 is pending] | Pending. [ledger: T9 is pending] |
| Goal 12/13 exact-commit CI | Standard and dedicated Linux workflows pass on one candidate SHA. [ledger: Final exact-commit CI at 224e326] | Seven standard and three dedicated jobs passed on `224e326`. [ledger: Final exact-commit CI at 224e326] | Pass for correctness/conformance. [ledger: Final exact-commit CI at 224e326] |

The Mac A/A gate computed CV across twenty measured trial-percentile values per arm. Every direct and gateway p50, p95, p99 and p99.9 CV had to be finite and at most 5%. The original pre-registration said to investigate CV above 5%; the operational eight-CV stop rule is stricter and was disclosed before attempts 2 and 3. No failed trial was replaced. These Mac runs used the legacy runtime without core isolation and do not score the registered Linux W2 gate. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure]

| Mac A/A attempt | Direct CV: p50 / p95 / p99 / p99.9 | Gateway CV: p50 / p95 / p99 / p99.9 | Environment and procedure | Outcome |
|---|---|---|---|---|
| 1, 23 October | 1.13% / 0.73% / 3.10% / 1.20% | 0.66% / 6.04% / 8.49% / 3.67% | AC power and `caffeinate`; Spotlight active; original procedure; Low Power Mode unverified. | Failed: gateway p95 and p99 above 5%; W2 did not start. [ledger: W2 macOS exploratory A/A attempt 1 failed its noise gate] |
| 2, 24 October | 1.46% / 11.92% / 20.00% / 10.71% | 2.48% / 14.26% / 20.05% / 32.61% | AC power, Spotlight disabled, nominal thermal state, Time Machine inactive; user-attested Low Power Mode off; discarded full-length warm-up pair added before each repetition. Runner/client edits remained uncommitted. | Failed: six CVs above 5%; W2 did not start. [ledger: W2 macOS exploratory A/A attempt 2 failed six of eight noise gates] |
| 3, 24 October | 1.47% / 1.54% / 7.26% / 2.72% | 0.44% / 1.27% / 6.77% / 3.73% | Recent restart; raw output on external T7 Shield SSD; AC power, Spotlight disabled; same discarded-pair procedure; runner/client and unrelated report edits uncommitted. | Failed: both p99 CVs above 5%; W2 did not start. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] |

The SSD and restart were not isolated interventions, so this table does not establish why the noise changed. Attempt 3 exhausted this host's three-attempt limit. Its registry briefly printed a final-host label at attempt start because the bookkeeping condition counted the running third attempt; the completed failed gate, rather than that premature label, establishes the final outcome. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure]

#### 4.3.2 Labelled retrieval versus answer quality

We compare exact dense session ranking, BM25 [23], and equal-weight reciprocal-rank fusion [24] on cached LongMemEval [20] embeddings. The evaluation includes 470 answerable questions and reports 30 questions with no annotated relevant session separately. Answerable cases contain 38–62 candidate sessions (median 47), so k=20 is a relatively broad cutoff and must be read with k=5 and k=10 values in the full result. Per-agent caps and shard count were explicit; no rejection or eviction occurred. [ledger: W3 committed-evaluator rerun]

| LongMemEval answerable cases at k=20 | Recall | nDCG | Interpretation |
|---|---:|---:|---|
| Exact dense | 0.9876 | 0.9237 | Strongest nDCG baseline. [ledger: W3 committed-evaluator rerun] |
| BM25 | 0.9615 | 0.8556 | Lexical baseline. [ledger: W3 committed-evaluator rerun] |
| RRF hybrid | 0.9938 | 0.9195 | Non-inferior under registered margin; not an improvement. [ledger: W3 committed-evaluator rerun] |

The paired bootstrap analysis in the committed W3 report covers Recall, RecallAny, RecallAll, and nDCG at k=5/10/20. At k=5, hybrid-minus-dense Recall is −0.0094 (paired 95% CI [−0.0274, 0.0083]); at k=10 it is −0.0041 ([−0.0175, 0.0091]). At k=20 the difference is +0.0062 ([0.0000, 0.0140]). Dense exceeds BM25 on the recorded recall and nDCG cutoffs. Hybrid lowers nDCG relative to dense at all three cutoffs, and the paired intervals do not establish a consistent improvement. Therefore “hybrid is better” is unsupported. W3 is session-ranking quality, not generated-answer accuracy or agent latency. [ledger: W3 committed-evaluator rerun] [ledger: W3 LongMemEval session retrieval]

We separately ran Goal 12 retrieval, answer generation, and local judging on 2,486 rows: 500 cleaned LongMemEval-S [20] cases and 1,986 LoCoMo [21] cases. Exact-match values were 0.086 and 0.0398 respectively. Those values use a local Qwen answerer/judge and differ in task/metric from the W3 session-ranking result. Their large gap is consistent with answer generation, context use, or strict exact-match judging being difficult, but does not isolate any of them as a cause. A controlled answerer ablation would be needed. [ledger: Goal 12 processed all 2,486 benchmark questions] [ledger: W3 committed-evaluator rerun]

The complete cutoff comparison below reports each point estimate with its 95% question-bootstrap interval (10,000 resamples, seed 20261014). RecallAny and RecallAll are separate binary question-level measures, also reported in the committed artifact. [ledger: W3 committed-evaluator rerun]

| k | Method | Recall [95% CI] | nDCG [95% CI] |
|---:|---|---:|---:|
| 5 | Dense | 0.9313 [0.9113, 0.9498] | 0.9024 [0.8810, 0.9222] [ledger: W3 committed-evaluator rerun] |
| 5 | BM25 | 0.8540 [0.8271, 0.8799] | 0.8159 [0.7881, 0.8429] [ledger: W3 committed-evaluator rerun] |
| 5 | Hybrid | 0.9219 [0.9014, 0.9408] | 0.8923 [0.8710, 0.9122] [ledger: W3 committed-evaluator rerun] |
| 10 | Dense | 0.9713 [0.9582, 0.9830] | 0.9184 [0.8999, 0.9356] [ledger: W3 committed-evaluator rerun] |
| 10 | BM25 | 0.9170 [0.8965, 0.9363] | 0.8412 [0.8165, 0.8648] [ledger: W3 committed-evaluator rerun] |
| 10 | Hybrid | 0.9672 [0.9533, 0.9795] | 0.9110 [0.8926, 0.9283] [ledger: W3 committed-evaluator rerun] |
| 20 | Dense | 0.9876 [0.9787, 0.9947] | 0.9237 [0.9069, 0.9397] [ledger: W3 committed-evaluator rerun] |
| 20 | BM25 | 0.9615 [0.9465, 0.9749] | 0.8556 [0.8330, 0.8772] [ledger: W3 committed-evaluator rerun] |
| 20 | Hybrid | 0.9938 [0.9883, 0.9980] | 0.9195 [0.9032, 0.9348] [ledger: W3 committed-evaluator rerun] |

| k | Hybrid − dense Recall [paired 95% CI] | Hybrid − dense nDCG [paired 95% CI] |
|---:|---:|---:|
| 5 | −0.0094 [−0.0274, 0.0083] | −0.0101 [−0.0270, 0.0064] [ledger: W3 committed-evaluator rerun] |
| 10 | −0.0041 [−0.0175, 0.0091] | −0.0074 [−0.0216, 0.0063] [ledger: W3 committed-evaluator rerun] |
| 20 | 0.0062 [0.0000, 0.0140] | −0.0042 [−0.0170, 0.0083] [ledger: W3 committed-evaluator rerun] |

![W3 session retrieval at three cutoffs](../figures/w3-retrieval.png)

#### 4.3.3 Exploratory ANN recall

Our HNSW [22] production tuple is M=16, efConstruction=256, efSearch=512. On 10,000 indexed vectors with 300 held-out queries per condition, recall@10 against exact cosine was 0.8753 on synthetic 1,536-dimensional vectors, 0.9010 on synthetic 1,024-dimensional vectors, and 0.9973 on cached real 1,024-dimensional embeddings. The matched-dimension synthetic control suggests dimension alone does not explain the difference; distribution and question/context structure remain confounded. This is geometric index recall, not labelled retrieval relevance. [ledger: Exploratory round-3 dimension control]

| Condition at production tuple | Dimensions | Recall@10 with 95% query-bootstrap CI | Qualification |
|---|---:|---:|---|
| Synthetic random | 1,536 | 0.8753 [0.8623, 0.8877] | Mac exploratory. [ledger: Exploratory round-3 dimension control] |
| Synthetic random control | 1,024 | 0.9010 [0.8900, 0.9117] | Matched dimensions, different distribution. [ledger: Exploratory round-3 dimension control] |
| Goal 12 cached real vectors | 1,024 | 0.9973 [0.9950, 0.9990] | Held-out question IDs/hashes. [ledger: Exploratory round-3 dimension control] |

A bench-only tuned tuple M=32/efConstruction=512/efSearch=1024 reached 0.9997 on the synthetic 1,536-dimensional condition, with longer build time. Production defaults were not changed because memory, latency, and workload tradeoffs were not established. The historical Goal 10 synthetic recall failure remains a valid result for its fixture. Fresh-process RSS deltas in the exploratory sweep were inconsistent and cannot serve as index-memory estimates. [ledger: Exploratory round-2 synthetic HNSW recall@10] [ledger: Exploratory round-3 dimension control]

![Exploratory HNSW recall against exact cosine by vector condition](../figures/hnsw-recall.png)

#### 4.3.4 Checkpoint stall and recovery cost

Checkpoint publication serializes the native image while holding the shard owner. In ten local dense 10,000-record trials, a queued same-shard read waited a median of 756 ms and a maximum of 882 ms; other-shard reads were 40.5/68 microseconds. A separately measured 10,000-vector JSON serialization took about 708 ms. Their proximity suggests serialization dominates, but they were different runs and are not a causal decomposition. The binary prototype encoded that fixture in about 17.6 ms and used fewer bytes; it was not installed as the snapshot format. [ledger: At 10,000 dense records] [ledger: A 10,000-vector binary feasibility prototype]

Recovery stage tracing shows synchronous ANN construction dominating the inspected condition, but peak process RSS and stage timing vary with fixture/process setup. At 50,000 rounded vectors the observed process high-water was already 2.02 GB before checkpoint and 2.20 GB afterward (decimal, rounded); the increase cannot be attributed solely to serialization. The measured checkpoint stall is a service limitation, while the memory interpretation is uncertain. [ledger: The fresh-process recovery and checkpoint stage evidence]

![Recovery-stage time breakdown for the measured local diagnostic](../figures/recovery-stage-breakdown.png)

![Checkpoint publication breakdown at ten thousand records](../figures/checkpoint-breakdown.png)

#### 4.3.5 Soak observations

Five CI runs recorded a 60-second warmup followed by 900 measured seconds, but these ran on hosted Linux workers and do not satisfy W4's one-hour dedicated-host condition. All were zero-error soak-job completions. Four first-to-last p99.9 pairs rose and one fell. The cause of variation is not isolated; the fixed preflight cannot explain the original HTTP `tools/list` lane, which used a separate in-memory worker. [ledger: Goal 11 soak completed 900 measured seconds] [ledger: A fifth Goal 11 15-minute soak] [protocol: One-hour measured soak]

| Source/run | First minute HTTP p99.9 | Last minute HTTP p99.9 | Reading |
|---|---:|---:|---|
| Original | 0.388 ms | 1.259 ms | Upward drift, cause not isolated. [ledger: Goal 11 soak completed 900 measured seconds] |
| `44e0812` | 1.285 ms | 1.201 ms | No upward drift in this run. [ledger: A separate Goal 11 15-minute soak] |
| `7b4d7f5` | 0.672 ms | 1.950 ms | Upward drift. [ledger: A third Goal 11 15-minute soak] |
| `f12a258` | 1.148 ms | 1.781 ms | Upward drift. [ledger: A fourth Goal 11 15-minute soak] |
| `224e326` | 0.822 ms | 1.547 ms | Upward drift; exact candidate's soak. [ledger: A fifth Goal 11 15-minute soak] |

First windows vary from 0.388 to 1.285 ms while final windows range from 1.201 to 1.950 ms. Warmup or hosted-runner variability could contribute, but this is a hypothesis. Server RSS changed by only a few hundred KiB across these runs, evidence against a large leak in these windows but not proof that no other accumulation exists. Queue depth and allocator gauges were not recorded at sufficient resolution to explain the p99.9 pattern. [ledger: A fifth Goal 11 15-minute soak]

![Five hosted-runner soak observations](../figures/soak-observations.png)

#### 4.3.6 Historic RESP comparison and negative results

The earlier SQRing-vs-Tokio RESP client comparison used conditions that matter to interpretation. The oldest sequential timer was asymmetric and remains only historical. Corrected Redis p99.9 favored Tokio/epoll in the measured depth-one regimes. The corrected Dragonfly sequential run initially appeared to favor SQRing, but its repeat reversed the ranking on a shared VM. A depth-one, 1,000-connection test does not equal pipelining, and shared/virtualized conditions limit causal attribution. These rows do not establish a general kernel-driver winner. [ledger: Goal 11 RESP client p99.9 observations]

| Backend and condition | SQRing p99.9 | Tokio p99.9 | Caveat |
|---|---:|---:|---|
| Redis, historical asymmetric sequential | 203.889 µs | 144.859 µs | Timer boundaries differed. [ledger: 2026-08-26 historical sequential] |
| Redis, corrected depth-one sequential | 179.750 µs | 145.584 µs | LinuxKit ARM64 VM. [ledger: 2026-09-14 corrected sequential] |
| Redis, 1,000 connections, depth one each | 11,223.584 µs | 6,561.125 µs | Not pipelined. [ledger: 2026-09-14 high concurrency] |
| Dragonfly, corrected sequential | 223.292 µs | 433.083 µs | Initial unstable ranking. [ledger: 2026-09-14 corrected sequential] |
| Dragonfly, sequential repeat | 286.166 µs | 258.125 µs | Ranking reversed. [ledger: 2026-09-14 Dragonfly sequential stability repeat] |

Goal 9 rejected SQPOLL, multishot receive, and zero-copy send for the measured workloads; registered buffers were also slower in their historical local condition. These negative decisions are valuable because adding kernel features without a measured benefit would increase complexity. A sequential, one-outstanding-request benchmark cannot expose batching opportunities typical of a concurrent service; T9 was designed to inspect workload shape and syscall costs, but no qualifying run has happened. [ledger: Goal 9 rejected SQPOLL] [ledger: Goal 6 registered buffers were slower] [ledger: T9 is pending]

| Optimization decision | Measured observation | Engineering decision and limit |
|---|---|---|
| Goal 6 registered buffers | Fixed-buffer rows were slower in all three measured cases on the recorded Linux x86-64 CI condition. [ledger: Goal 6 registered buffers were slower] | Ordinary buffers remain the production default; the opt-in path is retained for controlled testing. |
| Goal 9 SQPOLL | No measured benefit for the tested workload. [ledger: Goal 9 rejected SQPOLL] | Rejected for that workload; no universal claim about SQPOLL is made. |
| Goal 9 multishot receive | The tested workload and transport shape did not justify its additional state and cancellation complexity. [ledger: Goal 9 rejected SQPOLL] | Not enabled. |
| Goal 9 zero-copy send | No measured justification under the tested path. [ledger: Goal 9 rejected SQPOLL] | Not enabled. |
| Redis p99.9 | Corrected depth-one comparisons favored Tokio/epoll in the measured conditions. [ledger: Goal 11 RESP client p99.9 observations] | No io_uring speed claim; workload and host differences remain relevant. |
| Dragonfly repeat | The ranking reversed between the corrected sequential run and its shared-VM repeat. [ledger: Goal 11 RESP client p99.9 observations] | The comparison is unstable; no stable winner claim. |

#### 4.3.7 Demonstration scenarios

The demonstrations test whether an agent can use SQRing's memory and gateway controls through MCP. They are functional examples, not registered latency trials. Codex captures below are from CLI version 0.147.0. The direct condition uses the upstream fixture without SQRing's native memory tools; the after condition routes the client through SQRing. Counts and outcomes are limited to the captured fixtures. [ledger: One local Codex 0.147.0 session wrote an episodic record through SQRing gateway] [ledger: Provisional live Codex S3/S4 local observations] [ledger: Scripted local MCP scenario smoke]

| Scenario | Before: direct upstream | After: SQRing | Client and evidence status |
|---|---|---|---|
| S1: memory across sessions | The Everything fixture exposes no SQRing memory tool. | In Codex session 1, `memory_record` stores a marker; a separately started session 2 retrieves the same record ID and exact content. | Real Codex 0.147.0 captures; functional fixture result, not a retrieval-quality or latency claim. [ledger: One local Codex 0.147.0 session wrote an episodic record through SQRing gateway] |
| S2: shared project memory | Direct clients do not share SQRing-owned memory. | A scripted second MCP client retrieves a record using the same explicit `agent_id="demo-shared-project"`; the demonstration is labelled **SCRIPTED MCP CLIENT**. | Scripted only; does not prove sharing between distinct authenticated users or private agent IDs. [ledger: Scripted local MCP scenario smoke] |
| S3: opt-in cache | Two identical calls are forwarded to the upstream fixture. | The explicitly cacheable tool yields one upstream success and one `cache_hit` in the six-call redacted capture set; the cache remained warm across later sessions. | Real Codex 0.147.0 captures; repeated calls are not independent cold-cache trials and do not establish W2 speedup. [ledger: Provisional live Codex S3/S4 local observations] |
| S4: tool definition change | The changed tool remains visible and callable in the direct fixture. | A changed description or annotation is quarantined and omitted from discovery; the unchanged `stable` tool remains callable. | Real Codex 0.147.0 captures with deliberately changing local mock definitions; scoped demonstration, not coverage of all tool-poisoning attacks. [ledger: Provisional live Codex S3/S4 local observations] |

The OpenCode attempt failed binary signature verification and therefore supplies no live-client result. The redacted review set contains event transcripts rather than approved terminal screenshots. Screenshots are not embedded until the team has reviewed the redacted capture set. No verified final screen-recorded video is present; video status is **not recorded**. Any scripted segment must be identified on screen as scripted rather than presented as live Codex. [ledger: Provisional live Codex S3/S4 local observations]

### 4.4 Quality Assurance and Compliance

The project uses strict Clippy, formatter, locked builds/tests, line-coverage threshold, crash/fallback parity, protocol Inspector, container smoke, and manifest-bound evidence. The final exact-candidate standard workflow passed seven jobs, and the dedicated forced Linux workflow passed three jobs. The security checklist is test-scoped: restricted SQE policy, fallback parity, bounded upstream handling, and opt-in caching. No formal external certification or universal MCP conformance is claimed. [ledger: Final exact-commit CI at 224e326]

Benchmark metadata separate platform, driver, timer boundary, sample count, and fixture condition. The pre-registration's rejection/eviction kill criteria protect retrieval/scenario evaluations from silently changing their effective corpus. W3's committed rerun records explicit caps, one shard, and zero rejection/eviction, with its raw licensed rows on the external SSD and hashes in the compact result. [ledger: W3 committed-evaluator rerun]

### 4.5 Limitations and Threats to Validity

All three exploratory Mac A/A attempts failed the eight-CV gate before W2, making W2 not measurable on this host under this procedure. The registered Linux W2 and T9 gates remain pending, so neither gateway overhead nor a new Linux `io_uring`-vs-epoll crossover is known. The Azure for Students request for an eligible Arm family failed as unavailable for that offer, and we have no qualifying-host measurement. CI correctness on hosted runners does not establish performance. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] [ledger: T9 is pending]

Recovery measurements at larger sizes are unstable between runs. Checkpoints still hold their shard owner. The 512 MiB JSON snapshot limit is per shard, and count caps do not alone determine payload capacity. Mac RSS calibration is conservative but does not bound peak process memory. Goal 12 answer scores depend on its local model/judge; W3 rankings use labelled sessions and cannot be equated to answer accuracy. Exploratory HNSW recall uses different synthetic/real data distributions and includes no QPS claim. [ledger: Recovery with a 1,000-frame WAL tail] [ledger: Fresh-process RSS growth/original-accounting ratios] [ledger: Goal 12 processed all 2,486 benchmark questions] [ledger: Exploratory round-3 dimension control]

Our live Codex captures are functional examples, not paired W2 trials. S3 cache state warmed across sessions, and token counts include model/harness overhead. S4 uses deliberately changing mock tool definitions. Raw local originals remain private; a redacted review set is committed. We have not verified a final real screen-recorded before/after film in the repository. [ledger: Provisional live Codex S3/S4 local observations]

## 5 Standards Adopted

### 5.1 Architectural and Design Standards

The project follows MCP's published message and transport vocabulary for the tested revisions, and uses explicit JSON-RPC failure handling at those boundaries. It applies the single-owner shard pattern to native state and documents persistence ordering for WAL/snapshot transitions. “Followed” here describes observed design and tests; it is not a formal standards certification. Later MCP protocol features not implemented by the tested code remain outside the compatibility claim. [ledger: Final exact-commit CI at 224e326]

The threat analysis uses named OWASP MCP categories to locate tool-definition change and upstream-response hazards. SQRing's implemented TOFU, quarantine, validation, and audit mechanisms cover these selected cases only. They do not implement a general-purpose identity or policy server. [ledger: Final exact-commit CI at 224e326]

### 5.2 Programmatic Coding Standards

The Rust workspace uses locked dependency resolution for repeatable builds, formatter and strict Clippy in CI, explicit error results at unsupported operations, and testable module boundaries between native memory, transport, gateway, persistence, and benchmarks. Borrowing and single-owner shard design reduce unsynchronized shared mutation. These are engineering practices recorded by the repository and CI rather than a claim of formal compliance with an external software standard. [ledger: Final exact-commit CI at 224e326]

### 5.3 Automated Testing Standards

Unit, property, fault, and conformance tests are run in proportion to the changed area. Crash-sensitive paths receive repeated SIGKILL/recovery tests; parsing/upstream paths include malformed-input handling; forced Linux driver jobs test both the native and fallback executions. A release claim requires passing the entire specified CI suite on the submitted SHA. The exact candidate meets that CI bar, while W2/T9 performance and the one-hour dedicated-host soak retain separate pending gates. [ledger: Final exact-commit CI at 224e326] [ledger: T9 is pending]

## 6 Conclusion and Future Scope

### 6.1 Conclusion

SQRing demonstrates an MCP memory/gateway infrastructure implementation with bounded native memory, explicit cache admission, persistent native state, restricted `io_uring`, and fallback parity. Its preflight repair removed a severe size-dependent cost in local Mac diagnostics. Its local W3 session retrieval result met the non-inferiority gate but failed the stronger improvement claim. CI correctness and conformance passed on the tagged candidate. Three exploratory Mac A/A attempts failed the eight-CV gate and stopped before W2. W2 is not measurable on this host under this procedure; the registered Linux W2 and T9 gates remain pending. We make no gateway-overhead, `io_uring`-versus-epoll performance, broad latency or product-superiority claim from those unrun comparisons. [ledger: Current incremental preflight means] [ledger: W3 committed-evaluator rerun] [ledger: Final exact-commit CI at 224e326] [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] [ledger: T9 is pending]

### 6.2 Future Scope

The remaining registered measurements require a qualifying Linux host: its A/A noise floor and paired W2 direct-versus-gateway workload, followed by the Redis concurrency sweep and syscall/context-switch profiles. The one-hour persistent-write soak with queue/allocator metrics and remaining scenario repetitions also retain their separate gates. The three permitted Mac A/A attempts are exhausted; this report proposes no further Mac attempt under that procedure. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] [ledger: T9 is pending] [protocol: One-hour measured soak]

Engineering options suggested by measured limits include a binary vector snapshot format to reduce JSON work and a background ANN rebuild with an exact-search readiness state. Both require a design preserving WAL cut semantics, crash recovery, and write visibility during index construction; neither is described as shipped. The default cap should continue to be chosen from measured readiness and shard-stall requirements, not solely snapshot byte capacity. [ledger: A 10,000-vector binary feasibility prototype] [ledger: Recovery with a 1,000-frame WAL tail]

## References

We use primary research papers, specifications, and project documentation. Product descriptions and performance figures on vendor sites are vendor claims, not SQRing comparisons. Reference URLs were checked on 23 October 2026. The Robertson–Zaragoza publisher/DOI route returned HTTP 403 to the automated checker; the publisher's indexed primary record confirms the article metadata, and the DOI is retained for resolution by readers.

1. Model Context Protocol, official specification repository: https://github.com/modelcontextprotocol/modelcontextprotocol
2. Dragonfly DB documentation: https://www.dragonflydb.io/docs
3. Redis Agent Memory Server repository (distinguish V0 server): https://github.com/redis/agent-memory-server
4. Kong MCP documentation: https://developer.konghq.com/mcp/
5. Traefik Hub MCP Gateway: https://doc.traefik.io/traefik-hub/mcp-gateway/mcp
6. IBM ContextForge: https://github.com/IBM/mcp-context-forge
7. Supergateway: https://github.com/supercorp-ai/supergateway
8. `mcp-proxy` (specific repository): https://github.com/joshrotenberg/mcp-proxy
9. MetaMCP: https://github.com/metatool-ai/metamcp
10. Docker MCP Gateway: https://docs.docker.com/ai/mcp-catalog-and-toolkit/mcp-gateway/
11. Runlayer MCP Gateway: https://www.runlayer.com/mcp-gateway
12. agentgateway: https://agentgateway.dev/docs/standalone/latest/documentation/
13. MintMCP security page: https://www.mintmcp.com/for-security
14. Mem0 architecture: https://github.com/mem0ai/mem0/blob/main/docs/core-concepts/how-it-works.mdx
15. Zep/Graphiti documentation: https://help.getzep.com/graphiti/getting-started/welcome
16. Letta documentation: https://docs.letta.com/
17. LangMem repository: https://github.com/langchain-ai/langmem
18. OWASP MCP Top 10 project: https://owasp.org/www-project-mcp-top-10/
19. Linux man-pages project, “io_uring(7),” https://man7.org/linux/man-pages/man7/io_uring.7.html
20. D. Wu et al., “LongMemEval: Benchmarking Chat Assistants on Long-Term Interactive Memory,” ICLR, 2025. https://proceedings.iclr.cc/paper_files/paper/2025/hash/d813d324dbf0598bbdc9c8e79740ed01-Abstract-Conference.html
21. A. Maharana et al., “Evaluating Very Long-Term Conversational Memory of LLM Agents,” ACL, 2024, pp. 13851–13870. https://aclanthology.org/2024.acl-long.747/
22. Y. A. Malkov and D. A. Yashunin, “Efficient and Robust Approximate Nearest Neighbor Search Using Hierarchical Navigable Small World Graphs,” IEEE TPAMI, 2020. https://arxiv.org/abs/1603.09320
23. S. Robertson and H. Zaragoza, “The Probabilistic Relevance Framework: BM25 and Beyond,” Foundations and Trends in Information Retrieval, vol. 3, no. 4, pp. 333–389, 2009. DOI: https://doi.org/10.1561/1500000019
24. G. V. Cormack, C. L. A. Clarke, and S. Büttcher, “Reciprocal Rank Fusion Outperforms Condorcet and Individual Rank Learning Methods,” SIGIR, 2009, pp. 758–759. https://plg.uwaterloo.ca/~gvcormac/cormacksigir09-rrf.pdf
25. JSON-RPC Working Group, “JSON-RPC 2.0 Specification,” 2013. https://www.jsonrpc.org/specification
26. SQRing, “Goal 1: Native Agent-Memory Data Model,” project design note, `docs/design/goal-1.md`, 2026.
27. SQRing, “Goal 2: Bounded Hot-Tier Cache,” project design note, `docs/design/goal-2.md`, 2026.
28. SQRing, “Goal 4: Thread-Per-Core Native-Memory Sharding,” project design note, `docs/design/goal-4.md`, 2026.
29. SQRing, “Goal 6: Native-Memory Persistence and Registered I/O Buffers,” project design note, `docs/design/goal-6.md`, 2026.
30. SQRing, “Goal 7: Restricted io_uring Operation Policy and Seccomp Fallback,” project design note, `docs/design/goal-7.md`, 2026.
31. SQRing, “Goal 3: stdio and Streamable HTTP Transport,” project design note, `docs/design/goal-3.md`, 2026.
32. SQRing, “Goal 8: Observability and Production Hardening,” project design note, `docs/design/goal-8.md`, 2026.
33. SQRing, “Goal 5: Transparent MCP Gateway Mode,” project design note, `docs/design/goal-5.md`, 2026.
34. SQRing, “Goal 13: MCP Gateway Security Hardening,” project design note, `docs/design/goal-13.md`, 2026.

## Appendix A Evidence and Reproducibility

The reproducible code reference is tag `submission-candidate-1` at `224e3262aa8fa383e7169bd293b2c3b8699af3c8`. Standard run `39180186860` and dedicated run `39180186855` succeeded at this SHA. Later documentation/evidence commits do not extend those conclusions. The claims ledger links the precise raw artifact, condition, and command for each measured row. [ledger: Final exact-commit CI at 224e326]

We run `python3 scripts/check-report-claims.py` from a clean checkout to check ledger/protocol tags and selected raw-backed tables. `scripts/generate-report-figures.py` regenerates plots from tracked preflight, recovery, and HNSW sources. Licensed Goal 12/W3 raw rows remain outside the repository, with hashes and compact results recorded; access to those files must be arranged separately if the evaluator needs a full rerun. [ledger: Goal 12 processed all 2,486 benchmark questions] [ledger: W3 committed-evaluator rerun]

The CI gate does not decide every empirical hypothesis. We manually check recovery/checkpoint numbers, historical benchmark conditions, Goal 12 judge scores, W3 paired intervals, and demo counts outside automated table verification. We identify the frozen code SHA and report-build revision separately. [ledger: Final exact-commit CI at 224e326]

## Appendix B Pending Measurements

Three Mac exploratory A/A attempts ran, each with two complete repetitions; all failed the eight-CV gate. W2 never ran and is not measurable on this host under this procedure. Attempt 3 used a restarted Mac and external SSD for raw output while runner/client and unrelated report edits remained uncommitted; neither change isolates a noise cause. The registered Linux W2 gate, T9 A/A and concurrency/profiling, a qualified one-hour W4 soak, and the full registered scenario-repetition gate remain pending. We prepared a host-run kit but have no qualifying-host performance result. Forced `io_uring` CI is correctness evidence only. [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] [ledger: T9 is pending] [protocol: One-hour measured soak]

## Individual Contribution

We include one contribution sheet per member. Project guide: Dr. Vijay Kumar Meena.

## Plagiarism Report

The official similarity assessment is reserved for insertion following institutional review. No similarity percentage is reported here.

## What Changed Since the Approved Pitch

Our idea-submission email, titled “Idea Submission For 7th sem Project,” proposed an MCP-native Rust server using `io_uring` instead of an epoll-centered path, Redis/Dragonfly for plain key-value storage, and a thread-per-core, crash-safe memory layer for episodic history, embeddings, and tool-call caching. Our guide asked to see SQRing inside coding agents, with a visible before/after comparison. The available email establishes the proposal; a formal approval reply is not in the current evidence set.

We retained the plain-KV/native-memory split and thread-per-core design and added an optional third-party MCP gateway, bounded security controls, snapshot/WAL recovery tests, and explicit reproducibility gates. We delivered functional local client captures but not a verified final real screen recording. The proposed lower-overhead outcome remains unproved: all three Mac A/A attempts failed before W2; the registered Linux W2 and T9 comparisons remain pending; and earlier sequential Redis diagnostics did not show an `io_uring` p99.9 advantage. We therefore describe `io_uring` support as implemented and tested, not as a demonstrated speed win. [ledger: Final exact-commit CI at 224e326] [ledger: W2 is not measurable on this Mac under the three-attempt exploratory procedure] [ledger: T9 is pending] [ledger: Goal 11 RESP client p99.9 observations]
