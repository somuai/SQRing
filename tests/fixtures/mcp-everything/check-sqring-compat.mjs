import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { createInterface } from "node:readline";
import { resolve } from "node:path";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import { StreamableHTTPClientTransport } from "@modelcontextprotocol/sdk/client/streamableHttp.js";

const requireModern = process.argv[4] === "--require-modern";
assert.ok(process.argv.length === (requireModern ? 5 : 4),
  "pass a built gateway, an absolute Python interpreter and optional --require-modern");
const binary = resolve(process.argv[2]);
const python = resolve(process.argv[3]);
const fixture = resolve("demo/code_mode/deck_fixture.py");
const sdk = JSON.parse(await readFile(new URL(
  "./node_modules/@modelcontextprotocol/sdk/package.json", import.meta.url), "utf8"));
assert.equal(sdk.version, "1.30.0");
const options = { timeout: 5000 };

class ObservedStdio extends StdioClientTransport {
  setProtocolVersion(version) { this.negotiated = version; }
}

async function sdkCase(transport, run) {
  const client = new Client({name: "sqring-independent-compatibility", version: "1"});
  try {
    await client.connect(transport, options);
    return await run(client);
  } finally {
    await client.close();
  }
}

const native = new ObservedStdio({command: binary, args: ["--transport", "stdio"], stderr: "ignore"});
const nativeResult = await sdkCase(native, async client => {
  const {tools} = await client.listTools({}, options);
  assert.ok(tools.some(t => t.name === "redis_get"));
  assert.equal(native.negotiated, "2024-11-05");
  return {version: native.negotiated, tools: tools.length};
});

const proxy = new ObservedStdio({command: binary, stderr: "ignore", args: [
  "--gateway-upstream-stdio", python, "--gateway-upstream-arg", fixture, "--gateway-shards", "1",
]});
const proxyResult = await sdkCase(proxy, async client => {
  const {tools} = await client.listTools({}, options);
  assert.equal(tools.filter(t => t.name === "search_decks").length, 1);
  const result = await client.callTool({name: "search_decks", arguments: {query: "Release"}},
    undefined, options);
  assert.equal(result.isError ?? false, false);
  assert.deepEqual(JSON.parse(result.content[0].text), [
    {id: "d1", title: "Release"}, {id: "d2", title: "Release notes"},
  ]);
  assert.equal(proxy.negotiated, "2025-06-18");
  return {version: proxy.negotiated, tools: tools.length, read_checked: true};
});

const server = spawn(binary, ["--transport", "http", "--listen", "127.0.0.1:0"],
  {stdio: ["ignore", "ignore", "pipe"]});
