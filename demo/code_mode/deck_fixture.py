"""Synthetic, local stdio MCP upstream: no Canva, credentials or network."""
import json
import sys

DECKS = [
    {"id": "d1", "title": "Release", "slides": 12},
    {"id": "d2", "title": "Release notes", "slides": 3},
    {"id": "d3", "title": "Review", "slides": 8},
    {"id": "d4", "title": "Review", "slides": 2},
]


def definition(name, field):
    return {"name": name, "description": "Read synthetic deck metadata.",
            "annotations": {"readOnlyHint": True},
            "inputSchema": {"type": "object", "properties": {field: {"type": "string"}},
                            "required": [field], "additionalProperties": False}}


TOOLS = [definition("search_decks", "query"), definition("read_deck", "id")]


def handle(method, params, *, decks=DECKS):
    if method == "initialize":
        return {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                "serverInfo": {"name": "sqring-synthetic-decks", "version": "1"}}
    if method == "tools/list":
        return {"tools": TOOLS}
    if method != "tools/call":
        raise ValueError("unsupported method")
    tool, args = params["name"], params["arguments"]
    if tool == "search_decks" and set(args) == {"query"}:
        result = [{k: row[k] for k in ("id", "title")} for row in decks
                  if args["query"] in row["title"]]
    elif tool == "read_deck" and set(args) == {"id"}:
        result = next(row for row in decks if row["id"] == args["id"])
    else:
        raise ValueError("unsupported call")
    return {"content": [{"type": "text", "text": json.dumps(result)}]}


def serve(decks=DECKS):
    for line in sys.stdin:
        msg = json.loads(line)
        if "id" not in msg:
            continue
        reply = {"id": msg["id"], "jsonrpc": "2.0"}
        try:
            reply["result"] = handle(msg["method"], msg.get("params", {}), decks=decks)
        except (KeyError, ValueError, TypeError, StopIteration):
            reply["error"] = {"code": -32602, "message": "unsupported fixture request"}
        print(json.dumps(reply), flush=True)


if __name__ == "__main__":
    serve()
