# Goal 13 — MCP gateway security hardening

## Status and scope

This note defines the revised Goal 13 contract. Verification is in progress;
the evidence plan below is not a completion claim. Production changes are
confined to `sqring-gateway`; shard, memory, persistence, and downstream
transport code are unchanged.

The gateway already uses Reqwest and its Tokio runtime machinery for HTTP
upstream calls. This is a known existing exception to the single-runtime
architecture of the native monoio server, **not introduced by Goal 13**.
This goal neither creates another runtime nor removes that existing one.

## Control 1 — Per-tool integrity verification

The gateway maintains a bounded trust-on-first-use (TOFU) ledger. It computes
SHA-256 over deterministic JSON containing the exact `name`, `description`,
`inputSchema`, optional `outputSchema`, and optional `annotations`. Object
member order, including nested annotation keys, is canonicalized; strings and
array order are not normalized. Other fields remain raw `serde_json::Value`,
preserving extensions such as `execution.taskSupport`.

First complete discovery establishes the baseline. Reserved-name discovery
and subsequent ordinary/paginated `tools/list` observations share the verifier.
A changed tool is quarantined: its definition is removed from forwarded
listings, and calls to that name, including cache hits, are rejected.
**Unchanged tools remain listed and callable**; one changed definition does
not quarantine the whole upstream. A structured warning names the tool and
whether its name/catalog membership, description, or schema changed. Complete
discovery also compares membership: a rename appears as a removed and an
added name, not proof that the gateway knows the correspondence between them.

Both the discovery probe and ordinary listing require exactly one correlated
JSON-RPC response. Duplicate or uncorrelated responses are rejected, so an
upstream cannot put an unchecked poisoned definition in an earlier response
and a benign definition in the response the verifier happens to select.

Quarantine lasts for the gateway instance; restarting deliberately establishes
a new TOFU baseline. Adding `annotations` changes the fingerprint input. No
fingerprints are persisted, so there is no stored digest format to migrate;
however, every gateway restart is a fresh trust-on-first-use baseline. Before
deploying this change or restarting a gateway, an operator must verify the
upstream tool catalog, including annotations, because an altered annotation
present at first discovery will be accepted as the new baseline. Detection
requires another observed `tools/list`. This
does not authenticate a publisher, prove the first definition benign, or
detect malicious behavior behind an unchanged definition. Calls are checked
again after an upstream await before accepting the result; this cannot undo
an upstream side effect that already happened.

## Control 2 — Independent structured audit sink

Every gateway `tools/call` attempt is audited, including upstream calls,
native memory calls, opt-in cache hits, and failures. Entries contain a UTC
RFC 3339 timestamp, caller identity, correlation ID, tool name, sanitized
arguments, and status. The emitted statuses are `success`, `tool_error`,
`transport_error`, and `cache_hit`. Gateway rejections map to `tool_error`;
interrupted calls map to `transport_error`, without claiming the upstream
operation was undone.

Caller identity is `RequestContext.cache_agent_id`, supplied by the hosting
admission layer as an agent or session-scoped identity, not authenticated by
this crate. Recursive sanitization traverses objects and arrays. An object
key containing `password`, `secret`, `token`, or `key`, case-insensitively,
has its entire value replaced with `"[REDACTED]"` before sink delivery. This
intentionally matches benign names such as `monkey`; it does not recognize a
secret under an unrelated key or inside arbitrary free text. Original tool
arguments are not changed.

The default sink writes dedicated structured JSONL directly to stderr,
independently of tracing spans and subscriber filters; a tracing filter set
to `off` cannot suppress it. Records carry `event: sqring_gateway_audit` so a
collector can route them independently. The compatibility-named
`TracingAuditSink` uses the same dedicated writer, not tracing events.
An injectable sink supports tests and protected deployment storage. No
unbounded production in-memory audit vector is retained. The emitted record
contains result status, **not raw result bodies**, avoiding a second copy of
upstream secrets or large content in logs. Operators must configure capture,
access control, retention, and rotation; stderr is neither durable nor
tamper-evident by itself, and a blocked sink can backpressure a request.

Sink failure is fail-closed: the caller does not receive a successful result
as if audit delivery succeeded. A non-idempotent upstream/native side effect
may already have happened, so clients must not automatically retry an audit
failure. A pending-call guard attempts an interrupted-call record during
future cancellation or panic unwind; SIGKILL/process abort or an unavailable
sink cannot provide a guaranteed durable audit trail through that guard.

The stdio upstream adapter also owns a separate pending-response guard. If a
caller drops its exchange future, the guard removes that request's pending
slot and releases its active-request count, even when the timeout future is
dropped too. Removal is the ownership check shared with the reader, avoiding
double release when a response and cancellation race. The regression test
predeclares 100 sequential cancellations; its final result must be included
in verification evidence rather than assumed from this design description.

## Control 3 — Upstream result validation

