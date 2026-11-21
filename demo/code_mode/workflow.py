"""Replay fixed, trusted composition through direct MCP and optionally real SQRing.

This is a correctness oracle, not a sandbox, model run or latency benchmark.
"""
import argparse
import importlib.util
import json
import sys
import tempfile
from pathlib import Path

from deck_fixture import TOOLS

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("mcp_client", HERE.parents[1] / "scripts/t9-gateway-bench.py")
client = importlib.util.module_from_spec(spec)
spec.loader.exec_module(client)
EXPECTED = [{"title": "Release", "slides": 12}, {"status": "missing"}, {"status": "ambiguous"}]
CALLS = ["search_decks", "read_deck", "search_decks", "search_decks"]


def check_catalog(catalog):
    if "nextCursor" in catalog:
        raise ValueError("incomplete fixture catalog")
    for reviewed in TOOLS:
        if [t for t in catalog["tools"] if t["name"] == reviewed["name"]] != [reviewed]:
            raise ValueError("missing, ambiguous or changed binding")


def lookup(call, query):
    matches = [d for d in call("search_decks", {"query": query}) if d["title"] == query]
    if len(matches) != 1:
        return {"status": "ambiguous" if matches else "missing"}
    row = call("read_deck", {"id": matches[0]["id"]})
    if row["id"] != matches[0]["id"] or row["title"] != query:
        raise ValueError("inconsistent fixture detail")
    return {"title": row["title"], "slides": row["slides"]}


def run(command, log, compose=lookup):
    proc = client.McpProcess(command, log)
    names = []
    try:
        negotiated, _ = proc.exchange("initialize", {"protocolVersion": "2025-06-18",
            "capabilities": {}, "clientInfo": {"name": "sqring-composition-oracle", "version": "1"}})
        if negotiated["protocolVersion"] != "2025-06-18":
            raise ValueError("protocol negotiation mismatch")
        proc.notify_initialized()
        check_catalog(proc.exchange("tools/list", {})[0])

        def call(name, args):
            if name not in {"search_decks", "read_deck"} or len(names) >= 4:
                raise ValueError("outside fixture capability or budget")
            names.append(name)
            response, _ = proc.exchange("tools/call", {"name": name, "arguments": args})
            if response.get("isError"):
                raise RuntimeError("fixture tool error")
            return json.loads(response["content"][0]["text"])

        answers = [compose(call, title) for title in ("Release", "Missing", "Review")]
        if answers != EXPECTED or names != CALLS:
            raise ValueError("semantic or call trace mismatch")
        return answers
    finally:
        proc.close()
        proc.child.stdout.close()


def check_audit(lines):
    actual = []
    for line in lines:
        if line.startswith("{"):
            row = json.loads(line)
            if row.get("event") == "sqring_gateway_audit":
                actual.append((row["tool"], row["source"], row["status"]))
    if actual != [(name, "upstream", "success") for name in CALLS]:
        raise ValueError("gateway audit does not match complete uncached trace")
    return actual


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--gateway", type=Path, help="existing iouring-mcp-redis binary")
    mode.add_argument("--fixture-only", action="store_true")
    args = parser.parse_args()
    upstream = [sys.executable, str(HERE / "deck_fixture.py")]
    with tempfile.TemporaryDirectory(prefix="sqring-code-mode-") as temp:
        base = Path(temp)
        result = {"direct": run(upstream, base / "direct.log"), "gateway": "not run"}
        if args.gateway:
            log = base / "gateway.log"
            command = client.arm_command("gateway", "none", upstream, str(args.gateway.resolve()), 0, 0)
            result["gateway"] = run(command, log)
            result["gateway_audit"] = check_audit(log.read_text().splitlines())
        print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
