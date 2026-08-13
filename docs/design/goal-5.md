# Goal 5 — transparent MCP gateway mode

## Decision

SQRing will add a `sqring-gateway` crate above `sqring-shard`. The gateway
accepts raw JSON-RPC messages, forwards every method by default, and intercepts
only `tools/list` and `tools/call`. `tools/list` preserves every upstream Tool
object verbatim and appends the six native memory tools finalized in Goal 1.
`tools/call` routes those reserved names to `ShardedMemory`; every other tool
is forwarded unchanged unless its exact name has an explicit cache policy.
An upstream collision with a reserved memory-tool name fails discovery clearly:
silently shadowing, renaming, or emitting duplicate names is not transparent.

Protocol envelopes and upstream Tool/results stay as `serde_json::Value`.
The pinned `rmcp` protocol types remain useful for constants and validation,
but are not used to round-trip unknown upstream fields. This is required by the
real reference server: its Tool objects contain `execution.taskSupport`, which
the currently pinned `rmcp` Tool model does not preserve.

The crate supports two upstream connectors:

- a stdio subprocess hub with generated upstream request IDs, a pending-response
  table, bounded line size, separate stderr draining, and notification relay;
- a Streamable HTTP connector that retains `Mcp-Session-Id`, accepts either
  JSON or SSE POST responses, sends the negotiated `MCP-Protocol-Version`, and
  opens and reconnects the session's GET SSE stream for server-initiated
  messages.

The stdio connector cannot assume that the next stdout line answers the last
request. The independently-built Everything server emits tool-list changes
during initialized handling and progress notifications before a long-running
tool response. Responses are therefore correlated by JSON-RPC ID, and a
dedicated bounded relay carries unsolicited messages even while the downstream
is otherwise idle. During an active stdio request, preceding notifications and
the correlated response are emitted as one ordered bundle, so separate output
threads cannot reverse progress and completion. Non-intercepted requests,
notifications, client responses, and JSON-RPC batch members pass through raw;
intercepted batch members still receive the same tool injection/routing rules.
Both upstream transports and downstream stdio enforce a 4 MiB framing limit
during reads, and timed-out pending slots are removed, so malformed or silent
peers cannot create an unbounded accumulation path.

## Tool injection and caching contract

The reserved tools are `memory_record`, `memory_record_delete`,
`memory_retrieve`, `memory_tool_call_cache_put`,
`memory_tool_call_cache_get`, and `memory_tool_call_cache_delete`. Listing is
not enough: integration tests record and retrieve through the gateway to prove
the tools reach the sharded native-memory layer.

Gateway result caching is strictly opt-in by exact upstream tool name. It is
never inferred from `readOnlyHint`, `idempotentHint`, descriptions, or any other
upstream annotation. A cache policy supplies a positive TTL. The cache key uses
the configured caller/agent identity, exact tool name, and canonically ordered
arguments. On a hit, the stored upstream `tools/call` result is returned without
changing the client-visible result. On a miss, the request is forwarded and
only a successful object result whose `isError` is not true is stored. Transport
errors and tool errors are never cached. Cache lookup or write failure fails
open to the upstream call so the gateway does not turn an optional optimization
into an availability dependency. Unmarked tools do not even issue shard-cache
operations. Before an automatic cache write, the response must also be a
well-formed JSON-RPC 2.0 result with the expected request ID and no simultaneous
error, and its value must have a valid MCP CallToolResult shape; malformed or
mismatched upstream results are never admitted to cache. Intercepted JSON-RPC
notifications remain response-free, including when they appear in a batch.

## Alternatives rejected

- Typed deserialize/re-serialize of every Tool and CallToolResult was rejected
  because it would discard extensions and violate byte/value transparency.
- Sequential “write a line, read a line” stdio proxying was rejected because
  the third-party server emits `tools/list_changed` after initialized and
  progress notifications before a long-running tool response.
- Caching every read-only or idempotent upstream tool was rejected because the
  project contract is explicit opt-in only; annotations are not cache consent.
- Silently overriding an upstream tool whose name starts with `memory_` was
  rejected because the original server would no longer behave identically.
