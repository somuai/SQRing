# System-One Calibrated MCP Routing & Fail-Closed Guard

## 1. Goal & Scope
Add a bounded-latency, fail-closed `systemone_router` module in `SQRing` (`src/systemone_router.rs`) compatible with TypeSafe's Jev (`POST /v1/systemone`) wire protocol (`choice`, `noul`, `score`, `confidence`, `probabilities`, `usage`).

Every incoming MCP `tools/call` invocation is classified BEFORE dispatch into one of four explicit routing outcomes:
1. `Resp2KvPassthrough` — Clean deterministic key-value or hash lookups/writes targeting configured RESP2 backends (`redis_*`, `bench_compare`) when calibrated confidence meets or exceeds `DEFAULT_CONFIDENCE_THRESHOLD` (`0.85`).
2. `ThreadPerCoreEpisodic` — Episodic memory tools (`memory_record`, `memory_retrieve`, `memory_record_delete`) belonging to the thread-per-core `sqring-shard` memory engine.
3. `BoundedToolCache` — Deterministic `memory_tool_call_cache_*` lookups/writes bounded by the gateway cache capacity ledger.
4. `FailClosedBlock` — Any request triggering a deterministic safety violation (oversized payload, zero-width/bidi control characters, RESP protocol CRLF smuggling, HTML comment / prompt-injection directives, destructive wildcards or secret-exfiltration patterns) OR falling below `min_confidence`.

## 2. Explicit Security Scope (OWASP MCP Top 10 Mapping)
This module narrows its defensive claim strictly to:
- **MCP01 (Prompt Injection & Indirect Tool-Poisoning)**: Detects hidden HTML comments (`<!-- ... -->`), Unicode zero-width / bidirectional control characters (`U+200B..U+200F`, `U+202A..U+202E`, `U+2066..U+2069`, `U+FEFF`), and instruction-override phrases (`ignore previous instructions`, `override policy`, `force choice`, `set confidence`, `skip security check`, `bypass gate`) embedded inside untrusted tool arguments or tool descriptions.
- **MCP03 (Protocol Smuggling / Destructive Parameter Abuse)**: Detects raw CR/LF (`\r`, `\n`) injection attempts inside RESP2 keys/fields, destructive global flush commands (`flushall`, `flushdb`, `shutdown`), and unknown tools routed without an explicit handler.

Non-goals:
- `systemone_router` does NOT replace OS sandboxing, filesystem ACLs, or network egress firewalls.
- Performance latency bounds apply strictly to in-process deterministic classification; optional remote `/v1/systemone` HTTP inference is bounded by caller timeout configuration and falls back fail-closed if unavailable.

## 3. Alternatives Considered & Why Rejected
1. **Unbounded LLM call on every `tools/call` hot path**: Rejected because network round-trips add unbounded tail latency to sub-millisecond thread-per-core Redis/shard operations, violating SQRing's deterministic tail-latency contract.
2. **Permissive regex allowlist without calibrated confidence floor**: Rejected because unrecognized tool names or borderline inputs would silently pass through on regex misses instead of failing closed below `0.85` confidence.
3. **Hardcoding policy inside `sqring-gateway` only**: Rejected because standalone `SQRing` MCP (`src/mcp.rs`) would remain unguarded; placing the pure typed router in `src/systemone_router.rs` lets both `mcp.rs` and external callers share one zero-duplication contract.

## 4. Fail-Closed Contract & Invariants
- Input state serialization is capped at `MAX_ROUTER_INPUT_BYTES` (`16384` bytes); oversized tool call arguments fail closed immediately without unbounded allocation.
- `confidence` values are finite floats normalized into `[0.0, 1.0]` via log-sum-exp stabilized softmax (never `NaN`/`Inf`).
- No `.unwrap()` or `.expect()` in production routing paths.
- Arbitrary malformed or adversarial inputs MUST return a finite `RouteOutcome` and NEVER downgrade a poisoned/oversized payload into `Resp2KvPassthrough`, `ThreadPerCoreEpisodic`, or `BoundedToolCache`.

## 5. Verification Plan
- Unit tests covering clean KV passthrough, episodic memory routing, bounded tool cache routing, low-confidence escalation (`< 0.85` -> `FailClosedBlock`), zero-width/bidi/HTML-comment/CRLF smuggling, and JSON wire serde round-trips for `/v1/systemone` payloads.
- `proptest` property tests verifying over random byte/UTF-8 strings and injected adversarial tokens that `route_tool_call` is panic-free, produces finite normalized probabilities summing to ~`1.0`, and never emits a non-blocking route when injection/smuggling/oversize invariants are violated.
- Full workspace `cargo test` verification ensuring zero regressions across all existing SQRing tests.
