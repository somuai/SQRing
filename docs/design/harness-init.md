# Harness configuration generator (2026-10-14)

## Scope

Add `sqring init --harness codex|opencode` as a print-only generator for
project-scoped stdio MCP configuration. It accepts one real gateway upstream
(stdio command with ordered arguments, or HTTP endpoint), an absolute native
memory directory, and explicit shard/agent/record/accounted-byte limits.
The generator assigns distinct `codex` and `opencode` gateway agent IDs and
prints the exact executable path and gateway CLI flags. Native episodic
retrieval is explicitly scoped by the `agent_id` argument; distinct harness
IDs do not automatically share records. A cross-harness shared-memory demo
must opt both clients into a common project/team memory ID (or separately
retrieve and re-store records, which is a different behavior). The current
scripted S2 smoke uses that common-ID option and is not evidence of sharing
between isolated private IDs. It never edits a
global or project config itself, never starts an upstream, and never embeds
tokens. The user reviews and pastes one generated snippet into the project.

Tool auto-approval is excluded from the default Codex snippet. A separate
`--codex-auto-approve-tools` opt-in may emit a server-scoped
`default_tools_approval_mode = "approve"` with a warning in the generated
file. It is rejected for OpenCode. The demo can choose that setting for its
pinned local fixture, but a general upstream must not receive it silently.
Keeping the setting scoped to `[mcp_servers.<name>]` matches the installed
Codex profile's observed behavior; an app-wide setting was ignored in the
live demo probe.

Codex's documented stdio config uses `[mcp_servers.<id>]` with `command` and
`args`: https://learn.chatgpt.com/docs/extend/mcp?surface=cli . OpenCode's
documented v1 local MCP config uses an `mcp` object with `type: local` and a
`command` array: https://docs.opencode.ai/docs/mcp-servers/ . The installed
OpenCode 1.1.25 and Codex 0.147.0 previously negotiated 2025-11-25 and
2025-06-18 respectively with the current gateway; see
`s3-installed-stdio-compatibility.md`. This is not a claim about the newer
OpenCode v2 config schema.

## Alternatives

- Mutate `.codex/config.toml` or `opencode.json` automatically: rejected
  because existing user entries and secrets must not be overwritten, and
  OpenCode's schema is versioned.
- Rely on one global agent ID: rejected because the cross-harness demo needs
  separately attributable callers while accessing shared native state.
- Provide HTTP downstream snippets now: rejected because gateway mode only
  serves downstream MCP over stdio today. The configured standalone HTTP
  server is a different mode.
