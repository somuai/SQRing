# Code Mode above SQRing, not inside its shards

Post-submission experiment, 2026-11-20. No change to the tagged submission, gateway defaults or W2/T9 criteria.

## Decision

Use programmatic tool composition to reduce the intermediate data an agent must read. In a future deck workflow, code could search for a design, select its exact title, inspect matching metadata and return just the selected fields. Keep actual edits outside the first experiment. One search followed by an identical search is primarily a cache experiment; it is a poor test of composition.

Cloudflare describes generating TypeScript interfaces from tools, executing agent-written code in an isolate, and exposing tools through bindings rather than handing secrets to that code ([original article](https://blog.cloudflare.com/code-mode/)). Our proposed split:

    agent → isolated executor → capability broker → existing SQRing gateway → upstream MCP

The executor handles loops and projections. The broker owns identity, deadlines and call budgets. The gateway still owns upstream communication, integrity checks, explicit cache policy and audit. Do not put a JavaScript runtime in a shard, expose a shell, or let generated code choose its upstream. A constrained declarative workflow is the fallback if isolation cannot be demonstrated. Direct MCP stays the baseline for simple calls.

## Delivery gates

1. **Catalog contract (initial spike).** Translate one operator-reviewed, zero-input fixture tool from an MCP catalog into a deterministic TypeScript declaration. Ignore other names and untrusted prose; reject missing, duplicate, changed or unsupported definitions. No executor, network, model or credential required. The spike accepts a single complete catalog, not pagination. Run the fixture tests below.
2. **Gateway-connected adapter.** Discover via SQRing's filtered tools/list, not the upstream. Bind a reviewed catalog digest and principal to a short-lived invocation; recheck the gateway on every tools/call. Invalidate on catalog change, reconnect or page failure. Extend only explicitly supported schema shapes and validate arguments and results at runtime; TypeScript alone is not validation. Prove rejection, cancellation, quarantine, unchanged-tool availability and tenant separation over stdio before adding HTTP. See crates/sqring-gateway/src/lib.rs and audit.rs.
3. **Isolation decision.** Prototype a disposable isolate outside the Rust process with no network, filesystem, environment, credentials or general-purpose RPC. Compare Cloudflare's hosted executor against an offline declarative runner; evaluate residency, operational cost and portability before deployment. The only host capability is a broker-owned, explicitly allowlisted read. Bound CPU, wall time, memory, call count, parallelism, response bytes and final output. Abort outstanding calls on expiry; never retry mutations. Require negative tests for each limit and fault-injection under concurrent cancellation. No live account until these pass.
4. **Demonstration.** Start with deterministic search → filter → project over synthetic deck metadata; assert identical selected records in ordinary and programmatic paths, including empty and ambiguous matches. Audit each subcall with invocation ID, tool, disposition and duration; omit payloads and tokens. A Canva trial requires separate read-only authorization, matching upstream, and route evidence.
5. **Evaluation before adoption.** Pre-register fixtures, sizes, model/version, task rubric and stopping rules before timing. Compare direct MCP, classic SQRing, and programmatic SQRing with cache disabled, same upstream responses and alternating order. Score answer equivalence first. Record model turns, reported input/output tokens, upstream calls, model-visible bytes, failures and end-to-end latency separately from gateway service time. Report paired differences with intervals, cold start separately and a single-call negative control. Test caching in a separate condition. No inferred token counts, speedup or retrospective W2/T9 result.

Run first-stage checks: `python3 -m unittest discover -s demo/code_mode -p 'test_*.py' -v`. This is a fixture contract, not a general MCP schema compiler. See the [existing related-work discussion](goal-3.md) for engines, gateways, agent memory systems and security context.

## Post-submission product decision

Keep an ordinary MCP entry point regardless of the experiment's outcome. **Portability is an acceptance criterion:** existing stdio consumers must run with no account, SDK, or configuration change. A Cloudflare-hosted executor, if selected, is one deployment adapter, not the system of record. Its loss should disable composed invocations, not interrupt existing memory reads or direct gateway calls. Do not transparently replay a partially completed workflow via the fallback.

**Compatibility before branding:** certify a version/transport matrix using negotiated revisions and official client fixtures. Do not silently upgrade protocol constants: the [July 2026 specification announcement](https://blog.modelcontextprotocol.io/posts/2026-07-28/) changes HTTP semantics. A successful session against our older fixture does not certify current HTTP interoperability.

**Release sequence:** (1) locally reproduce semantic and audit parity through the native binary; make it a required assertion in the existing Rust checks job after the build. (2) Test out-of-process execution against fixture-only credentials and the isolation gates above. (3) Run a limited, opt-in pilot, with a kill switch that stops new composed calls. (4) Publish the frozen workload and scorer, collect held-out trials and release artifacts including negative results. Keep feature adoption separate from paper acceptance. Roll back on any unauthorized call, unexpected side effect, or cross-principal result. Retain ordinary MCP if composition offers no reproducible advantage over a fixed workflow.

**Telemetry gap:** the current stderr audit sink writes tool, caller, correlation ID, arguments, source and status, not per-call duration. Its key-name redaction is not proof of payload privacy. Use synthetic inputs for the initial gate. Before real tenants, create metadata-only telemetry with separate workflow/subcall IDs, backend timing and bounded retention. Do not upload the raw stderr as a public artifact.

See [protocol outlook](mcp-code-mode-outlook.md) and [proposed evaluation](../benchmarks/code-mode-evaluation.md). The new workflow is a trusted functional oracle, not execution of model-generated code.
