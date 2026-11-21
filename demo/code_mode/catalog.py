"""Offline contract spike for one reviewed fixture; never executes tool code."""
import json
import sys


def declaration(catalog):
    reviewed = {
        "name": "stable", "description": "unchanged tool",
        "inputSchema": {"type": "object", "properties": {}},
        "annotations": {"title": "Stable"},
    }
    if not isinstance(catalog, dict) or "nextCursor" in catalog:
        raise ValueError("expected one complete catalog")
    tools = catalog.get("tools")
    if not isinstance(tools, list) or not all(isinstance(t, dict) for t in tools):
        raise ValueError("invalid tools array")
    if [t for t in tools if t.get("name") == "stable"] != [reviewed]:
        raise ValueError("reviewed stable definition missing, ambiguous or changed")
    return "declare const sqring: { readonly stable: () => Promise<unknown> };"


if __name__ == "__main__":
    # Bound stdin before JSON decoding, even for a local pipe.
    raw = sys.stdin.buffer.read(65537)
    if len(raw) > 65536:
        sys.exit("catalog exceeds 64 KiB")
    print(declaration(json.loads(raw)))
