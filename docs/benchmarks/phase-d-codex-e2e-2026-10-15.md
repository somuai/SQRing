# Phase D local Codex-through-gateway check — 2026-10-15 IST

Scope: one local macOS session pair, not a latency or agent-quality benchmark.
The source tree included uncommitted Phase D `sqring init` work; this is **not**
an exact-commit CI result. No repository files were written by the Codex sessions.

- Client: `codex-cli 0.147.0`, signed in with ChatGPT.
- Gateway: locally built `target/debug/sqring`, wrapping the pinned local
  `@modelcontextprotocol/server-everything` stdio fixture.
- Config: `sqring init --harness codex` printed a project-scoped
  `[mcp_servers.sqring_e2e]` command/args snippet with one shard and explicit
  limits (8 agents, 100 records, 10,485,760 accounted bytes). Its values were
  passed to these isolated `codex exec` runs with `-c`, because the disposable
  `/tmp` project did not load its `.codex/config.toml` layer. The CLI used
  `default_tools_approval_mode="approve"` **only for this isolated fixture**;
  it must not become a broad production default.
- Native state: `/tmp/sqring-codex-e2e.kMHxaJ/memory`, reused across two
  separately started gateway and Codex processes.

Observed sequence:

1. A direct MCP probe against the same gateway negotiated `2025-06-18`,
   returned 19 tools, and returned a real record ID and matching retrieval.
   This isolated gateway functionality from the client approval behavior.
2. A new `codex exec` session called `sqring_e2e/memory_record` with
   `agent_id="codex-e2e"` and content
   `A separate Codex session stored the marker Fjord Amber 2026-10-15.`.
   The tool completed; Codex reported `Record ID: 2`.
3. A second, new `codex exec` session called `sqring_e2e/memory_retrieve`
   with the same agent ID and limit 10. It completed and reported ID `2`
   with the **exact same content**.

Two earlier non-interactive attempts without explicit MCP tool approval
returned `user cancelled MCP tool call`; they did **not** return a record ID.
The successful session used the documented per-server approval setting.
The CLI also printed an unrelated Neon MCP authorization warning despite
`--ignore-user-config`; that warning did not prevent the SQRing calls.

This establishes local Codex-to-SQRing tool invocation and cross-session
memory recall for this fixture. It does not establish that a checked-in
project config is loaded by every Codex installation, a live before/after
agent task, OpenCode compatibility, or any performance improvement.

## Follow-up demo probes — 2026-10-15

Client was Codex CLI `0.147.0`, authenticated through the existing ChatGPT
login; selected model was `gpt-5.6-luna`. The CLI model catalog was checked
locally. No API key or external paid provider was configured. The first live
S3 **direct/before** probe succeeded: Codex made two calls to
`trigger-long-running-operation` with identical `{duration: 0.2, steps: 1}`
arguments and received the same text result both times. The Codex JSON event
reported 36,400 input tokens (27,136 cached), 610 output tokens (521
reasoning). This includes Codex prompt/system overhead; it is not an agent
task token-efficiency comparison. The tool itself reported 0.2 seconds per
call.

Verbatim successful tool-event excerpt (JSONL fields as emitted by Codex):

```json
{"type":"item.started","item":{"type":"mcp_tool_call","server":"everything","tool":"trigger-long-running-operation","arguments":{"duration":0.2,"steps":1}}}
{"type":"item.completed","item":{"type":"mcp_tool_call","server":"everything","tool":"trigger-long-running-operation","arguments":{"duration":0.2,"steps":1},"result":{"content":[{"type":"text","text":"Long running operation completed. Duration: 0.2 seconds, Steps: 1."}]},"status":"completed"}}
```

