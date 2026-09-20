# SQRing Codex gateway demo design

## Purpose

This demo compares the official MCP Everything server directly with the same
server wrapped by SQRing. It demonstrates only behavior that was exercised
locally on 2026-09-20:

- direct Everything has no `memory_record` or `memory_retrieve` tool;
- SQRing injects those tools and persists native memory across gateway process
  restarts when `--native-memory-dir` is supplied;
- gateway caching is explicitly enabled for one upstream tool and leaves all
  other tools uncached.

## Design

Both Codex profiles expose one MCP server named `everything`. The before profile
starts the pinned local Everything fixture directly. The after profile starts
the same fixture as SQRing's stdio upstream, enables a persistent native-memory
directory, and opts only `trigger-long-running-operation` into a 60-second
cache.

The deterministic evidence was collected at the JSON-RPC boundary instead of
relying on an LLM to decide whether to call a tool. This separates gateway
behavior from model tool-selection behavior. The runbook also provides the
requested side-by-side Codex/tmux presentation.

## Alternatives considered

- An HTTP upstream was unnecessary for this comparison and would add a second
  process and port lifecycle without changing the gateway behavior being shown.
- In-memory SQRing state was rejected because it cannot demonstrate recall
  after a gateway restart.
- Enabling caching for every tool was rejected because SQRing's cache is
  opt-in-only and caching mutating tools by default would be incorrect.

## Scope and limitations

The timings are a two-call local demonstration, not a throughput benchmark.
The direct server cannot store the fact because it does not implement SQRing's
memory tools; this is a capability comparison, not evidence that the Everything
server lost data it had accepted. The checked executable's `--help` output lists
only standalone transport flags and omits the implemented gateway flags; the
gateway invocation below was therefore also verified by executing it end to
end.
