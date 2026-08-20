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