The matching live S3 **gateway/after** probe did not complete: Codex reported
`everything` unavailable; shutdown diagnostics included
`upstream closed before responding`. It produced no successful proxied tool
call and no cache-hit evidence. Its Codex event reported 80,992 input tokens
(66,560 cached) and 1,031 output tokens (780 reasoning), mostly failed-turn
overhead. The final event text was: `I couldn't call the tool: the MCP server
everything is unavailable in this session, so no comparison could be made.`
Do not compare these token totals to the successful direct turn or claim live
S3 caching. The earlier unsupported `gpt-6-luna` attempt was also
not evidence. Codex loaded unrelated globally configured Devfolio and Neon
MCP servers in both probes; their missing-auth warnings were unrelated to the
Everything fixture.

S2 was run separately by the deterministic scripted MCP harness, not by
Codex or OpenCode. A client labelled `codex-scripted` stored record ID 1 and
a newly started client labelled `opencode-scripted` retrieved the exact
record, with both using shared agent ID `demo-shared-project`. This proves
the scripted shared-project-identity path only; it does **not** prove that
separate private Codex/OpenCode agent IDs can see each other's records.
Codex/OpenCode token usage is `not measured` for this scripted scenario.

S4 description and annotation rug-pull checks remain scripted MCP-level
checks in `demo/scripted-scenarios-2026-10-15.json`: the changed tool was
absent on the second gateway listing while an unchanged tool remained; the
direct fixture continued to show both. They are not live Codex observations.
The requested live S4 before/after is therefore still open. S3 live gateway
and S4 live client checks remain blocked on diagnosing the gateway startup
failure; do not treat the scripted rows as replacements for live-client
evidence.

## AFTER profile diagnosis and live rerun — 2026-10-16 IST

The installed client remained Codex CLI `0.147.0`. The live profile had
`default_tools_approval_mode = "approve"` at the TOML top level, outside
`[mcp_servers.everything]`. A new Codex session attempted
`memory_record(agent_id="codex-after-20261016", content="AFTER memory smoke
marker Cedar Lantern 2026-10-16.")`; the JSON event ended with
`"error":{"message":"user cancelled MCP tool call"}`. After moving the
setting into the server table, a separate fresh session stored record ID `1`
and another fresh session retrieved the exact content. This reproduced the
approval failure and verified the scoped configuration repair.

With the generated gateway args and installed Node fixture, Codex completed
the AFTER S3 call twice in one session. Each returned:

```text
Long running operation completed. Duration: 0.2 seconds, Steps: 1.
```

The captured installed-client protocol transcript (initialize, tools/list,
and both tools/call exchanges) is in
`/tmp/sqring-codex-probe/after-s3-codex-protocol.jsonl` on the demo host. The
direct upstream protocol probe and process record are in
`/tmp/sqring-codex-probe/upstream-direct-protocol.jsonl` and
`/tmp/sqring-codex-probe/upstream-direct-process.txt`. The upstream fixture
wrote `Starting default (STDIO) server...` to stderr and exited `0` after stdin
EOF. The Codex-owned
gateway process was terminated at session shutdown, so its child exit status
was not observable through SQRing. `upstream closed before responding` occurred
in Codex shutdown diagnostics, not during the successful tool calls.

An initial live Codex S4 probe used `--flip-after 2`; that left `mutable`
listed and both live calls returned `fixture`, so it did not stage a change in
time. With the mock changed after its first upstream discovery, SQRing's
reserved-name probe established the baseline and the next client discovery
observed the changed catalog. For both description and annotation changes,
Codex 0.147.0 did not receive `mutable` in its tool catalog, then called
`stable({})` successfully with exact result
`{"content":[{"type":"text","text":"fixture"}]}`. The deterministic
scripted S4 checks also passed: direct lists retained both tools, while the
gateway's second listing omitted `mutable` and kept `stable` for both changes.

The reviewed, redacted S3/S4 transcripts are in the
[`s3-s4-review` set](phase-d-live-codex-2026-10-16/s3-s4-review/README.md).
Raw protocol probes and three later fresh Codex AFTER captures are retained
locally, not committed; their source/redacted SHA-256s and redaction counts
are in the [hash manifest](phase-d-live-codex-2026-10-16/manifest.json).
Each fresh session completed a memory write and an exact-marker retrieval. These
functional checks do not turn the scripted S2 or incomplete live before/after
comparison into a verified end-to-end result.
