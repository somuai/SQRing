# S3: installed-client stdio compatibility probe

Date: 2026-10-14. Scope is the installed Codex and OpenCode versions required
for the deadline demo. This note precedes any S3 probe implementation.

Use a small transparent stdio relay around the existing SQRing gateway. It
records only the client's `initialize` protocolVersion and clientInfo plus the
server's negotiated protocolVersion, then forwards every original line and
byte stream unchanged. A real client launches the relay as its configured
local MCP server. Probe direct and gateway paths separately, then compare
tools/list and the echoed upstream tool fields.

Alternatives: infer client versions from package documentation, or send a
synthetic initialize message manually. Both are useful checks but cannot
establish the bytes sent by the installed clients. Instrumenting SQRing's
production parser would change the product and risk logging arbitrary MCP
payloads, so the probe lives outside the server. A model-backed client run
is only needed if its CLI has no connection-only command; disclose any model
use and avoid OpenCode provider spend without approval.

The relay's observation file must live outside Git and contain no arguments,
tool results, credentials or general traffic. A failed client launch or
missing initialize is a failed observation, not an inferred protocol version.

## First installed-client observations (2026-10-14 IST)

| Client | Version evidence | Sent `protocolVersion` | Gateway returned | Connection/tool discovery |
|---|---|---|---|---|
| Codex | `codex --version` → `codex-cli 0.147.0`; initialize `clientInfo.version=0.147.0` | `2025-06-18` | `2025-06-18` | Real `codex exec` connected and exposed `mcp__sqring_probe__echo`; no tool call made. |
| OpenCode | Homebrew metadata `1.1.25`; official v1.1.25 release executable returned `1.1.25` after local re-signing | `2025-11-25` | `2025-11-25` | Real `opencode mcp list` connected; a successful `tools/list` returned 19 tools. No model call made. |

The unmodified Homebrew OpenCode executable exited 137 before printing its
version; `codesign --verify` reported an invalid signature. An official
`v1.1.25` Darwin arm64 zip was downloaded to an isolated `/tmp` directory,
verified against the GitHub release SHA-256
`418694d2b61eec580c9a58a58cbd0282c8f85f159d51de914f56949899f44d01`,
and only that temporary copy was ad hoc re-signed. The user's Homebrew binary
was not changed. The global OpenCode config also has an invalid `mcp.aws-mcp`
entry, so the connection-only probe used an isolated XDG config and data
directory. Both installation issues must be resolved before the live demo.
The T7 Shield was not mounted during this check; the local Qwen model was
not run.

## Clean-install attempt after SSD remount (2026-10-14 IST)

The T7 Shield is now mounted, and
`/Volumes/T7 Shield/SQRing-goal12/models/Qwen3-8B-Q4_K_M.gguf` exists.
The installed Homebrew OpenCode binary still exits 137 before printing a
version; `codesign --verify` reports an invalid arm64 signature. A clean,
project-isolated installation of pinned `opencode-ai@1.1.25` into
`/tmp/sqring-opencode-clean.7NtOTa` from the official npm package was also
tried, without re-signing or changing the global install. Its native arm64
binary likewise exited 137, and `codesign --verify` likewise reported an
invalid signature. The npm wrapper itself returned 0 without output because
it does not propagate a signal-only child exit; this is **not** a successful
version check. No local-model OpenCode tool-call trial has run, so the requested
20-trial reliability rate is **not measured**.

The clean reinstall path is to obtain a signed/notarized OpenCode package
whose native arm64 executable passes `codesign --verify` and runs
`--version`, install it in an isolated project-scoped location, then run the
20 predeclared MCP-tool-call trials with the mounted model. Do not use the
ad-hoc re-signed probe copy for publishable demo numbers. If no verified
binary is available before the code freeze, use a clearly labeled scripted
MCP client for the recording and do not present it as a live OpenCode agent.
OpenCode documents npm and Homebrew install methods and local MCP config at
https://opencode.ai/docs/ and https://docs.opencode.ai/docs/mcp-servers/.

The server's *standalone* stdio path returned its fixed `2024-11-05` to a
synthetic `2025-06-18` initialize. The gateway correctly relayed the installed
clients' versions from the upstream Everything server. The gateway path is
therefore the verified S3 path for these two clients. This is a handshake
observation, not a broader MCP conformance claim.

The probe emits only version/name and tools/list count to `/tmp`; it is
[`scripts/probe-mcp-stdio.py`](../../scripts/probe-mcp-stdio.py). It does not
log messages, credentials, arguments or tool results. Codex's local client
run also printed an unrelated Neon MCP auth failure; it did not prevent the
SQRing connection. OpenCode used the published `mcp` local-command schema
and `OPENCODE_CONFIG` override from the
[OpenCode MCP](https://docs.opencode.ai/docs/mcp-servers/) and
[configuration](https://docs.opencode.ai/docs/config/) documentation.

## Demo model proposal, awaiting user spending decision

Use the already evaluated local `Qwen3-8B-Q4_K_M.gguf` through an
OpenAI-compatible local server and OpenCode's documented local-model provider.
The estimated **API charge is $0**; device electricity and the time cost of
generation are not measured. The exact file and tool-call compatibility must
be checked after the T7 Shield is remounted. No paid provider is configured
or invoked by this proposal. For the statistical before/after comparison,
the same model must be available to both harnesses; otherwise label the
cross-harness video anecdotal and avoid quantitative agent-speed claims.
