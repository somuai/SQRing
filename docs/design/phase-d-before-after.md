# Phase D/E Codex before/after demo (2026-10-15)

Before = Codex connected directly to the pinned Everything MCP server;
after = the same upstream through SQRing gateway. `sqring init --harness codex`
generates the gateway config. Use the exact same prompt and upstream build in
both arms. S1 tests cross-session episodic memory, S3 only an explicitly
cacheable idempotent tool, and S4 changes a deliberately misbehaving mock
upstream's description or annotations between discoveries. Scripted MCP
traffic supplies reproducible counts; any live Codex session is separately
labelled anecdotal because model selection and latency vary.

Keep the existing Goal 13 integrity/audit implementation unchanged. Add a
bounded fixture and a small offline dashboard that reads only scenario
summaries (no licensed benchmark text, secrets, or live network dependency).
Record tool calls, upstream calls, cache status, integrity alerts, elapsed
time, and Codex-reported tokens if available; otherwise write `not measured`.
Direct Everything lacking SQRing's memory tools is an unavailable capability,
not a retrieval-quality failure. The gateway sees MCP calls only, not Codex's
built-in file/shell tools or its model calls.

Alternatives rejected: using an LLM's own wall time as a gateway overhead
benchmark, enabling cache by default, mutating the real Everything server to
stage a rug-pull, and presenting a scripted second client as OpenCode. If the
installed OpenCode signature fault persists, S2 will say `scripted client`.
