# Goal 8: observability and production hardening

## Decision

SQRing will add one process-wide observability and admission layer around the
existing transport, gateway, shard, and persistence boundaries. The native
memory stores remain single-owner state inside their shard runtimes. Metrics,
tracing context, rate-limit state, and shutdown state are shared control-plane
objects; they do not move a `MemoryStore` across threads or introduce another
async runtime.

## Process-wide native-memory cardinality limits

Deployment configuration exposes `memory.max_agents` and
`memory.max_total_records` (defaults: 10,000 and 100,000). `ShardConfig`
partitions each process-wide total deterministically across the fixed shard
topology. A shard rejects creation of a new agent or record when its local
slice is full, returning typed `CapacityExceeded` to the MCP caller. Deletes
free record and agent slots; per-agent retention continues to evict only that
agent's oldest record. Quotas are not borrowed between shards, so a skewed
shard can reject writes while another has spare capacity; this is the
deliberate tradeoff for avoiding shared hot-path counters and reservation
rollback races. Persistent startup and shard restart replay the same quota and
fail closed if recovered state exceeds it.
For persistent shards, the JSON snapshot payload has an additional 512 MiB
per-shard format limit. Its exact post-write size is checked before the WAL
append. Agent, record, accounted-byte, and serialized-snapshot limits are
independent upper bounds; 100,000 records is reachable with small records,
but 1,536-dimensional dense JSON vectors reach the snapshot limit first.
See [snapshot capacity reconciliation](snapshot-capacity-reconciliation.md)
for the measured fixture boundary and the format alternatives.

Production HTTP deployment settings are represented by a versioned `DeploymentConfig`
loaded from a JSON file named by `--config`. Existing command-line invocations
remain valid as compatibility modes. Every production HTTP tuning value has a
config-file field: listener and backlog, maximum live connections and in-flight
requests, per-agent token-bucket parameters, shard and memory limits,
persistence directory, shutdown deadline, and tracing filter. Unknown fields,
zero capacities, and inconsistent limits fail startup before a listener or
upstream child is created. Secrets are deliberately absent because SQRing has
no authentication system in scope.

## Admission and backpressure

Admission is bounded at three layers:

1. The HTTP listener uses an explicit configured backlog and a process-wide
   live-connection cap. A connection beyond that cap receives a bounded `503`
   response and is closed without allocating an MCP session or request body.
2. Accepted work must acquire a configured in-flight request permit before
   body parsing or dispatch. Exhaustion receives `503` with `Retry-After`;
   permits are released by RAII on every response, parse error, disconnect,
   and panic-unwind path.
3. A per-peer-IP token bucket and an additional process-wide token bucket are
   charged before dispatch. `x-sqring-agent-id` is client-selected application
   data, not an authenticated principal, and therefore cannot be used as the
   abuse-resistant limiter key. The peer bucket map remains bounded by
   `max_agents` and idle TTL; global burst/refill limits cap aggregate ingress.
   Clients sharing a NAT or reverse proxy share a peer bucket; do not trust
   forwarded identity headers unless a trusted-proxy/authentication contract
   exists. The current stdio gateway is one configured local caller rather than a
   multi-tenant listener; its shard queues remain bounded, while tenant rate
   limiting applies at the production HTTP ingress. Rejected HTTP callers
   receive `429` and a bounded retry delay. Token
   state has a configured maximum number of peer buckets and idle TTL; it
   cannot grow without bound under attacker-controlled agent IDs.

The shard queues remain the final bounded layer. Admission does not enlarge or
replace their existing bounded channels. The connection-burst test first holds
the configured live-connection capacity, then drives a bounded 64-client burst.
It records both wire-visible `503` responses and bounded client-side reset/
broken-pipe outcomes caused by the deliberately saturated backlog, and asserts
continued health with no server or harness panic.

## Metrics and tracing

The standard `prometheus` crate owns a registry with:

- per-shard ready, generation, restart, and processed/load gauges;
- request and upstream-call latency histograms;
- accepted/rejected connection, in-flight, and per-agent rate-limit counters;
- io_uring and legacy operation counters from the selected Monoio driver;
- per-shard WAL append/fsync latency and snapshot-publication duration
  histograms; and
- graceful-shutdown state, drained requests, and shutdown failures.

Metrics use bounded label sets. Agent IDs and correlation IDs are never metric
labels. Shard labels are fixed at startup; method/transport labels come from a
closed enum. `/metrics` encodes a snapshot from the registry, while `/livez`
means the process event loop is serving and `/readyz` requires admission to be
open, every configured shard to report ready, and the configured upstream
backend not to be in a terminal/closed state.

