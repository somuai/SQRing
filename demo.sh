#!/bin/bash
set -e

echo "=== [SQRing Demo Setup] ==="

# Check Redis
if ! pgrep -x "redis-server" > /dev/null; then
    echo "[+] Starting local Redis daemon..."
    redis-server --daemonize yes || echo "[-] Warning: Could not start redis-server. Make sure Redis is installed and running."
else
    echo "[+] Redis server is already running."
fi

# Build project
echo "[+] Building SQRing (iouring-mcp-redis)..."
cargo build --release

# Run Agent
echo "[+] Running Python Agent Demo..."
python3 agent/agent.py
