import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { resolve } from "node:path";
import { Client, StreamableHTTPClientTransport } from "@modelcontextprotocol/client";

assert.equal(process.argv.length, 4, "usage: check-sqring.mjs BINARY legacy|modern");
const expected = process.argv[3];
assert.ok(["modern", "legacy"].includes(expected));
const child = spawn(resolve(process.argv[2]), ["--transport", "http", "--listen", "127.0.0.1:0"],
  {stdio: ["ignore", "ignore", "pipe"]});
const exited = once(child, "exit");
const lines = createInterface({input: child.stderr});
const opts = {timeout: 5000};
const revision = "2026-07-28";

try {
  const url = await new Promise((done, reject) => {
    AbortSignal.timeout(5000).addEventListener("abort",
      () => reject(new Error("HTTP fixture startup timed out")), {once: true});
    exited.then(([code]) => reject(new Error(`HTTP fixture exited: ${code}`)), reject);
    lines.on("line", line => {
      const match = /^SQRing Streamable HTTP listening on (http:\/\/127\.0\.0\.1:\d+\/mcp)$/.exec(line);
      if (match) done(new URL(match[1]));
    });
  });
  const sdkRead = async (mode, shouldReject = false) => {
    const client = new Client({name: "sqring-modern-sdk-check", version: "1"}, {
      versionNegotiation: {mode, probe: {timeoutMs: 3000, maxRetries: 0}},
    });
    const transport = new StreamableHTTPClientTransport(url);
    try {
      if (shouldReject) {
        await assert.rejects(client.connect(transport, opts), {code: "ERA_NEGOTIATION_FAILED"});
        return "pin_refused";
      }
      await client.connect(transport, opts);
      assert.equal(client.getProtocolEra(), expected);
      const {tools} = await client.listTools({}, opts);
      if (expected === "modern") {
        assert.deepEqual(tools.map(t => t.name), ["memory_retrieve"]);
      } else {
        assert.ok(tools.some(t => t.name === "memory_retrieve"));
      }
      const result = await client.callTool({name: "memory_retrieve",
        arguments: {agent_id: "compat-only", limit: 1}}, undefined, opts);
      assert.equal(result.isError ?? false, false);
      assert.deepEqual(result.structuredContent, {records: []});
      return "empty_read_verified";
    } finally {
      await client.close();
    }
  };
  const auto = await sdkRead("auto");
  const pinned = await sdkRead({pin: revision}, expected === "legacy");
  console.log(JSON.stringify({expected, auto, pinned}));
} finally {
  lines.close();
  child.kill("SIGKILL");
  await exited;
}