Before forwarding an upstream result or inserting it into the opt-in cache,
the gateway requires a correlated JSON-RPC 2.0 response containing exactly one
of `result` or `error`. A result must be an object with a `content` array;
every element must be an object with a non-empty string `type`. Serialized
result size cannot exceed `GatewaySecurityConfig.max_tool_result_bytes`,
default **1 MiB (1,048,576 bytes)**. This is a configuration default, not a
measurement. Malformed results produce `MalformedUpstream`; oversized
results produce `ToolResultTooLarge`. Results are rejected, never silently
truncated or repaired. Native memory results do not run through this
upstream validator.

Type-specific checks close the original audit example:
`{"type":"text"}` without a string `text` **is rejected**. Known image/audio
blocks require string `data` and `mimeType`; embedded resources require a
string URI and either text or blob; resource links require string name and
URI. Optional `isError` must be boolean and optional `structuredContent`
must be an object. Unknown non-empty content types remain forward-compatible:
their extension-specific required fields are not understood or validated.
This is not full output-JSON-Schema validation, URI safety enforcement,
base64 decoding, malware inspection, or semantic prompt-injection filtering.

JSON-RPC errors must have an integer code and string message and obey the
size boundary; legitimate errors are preserved. Cached upstream results are
revalidated on every hit. A bad cache value is deleted and treated as a miss,
so another native cache insertion path cannot bypass validation. A
quarantined tool cannot bypass its integrity block through a cached result.
Cacheability remains explicitly opt-in per exact tool name, never inferred
from an annotation.

Unsolicited stdio and independent HTTP GET SSE traffic cannot bypass result
validation by masquerading as server messages. Such envelopes must be JSON
objects with `jsonrpc: "2.0"`, a non-empty string `method`, and neither
`result` nor `error`. Responses and request/response hybrids are rejected on
these unsolicited paths. The independent GET SSE adapter does not implement
correlated asynchronous tool-response routing: legitimate responses delivered
only on that independent stream are not supported, rather than being blindly
relayed without this validator. This boundary is implemented in the gateway's
upstream adapters; it does not change the native/downstream transport layer.

## Additional bounded-discovery closure

The earlier cursor-cycle issue is outside the revised minimum control list,
but bounded discovery is already part of this local change rather than
silently left for Goal 14. Discovery rejects repeated cursors and caps a whole
operation at **128 pages, 4 MiB of upstream message data, and 1,024 messages**.
The tool/ledger count has a configurable **4,096-tool** default. These are
resource limits, not benchmark results. A malicious server cannot avoid the
operation bound by inventing a different cursor forever. Tests must cover
both repeated cursors and endless unique cursors before accepting this
closure. If those tests pass, no deferred Goal 14 cleanup item is needed for
that precise defect; residual defects must still be reported explicitly.

## Alternatives rejected

- Global upstream quarantine was rejected because it blocks legitimate peers
  and contradicts the revised per-tool isolation requirement.
- Raw-text fingerprinting was rejected because object order is not semantic.
  Fingerprinting every unknown extension was rejected to preserve Goal 5's
  transparent handling of evolving extension fields.
- Logging only successful upstream calls, excluding native/cache calls, or
  relying on tracing filters was rejected because each loses required audit
  visibility. Unredacted arguments introduce a credential disclosure path.
- An unbounded in-memory audit vector violates the overload-memory bound.
- Removing malformed blocks or truncating oversized results silently changes
  tool semantics; explicit rejection preserves transparency for valid data.
- Automatically accepting a changed definition or clearing quarantine after a
  later apparently benign listing is not operator approval.

## OWASP MCP Top 10 mapping and limits

Category names were verified against primary OWASP pages on 2026-09-13.
These are partial controls in the named categories, not category-wide coverage.