- A self-written fake as the passthrough evidence was rejected by the Goal. Unit
  fakes remain useful for edge cases, but completion depends on the pinned real
  third-party server.

## Independent upstream and evidence plan

The mandatory upstream is the official independently-built
`@modelcontextprotocol/server-everything@2026.7.4`, from commit
`6dd0a683e198783e30feabf7abaf42f925bd18b1` in the Model Context Protocol
servers repository. The npm integrity is
`sha512-ydMW/M6rk9tK23b+U38trsNLHhd5eF+ntiv2Vr+RPMDhbiKY/IKrZU25ukvSXVPUBvy7TxTPWpeV4KcYcXg72w==`.
Its source license records the repository's MIT-to-Apache-2.0 transition, with
documentation under CC-BY-4.0. CI installs the committed lockfile and tests the
installed server directly; the suite fails rather than skips if it is absent.

Direct and proxied sessions must deep-compare all original `tools/list` objects,
ordinary `echo`, structured content, image content, invalid-argument behavior,
and a non-intercepted method. The gateway result may differ only by the six
appended memory tools. Both stdio and Streamable HTTP upstream connectors are
covered. External processes use bounded response deadlines and kill-and-wait
cleanup. Parsers receive property tests over arbitrary and corrupted framing.

For the cache test, only the real server's `trigger-long-running-operation` is
marked cacheable. After warm initialization, the first identical call is a
miss and the second a hit; results must be deeply identical, both elapsed times
and their difference are printed, and the hit must be less than half the miss.
These are fixture-specific latency observations, not general throughput claims.
For the negative test, `toggle-simulated-logging` remains unmarked: identical
calls must return Started then Stopped, proving both reached upstream. A unit
test also verifies that read-only annotations do not enable caching.

The full workspace suite remains the standalone regression gate. An explicit
binary test also starts SQRing with no gateway arguments and checks its existing
stdio initialization and tool surface, proving gateway wiring did not change
the default mode.

## Verified result

The final local evidence run used an Apple M4 Pro (12 logical CPUs, 24 GiB RAM)
on arm64 Darwin 27.0.0. The pinned Everything server's explicitly marked
`trigger-long-running-operation` produced an identical result on miss and hit;
the miss took **207.359792 ms**, the hit took **166.250 µs**, and the observed
difference was **207.193542 ms**. Shard command counters independently showed
two native operations for the miss (lookup plus put) and one for the hit
(lookup), rather than inferring cache disposition from latency alone. This is
one fixture-specific latency observation, not a throughput result or a general
performance claim.

The same real-server suite deep-compared every original Tool object and the
results/errors for text, structured content, image content, invalid arguments,
and `resources/list`; the only tools/list delta was the exact six finalized
memory schemas. It exercised stdio and Streamable HTTP upstreams, the HTTP GET
SSE relay, ordered stdio progress-before-response delivery, and actual native
record/retrieve calls. The negative cache test called the unmarked stateful
`toggle-simulated-logging` twice and observed Started then Stopped while the
shard processed count stayed unchanged, proving both calls reached upstream and
neither touched the cache.

## Honest positioning

Kong, Traefik Hub, IBM ContextForge, Supergateway, mcp-proxy, and MetaMCP are
existing MCP gateway/proxy projects centered on aggregation, connectivity, or
governance. SQRing's narrower delta in this goal is transparent raw-protocol
passthrough plus injection of its Rust thread-per-core native-memory tools and
explicitly configured local result caching. This goal does not claim broader
governance, security, interoperability, or performance superiority over those
gateways. Mem0, Zep/Graphiti, Letta, LangMem, and Redis Agent Memory Server
remain the relevant agent-memory systems; SQRing still makes no memory-
intelligence or retrieval-quality claim against them. DragonflyDB remains the
thread-per-core engine prior art. OWASP MCP Top 10, Vulnerable MCP disclosures,
Docker MCP Gateway, Runlayer, agentgateway, and MintMCP motivate Goal 13's
security controls; this goal does not claim those controls before they exist.
