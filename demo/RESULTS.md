# Local demo evidence — 2026-09-20

Host: the local macOS workspace at
`/Users/soumyajitghosh/Downloads/SQRing`.

## Actual CLI surface

The compiled executable was invoked directly:

```text
$ target/debug/iouring-mcp-redis --help
usage: iouring-mcp-redis [--transport stdio|http] [--listen HOST:PORT]
```

The help output does **not** enumerate gateway options. The following actual
gateway flags were verified by successful execution:

```text
--gateway-upstream-stdio PROGRAM
--gateway-upstream-arg VALUE          (repeatable)
--gateway-upstream-http URL           (alternative to stdio upstream)
--gateway-agent-id ID
--gateway-cache-tool NAME=TTL_MS      (repeatable, opt-in)
--native-memory-dir PATH
```

Gateway mode currently serves its downstream MCP connection over stdio; it
rejects `--transport` and `--listen` in gateway mode.

## Memory across process restarts

Fact used in both paths:

```text
The project codename is Paper Kite.
```

### Before: direct Everything server

Session 1 attempted `memory_record`:

```json
{"result":{"content":[{"type":"text","text":"MCP error -32602: Tool memory_record not found"}],"isError":true},"jsonrpc":"2.0","id":2}
```

The direct server was stopped and a fresh process was started. Session 2
attempted `memory_retrieve`:

```json
{"result":{"content":[{"type":"text","text":"MCP error -32602: Tool memory_retrieve not found"}],"isError":true},"jsonrpc":"2.0","id":2}
```

Result: the direct server could neither accept nor recall the fact because
those memory tools are absent.

### After: Everything wrapped by SQRing

Session 1 ran the gateway with a fresh native-memory directory and called
`memory_record`:

```json
{"id":2,"jsonrpc":"2.0","result":{"content":[{"text":"{\"created_at\":\"2026-09-20T07:37:54.820313Z\",\"id\":1,\"vector_indexed\":false}","type":"text"}],"structuredContent":{"created_at":"2026-09-20T07:37:54.820313Z","id":1,"vector_indexed":false}}}
```

That gateway process was stopped. A fresh gateway process was started with the
same `--native-memory-dir`, and session 2 called `memory_retrieve`:

```json
{"id":2,"jsonrpc":"2.0","result":{"content":[{"text":"{\"records\":[{\"agent_id\":\"demo-agent\",\"content\":\"The project codename is Paper Kite.\",\"created_at\":\"2026-09-20T07:37:54.820313Z\",\"id\":1,\"metadata\":{},\"vector_indexed\":false}]}","type":"text"}],"structuredContent":{"records":[{"agent_id":"demo-agent","content":"The project codename is Paper Kite.","created_at":"2026-09-20T07:37:54.820313Z","id":1,"metadata":{},"vector_indexed":false}]}}}
```

Result: the SQRing path recalled the exact fact after a full gateway restart.

## Explicit opt-in cache timing

The upstream call was
`trigger-long-running-operation(duration=0.2, steps=1)`. Each timing starts
immediately before writing the JSON-RPC call and stops when its correlated
response is read. The two returned `result` objects were equal in both paths.

| Path | First call | Second call | Observed behavior |
|---|---:|---:|---|
| Direct Everything | 204.599 ms | 202.100 ms | both reached upstream |
| SQRing gateway, tool explicitly cacheable | 209.860 ms | 0.658 ms | first was upstream; second was `cache_hit` |

The gateway's dedicated audit output independently labeled the two calls:

```json
{"arguments":{"duration":0.2,"steps":1},"caller":"demo-cache-agent","correlation_id":"0def5d7b-c34a-460f-b906-22ef802befbe","event":"sqring_gateway_audit","source":"upstream","status":"success","timestamp":"2026-09-20T07:38:28.264664Z","tool":"trigger-long-running-operation"}
{"arguments":{"duration":0.2,"steps":1},"caller":"demo-cache-agent","correlation_id":"07b70760-6d78-4393-b34e-901c0bcd9493","event":"sqring_gateway_audit","source":"cache","status":"cache_hit","timestamp":"2026-09-20T07:38:28.265443Z","tool":"trigger-long-running-operation"}
```

These are single local observations intended for a live demonstration. They
are not substituted for the reproducible benchmark protocol in
`docs/benchmark-protocol.md`.