Every inbound request accepts a syntactically bounded correlation ID or gets a
generated UUID. A `tracing` span records that ID at transport receipt, gateway
interception, upstream exchange, shard call, and response completion. The
gateway `RequestContext` carries the same ID through its upstream await; it is
not inserted into tool arguments or used as cache-key material. Responses
return the ID as `x-sqring-correlation-id` on HTTP. Audit logging remains Goal
13; these spans prove request correlation, not a security audit trail.

The vendored Monoio driver will count accepted io_uring and completed legacy
operations with relaxed atomics. This is a new Goal 8 requirement and replaces
Goal 7's production-build statement that no per-operation statistics increment
was paid. The op allowlist itself does not change; the Goals 6–7 forced-driver
and forbidden-op tests will be rerun after instrumentation.

## Graceful shutdown and persistence

SIGTERM and SIGINT set a process-local shutdown signal consumed by the existing
Monoio runtime. No signal handler performs allocation, logging, I/O, or locking.
Shutdown proceeds in this order:

1. close admission and readiness, then stop accepting new connections;
2. wait, up to the configured deadline, for accepted requests and gateway
   upstream calls to release their permits;
3. enqueue one snapshot/flush barrier on every persistent shard and wait for
   all cutoffs; ordinary WAL mutations are already acknowledged only after
   their per-operation durability barrier;
4. send FIFO shard shutdown commands and join the owner threads; and
5. terminate an owned upstream subprocess only after relayed calls drain.

The drain result is explicit. Deadline expiry produces a non-zero exit and a
metric/log naming the unfinished phase; it never reports a graceful shutdown.
The SIGTERM integration test drives deterministic native writes through the
production binary, waits until they are acknowledged, sends the real signal,
and independently recovers the persisted state. It requires zero missing or
corrupted acknowledged writes and has a watchdog rather than an unbounded
join.

## Container and seccomp boundary

The multi-stage Dockerfile builds the locked workspace and copies only the
server binary, example config, and Goal 7 seccomp documentation/overlay into a
minimal non-root runtime image. A container image cannot install its own
seccomp policy: enforcement belongs to the host container runtime before the
process starts. The image therefore bakes in the auditable three-syscall native
io_uring overlay and its checksum, while the recommended default invocation
uses Docker's maintained default profile and proves the logged legacy fallback.
The CI smoke test starts the image under that default profile, checks
`/livez`, `/readyz`, and `/metrics`, and sends SIGTERM. A second, explicitly
configured native profile may be validated only on a runner whose runtime
supports merging that overlay; SQRing will not publish a stale copied Docker
default or use `seccomp=unconfined`.

## Alternatives rejected

- **An unmanaged Tokio admin runtime:** it would violate the single-runtime
  bridge established in Goal 3 and complicate shutdown ordering. Health and
  metrics share the existing Monoio listener/event loop.
- **Unbounded maps keyed by agent or correlation ID:** attacker-controlled
  cardinality would create a sustained-growth path. Correlation IDs are trace
  fields only; agent buckets have a hard cap and idle eviction.
- **Only request-queue limiting:** Goal 7 reproduced failures before request
  dispatch through ephemeral-port and listen-backlog pressure. Connection and
  request admission are separate bounds.
- **A global requests-per-second counter:** it allows one agent to starve every
  other tenant and cannot document per-agent backpressure.
- **Readiness equal to listener availability:** a process with an unavailable
  shard or terminal upstream is alive but must not receive production traffic.
- **Dropping the runtime on SIGTERM and relying on WAL fd close:** it cannot
  prove accepted work drained or snapshots completed.
- **A copied full Docker default seccomp JSON:** it would drift from the
  runtime-maintained profile and contradict Goal 7's security decision.

## Verification plan

- Property tests exercise token refill, burst boundaries, retry calculations,
  agent eviction, and invariants under arbitrary monotonic time sequences.
- Endpoint tests scrape real Prometheus text and assert all required metric
  families plus real per-shard readiness/load values.
- Rate-limit boundary tests prove exactly `burst` immediate admissions, a
  deterministic rejection/retry delay, refill, and tenant isolation.
- Request-queue and preconnected connection-burst tests exceed both configured
  caps, require bounded explicit rejections, assert live/in-flight counters
  return to zero, and verify a subsequent health/MCP request succeeds.
- A cross-goal fault test runs request dispatch through the same
  `AdmissionController::run_admitted` wrapper used by production HTTP, then
  injects Goal 4's after-mutation/before-reply shard panic. A deterministic
  test-only supervisor gate pauses after `ready=false` is published and before
  replacement construction, so the test can require a released request permit,
  `/readyz` 503 during the restart, and `/readyz` 200 after the new generation.
  It uses a predeclared 100-run batch with no failed-trial retry.
- A tracing capture test requires one correlation ID at downstream, gateway,
  upstream, and completion spans, with no ID in cache keys or metric labels.
