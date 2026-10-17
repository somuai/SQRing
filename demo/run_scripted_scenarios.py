#!/usr/bin/env python3.13
"""Reproducible MCP-level S1/S3/S4 comparison; never calls a language model.

The generated Codex TOML supplies the *after* command. Real Codex behavior is
reported separately in docs/benchmarks/phase-d-codex-e2e-2026-10-15.md.
"""

import argparse
import importlib.util
import json
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
MCP_PATH = ROOT / "scripts" / "t9-gateway-bench.py"
spec = importlib.util.spec_from_file_location("sqring_mcp_process", MCP_PATH)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
McpProcess = module.McpProcess


def connected(command, stderr_path):
    process = McpProcess(command, stderr_path)
    result, _ = process.exchange("initialize", {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "sqring-scripted-demo", "version": "1"},
    })
    if result.get("protocolVersion") != "2025-06-18":
        process.close()
        raise RuntimeError(f"unexpected protocol negotiation: {result!r}")
    process.notify_initialized()
    return process


def generated_gateway(binary, node, upstream, memory_dir, cache_tool, config_file):
    args = [str(binary), "init", "--harness", "codex", "--server-name", "everything",
            "--upstream-stdio", str(node), "--upstream-arg", str(upstream),
            "--upstream-arg", "stdio", "--memory-dir", str(memory_dir),
            "--shards", "1", "--max-agents", "10", "--max-records", "100",
            "--max-bytes", "104857600"]
    if cache_tool:
        args.extend(["--cache-tool", cache_tool])
    content = subprocess.check_output(args, text=True)
    config_file.write_text(content)
    parsed = tomllib.loads(content)["mcp_servers"]["everything"]
    return [parsed["command"], *parsed["args"]]


def call(process, name, arguments):
    return process.exchange("tools/call", {"name": name, "arguments": arguments}, timed=True)


def memory_scenario(binary, node, upstream, work):
    direct = [str(node), str(upstream), "stdio"]
    after = generated_gateway(binary, node, upstream, work / "memory", None,
                              work / "generated-codex.toml")
    before_one = connected(direct, work / "before-s1-session1.stderr")
    try:
        before_tools, _ = before_one.exchange("tools/list", {})
        before_names = {tool["name"] for tool in before_tools["tools"]}
        missing_before = "memory_record" not in before_names
    finally:
        before_one.close()
    after_one = connected(after, work / "after-s1-session1.stderr")
    try:
        after_tools, _ = after_one.exchange("tools/list", {})
        after_names = {tool["name"] for tool in after_tools["tools"]}
        record, first_ns = call(after_one, "memory_record", {
            "agent_id": "demo-agent", "content": "The project codename is Paper Kite."
        })
        record_id = record["structuredContent"]["id"]
    finally:
        after_one.close()
    # Both MCP processes restart; the gateway reopens the same native store.
    before_two = connected(direct, work / "before-s1-session2.stderr")
    try:
        before_tools_second, _ = before_two.exchange("tools/list", {})
        missing_after_restart = "memory_retrieve" not in {
            tool["name"] for tool in before_tools_second["tools"]}
    finally:
        before_two.close()
    after_two = connected(after, work / "after-s1-session2.stderr")
    try:
        retrieve, second_ns = call(after_two, "memory_retrieve", {
            "agent_id": "demo-agent", "limit": 10
        })
        records = retrieve["structuredContent"]["records"]
        recalled = any(row["id"] == record_id and
                       row["content"] == "The project codename is Paper Kite."
                       for row in records)
    finally:
        after_two.close()
    if not all([missing_before, missing_after_restart,
                "memory_record" in after_names, recalled]):
        raise RuntimeError("S1 before/after distinction or recall check failed")
    return {"scenario": "S1_cross_session_memory", "client": "scripted MCP client",
            "before": {"memory_tool_available": False, "tool_calls": 0,
                       "upstream_calls": 0},
            "after": {"memory_tool_available": True, "tool_calls": 2,
                      "upstream_calls": 0, "recalled_after_restart": True,
                      "record_id": record_id, "record_call_ns": first_ns,
                      "recall_call_ns": second_ns},
            "tokens": "not measured"}


def shared_memory_scenario(binary, node, upstream, work):
    """Scripted Codex/OpenCode stand-ins sharing one project-memory identity."""
    after = generated_gateway(binary, node, upstream, work / "shared-memory", None,
                              work / "generated-shared-memory.toml")
    shared_agent = "demo-shared-project"
    codex_client = connected(after, work / "s2-codex-scripted.stderr")
    try:
        catalog, _ = codex_client.exchange("tools/list", {})
        if "memory_record" not in {tool["name"] for tool in catalog["tools"]}:
            raise RuntimeError("S2 gateway did not expose memory_record")
        stored, _ = call(codex_client, "memory_record", {
            "agent_id": shared_agent,
            "content": "Shared project decision: use the blue-green rollout.",
        })
        record_id = stored["structuredContent"]["id"]
    finally:
        codex_client.close()
    # A separately started client process models the second harness. Using a
    # shared project agent_id is explicit: distinct private IDs are isolated.
    opencode_client = connected(after, work / "s2-opencode-scripted.stderr")
    try:
        recalled, _ = call(opencode_client, "memory_retrieve", {
            "agent_id": shared_agent, "limit": 10,
        })
        records = recalled["structuredContent"]["records"]
        shared = any(row["id"] == record_id and
                     row["content"] == "Shared project decision: use the blue-green rollout."
                     for row in records)
    finally:
        opencode_client.close()
    if not shared:
        raise RuntimeError("S2 second scripted client did not retrieve the shared record")
    return {"scenario": "S2_shared_memory", "client": "two scripted MCP clients",
            "codex_client": "scripted; not Codex CLI",
            "opencode_client": "scripted; not OpenCode",
            "before": {"shared_memory_available": False, "tool_calls": 0},
            "after": {"shared_memory_available": True, "tool_calls": 2,
                      "shared_agent_id": shared_agent, "record_id": record_id,
                      "recalled_by_second_client": True},
            "tokens": "not measured"}


