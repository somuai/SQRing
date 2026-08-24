# SQRing benchmark protocol

Measured results only are recorded here. Broader Redis/Dragonfly, native-memory,
p99.9, and soak comparisons belong to Goal 11; this Goal 6 section isolates the
registered-buffer change required before those full-system measurements.

## Goal 6: registered buffers

The reproducible harness is `goal6-buffer-bench` in `sqring-persist`. CI runs it
in release mode with the compile-time forced `IoUringDriver` and explicit
`registered-buffers` feature; it fails unless
kernel buffer registration succeeds, WAL rows advance `WriteFixed`, and the
RESP row advances `ReadFixed`. RESP sends retain `SEND | MSG_NOSIGNAL` to avoid
the socket `WriteFixed` SIGPIPE hazard. An ordinary owned buffer and a
registered buffer are preallocated with the same 1,024-byte payload. Both
variants receive 100 warmup operations, and successive 100-operation batches
counterbalance which variant runs first. Registration is outside steady-state
timing and reported separately; fixed-op counters are captured per row.

WAL writes are measured both without a durability barrier and with `fdatasync`
after every operation. The RESP-shaped case uses two persistent loopback TCP
connections to the same in-process `+OK` server and measures one 1,024-byte
request plus its five-byte response. The ordinary and fixed variants perform
the same number of syscalls and copies after setup. Values below are from one
unretried CI invocation on Linux x86-64, kernel `6.17.0-1020-azure`, from
GitHub Actions run
[`31727764472`](https://github.com/somuai/SQRing/actions/runs/31727764472)
at commit `d80f4181bd6da7301086aead2a2e064f6fe6efed`. The measured one-time
registration cost was 6 us. Goal 11 will add repeated-trial statistical rigor.

| Fixed-buffer isolation row | Iterations | Ordinary mean | Registered mean | Latency change | Ordinary throughput | Registered throughput | Throughput change |
|---|---:|---:|---:|---:|---:|---:|---:|
| WAL write, no `fdatasync` | 10,000 | 30.822 us | 31.383 us | +1.822% | 32,444.43 ops/s | 31,863.96 ops/s | -1.789% |
| WAL write + `fdatasync` each op | 200 | 373.416 us | 407.794 us | +9.206% | 2,677.98 ops/s | 2,452.22 ops/s | -8.430% |
| RESP-shaped loopback round trip | 10,000 | 45.198 us | 46.790 us | +3.523% | 22,124.91 ops/s | 21,371.87 ops/s | -3.404% |

Positive latency change means the registered variant was slower. The fixed-op
counters prove that the measured paths submitted 10,000 `WriteFixed`
operations in the first WAL row, 200 in the durable WAL row, and 10,000
`ReadFixed` operations in the RESP row. Registered buffers were slower in all
three rows on this runner; this is a negative result, not evidence of a
performance benefit. Accordingly, production builds use ordinary buffers by
default; fixed buffers require the explicit `registered-buffers` build feature.
The local Apple M4 Pro host exercises only the
kqueue/legacy fallback and cannot supply a registered-buffer number.

## Goal 9: advanced `io_uring` evidence gates

Goal 9 measured each candidate before any production implementation. The
measurement-only commit was `899f4279d7a4c8bf99aaed8734b9120eb138d575`;
the unretried Linux run was
[`32735668771`](https://github.com/somuai/SQRing/actions/runs/32735668771)
on x86-64, kernel `6.17.0-1022-azure`, with two logical CPUs. Its raw
machine-readable results are the `goal9-preimplementation-measurements`
artifact. The benchmark uses restricted rings and registered buffers, but it
does not add a production opcode, setup flag, or configuration value.

### SQPOLL tradeoff

Six counterbalanced batches performed 12,000 production-shaped 1 KiB
`WriteFixed` operations per variant after warmup. The application thread was
pinned to CPU 0 and SQPOLL to CPU 1. `/proc/stat` measured the polling CPU over
the timed intervals. Process CPU time excludes the SQPOLL kernel thread, so the
separate polling-CPU utilization is the authoritative dedicated-core cost.

| SQPOLL tradeoff | Ordinary ring | SQPOLL ring | Change |
|---|---:|---:|---:|
| Mean latency | 6.113 us | 6.228 us | +1.890% |
| p50 latency | 5.769 us | 5.809 us | +0.693% |
| p95 latency | 7.050 us | 6.260 us | -11.206% |
| p99 latency | 9.084 us | 11.728 us | +29.106% |
| Throughput | 162,651.08 ops/s | 159,587.30 ops/s | -1.884% |
| Process CPU time | 84.198 ms | 147.555 ms | +75.250% |
| Dedicated polling CPU utilization | 12.5% background | 100.0% | +87.5 pp |
| Throughput per reserved CPU | 162,651.08 ops/s/core | 79,793.65 ops/s/core | -50.942% |

SQPOLL is not implemented. It slightly reduced p95 in this invocation, but
mean, p50, p99, raw throughput, process CPU, and throughput after charging the
dedicated core all regressed. In SQRing's one-ring-per-shard architecture it
would also reserve one extra polling CPU per shard, so the isolated p95 result
does not justify its production cost. The existing ordinary restricted ring
remains the only configured mode.

### MCP message distribution and multishot receive

The unchanged Goal 3 live Streamable HTTP sweep opened real TCP connections
at N = 10, 100, 1,000, 2,000, 4,000, and 8,000. It captured the complete
JSON-RPC body sizes for the six initialize exchanges and 15,110 tools/list
exchanges. All 15,116 connections succeeded.

| Direction | Count | Min | p50 | p95 | p99 | Max | Total |
|---|---:|---:|---:|---:|---:|---:|---:|
| Request body | 15,116 | 58 B | 58 B | 58 B | 58 B | 163 B | 877,358 B |
| Response body | 15,116 | 154 B | 1,163 B | 1,163 B | 1,163 B | 1,163 B | 17,573,854 B |

The observed minimum, median, and maximum were exactly one MCP message per
connection. Multishot receive is therefore not implemented: although every
body is small enough for a bounded provided-buffer pool, the measured Goal 3
transport never has a second receive to amortize from the same multishot SQE.
Adding buffer-group registration, recycling, and multishot lifecycle handling
would add complexity and restricted-ring surface with zero submission savings
for the measured workload.

### Zero-copy send

The benchmark generated an actual format-v1 WAL record frame and snapshot
image through Goal 6's production encoders, then sent each payload over
loopback TCP using ordinary `SEND | MSG_NOSIGNAL` and registered-buffer
`SEND_ZC`. Ten batches counterbalanced variant order. The timer for `SEND_ZC`
ends only after its notification CQE, when the buffer is safe to reuse. Every
measured zero-copy operation emitted a notification and none reported the
kernel's copied-fallback flag.

| Payload | Size | Operations | Ordinary mean | `SEND_ZC` mean | Latency change | Ordinary throughput | `SEND_ZC` throughput | Throughput change | Copied fallbacks |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| WAL frame | 1,205 B | 5,000 | 5.184 us | 14.582 us | +181.283% | 191,747.13 ops/s | 68,429.87 ops/s | -64.312% | 0/5,000 |
| Snapshot image | 1,090,265 B | 100 | 173.358 us | 314.126 us | +81.201% | 5,766.78 ops/s | 3,182.96 ops/s | -44.805% | 0/100 |

For completeness, WAL p50/p95/p99 were 3.125/12.889/15.483 us for ordinary
send and 14.151/16.335/24.196 us for `SEND_ZC`. Snapshot p50/p95/p99 were
95.193/596.648/623.769 us for ordinary send and
287.733/632.352/836.039 us for `SEND_ZC`.

Zero-copy send is not implemented. It was materially slower for both the small
WAL frame and the 1.09 MiB snapshot, even though the kernel reported genuine
zero-copy completion rather than copied fallback. Production retains Goal 6's
ordinary `SEND | MSG_NOSIGNAL`; `SEND_ZC` is not admitted to Goal 7's restricted
opcode set.
