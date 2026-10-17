# Side-by-side SQRing gateway demo

## Current scripted evidence and offline dashboard (2026-10-15)

The reproducible S1/S3/S4 smoke uses the generated Codex config as the
gateway command, then sends MCP JSON-RPC directly. It is **not** a live Codex
agent run. From a checkout with the pinned Everything fixture installed:

```bash
cargo build --locked --bin iouring-mcp-redis
python3.13 demo/run_scripted_scenarios.py \
  --binary target/debug/iouring-mcp-redis --node /usr/local/bin/node \
  --output demo/scripted-scenarios-2026-10-15.json
python3.13 -m http.server 4173 --bind 127.0.0.1 --directory demo
```

Open `http://127.0.0.1:4173/dashboard.html`. This uses only the local JSON
file and no external network requests. The [scripted result](scripted-scenarios-2026-10-15.json)
shows direct vs gateway tool availability and call counts, opt-in cache audit
status, and description/annotation changes blocked while the stable tool
remains visible. Timings are single local observations, not the W2 benchmark.
The real Codex memory-across-sessions smoke is separately recorded in
[`docs/benchmarks/phase-d-codex-e2e-2026-10-15.md`](../docs/benchmarks/phase-d-codex-e2e-2026-10-15.md).
Token usage is not measured; S2 has no verified OpenCode run and must be
labelled `scripted second client` if recorded. The gateway sees MCP traffic
only, not Codex built-in tools or model calls.

The 2026-10-16 live rerun in that report also covers Codex AFTER S3 calls and
S4 description/annotation quarantine. In the S4 fixture, the changed tool is
removed from Codex's first catalog while `stable` remains callable.

All commands below assume the repository is at
`/Users/soumyajitghosh/Downloads/SQRing`.

## 1. Prepare the pinned fixture and executable

```bash
cd /Users/soumyajitghosh/Downloads/SQRing
npm ci --ignore-scripts --prefix tests/fixtures/mcp-everything
cargo build --locked
rm -rf /tmp/sqring-demo-native-state
mkdir -p /tmp/sqring-demo-native-state
```

The removal above targets only the demo's explicit `/tmp` state directory. It
starts the presentation with no previously stored facts.

## 2. Install the two local Codex profiles

Codex 0.147.0 loads profile `NAME` from `$CODEX_HOME/NAME.config.toml`; with
the standard installation that directory is `~/.codex`.

```bash
cp /Users/soumyajitghosh/Downloads/SQRing/demo/codex-config-before.toml ~/.codex/sqring-before.config.toml
cp /Users/soumyajitghosh/Downloads/SQRing/demo/codex-config-after.toml ~/.codex/sqring-after.config.toml
```

The AFTER profile scopes `default_tools_approval_mode = "approve"` to its
`everything` server so the isolated fixture's memory writes can run in the
demo. Keep this setting inside `[mcp_servers.everything]`; Codex ignores it at
the profile's top level. Do not copy this approval policy into general project
configuration for an unreviewed upstream.

Inspect what each profile exposes before presenting:

```bash
codex -p sqring-before mcp list
codex -p sqring-after mcp list
```

## 3. Open both Codex clients in tmux

```bash
tmux new-session -d -s sqring-demo -n compare -c /Users/soumyajitghosh/Downloads/SQRing \
  "codex -p sqring-before -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen"
tmux split-window -h -t sqring-demo:compare -c /Users/soumyajitghosh/Downloads/SQRing \
  "codex -p sqring-after -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen"
tmux select-layout -t sqring-demo:compare even-horizontal
tmux attach-session -t sqring-demo
```

The left pane is direct Everything (“before”); the right pane is the same
Everything fixture behind SQRing (“after”).

## 4. Memory-across-sessions presentation

Give both panes this explicit prompt:

```text
Call memory_record with agent_id "demo-agent" and content "The project codename is Paper Kite." Report the tool result exactly.
```

The before pane should report that `memory_record` is unavailable. The after
pane should return a record ID. Exit both Codex sessions, then repeat step 3;
this restarts both MCP server processes while preserving only SQRing's
configured native-memory directory.

Give both fresh panes this prompt:

```text
Call memory_retrieve with agent_id "demo-agent" and limit 10. Report the tool result exactly.
```

The expected, locally verified distinction is recorded in `RESULTS.md`: direct
Everything has no memory tool, while the restarted SQRing gateway returns the
Paper Kite record.

## 5. Cache presentation

In each pane, ask for two consecutive calls in the same session:

```text
Call trigger-long-running-operation with duration 0.2 and steps 1 twice, sequentially. Time each tool call separately and report both results and both elapsed times without rounding them to the same value.
```

Only the after profile explicitly marks that tool cacheable. The local
deterministic run measured 204.599/202.100 ms direct and 209.860/0.658 ms via
SQRing; do not present those values as universal performance claims.

## 6. Stop and clean up

```bash
tmux kill-session -t sqring-demo
rm -f ~/.codex/sqring-before.config.toml ~/.codex/sqring-after.config.toml
rm -rf /tmp/sqring-demo-native-state
```

The cleanup removes only files and state created by this runbook.
