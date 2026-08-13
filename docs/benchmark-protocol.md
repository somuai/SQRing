# SQRing benchmark protocol

Measured results only are recorded here. Broader Redis/Dragonfly, native-memory,
p99.9, and soak comparisons belong to Goal 11; this Goal 6 section isolates the
registered-buffer change required before those full-system measurements.

## Goal 6: registered buffers

The reproducible harness is `goal6-buffer-bench` in `sqring-persist`. CI runs it
in release mode with the compile-time forced `IoUringDriver`; it fails unless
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
unretried CI invocation; Goal 11 will add repeated-trial statistical rigor.

| Fixed-buffer isolation row | Iterations | Ordinary mean | Registered mean | Latency change | Ordinary throughput | Registered throughput | Throughput change |
|---|---:|---:|---:|---:|---:|---:|---:|
| WAL write, no `fdatasync` | Pending CI measurement | — | — | — | — | — | — |
| WAL write + `fdatasync` each op | Pending CI measurement | — | — | — | — | — | — |
| RESP-shaped loopback round trip | Pending CI measurement | — | — | — | — | — | — |

The table is intentionally pending until the Linux runner produces real
io_uring fixed-op evidence; the local Apple M4 Pro host exercises only the
kqueue/legacy fallback and cannot supply a registered-buffer number.
