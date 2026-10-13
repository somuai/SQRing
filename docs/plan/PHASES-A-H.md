# Earlier phase requirements (archived)

Saved 2026-10-14 from the supplied conversation prompts. This is a requirements
transcription, not a claim of completion. MASTER-PLAN.md's dated deadline revision
takes precedence where it cuts or narrows these earlier requirements.

Rules: design before code; no invented paths/flags/APIs or results; verify primary
external specs; preserve unrelated files; no agent commit/push/tag/publish; stop
and report gates. Every number maps to the claims ledger with raw data, command,
platform/driver, run count and date.

## A: Reliability and local gates

Investigate rate-limit flakiness with deterministic clocks/test isolation and
predeclared repetitions; maintain peer/global and bounded per-agent layers with
fairness and rotating-ID tests. Keep agent/record and logical-byte budgets with
clear errors; measure RSS without claiming a hard RSS cap. Diagnose persistent
ANN writes at declared sizes with preflight/WAL/ANN breakdown. Remove dead config,
pin toolchain, address vendored warning; prepare forced Linux/legacy verification.
The later recovery follow-up and its deadline cut are saved separately.

## B: Earlier full measurement plan

Dedicated Linux host for io_uring claims; pinned CPUs, documented CPU frequency
controls, excluded warmup, open-loop/coordinated-omission-safe load, HdrHistogram,
300k samples/run and ten runs for tail comparisons, median/IQR/bootstrap 95% CI/CV.
Gateway added latency/throughput, Zipfian cache curves, SLO throughput, persistent
keepalive, shard balance, RSS, durability RTO/RPO and long soak. ANN recall/QPS
curves and retrieval BM25/full-context/dense baselines. Preserve negative tuning
and unstable competitor outcomes. Revised W2/W3/soak scope is in WIN-PLAN.md.

## C: Protocol and observability

Verify current MCP spec against primary sources; test negotiation with actual
installed Codex/OpenCode, recording versions. Verify OTel MCP convention names,
trace context in params._meta, OTLP and Prometheus. Earlier broad migration is
now narrowed to what installed clients require; do not claim current-spec
conformance solely from an older client handshake.

## D: Harness integration

Generate verified Codex .codex/config.toml and OpenCode opencode.json snippets
through an init command; distinct harness agent IDs. Real-client MCP connection
and listing tests with unchanged legitimate upstream tools plus injected native
tools. Document that shell/file tools and model calls are outside visibility.

## E: Before/after evaluation

Deterministic upstream with latency, idempotent/non-idempotent tools, plus a real
server. Direct vs gateway: cross-session memory, shared harness memory, opt-in
cache, description/annotation rug-pull, cold extra-hop overhead. Scripted tier
for statistics; live-agent tier labeled anecdotal. Record tool calls/tokens,
time-to-first-useful-action and calls avoided; no unmeasured agent speedup.
Small offline BEFORE/AFTER dashboard with latency/cache/recalls/alerts/audit.

## F: Documents

Honest README, architecture, limits, quickstart, related work (Dragonfly, Redis
Agent Memory Server, Mem0, Zep, Letta, gateway landscape), mentor summary/deck,
what changed since approval and ledger links. No undocumented numbers.

## G: Publish preparation

Metadata/name availability/publish order, package list and dry-run plan; verify
live registry package types and namespace io.github.somuai/<name>; visible MCP
name for cargo if supported, OCI/MCPB alternatives otherwise. LICENSE/SECURITY/
CHANGELOG/CONTRIBUTING, supply-chain checks, MSRV, SBOM and signed checksums.
Directories and ordered human publishing commands. Revised scope makes W5/G
a written roadmap; do not execute checks/publishing merely from this archive.

## H: Video

Reproducible demo command with pinned versions and fallback recording; 4–5 minute
storyboard: problem, harness→gateway→upstream, split-screen direct/gateway,
Codex↔OpenCode memory, tamper detection, honest limits/results, install/release
plan. Exact commands per shot, tmux layout, VHS/OBS suggestions and mentor brief.
