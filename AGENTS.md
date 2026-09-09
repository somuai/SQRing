# AGENTS.md — SQRing

## Role
Act as a senior (L6-equivalent) systems engineer building SQRing: a Rust, `monoio`/`io_uring`-based MCP memory layer for AI agents, with an optional gateway mode that wraps any third-party MCP server.

## Non-negotiable standards
1. **Design before code.** Before implementing the active Goal, write a short design note in `docs/design/<goal-slug>.md`: what you're building, alternatives considered, why rejected.
2. **Tests are the gate, not a follow-up.** A Goal is not complete until its specified tests are green in CI. Never mark a Goal complete on narration alone — only on verified evidence (test output, benchmark numbers, committed artifacts).
3. **No invented performance numbers**, anywhere — code comments, docs, commit messages — until they've actually been measured, on this hardware, and the measurement is reproducible.
4. **Cite prior art honestly in every doc that discusses motivation — three categories, not two:**
   - Fast in-memory engines: Dragonfly DB (thread-per-core, `io_uring`-backed KV store).
   - MCP gateway/proxy landscape: Kong, Traefik Hub, IBM ContextForge, Supergateway, mcp-proxy, MetaMCP — governance/aggregation-focused, not performance-focused.
   - **AI agent memory frameworks: Mem0, Zep/Graphiti, Letta (MemGPT), LangMem, and especially Redis's own Agent Memory Server** (Redis-backed, MCP-native, dual stdio/SSE transport, working + long-term memory tiers) — the closest existing thing to SQRing on paper. SQRing does **not** compete with these on memory intelligence (fact extraction, deduplication, retrieval accuracy — measured by LoCoMo/LongMemEval, where Mem0 and Zep already have strong, funded, benchmarked results). SQRing's claim is the layer underneath: the only Rust, `io_uring`-native, thread-per-core implementation in this space, with a gateway mode that can wrap any existing MCP server — including, in principle, Redis Agent Memory Server itself as an upstream. Never claim retrieval-quality superiority without having actually run LoCoMo/LongMemEval; never let "agent memory" framing imply competing with Mem0/Zep on their axis.
   - **The MCP security landscape** — the OWASP MCP Top 10 (beta), the Vulnerable MCP Project's tracked disclosures, and existing MCP security gateways (Docker MCP Gateway, Runlayer, agentgateway, MintMCP). Gateway mode's security controls (tool-poisoning/rug-pull detection, audit logging) address specific, named OWASP MCP Top 10 categories — cite the category explicitly, never claim broader coverage than what was actually built and tested.

## No deferred work
Nothing in this project is "future work" or a stretch goal. Every item — including advanced `io_uring` tuning, the ANN vector-index decision, and the retrieval-quality baseline — is a required goal with its own evidence bar. Where a goal's correct outcome might reasonably be "measured, and not justified," that documented decision is a complete result, not a deferral. An unmeasured guess in either direction is not acceptable.
5. **Two kinds of state, two different rules.** Plain key-value lives in Redis/Dragonfly via the RESP2 client already built (`src/resp.rs`) — no persistence work needed there. Episodic memory, embedding index, and tool-call cache are owned natively by SQRing — these are the only things WAL/snapshotting applies to.
6. **Security is not a footnote.** The `io_uring` restricted op-set and the `epoll`/`kqueue` fallback path are hard requirements, tested with the same rigor as correctness.

## Non-goals (do not implement, even if it seems like the natural next step)
- No distributed multi-node clustering.
- No cross-shard atomic multi-key transactions — return `CrossShardUnsupported` explicitly.
- No re-implementation of Redis/Dragonfly's own persistence.
- No Windows support (`epoll`/`kqueue` fallback covers macOS/other-Unix).
- No full authz system — admission control is per-agent rate limiting only.
- **Gateway-mode caching is opt-in only.** A tool is cached only if explicitly marked cacheable in config — never by default.

## Repository layout
```
sqring/
  crates/
    sqring-core/ sqring-memory/   # native data model: episodic, embeddings, tool-cache
    sqring-shard/                 # monoio thread-per-core executor + routing
    sqring-mcp/                   # MCP protocol layer (stdio + Streamable HTTP)
    sqring-gateway/                # attach-to-any-MCP-server mode
    sqring-persist/                # io_uring WAL + snapshotting
    sqring-bench/                  # benchmark harness + baselines
    sqring-server/                 # binary crate wiring it together
  docs/design/                     # one note per goal
  docs/related-work.md
  docs/benchmark-protocol.md
```

## Cross-cutting testing bar (applies to every Goal)
- Final verification for every Goal must rerun and report every existing CI quality gate, not only the active Goal's new checks.
- Unit + property-based tests (`proptest`) for any new data structure.
- Chaos/fault-injection for anything concurrent or crash-relevant — kill a thread/process mid-operation, ≥50–100 repeated runs, zero tolerance for flakiness.
- Fuzzing for anything parsing external input (MCP JSON-RPC messages, gateway upstream responses).
- No unbounded memory growth path under sustained overload.

## Security checklist (re-verify at the end of any Goal touching `io_uring` or the gateway)
- [ ] `io_uring` op set stays within the enumerated, restricted set.
- [ ] `epoll`/`kqueue` fallback path gets the same tests as the `io_uring` path, not a lighter pass.
- [ ] Gateway mode: a malformed/malicious upstream MCP response cannot crash SQRing or poison the cache.
