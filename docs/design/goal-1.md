# Goal 1 — native agent-memory data model

## Decision

Goal 1 uses a record-oriented native memory model. `sqring-memory` is a
single-threaded, in-memory reference crate containing a bounded-retention
episodic log, a brute-force cosine-KNN index attached to its records, and a TTL-aware
tool-call-result cache. It performs no I/O, starts no threads, owns no
Redis/Dragonfly state, and exposes no MCP transport. Goal 4 will shard this
reference behavior; Goal 6 will make its native state durable.

The store has explicit per-agent record-retention, cache-entry, and
vector-dimension limits. A valid record write at an agent's retention cap
evicts that agent's oldest record (and its embedding, if present) before
inserting the new one; another agent's records are never considered. Validation
happens before eviction, so an invalid request cannot discard retained memory.
This avoids both unbounded sustained growth and permanent write failure for an
active agent.

## Why record-oriented tools

The public tools operate on agent-facing memory records rather than exposing
independent vector mutations. This mirrors the high-level add/retrieve/list
shape of [Mem0's memory API](https://docs.mem0.ai/api-reference), the
session-level add/get shape of [Zep's Memory API](https://help.getzep.com/v2/memory),
and the working/long-term memory service interface described for
[Redis Agent Memory Server](https://redis.io/docs/latest/develop/use-cases/agent-memory/).
It does not imply comparable memory intelligence: SQRing does not perform fact
extraction, deduplication, consolidation, or reranking.

More importantly, it prevents an LLM-driven caller from appending an episode
and then forgetting a separate embedding-upsert call. When `vector` is
supplied, `memory_record` validates it and atomically creates the episode and
its index entry; on any failure neither exists. When no vector is supplied,
the operation is intentionally a plain episodic append. Option A's independent
primitives remain more flexible for raw-document indexing and re-embedding,
but do not guard against this partial-write failure mode.

## Data-model contract

- Every operation is scoped by a non-empty `agent_id`. This is the tenancy
  boundary and the future Goal 4 shard-routing key.
- Record IDs are monotonically increasing positive integers. `created_at` and
  cache `expires_at` are RFC 3339 UTC timestamps.
- `max_records` is a **per-agent** retention cap. Once an agent reaches it, a
  later valid `memory_record` rolls off that agent's oldest record and any
  attached embedding. Explicit deletion uses the same cleanup path. Record-ID
  exhaustion remains an independent, terminal allocation failure.
- Both record deletion and retention eviction remove the ID from that agent's
  chronological index before retrieval. A retrieval limit therefore applies to
  live records rather than stale index entries.
- `metadata` is a JSON object and defaults to `{}`.
- An optional vector must be non-empty, finite, and within the configured
  dimension limit. The first indexed record for an agent establishes that
  agent's dimension; later vectors and semantic queries for that agent must
  have the same dimension.
- `arguments` must be a JSON object. Cache identity is the canonical JSON
  serialization of `(agent_id, tool_name, arguments)`, with object keys sorted
  recursively. Equivalent objects with different member order therefore share
  an entry.
- `result` is retained as an opaque JSON object in MCP `CallToolResult` form;
  the model does not reduce it to text and so preserves structured results and
  errors. Transport-level MCP validation belongs to Goal 3.
- Cache entries expire on read and are evicted deterministically by earliest
  expiry (then canonical key) when the configured cache-entry cap is full.

## Finalized MCP tool schema

All schemas below are JSON objects. `limit` defaults to `10`, must be a
positive integer, and may not exceed the server's configured retrieval bound.
The server will translate the typed errors in the final section into JSON-RPC
invalid-params or application errors when these methods are exposed in Goal 3.

### `memory_record`

Append an episodic record. With `vector`, append and index are atomic; without
it, this is a log-only append. At the configured per-agent retention cap, a
valid append first rolls off the calling agent's oldest record and associated
embedding.

| Field | Type | Required | Meaning |
| --- | --- | --- | --- |
| `agent_id` | string | yes | non-empty memory tenant key |
| `content` | string | yes | non-empty episodic text |
| `vector` | number[] | no | finite embedding vector |
| `metadata` | object | no | application metadata, default `{}` |

Returns `{ "id": integer, "created_at": string, "vector_indexed": boolean }`.

### `memory_record_delete`

Explicitly remove an episodic record that a caller knows is stale. This is
needed in addition to bounded retention: rolling off the oldest record does not
let a caller remove one specific record now.

| Field | Type | Required | Meaning |
| --- | --- | --- | --- |
| `agent_id` | string | yes | non-empty memory tenant key |
| `record_id` | integer | yes | positive record ID |

Returns `{ "deleted": boolean }`. A record owned by another agent, or an
unknown ID, returns `false` and leaves all state unchanged.

### `memory_retrieve`

Retrieve memory for one agent. It has two modes:

- With `query_vector`, search only the agent's indexed records by cosine
  similarity, descending score; ties use ascending record ID.
- Without `query_vector`, return the agent's most recent records in reverse
  chronological append order, including records that have no vector.

| Field | Type | Required | Meaning |
| --- | --- | --- | --- |
| `agent_id` | string | yes | non-empty memory tenant key |
| `query_vector` | number[] | no | finite vector for semantic retrieval |
| `limit` | integer | no | maximum result count, default `10` |

Returns `{ "records": [record...] }`, where each `record` contains `id`,
`agent_id`, `content`, `metadata`, `created_at`, `vector_indexed`, and (only
for semantic retrieval) `similarity`.

### `memory_tool_call_cache_put`

Store or replace one explicitly managed tool-call result.

| Field | Type | Required | Meaning |
| --- | --- | --- | --- |
| `agent_id` | string | yes | non-empty memory tenant key |
| `tool_name` | string | yes | non-empty MCP tool name |
| `arguments` | object | yes | tool-call arguments |
| `result` | object | yes | opaque MCP `CallToolResult` JSON object |
| `ttl_ms` | integer | yes | positive cache lifetime in milliseconds |

Returns `{ "expires_at": string, "replaced": boolean }`.

### `memory_tool_call_cache_get`

Look up a non-expired cached result using `agent_id`, `tool_name`, and
`arguments` (all required and with the same types as cache put). Returns
`{ "hit": false }` or `{ "hit": true, "result": object, "expires_at": string }`.

### `memory_tool_call_cache_delete`

Explicitly remove a result that a caller knows is stale. It accepts the same
required key fields as cache get and returns `{ "deleted": boolean }`. This is
intentional: TTL handles time-based expiry, while callers need deterministic
invalidation after a known upstream state change.

## Error contract

The crate returns typed errors, never silently substitutes values:

| Error | Condition |
| --- | --- |
| `InvalidInput` | empty identifiers/content, non-object metadata or arguments, zero TTL/limit, or non-object result |
| `CapacityExceeded` | vector-dimension/retrieval bound or shard-wide agent/record budget is exceeded; per-agent retention rolls over |
| `RecordIdExhausted` | no further monotonic record ID can be allocated; retention cannot resolve ID-space exhaustion |
| `NonFiniteVector` | a vector contains `NaN` or infinity |
| `EmbeddingDimensionMismatch` | a vector or query differs from the agent's established dimension, or an internal cosine comparison receives unequal lengths |

Per-agent retention remains eviction-on-write: when that agent reaches
`max_records`, its own oldest record (and embedding) is removed before insert.
The process budget is a distinct hard ceiling: when the owning shard's
`max_agents` or `max_total_records` quota is exhausted, a write returns
`CapacityExceeded` with resource `agents per shard` or `records per shard`.
Those limits are not silently converted into cross-agent eviction.
`RecordIdExhausted` remains distinct because no retention policy can create a
new monotonic ID after that space is exhausted.

## Alternatives rejected

- **Independent episodic/vector primitives (Option A):** rejected for the
  agent-facing schema because it allows an episode and its vector to diverge.
- **Multi-threading now:** rejected because Goal 1 is the single-threaded
  reference; thread-per-core ownership is Goal 4.
- **Native WAL/snapshots now:** rejected because native-memory persistence is
  precisely the scope of Goal 6.

## Verification

The CI workflow enforces the complete workspace build/test/clippy/format suite
and runs:

```sh
cargo llvm-cov --package sqring-memory --lib --summary-only --fail-under-lines 90
```

On 2026-08-11, that command passed with 16 unit/property tests and **97.00%
line coverage** (776 of 800 executable lines). The result is measured locally
on this workspace; it is not a performance claim.