const exit = once(server, "exit");
const lines = createInterface({input: server.stderr});
let httpResult;
try {
  const abort = AbortSignal.timeout(5000);
  const url = await new Promise((done, reject) => {
    abort.addEventListener("abort", () => reject(new Error("HTTP startup timed out")), {once: true});
    exit.then(([code]) => reject(new Error(`HTTP server exited: ${code}`)), reject);
    lines.on("line", line => {
      const match = /^SQRing Streamable HTTP listening on (http:\/\/127\.0\.0\.1:\d+\/mcp)$/.exec(line);
      if (match) done(new URL(match[1]));
    });
  });
  const transport = new StreamableHTTPClientTransport(url);
  const httpPost = (method, params, headers = {}) => fetch(url, {
    method: "POST", signal: AbortSignal.timeout(5000),
    headers: {"Content-Type": "application/json", Accept: "application/json, text/event-stream", ...headers},
    body: JSON.stringify({jsonrpc: "2.0", id: 0, method, params}),
  });
  const modernVersion = "2026-07-28";
  const modernPost = async (method, params = {}, override = {}, version = modernVersion) => {
    const response = await httpPost(method, {
      ...params,
      _meta: {
        "io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {name: "modern-wire-probe", version: "1"},
      },
    }, {
      "MCP-Protocol-Version": version, "Mcp-Method": method,
      ...(method === "tools/call" ? {"Mcp-Name": params.name} : {}),
      ...override,
    });
    assert.equal(response.headers.has("mcp-session-id"), false,
      "a modern request must not allocate a legacy session");
    const body = await response.text();
    const contentType = response.headers.get("content-type") ?? "";
    const message = contentType.includes("application/json") ? JSON.parse(body) : null;
    return {status: response.status, message};
  };
  const discovery = await modernPost("server/discover");
  const modernResult = {discover_status: discovery.status, modern_subset_checked: false};
  if (discovery.status === 200) {
    assert.equal(discovery.message?.id, 0);
    assert.equal(discovery.message.result.resultType, "complete");
    assert.equal(discovery.message.result.ttlMs, 0);
    assert.equal(discovery.message.result.cacheScope, "private");
    assert.ok(discovery.message.result.supportedVersions.includes(modernVersion));
    const list = await modernPost("tools/list");
    assert.equal(list.status, 200);
    assert.equal(list.message.result.ttlMs, 0);
    assert.equal(list.message.result.cacheScope, "private");
    assert.deepEqual(list.message.result.tools.map(t => t.name), ["memory_retrieve"]);
    const call = {name: "memory_retrieve", arguments: {agent_id: "compat-only", limit: 1}};
    const read = await modernPost("tools/call", call);
    assert.equal(read.status, 200);
    assert.equal(read.message.result.resultType, "complete");
    assert.deepEqual(read.message.result.structuredContent, {records: []});
    const encoded = await modernPost("tools/call", call, {
      "Mcp-Name": `=?base64?${Buffer.from(call.name).toString("base64")}?=`,
    });
    assert.equal(encoded.status, 200);
    for (const headers of [{"MCP-Protocol-Version": "2025-11-25"},
      {"Mcp-Method": "tools/list"}, {"Mcp-Name": "memory_record"},
      {"Mcp-Name": "=?base64?not valid?="}, {"Mcp-Session-Id": "unexpected"}]) {
      const mismatch = await modernPost("tools/call", call, headers);
      assert.equal(mismatch.status, 400);
      assert.equal(mismatch.message?.error?.code, -32020);
    }
    const invalidOrigin = await modernPost("server/discover", {}, {Origin: "http://example.invalid"});
    assert.equal(invalidOrigin.status, 403);
    const versionRejected = await modernPost("server/discover", {}, {}, "2030-01-01");
    assert.equal(versionRejected.status, 400);
    assert.equal(versionRejected.message.error.code, -32022);
    assert.deepEqual(versionRejected.message.error.data.supported, [modernVersion]);
    for (const change of [{name: "memory_record"}, {arguments: {agent_id: "other", limit: 1}}]) {
      const denied = await modernPost("tools/call", {...call, ...change});
      assert.equal(denied.status, 400);
      assert.equal(denied.message.error.code, -32602);
    }
    modernResult.modern_subset_checked = true;
  } else {
    assert.ok(discovery.status >= 400 && discovery.status < 500);
    modernResult.error_code = discovery.message?.error?.code ?? null;
    modernResult.legacy_fallback = ![-32020, -32021, -32022].includes(modernResult.error_code);
  }
  httpResult = await sdkCase(transport, async client => {
    const {tools} = await client.listTools({}, options);
    assert.ok(tools.some(t => t.name === "memory_retrieve"));
    assert.equal(transport.protocolVersion, "2025-11-25");
    const result = await client.callTool({name: "memory_retrieve",
      arguments: {agent_id: "compat-only", limit: 1}}, undefined, options);
    assert.equal(result.isError ?? false, false);
    assert.deepEqual(result.structuredContent, {records: []});
    assert.ok(transport.sessionId);
    const session = {"Mcp-Session-Id": transport.sessionId};
    const missing = await httpPost("tools/list", {}, session);
    assert.equal(missing.status, 400);
    await missing.arrayBuffer();
    const wrongVersion = await httpPost("tools/list", {},
      {...session, "Mcp-Protocol-Version": "2025-06-18"});
    assert.equal(wrongVersion.status, 400);
    await wrongVersion.arrayBuffer();
    const unsupported = await httpPost("initialize", {
      protocolVersion: "2026-07-28", capabilities: {},
      clientInfo: {name: "negative-control", version: "1"},
    });
    assert.equal(unsupported.status, 400);
    assert.equal(unsupported.headers.has("mcp-session-id"), false);
    await unsupported.arrayBuffer();
    await transport.terminateSession();
    const closed = await httpPost("tools/list", {},
      {...session, "Mcp-Protocol-Version": "2025-11-25"});
    assert.equal(closed.status, 404);
    await closed.arrayBuffer();
    return {version: transport.protocolVersion, tools: tools.length,
      read_checked: true, missing_header: 400, wrong_header: 400,
      probe_2026_07_28: 400, closed_session: 404};
  });
  httpResult.modern_wire = modernResult;
} finally {
  lines.close();
  server.kill("SIGKILL");
  await exit;
}

console.log(JSON.stringify({sdk: sdk.version, native_stdio: nativeResult,
  proxied_stdio: proxyResult, native_http: httpResult}));
if (requireModern && !httpResult.modern_wire.modern_subset_checked) {
  console.error("modern stateless HTTP qualification failed");
  process.exitCode = 1;
}
