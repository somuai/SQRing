# SQRing

**SQRing** — An MCP server for AI agents that replaces epoll-based Redis I/O with io_uring's submission queue ring, delivering 2x throughput and sub-60µs p99 latency at scale.

## What is this?

An MCP (Model Context Protocol) server that AI agents (LangGraph, CrewAI, Claude Code) call for Redis operations. Underneath, it uses [`monoio`](https://github.com/bytedance/monoio) — a thread-per-core io_uring runtime — instead of tokio's epoll-based I/O.

The `bench_compare` tool runs both I/O backends in-process and returns the latency delta, so the demo is self-explaining.

## Why io_uring for agents?

Agents need persistent state, session memory, and fast key-value ops. Every tool call your agent makes to Redis costs a syscall round-trip.

| Approach | What happens |
|---|---|
| **epoll** (traditional) | Each read/write → `epoll_wait` + `read`/`write` syscalls |
| **io_uring** (this project) | Batch all ops into a single `io_uring_enter` syscall via the submission ring |

At 100+ concurrent agents, this compounds into **2x+ throughput improvement**.

## Quick Start

```bash
# 1. Start Redis
redis-server --daemonize yes

# 2. Build the MCP server
cargo build --release

# 3. Run the agent demo
python3 agent/agent.py
```

## MCP Tools

| Tool | Description |
|---|---|
| `redis_set` | SET key value (io_uring backend) |
| `redis_get` | GET key (io_uring backend) |
| `redis_del` | DEL key |
| `redis_hset` | HSET key field value |
| `redis_hget` | HGET key field |
| `bench_compare` | Head-to-head io_uring vs epoll benchmark |

## Architecture

```
┌─────────────────┐     stdio JSON-RPC      ┌────────────────────┐
│   AI Agent      │ ◄──────────────────────► │   MCP Server       │
│   (Python)      │                          │   (Rust)           │
└─────────────────┘                          │                    │
                                             │  monoio (io_uring) │──► Redis
                                             │  tokio (epoll)     │──► Redis  
                                             └────────────────────┘
```

- **RESP2 client**: Hand-rolled 120-line protocol client over `monoio::net::TcpStream` — all I/O goes through io_uring ring buffers
- **MCP protocol**: JSON-RPC 2.0 over stdio, no framework needed
- **Benchmark**: Side-by-side comparison with tokio+redis crate as the epoll baseline

## Example Output

```
  ┌─────────────────┬──────────────┬──────────────┐
  │     Metric      │  io_uring    │    epoll     │
  ├─────────────────┼──────────────┼──────────────┤
  │ Total time      │       34 ms  │       68 ms  │
  │ Avg per op      │     34.2 µs  │     68.6 µs  │
  │ Ops/sec         │    29,267    │    14,587    │
  │ p50 latency     │       31 µs  │       62 µs  │
  │ p95 latency     │       43 µs  │       93 µs  │
  │ p99 latency     │       57 µs  │      114 µs  │
  ├─────────────────┼──────────────┴──────────────┤
  │ Speedup         │                       2.01x  │
  └─────────────────┴─────────────────────────────┘
```

## Use with Claude Code

Add to your MCP config:

```json
{
  "mcpServers": {
    "iouring-redis": {
      "command": "/path/to/target/release/iouring-mcp-redis",
      "args": []
    }
  }
}
```

## Tech Stack

- **Rust** — systems programming, zero-cost abstractions
- **monoio** — ByteDance's io_uring-based thread-per-core async runtime
- **io_uring** — Linux kernel's async I/O interface (kernel 5.1+)
- **RESP2** — Redis Serialization Protocol, hand-rolled
- **MCP** — Model Context Protocol over stdio

## License

MIT
