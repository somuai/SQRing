# Goal 3 — stdio and Streamable HTTP transport

## Decision

SQRing will expose two **exclusive** modes in the existing server binary:

- `stdio` is the default, retaining the current line-delimited JSON-RPC
  behavior and its advertised MCP revision, `2024-11-05`.
- `--transport http --listen 127.0.0.1:PORT` starts a Streamable HTTP endpoint
  at `/mcp`, advertising `2025-03-26`. It supports POST JSON-RPC, session
  creation and deletion, and session-scoped GET SSE streams.

Mode selection is intentional. A stdio server is a child process whose standard
input is consumed by the caller; an HTTP server is a long-lived listener. A
single invocation therefore owns one transport, while the same request handler
and tool surface are used by both. The default invocation remains stdio, so an
existing MCP client sees the same protocol revision, newline framing, tool
schemas, results, and errors that it saw before this goal.

The HTTP mode implements the Streamable HTTP transport introduced in MCP
`2025-03-26`, rather than the deprecated `2024-11-05` HTTP+SSE transport. The
two revisions are deliberately not conflated: `2024-11-05` remains the stdio
compatibility contract, while HTTP initialization must negotiate
`2025-03-26`. Supporting the deprecated two-endpoint HTTP transport would add
another externally visible protocol without serving the requested transport.

Goal 11 later extended this same transport to negotiate `2025-06-18` and
`2025-11-25` for the current official Inspector CLI while preserving
`2025-03-26`. Sessions retain the negotiated revision, and subsequent requests
on either newer revision must supply the matching `Mcp-Protocol-Version`
header. The older HTTP revision remains covered by the original Goal 3
conformance suite.

### Current MCP revision compatibility note (checked 2026-10-13)

SQRing's Streamable HTTP implementation targets the pre-`2026-07-28`
initialize/session model: clients initialize, receive `Mcp-Session-Id`, and
send it on later requests. MCP `2026-07-28` retires that exchange and session
header and instead uses stateless per-request metadata, `Mcp-Method`/`Mcp-Name`
routing headers, and MRTR for server-to-client round trips. The release
announcement establishes a formal twelve-month minimum deprecation window, but
its text calls initialize/session **retired** and specifically assigns the
twelve-month statement to Roots, Sampling, and Logging (and a year-long off-ramp
to legacy HTTP+SSE). This document therefore does not claim a twelve-month
compatibility grace period for the old initialize/session behavior. Supporting
the current stateless/MRTR model is tracked as a protocol-compatibility item;
under the present release plan it is not a prerequisite for Goal 15 preparation.
This is a disclosed interoperability gap, not a conformance claim.