| Control | Category addressed | Exact boundary |
| --- | --- | --- |
| Per-tool TOFU ledger/quarantine | [MCP03:2025 — Tool Poisoning](https://owasp.org/www-project-mcp-top-10/2025/MCP03-2025%E2%80%93Tool-Poisoning) | Detects observed definition/catalog changes after baseline discovery. Does not authenticate publishers, judge first-use trust, or detect unchanged malicious implementations. |
| Independent audit with argument redaction | [MCP08:2025 — Lack of Audit and Telemetry](https://owasp.org/www-project-mcp-top-10/2025/MCP08-2025%E2%80%93Lack-of-Audit-and-Telemetry) | Records caller/tool/status/time and sanitized arguments for native, upstream, and cached calls independently of tracing filters. Does not supply authenticated identity, durable tamper-evident storage, SIEM alerting, or retention policy. |
| Result shape/size and cache-hit validation | [MCP10:2025 — Context Injection & Over-Sharing](https://owasp.org/www-project-mcp-top-10/2025/MCP10-2025%E2%80%93ContextInjection%26OverSharing) | Limits malformed/excessive upstream data entering client context. Does not prevent semantic prompt injection, cross-tenant disclosure in authorized-looking data, or secrets in valid result text. This is not a complete over-sharing defense. |

No protection against other OWASP MCP Top 10 categories is claimed. SQRing
still has no full authentication/authorization system. Client/host enforcement
is required to authenticate callers, approve changed definitions, isolate
privileged tools, and stop an LLM obeying malicious instructions in otherwise
valid text. Audit-key redaction is not redaction of upstream results sent to
clients.

## Prior art and interaction with earlier goals

Dragonfly DB is prior art for thread-per-core, io_uring-backed in-memory
engines. Kong, Traefik Hub, IBM ContextForge, Supergateway, mcp-proxy, and
MetaMCP are part of the MCP gateway/proxy landscape. Mem0, Zep/Graphiti,
Letta (MemGPT), LangMem, and Redis Agent Memory Server address agent memory,
including intelligence layers that SQRing does not implement. Goal 13 adds
no fact extraction, deduplication, consolidation, retrieval-quality claim, or
KV speed claim. The security landscape also includes Docker MCP Gateway,
Runlayer, agentgateway, MintMCP, the Vulnerable MCP Project's tracked
disclosures, and OWASP's MCP work. This goal does not claim to match their
broader policy, identity, or governance features.

- Goal 5 raw-JSON transparency remains for unchanged legitimate tools and
  well-formed results, with the existing explicitly opt-in agent-scoped cache.
- Goal 4 routing and `CrossShardUnsupported` are untouched; existing native
  operations remain single-agent, with no new multi-key operation.
- Goal 8 correlation IDs still use existing upstream spans; mandatory audit
  is an independent path using the same request context.
- Goal 7's io_uring inventory is unchanged by gateway-only work; neither
  driver configuration's regression gate is waived.

## Evidence plan — not yet completion evidence

Deliberately misbehaving mock upstreams must establish:

1. Description/schema changes block only the changed tool, while unchanged
   peers remain usable and repeated unchanged discovery remains valid.
2. Every upstream/native call and cache hit has required audit fields,
   correct status, and recursive case-insensitive key redaction.
3. Missing type, missing required text, and oversized results are rejected
   before delivery/cache insertion; legitimate raw results pass unchanged.
4. Bad cached values cannot bypass validation, and quarantine cannot be
   bypassed through cache hits or already-awaited upstream results.
5. Repeated/endless unique cursors terminate within whole-operation bounds;
   concurrent discovery and cancellation tests exercise relevant race/drop
   paths with predeclared counts and no retries.
6. Property tests generate malformed/near-valid responses and check
   canonical-fingerprint invariants, not only fixed examples.
7. Duplicate listing responses and response-shaped unsolicited stdio/GET SSE
   messages cannot bypass the correlated-response validator. One hundred
   sequential stdio exchange cancellations release their pending slots.

Then the pinned independently built
`@modelcontextprotocol/server-everything` regression suite must remain green.
Final verification reruns format, build, the full suite, clippy, clean-profile
memory coverage at least 90%, registered-buffer/fallback paths, container
smoke, MCP Inspector, and benchmark/soak gates. Record the exact commit, final
CI conclusions, real test counts, and rejected preliminary runs before
marking Goal 13 complete. No passing result or performance measurement is
asserted by this evidence plan.

## Local verification record — 2026-09-13

The final gateway suite includes 29 unit/property tests, four existing
independently-built Everything-server regressions, and nine public security
tests. The public tests include 100/100 predeclared conflicting-discovery
trials and 100/100 in-flight rug-pull trials, with zero retries. A separate
unit test drops 100 pending stdio exchanges and asserts both the pending map
and active-request count return to zero each time. Live HTTP GET SSE testing
rejects a forged response while delivering legitimate notifications before
and after reconnect.

Local verification ran format check, workspace/all-target build, full
workspace/all-target tests, and clippy with warnings denied, in that order;
all passed. Clean coverage using the existing CI command
`cargo llvm-cov --locked --package sqring-memory --lib --summary-only --fail-under-lines 90`
after `cargo llvm-cov clean --workspace` passed at **98.67% lines**
(1,877 lines, 25 missed). The full registered-buffer-feature workspace suite
also passed on macOS; this proves fallback regression behavior, not Linux
fixed-buffer execution. The existing Linux CI driver-specific jobs remain
required and no CI conclusion is asserted here yet.

Rejected intermediate evidence is retained explicitly: an early local
coverage invocation accidentally omitted CI's `--lib` scope and included
the benchmark executable, producing 89.42% total while the library itself
was 98.67%. It was not accepted as the existing library gate; the clean exact
CI-scope rerun above supplies that evidence without changing thresholds or
exclusions. Two initial unit assertions expected raw audit result bodies
from the superseded contract; they failed and were changed to assert the
revised status-only contract. No concurrency retries or tolerances were added.

Final review of implementation commit `aa42b409` found that reader EOF or
malformed-input shutdown removed pending slots without decrementing their
active-request count. The reader now decrements once for each slot it owns
while draining, before notifying the caller. The cancellation guard cannot
double-decrement a slot already removed by the reader. The new subprocess
regression passed 100 EOF and 100 malformed-envelope trials with zero retries,
asserting both pending-map length and active count return to zero. This was
an actual cleanup defect, not merely missing coverage; `aa42b409` is not the
final acceptance commit. Full local verification is repeated after the fix.
