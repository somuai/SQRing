# Goal 9: evidence-gated advanced `io_uring`

## Scope and decision rule

Goal 9 evaluates three optional Linux-only mechanisms on top of Goal 6's
registered-buffer work: SQPOLL, multishot receive, and zero-copy send. None is
enabled by default, and none enters the production path before its baseline is
measured. A measured negative result is a final decision for that mechanism,
not deferred implementation.

The existing restricted-ring capability detector remains authoritative. Any
production feature justified by the measurements must add its setup flag,
opcode, and register command to that detector and to Goal 7's application and
kernel restriction tests. Unsupported kernels, seccomp denial, registration
failure, or explicit disablement retain the existing ordinary/fallback path.

These are infrastructure measurements, not memory-intelligence claims.
Dragonfly remains the relevant thread-per-core engine prior art; Kong,
Traefik Hub, IBM ContextForge, Supergateway, mcp-proxy, and MetaMCP remain the
gateway landscape; Mem0, Zep/Graphiti, Letta, LangMem, and Redis Agent Memory
Server remain the agent-memory landscape. SQRing does not claim retrieval
quality against those systems. The OWASP MCP Top 10, Vulnerable MCP Project,
Docker MCP Gateway, Runlayer, agentgateway, and MintMCP remain the security
context; optional performance paths do not expand the security coverage
claimed in Goals 7 and 13.

## Measurement order

### SQPOLL

The benchmark-only prototype uses the same pinned `io-uring` crate and
restricted ring construction as the vendored Monoio build. It compares a
normal ring with an otherwise-identical ring configured with
`setup_sqpoll`, using registered buffers and the same WAL-shaped 1 KiB writes.
It runs warmups followed by counterbalanced batches and reports p50/p95/p99,
mean latency, throughput, and the SQPOLL CPU's measured `/proc/stat`
utilization. The SQ polling thread is affined to a distinct logical CPU when
the runner exposes at least two CPUs.

The tradeoff is reported two ways: raw latency/throughput and throughput per
reserved CPU. In SQRing's one-ring-per-shard architecture, SQPOLL reserves an
additional polling CPU per ring. Therefore it is justified only if the raw
gain is repeatable and remains positive after charging that dedicated core.
Setup denial or a runner that cannot isolate the polling CPU is reported as
inconclusive with the exact kernel/error; it is not converted into a positive
or negative performance result.

### MCP message sizes and multishot receive

The measurement runs against the real Goal 3 Streamable HTTP server over TCP
and records complete JSON-RPC request and response body sizes for initialize,
tools/list, malformed-input, and the live concurrency workload. It reports
count, min, p50, p95, p99, max, total bytes, and messages per connection. The
raw samples are emitted as a CI artifact so the percentile table is
reproducible rather than copied from constants in the test.

Multishot receive is useful here only if the measured transport reuses a
connection for multiple MCP messages and the body distribution fits a bounded
provided-buffer pool without turning fragmentation into the dominant path.
If Goal 3's actual workload carries one MCP message per connection, a
multishot request cannot amortize a second receive submission and will not be
implemented regardless of small message size. If it is justified, the
implementation must bound the provided-buffer group, recycle every selected
buffer, handle CQEs without `IORING_CQE_F_MORE`, and add `RECV` multishot plus
the required buffer registration commands to the restricted policy.

### Zero-copy send

The benchmark-only prototype sends the actual encoded Goal 6 WAL-frame and
snapshot-image payload shapes over loopback TCP using ordinary `SEND` and
`SEND_ZC`, with the same pre-registered buffers, connection lifetime, payload,
receiver, warmup, and counterbalanced order. WAL-sized and snapshot-sized rows
are separate. It waits for both the ordinary completion and the zero-copy
notification CQE before reusing a buffer, so timing cannot claim completion
while the kernel still owns the memory. It reports p50/p95/p99, throughput,
CPU time, fallback/error counts, and the exact kernel.

Production `SEND_ZC` is justified only when it produces a repeatable benefit
for at least one measured Goal 6 payload class without regressing the other,
and when the notification lifecycle can be represented safely in Monoio's
owned-buffer contract. Otherwise the ordinary `SEND | MSG_NOSIGNAL` path stays
authoritative and no new opcode is admitted.

## Alternatives rejected before measurement

- Enabling all three features behind flags and benchmarking afterward violates
  the goal's measure-before-implementation requirement and expands the Goal 7
  attack surface without evidence.
- Treating small MCP messages alone as proof for multishot receive ignores the
  number of messages per connection, which determines whether a submission can
  actually be amortized.
- Timing only the first `SEND_ZC` CQE is invalid because zero-copy sends may
  retain the user buffer until a later notification.
- Calling SQPOLL faster without charging its polling CPU hides its defining
  production cost.

## Verification gate

The final evidence must include the three measured tables in
`docs/benchmark-protocol.md`, the raw machine-readable artifact, capability and
restricted-op tests for every implemented feature, explicit opt-in config
tests, unchanged defaults, fallback parity, and the complete Goals 1-8 test
suite. Measurements are taken before any production feature patch; their
commit and CI run are recorded separately from a later implementation commit.

## Measured decisions

The pre-implementation measurement commit is
`899f4279d7a4c8bf99aaed8734b9120eb138d575`, and Linux CI run
[`32735668771`](https://github.com/somuai/SQRing/actions/runs/32735668771)
produced both raw JSON artifacts without retrying the benchmark.

- **SQPOLL: do not implement.** Mean latency regressed 1.890%, throughput
  regressed 1.884%, the polling CPU was 100% utilized, and throughput after
  charging its additional reserved CPU regressed 50.942%. Its p95 improvement
  did not survive the other latency, throughput, and CPU criteria.
- **Multishot receive: do not implement.** The real Goal 3 sweep measured
  15,116 successful connections. Requests were 58 B at p50/p99 and at most
  163 B; responses were 1,163 B at p50/p99 and at most 1,163 B. Every measured
  connection carried exactly one MCP message, leaving no repeated receive
  submission for a multishot SQE to amortize. This is a property of SQRing's
  shipped transport, not merely the Goal 3 client harness: both standalone and
  production connection handlers call `ServerCodec::next()` exactly once,
  flush one response, return, and drop the socket. A client-supplied
  `Connection: keep-alive` therefore does not enable request reuse or HTTP
  pipelining. The live regression test
  `http_transport_closes_after_one_response_even_when_keep_alive_is_requested`
  confirms EOF after that first response. The negative multishot decision
  would no longer apply if this one-request-per-connection contract changed.
- **Zero-copy send: do not implement.** `SEND_ZC` regressed mean latency by
  181.283% for the actual 1,205 B WAL frame and 81.201% for the actual
  1,090,265 B snapshot image. All 5,100 operations produced zero-copy
  notification CQEs and zero copied-fallback notifications, so the negative
  result is not explained by silent kernel copying.

The full tables and protocol are in `docs/benchmark-protocol.md`. Because all
three decisions are negative, production configuration, Monoio runtime
construction, fallback behavior, and Goal 7's restricted operation set remain
unchanged. The benchmark-only prototypes stay reproducible in CI and cannot be
selected by a deployment configuration.
