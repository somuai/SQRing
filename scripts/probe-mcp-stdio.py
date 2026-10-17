#!/usr/bin/env python3
"""Relay MCP stdio and record only initialize-version metadata.

Usage: SQRING_MCP_PROBE_PATH=/tmp/probe.jsonl python3 probe-mcp-stdio.py -- COMMAND [ARG...]
"""

import json
import os
import subprocess
import sys
import threading


def main():
    if len(sys.argv) < 3 or sys.argv[1] != "--":
        raise SystemExit("usage: probe-mcp-stdio.py -- COMMAND [ARG...]")
    log_path = os.environ.get("SQRING_MCP_PROBE_PATH")
    if not log_path:
        raise SystemExit("SQRING_MCP_PROBE_PATH is required")

    child = subprocess.Popen(
        sys.argv[2:], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    )
    initialize_ids = set()
    list_ids = set()

    def record(event):
        with open(log_path, "a", encoding="utf-8") as log:
            log.write(json.dumps(event, sort_keys=True) + "\n")

    def client_to_server():
        try:
            for line in sys.stdin.buffer:
                try:
                    message = json.loads(line)
                    if isinstance(message, dict) and message.get("method") == "initialize":
                        initialize_ids.add(message.get("id"))
                        params = message.get("params") or {}
                        client = params.get("clientInfo") or {}
                        record(
                            {
                                "direction": "client_initialize",
                                "protocolVersion": params.get("protocolVersion"),
                                "clientName": client.get("name"),
                                "clientVersion": client.get("version"),
                            }
                        )
                    elif isinstance(message, dict) and message.get("method") == "tools/list":
                        list_ids.add(message.get("id"))
                        record({"direction": "client_tools_list"})
                except (json.JSONDecodeError, TypeError, AttributeError):
                    pass
                child.stdin.write(line)
                child.stdin.flush()
        except (BrokenPipeError, OSError):
            pass
        finally:
            try:
                child.stdin.close()
            except OSError:
                pass

    def server_to_client():
        for line in child.stdout:
            try:
                message = json.loads(line)
                if isinstance(message, dict) and message.get("id") in initialize_ids:
                    result = message.get("result") or {}
                    record(
                        {
                            "direction": "server_initialize",
                            "protocolVersion": result.get("protocolVersion"),
                            "error": message.get("error") is not None,
                        }
                    )
                elif isinstance(message, dict) and message.get("id") in list_ids:
                    result = message.get("result") or {}
                    tools = result.get("tools") or []
                    record(
                        {
                            "direction": "server_tools_list",
                            "toolCount": len(tools) if isinstance(tools, list) else None,
                            "error": message.get("error") is not None,
                        }
                    )
            except (json.JSONDecodeError, TypeError, AttributeError):
                pass
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()

    def forward_stderr():
        while chunk := child.stderr.read(4096):
            sys.stderr.buffer.write(chunk)
            sys.stderr.buffer.flush()

    threads = [
        threading.Thread(target=client_to_server, daemon=True),
        threading.Thread(target=server_to_client, daemon=True),
        threading.Thread(target=forward_stderr, daemon=True),
    ]
    for thread in threads:
        thread.start()
    status = child.wait()
    threads[1].join()
    threads[2].join()
    return status


if __name__ == "__main__":
    raise SystemExit(main())