- The production SIGTERM test repeats the drain/recover sequence at least 50
  times with deterministic timing variation and zero retries after a failed
  trial. Any shutdown-path change reruns this test before more functionality is
  added.
- Config tests launch the production binary with two materially different
  files and prove listener, limits, persistence, and tracing behavior change;
  invalid/unknown config fails before startup.
- CI builds the multi-stage image, runs it as a non-root user under Docker's
  default seccomp profile, verifies legacy fallback and all three admin
  endpoints, then checks clean SIGTERM exit.
- The complete Goals 1–7 suite runs under default, registered-buffer,
  forced-io_uring, Linux legacy, and macOS kqueue configurations. The SQE
  allowlist and gateway malicious-response/cache-poisoning regressions remain
  green.

## Honest positioning

Dragonfly is the relevant thread-per-core, io_uring-backed engine prior art.
Kong, Traefik Hub, IBM ContextForge, Supergateway, `mcp-proxy`, and MetaMCP are
gateway/aggregation prior art. Mem0, Zep/Graphiti, Letta/MemGPT, LangMem, and
Redis Agent Memory Server provide richer memory intelligence; operational
metrics and backpressure make no retrieval-quality claim. The OWASP MCP Top
10, Vulnerable MCP Project, Docker MCP Gateway, Runlayer, agentgateway, and
MintMCP frame the security landscape. This goal adds availability controls and
telemetry, but does not claim Goal 13's tool-integrity, result-validation, or
audit-log coverage.

## Evidence (2026-08-21)

- `cargo test --locked --workspace --all-targets -- --test-threads=1` passed
  the complete Goals 1–8 default suite, including Goal 3's real TCP sweep,
  Goal 4's 100/100 runtime-restart chaos test, the independently-built Goal 5
  upstream, and Goal 6's 50-run SIGKILL harness.
- The same complete workspace suite passed with
  `iouring-mcp-redis/registered-buffers`, preserving the opt-in fixed-buffer
  build as well as the ordinary-buffer default.
- The final shutdown-path revision passed `GOAL8_SIGTERM_DRAIN 50/50` in one
  predeclared batch with no failed-trial retry. Every iteration obtained a
  real `memory_record` acknowledgement through gateway mode, sent SIGTERM to
  the production process, reopened the same persistent shard topology, and
  compared content plus vector-index state.
- The live production endpoint test passed with exact token-bucket boundaries,
  another tenant admitted independently, one deliberately stalled request
  saturating the request permit, two held connections saturating the live
  connection cap, and a 64-client connection burst. The accepted oracle keeps
  all outcomes, requires a wire-visible `503`, allows only bounded client I/O
  failures at the saturated backlog, then proves health recovery and a sole
  metrics-scrape connection. A preliminary version incorrectly panicked on
  reset/broken-pipe client outcomes; it was rejected, not counted as evidence,
  and the server rejection path was changed from one spawned task per rejected
  socket to an inline bounded write.
- The Goal 4/Goal 8 intersection test passed
  `GOAL8_SHARD_PANIC_ADMISSION 100/100` in a predeclared batch without retries.
  On every run the request permit and `sqring_in_flight_requests` gauge were
  one while the faulted call was paused, returned to zero after the caller got
  `ShardPanicked`, `/readyz` returned 503 while the supervisor was held after
  publishing not-ready, and returned 200 after generation recovery. The first
  preliminary harness run was rejected at run 28 because it sampled the
  separate readiness HTTP connection's RAII counter immediately after client
  EOF but before the server task had dropped that connection guard; replacing
  that instantaneous sample with a bounded zero-count watchdog removed the
  observer race without retrying or relaxing any shard/in-flight assertion.
- The Prometheus endpoint exposes real shard health/load plus request, upstream,
  driver, WAL, snapshot, admission, and shutdown families. Dedicated
  persistence tests prove the WAL and snapshot histograms advance only around
  successful real operations. A tracing capture test finds the same supplied
  correlation ID in transport/gateway, upstream, and native-shard boundary
  spans.
- Workspace Clippy with `-D warnings`, formatting, and diff whitespace checks
  are green. The Goal 7 allowlist is unchanged; only relaxed accepted-SQE and
  attempted-legacy counters were added.
- The first local Docker build downloaded both pinned base-image manifests and
  reached locked release compilation, then Docker Desktop's build filesystem
  returned `EIO` and remounted read-only because the host data volume had only
  124 MiB free. Only the repository's recoverable incremental build cache was
  removed; Docker Desktop was not restarted because doing so could disrupt
  unrelated user containers. The mandatory Linux CI container job performs
  the authoritative build, default-seccomp fallback, endpoint, non-root, and
  SIGTERM smoke evidence.
