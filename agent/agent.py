#!/usr/bin/env python3
"""
SQRing Agent Client Demo
Sends MCP JSON-RPC protocol requests over stdio to the iouring-mcp-redis binary.
"""

import json
import os
import subprocess
import sys

def send_rpc(proc, request):
    req_json = json.dumps(request) + "\n"
    proc.stdin.write(req_json)
    proc.stdin.flush()
    response_line = proc.stdout.readline()
    if not response_line:
        return None
    return json.loads(response_line)

def main():
    binary_path = os.path.join(os.path.dirname(__file__), "..", "target", "release", "iouring-mcp-redis")
    if not os.path.exists(binary_path):
        binary_path = os.path.join(os.path.dirname(__file__), "..", "target", "debug", "iouring-mcp-redis")
    
    if not os.path.exists(binary_path):
        print(f"[-] Binary not found at {binary_path}. Please run `cargo build --release` first.")
        sys.exit(1)

    print(f"[+] Launching SQRing MCP Server: {binary_path}")
    proc = subprocess.Popen(
        [binary_path],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True
    )

    try:
        # 1. Initialize
        print("\n--- [1] Initializing MCP Connection ---")
        init_res = send_rpc(proc, {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {"clientInfo": {"name": "agent-py", "version": "1.0"}}
        })
        print(json.dumps(init_res, indent=2))

        # 2. List tools
        print("\n--- [2] Discovering Available Tools ---")
        list_res = send_rpc(proc, {
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        })
        print(json.dumps(list_res, indent=2))

        # 3. SET Key
        print("\n--- [3] Tool Call: redis_set ---")
        set_res = send_rpc(proc, {
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "redis_set",
                "arguments": {"key": "agent_session_state", "value": "active_context_v1"}
            }
        })
        print(json.dumps(set_res, indent=2))

        # 4. GET Key
        print("\n--- [4] Tool Call: redis_get ---")
        get_res = send_rpc(proc, {
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "redis_get",
                "arguments": {"key": "agent_session_state"}
            }
        })
        print(json.dumps(get_res, indent=2))

        # 5. Benchmark Comparison
        print("\n--- [5] Tool Call: bench_compare (io_uring vs epoll) ---")
        bench_res = send_rpc(proc, {
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "bench_compare",
                "arguments": {"iterations": 500}
            }
        })
        print(json.dumps(bench_res, indent=2))

    finally:
        proc.terminate()

if __name__ == "__main__":
    main()