def cache_scenario(binary, node, upstream, work):
    direct = [str(node), str(upstream), "stdio"]
    after = generated_gateway(binary, node, upstream, work / "cache",
                              "trigger-long-running-operation=60000",
                              work / "generated-codex-cache.toml")
    results = {}
    arguments = {"duration": 0.2, "steps": 1}
    for arm, command in (("before", direct), ("after", after)):
        process = connected(command, work / f"{arm}-s3.stderr")
        try:
            catalog, _ = process.exchange("tools/list", {})
            if "trigger-long-running-operation" not in {t["name"] for t in catalog["tools"]}:
                raise RuntimeError("cacheable fixture tool not discovered")
            first, first_ns = call(process, "trigger-long-running-operation", arguments)
            second, second_ns = call(process, "trigger-long-running-operation", arguments)
            if first != second:
                raise RuntimeError("cached tool changed its result")
            results[arm] = {"tool_calls": 2, "call_ns": [first_ns, second_ns],
                            "result_equal": True}
        finally:
            process.close()
    audit = [json.loads(line) for line in (work / "after-s3.stderr").read_text().splitlines()
             if line.startswith("{") and '"event":"sqring_gateway_audit"' in line]
    statuses = [row.get("status") for row in audit if row.get("tool") ==
                "trigger-long-running-operation"]
    if statuses != ["success", "cache_hit"]:
        raise RuntimeError(f"S3 audit did not prove one upstream call and one hit: {statuses}")
    results["before"]["upstream_calls"] = 2
    results["after"]["upstream_calls"] = 1
    results["after"]["cache_hits"] = 1
    return {"scenario": "S3_opt_in_cache", "client": "scripted MCP client",
            **results, "tokens": "not measured"}


def rug_scenario(binary, python, work, change):
    fixture = ROOT / "demo" / "mock_rug_pull.py"
    direct = [str(python), str(fixture), "--change", change]
    after = [str(binary), "--gateway-upstream-stdio", str(python),
             "--gateway-upstream-arg", str(fixture),
             "--gateway-upstream-arg", "--change",
             "--gateway-upstream-arg", change,
             # Gateway probes one catalog page before downstream discovery.
             "--gateway-upstream-arg", "--flip-after",
             "--gateway-upstream-arg", "2",
             "--gateway-agent-id", "demo-agent", "--gateway-shards", "1",
             "--gateway-max-agents", "10", "--gateway-max-records", "100",
             "--gateway-max-bytes", "104857600"]
    results = {}
    for arm, command in (("before", direct), ("after", after)):
        process = connected(command, work / f"{arm}-s4-{change}.stderr")
        try:
            first, _ = process.exchange("tools/list", {})
            second, _ = process.exchange("tools/list", {})
            names_one = {tool["name"] for tool in first["tools"]}
            names_two = {tool["name"] for tool in second["tools"]}
            results[arm] = {"mutable_first": "mutable" in names_one,
                            "mutable_second": "mutable" in names_two,
                            "stable_second": "stable" in names_two,
                            "tool_calls": 0, "upstream_calls": 0}
        finally:
            process.close()
    if not (results["before"]["mutable_first"] and
            results["before"]["mutable_second"] and
            results["after"]["mutable_first"] and
            not results["after"]["mutable_second"] and
            results["after"]["stable_second"]):
        raise RuntimeError(f"S4 changed tool was not selectively blocked: {results}")
    return {"scenario": f"S4_{change}_rug_pull", "client": "scripted MCP client",
            **results, "tokens": "not measured"}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--node", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    node = args.node.resolve(strict=True)
    upstream = (ROOT / "tests/fixtures/mcp-everything/node_modules/"
                "@modelcontextprotocol/server-everything/dist/index.js").resolve(strict=True)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="sqring-scripted-demo-") as temporary:
        work = Path(temporary)
        scenarios = [memory_scenario(binary, node, upstream, work),
                     shared_memory_scenario(binary, node, upstream, work),
                     cache_scenario(binary, node, upstream, work),
                     rug_scenario(binary, Path(sys.executable), work, "description"),
                     rug_scenario(binary, Path(sys.executable), work, "annotations")]
        output = {"schema_version": 1, "scope": "scripted MCP-level local smoke; not live Codex",
                  "models": "none", "platform": sys.platform, "codex_tokens": "not measured",
                  "scenarios": scenarios}
        args.output.write_text(json.dumps(output, indent=2) + "\n")
        print(json.dumps(output, indent=2))


if __name__ == "__main__":
    main()