Sources: [MCP 2026-07-28 release announcement](https://blog.modelcontextprotocol.io/posts/2026-07-28/),
[versioned specification](https://modelcontextprotocol.io/specification/2026-07-28),
and [transport requirements](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports).

## Runtime bridge

Both modes run on the process's one `monoio` executor.

- In stdio mode, the existing `BufRead::lines` loop runs inside the
  `#[monoio::main]` future and dispatches each complete line to the shared MCP
  handler. The standard-library read is blocking, but that is acceptable in
  this exclusive child-process mode: there is no HTTP accept loop to starve.
- In HTTP mode, a `monoio::net::TcpListener` accepts connections and
  `monoio-http` parses and writes HTTP/1.1 on tasks spawned by that same
  executor. A request is parsed, validated, and dispatched to the same MCP
  handler without a channel, a background Tokio runtime, or a cross-runtime
  adapter. GET SSE responses use monoio's chunked response support and a
  monoio timer to bound their idle heartbeat lifetime, so a disconnected
  client cannot leave an unbounded background task behind.

`rmcp` is used for the MCP `ProtocolVersion` model types. Its ready-made
Streamable HTTP server is intentionally not used: it is a Tokio/Tower service,
and monoio's io_uring driver cannot be combined with its Tokio compatibility
layer. Running it beside monoio would create exactly the unmanaged second
transport runtime this goal excludes. The pre-existing `bench_compare` tool
constructs a short-lived Tokio runtime only to measure the Redis Tokio baseline;
it neither accepts transport traffic nor bridges HTTP requests, and is unchanged
by this goal.

## HTTP behavior

The endpoint is bound to loopback by default and validates any supplied
`Origin` against its local listener authority. POST requires both
`application/json` and `text/event-stream` in `Accept`; a request response is
returned as `application/json`, which Streamable HTTP permits when only one
response is produced. A GET with a valid session returns a chunked
`text/event-stream` heartbeat stream. This server has no server-initiated MCP
messages yet, so that stream carries no JSON-RPC response or notification and
ends after its bounded idle period; Streamable HTTP permits the server to close
a GET SSE stream at any time. It exists for standards-compliant clients that
open an SSE channel and for the session/disconnect lifecycle.

HTTP initialization creates a cryptographically random UUIDv4
`Mcp-Session-Id`. Every later POST, GET, and DELETE must carry that ID. Missing
IDs receive `400`, unknown or deleted IDs receive `404`, and DELETE returns
`204` after removing the local session. An SSE disconnection does not cancel
the session or a tool request: MCP specifies explicit cancellation separately.
Session state is process-local and intentionally minimal in this goal.

Request bodies are capped at 1 MiB and malformed JSON or invalid JSON-RPC
envelopes receive a finite `400` JSON-RPC error response. Notifications receive
`202` with no body. Batches are supported for the `2025-03-26` revision; a
batch containing only notifications receives `202` and a batch containing
requests receives a JSON response array.

The stdio transport applies the same JSON-RPC input-error contract rather than
silently dropping malformed lines: invalid JSON (including invalid UTF-8 line
bytes) emits a JSON-RPC Parse Error with `id: null`, code `-32700`, and message
`Malformed JSON`; a syntactically valid but structurally invalid JSON-RPC
envelope emits Invalid Request with `id: null`, code `-32600`, and message
`Invalid JSON-RPC request`. The line loop continues after either response, so a
client can distinguish rejection from a lost or still-processing request.

## Alternatives rejected

- **Tokio + Axum/Tower + rmcp Streamable HTTP service:** rejected because it
  would make a second async runtime own the HTTP transport while monoio owns
  the RESP client. Monoio's io_uring configuration deliberately cannot be
  linked with Tokio compatibility, so an adapter would not be clean or safe.
- **A Tokio-only server with a monoio sidecar:** rejected for the same
  ownership problem, and because it would turn each request into a
  cross-runtime message-passing operation before Goal 4 defines ownership and
  supervision.
- **Deprecated `2024-11-05` HTTP+SSE endpoints:** rejected because Streamable
  HTTP replaces them and the existing `2024-11-05` stdio behavior is preserved
  without claiming HTTP compatibility it does not provide.
- **Stateless HTTP:** rejected because the goal requires session lifecycle and
  abrupt-disconnect evidence. The small local session registry supplies a clear
  lifecycle without inventing persistence ahead of Goal 6.

## Evidence plan

The test harness starts the compiled server process and uses real TCP client
connections; it does not call the handler directly for conformance or load
claims. It verifies initialize, `tools/list`, and tool-schema parity on stdio
and HTTP; HTTP session creation, SSE disconnect, and DELETE; invalid origin,
headers, body, JSON, and JSON-RPC envelopes; property-based fuzz tests of both
the stdio line parser and HTTP body parser; and release of the SSE lease after
an idle stream's bounded lifetime. Each parser corpus contains arbitrary bytes
and single-byte corruptions of a near-valid JSON-RPC envelope. Each of the four
property cases runs 512 generated inputs and accepts only a parsed value or a
finite clean parse error. The load sweep issues real HTTP `tools/list` requests
at N = 10, 100, 1000, then increasing ceiling candidates, recording elapsed
time, success/error counts, and p50/p95/p99 client-observed latency. The
resulting degradation point is recorded only after the live run.

## Measured live sweep

On 2026-08-13, `cargo test --test goal3_live
live_server_concurrency_sweep_uses_real_tcp_clients -- --nocapture` exercised
the compiled debug server over loopback TCP on a macOS 27.0 ARM64 host (12
logical CPUs, 24 GiB RAM, `ulimit -n` 1,048,575). Each client opened a real
connection for `initialize`, received an `Mcp-Session-Id`, synchronized with
the other clients, then opened a second real connection for `tools/list` with
that session ID. The server did not need Redis for either method. Latencies are
client-observed per post-initialization `tools/list` request.

| Concurrent initialized sessions | Successes | Errors | Total elapsed | p50 | p95 | p99 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 10 | 10 | 0 | 4 ms | 1.720 ms | 2.268 ms | 2.268 ms |
| 100 | 100 | 0 | 29 ms | 9.599 ms | 14.458 ms | 14.877 ms |
| 1,000 | 1,000 | 0 | 258 ms | 78.316 ms | 128.955 ms | 133.392 ms |
| 2,000 | 2,000 | 0 | 516 ms | 156.880 ms | 256.574 ms | 265.348 ms |
| 4,000 | 4,000 | 0 | 1,036 ms | 314.544 ms | 513.948 ms | 531.629 ms |
| 8,000 | 8,000 | 0 | 2,126 ms | 648.219 ms | 1,069.372 ms | 1,105.837 ms |

For this bounded loopback probe, degradation is defined before interpreting the
table as the first tested concurrency with p99 at or above one second. The
determined point is therefore **8,000 sessions**; 4,000 is the largest tested
level below that operational threshold. There were zero transport errors at
both levels. These numbers characterize only this debug-build `tools/list`
workload on this host; they are not server throughput, Redis tool-call, or
production multi-tenant capacity claims. Goal 11 owns the broader benchmark
methodology and regression conclusions.

An immediate second execution of the same live sweep again returned zero
errors at every level, with p99 ranging from 526.078–531.629 ms at 4,000 and
from 1,057.882–1,105.837 ms at 8,000. It confirms the recorded threshold while
also showing why these are run-specific observations rather than a general
capacity promise.

Those rows preserve the original Goal 3 measurement and methodology. During
Goal 7's repeated-regression investigation, the harness was corrected to
separate host TCP setup limits from server request concurrency: it now creates
one valid shared session, establishes N real sockets before the measured
barrier, and then issues N simultaneous `tools/list` requests. A fresh server
destination is used at each N. The correction does not retroactively replace
the table above with faster, non-comparable timings; its repeated-run evidence
and the reason for the change are recorded in `goal-7.md`.

Final verification on the same checkout passed `cargo build --workspace
--all-targets`, `cargo test --workspace --all-targets --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings`, and `cargo fmt --all
-- --check`. The existing `sqring-memory` coverage gate also remained above its
Goal 1 requirement at 97.08% line coverage (964/993 lines).

## Prior-art context

[DragonflyDB](https://www.dragonflydb.io/) is the relevant fast in-memory
thread-per-core and io_uring-oriented engine reference; this goal does not
claim its throughput or clustering capabilities. MCP gateways and proxies such
as [Kong](https://konghq.com/), [Traefik Hub](https://traefik.io/traefik-hub/),
[IBM ContextForge](https://github.com/IBM/mcp-context-forge),
[Supergateway](https://github.com/supercorp-ai/supergateway),
[mcp-proxy](https://github.com/sparfenyuk/mcp-proxy), and
[MetaMCP](https://github.com/metatool-ai/metamcp) focus on aggregation or
governance rather than this native transport implementation. Agent-memory
frameworks—including [Mem0](https://mem0.ai/), [Zep/Graphiti](https://www.getzep.com/),
[Letta](https://www.letta.com/), [LangMem](https://langchain-ai.github.io/langmem/),
and [Redis Agent Memory Server](https://github.com/redis/agent-memory-server)—
address memory intelligence or Redis-backed MCP memory tiers; SQRing makes no
retrieval-quality claim against them. The [OWASP MCP Top 10](https://owasp.org/www-project-mcp-top-10/),
the [Vulnerable MCP Project](https://github.com/vulnerable-mcp/vulnerable-mcp),
and MCP security gateways including Docker MCP Gateway, Runlayer, agentgateway,
and MintMCP motivate later gateway security controls; this goal's transport
controls are limited to loopback binding, Origin validation, and bounded input.
