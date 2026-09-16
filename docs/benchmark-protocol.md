# SQRing benchmark protocol

Measured results only are recorded here. Goal 11 contains the full
Redis/Dragonfly, native-memory, p99.9, and soak evidence; the Goal 6 section
separately isolates the registered-buffer change.

## Goal 12: full LongMemEval and LoCoMo retrieval baseline

The complete `sqring-goal12-v3` run processed all 500 LongMemEval-S cleaned
questions and all 1,986 LoCoMo questions. The raw retrieval, answer, judgement,
manifest, and aggregate artifacts are retained on the external SSD at
`/Volumes/T7 Shield/SQRing-goal12/results/qwen3-embedding-0.6b-v3/`; the
committed compact summary is
[`docs/benchmarks/goal12-v3-summary.json`](benchmarks/goal12-v3-summary.json).
The aggregate SHA-256 is
`18e4a7e7ebdcc3c610074f4667c7fded5d24f419ec6280c845a958ad7c6eadea`.
All 2,486 retrieval rows, 2,486 answers, and 2,486 judgements are present;
each file has zero error rows. The run manifest SHA-256 is
`83d3823db553f82ae8df915c6efd934ba26aa6b4fc2a9611befb873a0edf84d5` and the
retrieval artifact SHA-256 is
`ef1f4c33a3a76e4096fd043059a06d39619517b53685c9c38d5b973185b679f7`.

| Dataset / slice | Questions | Exact match | Token F1 | Local-judge accuracy |
|---|---:|---:|---:|---:|
| LongMemEval-S cleaned, all | 500 | 0.086000 | 0.191367 | 0.606000 |
| LoCoMo, categories 1–4 | 1,540 | 0.051299 | 0.285297 | 0.910390 |
| LoCoMo, category 5 adversarial/unanswerable | 446 | 0.000000 | 0.000299 | 0.883408 |
| LoCoMo, all categories | 1,986 | 0.039778 | 0.221294 | 0.904330 |

Retrieval metrics are recorded in the compact summary for every declared
cutoff. At the reader cutoffs, LongMemEval-S cleaned nDCG@20 is `0.923722`
over 470 non-abstention questions, and LoCoMo nDCG@200 is `0.539765` over
1,536 comparable retrieval questions. The answerer and judge are the local
`Qwen3-8B-Q4_K_M.gguf` model at temperature zero; embeddings use
`Qwen3-Embedding-0.6B-Q8_0.gguf`. Because the published benchmark rows use
GPT-4/GPT-4o or other supported judge models, these answer-quality numbers are
within-project infrastructure baselines and are not directly comparable to
Mem0, Zep, or other published proprietary-judge results. LoCoMo uses the
pinned Mem0 protocol revision recorded in the manifest. SQRing has no fact
extraction, deduplication, consolidation, temporal invalidation, entity graph,
or cross-encoder reranking layer; the scores therefore describe a minimal
native retrieval implementation, not a competitive claim against
memory-intelligence systems. The LoCoMo license also means these results are
for the documented non-commercial student research use; the dataset and raw
derived artifacts are not committed here.

## Goal 11: full-system benchmark

### Standard RESP server characterization with memtier_benchmark

The custom Rust client comparison below remains useful for comparing SQRing's
RespClient with the redis crate, but it is not a server-industry reference
benchmark and is no longer the primary Redis/Dragonfly characterization.
SQRing now has a separate
[memtier_benchmark runner](../crates/sqring-bench/scripts/run-memtier-comparison.sh).
memtier_benchmark is Redis's purpose-built load generator; its upstream
documentation defines p50, p99, and p99.9 reporting using HdrHistogram, and
Dragonfly uses it in its own published benchmark protocols. This establishes
tool and workload comparability, not a claim that one configuration is a
universal industry standard.

The runner pins these immutable multi-architecture image manifests, resolved
on 2026-09-14:

| Component | Version | Immutable image |
|---|---|---|
| memtier_benchmark | 2.5.1 | redislabs/memtier_benchmark@sha256:5f15b74f657fd30ee73453af9caa1781de1614f4d934d46feee711dc19b758af |
| Redis | 8.8.2 Alpine 3.23 | redis@sha256:96cb544fa0af5aa898d160cffb7dae70c3df117190fc123831c64712cda425ff |
| Dragonfly | 1.40.0 | ghcr.io/dragonflydb/dragonfly@sha256:18228a84e2305d60de390f972f9622ec252120834b22c12b9e5025144b0b37fe |

The predetermined workload is ratio 1:15, 20 clients per thread, four
threads, 256-byte values, and 100,000 requests per client, with distinct
client seeds and p50/p99/p99.9 output. In memtier terminology, requests are
per client, so 4 threads x 20 clients x 100,000 requests produces 8,000,000
operations per backend trial. Each backend is flushed and measured exactly
three consecutive times. The committed runner preserves every raw JSON and
text result, derives a summary containing throughput/p50/p99/p99.9 for all
six trials, and marks a backend high_variance when the relative spread of
any reported metric is greater than 10%. It never selects a best run.

The Linux runner uses host networking, disjoint server/client CPU sets
(0 and 1-3 by default), and temporarily sets transparent huge pages to
never, restoring the prior setting on exit. It records the kernel, CPU,
virtualization type, THP state, exact software versions, image manifests,
and SHA-256s beside the results. The manual GitHub Actions workflow runs the
same script on ubuntu-latest. The current hosted runner exposes only two
logical CPUs, so that fallback pins the server to CPU 0 and the load generator
to CPU 1; all four memtier threads therefore share one client CPU and may be
load-generator-bound. Its output must still be labeled virtualized because CPU
pinning and host networking do not turn a hosted runner into bare metal.

**Measured 2026-09-14 on the virtualized fallback:** the fixed workflow
[run 34812647721](https://github.com/somuai/SQRing/actions/runs/34812647721)
completed all six trials at commit `7521ecb`. Every trial completed exactly
8,000,000 operations (500,000 SET and 7,500,000 GET), with zero connection
errors and no interruption. The downloaded artifact's complete SHA-256 manifest
verified successfully; the compact committed evidence is
[`memtier-2026-09-14.json`](../crates/sqring-bench/results/memtier-2026-09-14.json).

| Backend | Trial | Throughput (ops/s) | p50 (ms) | p99 (ms) | p99.9 (ms) |
|---|---:|---:|---:|---:|---:|
| Redis 8.8.2 | 1 | 53,009.30 | 0.351 | 7.295 | 9.535 |
| Redis 8.8.2 | 2 | 53,158.87 | 0.351 | 6.879 | 10.367 |
| Redis 8.8.2 | 3 | 53,386.58 | 0.351 | 6.591 | 9.343 |
| Dragonfly 1.40.0 | 1 | 51,885.90 | 0.367 | 6.655 | 9.407 |
| Dragonfly 1.40.0 | 2 | 52,076.89 | 0.367 | 6.655 | 9.407 |
| Dragonfly 1.40.0 | 3 | 52,517.03 | 0.359 | 6.623 | 9.215 |

Redis is marked **high variance**: its maximum relative spread was 10.960%
(p99.9), just above the predeclared 10% threshold; throughput spread was
0.712%. Dragonfly was not marked high variance: its maximum spread was 2.228%
(p50), with 1.216% throughput spread.

These are not bare-metal results. The GitHub-hosted runner was a Microsoft
virtual machine exposing two logical CPUs of an AMD EPYC 9V74. Server and load
generator were pinned to CPUs 0 and 1 respectively, THP was disabled during the
run, and all four memtier threads shared the single client CPU. The roughly
52--53k ops/s values may therefore reflect a load-generator bottleneck and must
not be used as stable server-capacity claims. A dedicated Linux bare-metal run
of the same immutable protocol is required for that purpose.

Primary methodology references:
[memtier_benchmark documentation](https://github.com/redis/memtier_benchmark)
and
[Dragonfly's published memtier configuration](https://www.dragonflydb.io/blog/dragonfly-swarm-2tb-enhanced-10m-rps-20m-with-pipelining).

### Native agent-memory characterization

The dedicated
[native-memory-benchmark](../crates/sqring-bench/src/bin/native-memory-benchmark.rs)
characterizes SQRing's own layer rather than comparing those operations with
Redis or Dragonfly raw KV commands. It runs each row three times, with 1,000
unmeasured warmups and 10,000 measured operations per run, reports
p50/p99/p99.9 and throughput for every run, and flags a row when any reported
metric has greater than 10% relative spread. The fixed conditions are:

| Row | Fixed condition |
|---|---|
| memory_record, plain | One-shard public routing path, persistent WAL, each completion includes the configured durability sync |
| memory_record, vector/exact | 1,536 dimensions, 64 interleaved agents so every agent stays below the 1,001-record ANN activation boundary, persistent WAL |
| memory_record, vector/HNSW | 1,536 dimensions, one agent preloaded with 5,000 indexed records, persistent WAL |
| memory_retrieve | HNSW semantic search plus exact rerank, k=10, 1,536 dimensions, 5,000 records |
| tool-cache HIT | Public sharded cache-get path with mini-moka hot tier populated before warmup |
| gateway cache MISS | Full gateway miss, real @modelcontextprotocol/server-everything 2026.7.4 stdio call lasting 0.2 seconds, then cache write; each sample uses a unique cache tenant so it cannot become a hit |

Vector generation and owned input construction occur inside the record-call
timer; fixture population, gateway initialization, connection/process startup,
and warmup are excluded. Retrieval uses one fixed query so this measures
steady-state query cost, not query-vector generation. The gateway row uses a
discarding audit sink to isolate request processing from the operator-selected
audit destination, while preserving the gateway's synchronous audit call.
The benchmark records the OS, architecture, kernel, CPU model, Rust version,
io_uring capability result, immutable process-start commit, harness SHA-256,
and protocol in its JSON artifact. The full fixed suite runs in the dedicated
Linux workflow; a macOS fallback trial was rejected before completion because
it would characterize a different runtime and its vector-plus-WAL phase was
not representative of the production Linux path.

These rows are absolute SQRing operation costs. They are not directly
comparable to Redis/Dragonfly throughput because the operations, durability,
indexing, routing, and protocol work are different.

**Incomplete execution, 2026-09-14:** [run 34812970689](https://github.com/somuai/SQRing/actions/runs/34812970689)
at `c078038` was cancelled by the configured five-hour job limit; GitHub's
annotation states “The job has exceeded the maximum execution time of 5h0m0s”.
The [preserved checkpoint](../crates/sqring-bench/results/native-memory-2026-09-14-incomplete.json)
contains 6/18 trials: three plain persistent writes and three brute-force vector
writes, each with all 10,000 measured samples after 1,000 warmups. Execution
stopped inside the first ANN-write trial; the available logs cannot distinguish
its fixture population, warmup, or measured phase. Retrieval, hot-cache, and
gateway-miss trials were not reached. No completed native-suite claim is made.
The downloaded checkpoint SHA-256 is
`9150c307c4d86b588527eae018cb65397d2c9d374859ef0d10750c267538e1db`;
the committed copy adds only a final newline and has SHA-256
`bab15ccef189b5ddcd225adb97eeb9d8286f4ae6a50f48cc1ad4dfddc992ab14`.
its harness hash was independently matched to the source at `c078038`.
Plain writes have 15.676% maximum inter-trial spread (high variance); brute-force
vector writes have 0.937%. Those vector trials each took about 55 minutes.
The original five-hour execution budget was insufficient. Remaining work needs
separate bounded jobs with the same workload and sample counts; no performance
parameters were tuned and no retry was launched for this failed execution.

**Bounded continuation, 2026-09-14:** [run 34859220932](https://github.com/somuai/SQRing/actions/runs/34859220932)
at `9f4d800` preserved the original workload and sample counts while placing
the remaining conditions in independent jobs. The compact committed evidence is
[`native-memory-2026-09-14-continuation.json`](../crates/sqring-bench/results/native-memory-2026-09-14-continuation.json).
Its three completed artifacts all match the source commit and harness SHA-256
`d5e0938c0e8487f39b3586ebd5e1e4f81fbb1fe9a3351c93c68cab5267f7879b`.
Each has three runs of 10,000 measured operations after 1,000 warmups. The
individual GitHub-hosted VMs differ (as recorded in the artifact), so their
variance includes host variation as well as execution variation.

| Completed row | Run | p50 | p95 | p99 | p99.9 | Throughput | Maximum spread / status |
|---|---:|---:|---:|---:|---:|---:|---|
| HNSW retrieve, k=10, 5,000 records | 1 | 3.466 ms | 3.623 ms | 3.789 ms | 6.785 ms | 288.638 ops/s | 49.754%; high variance |
|  | 2 | 3.692 ms | 3.933 ms | 4.500 ms | 9.909 ms | 268.959 ops/s |  |
|  | 3 | 3.688 ms | 3.946 ms | 4.802 ms | 10.161 ms | 267.820 ops/s |  |
| Tool-cache hot-tier HIT | 1 | 23.163 us | 41.647 us | 51.356 us | 161.051 us | 37,031.759 ops/s | 72.624%; high variance |
|  | 2 | 39.794 us | 46.797 us | 64.501 us | 135.523 us | 26,255.950 ops/s |  |
|  | 3 | 39.985 us | 48.390 us | 62.127 us | 112.791 us | 25,820.931 ops/s |  |
| Gateway cache MISS + real Everything upstream + write | 1 | 201.049 ms | 201.214 ms | 201.544 ms | 202.258 ms | 4.974 ops/s | 0.261%; not high variance |
|  | 2 | 201.054 ms | 201.199 ms | 201.541 ms | 202.623 ms | 4.974 ops/s |  |
|  | 3 | 201.041 ms | 201.215 ms | 201.546 ms | 202.095 ms | 4.974 ops/s |  |

The continuation's ANN-write trial is deliberately **not** represented as a
latency row. It populated all 5,000 vectors at 20:36:08 UTC, then was cancelled
at the configured six-hour limit at 21:00:04 UTC without reaching a warmup or
producing a measured sample (`completed_rows: 0`). The preserved checkpoint is
artifact `10368393424`; it matches the same source commit and harness hash.
This is a measured execution-limit finding under the fixed reference path, not
a reduced-sample result. The production persistent path exports/imports a
validation copy before each mutation
(`PersistentMemory::commit_with_checkpoint_threshold`), so ANN-active writes
also rebuild that validation index. No further ANN trial was launched, no
sample count was reduced, and the complete six-condition native suite is **not
claimed**.

The continuation harness logs fixture and warmup boundaries outside sample
timers and retains fractional throughput in variance calculations. The original
six rows remain in the earlier checkpoint without alteration. Across both
artifacts, 15 of the planned 18 trial rows completed; the three ANN-write rows
remain unavailable because trial 1 could not complete within the fixed cap.

### Predetermined timing-correction protocol (2026-09-13)

This is a measurement correction, not a client capability change. The old
RESP comparison below used asymmetric per-operation timer boundaries:
SQRing constructed its key before timing and reused a payload, while Tokio
constructed both during timing. Those historical rows are retained for
provenance, but are superseded for fair-comparison claims by corrected rows
once measured. Native and persistence rows are unaffected.

Both clients now construct the same 32-byte key and 128-byte payload inside
each operation's timer. Corrected sequential sampling remains 100,000 SETs,
1,000 warmups, one persistent connection, alternating 1,000-operation client
batches. The additional **high-concurrency/batched** condition uses exactly
1,000 persistent connections per client, 10 warmup SETs per connection and
100 measured SETs per connection (100,000 observations per client). It is
the high-concurrency variant, **not RESP pipelining**: at most one SET per
connection is outstanding, at most 1,000 overall. Connection setup and
warmup are excluded. Each client uses one current-thread runtime; connections
are all established before measurement. The timer for each SET includes
input construction and awaiting its response; throughput uses whole-phase
wall time, including task dispatch/join overhead. This is closed-loop load,
not an open-loop queueing-latency test; samples across connections are not
independent trials. High-concurrency client order is fixed: SQRing then
Tokio on Redis, Tokio then SQRing on Dragonfly. Both regimes run once per
backend without parameter search, retries, or confirmation reruns. Failures
must be reported, not dropped from successful latency percentiles.

The [upstream liburing manual](https://kernel.googlesource.com/pub/scm/linux/kernel/git/axboe/liburing/+/refs/heads/master/man/io_uring.7)
describes batching submissions/completions to amortize kernel transitions.
Concurrency enables that opportunity but does not establish actual syscall
batch sizes. Sequential depth-one requests cannot amortize a transition over
multiple outstanding requests, so this mechanism offers no batching benefit
there. This is **not** a universal claim that io_uring can never improve
depth-one latency or must outperform epoll at high concurrency; implementations,
runtime scheduling, backend work, and the actual kernel still decide the result.
The corrected experiment records both outcomes without assuming a winner.

Predetermined environment: local Docker Desktop LinuxKit `6.10.14-linuxkit`
on ARM64, 12 VM logical CPUs and 8,025,148 KiB VM RAM. The benchmark container
is limited to two CPUs and 2 GiB; each dedicated backend container is limited
to two CPUs and 1 GiB, using Redis `8.8.2-alpine3.23` and Dragonfly `v1.40.0`,
one backend at a time on a private Docker network. Neither ports nor existing
backend databases are reused. The benchmark's `FLUSHDB` therefore touches
only its disposable backend. Forced io_uring runs with container seccomp
unconfined; this experiment measures clients, not the production seccomp
posture. Host CPU: Apple M4 Pro. Release build, Rust 1.98, Clang 19 for native
C/C++ dependencies, no SQPOLL or registered buffers. The whole
invocation has a fixed 300-second timeout. Unrelated containers share the VM
and are left running: these are single-run, potentially noisy within-host
comparisons, not a reproduction of Azure's absolute historical timings.
Artifact source SHA-256 identifies the exact harness even before committing.
Compiler setup required GCC 12/Clang 14 compatibility attempts followed by
Clang 19 because the existing `numkong` ARM intrinsics did not build with the
older compilers; those were build failures, not measured trials. The final
link explicitly includes Clang 19's `libclang_rt.builtins-aarch64.a` for the
existing dependency's `__arm_get_current_vg` symbol (Rust disables default
native runtime libraries). No dependency source or feature was changed. Backend
images are `sha256:96cb544fa0af5aa898d160cffb7dae70c3df117190fc123831c64712cda425ff`
(Redis) and `sha256:18228a84e2305d60de390f972f9622ec252120834b22c12b9e5025144b0b37fe`
(Dragonfly). Redis protected mode is disabled only on this disposable private
network; Dragonfly is bound to `0.0.0.0` inside its private container.

### Corrected results — one run per backend, 2026-09-14 IST

Both invocations exited successfully on the configuration above, with
100,000 successful observations in **each** of eight client/regime/backend
rows, zero observed operation errors, no timeout, and no reruns. The benchmark
returns an error rather than dropping failed requests. The Rust version
actually resolved by the image was **1.98.1 (48a229cea 2026-09-01)**.

| Regime | Backend | Client | p50 (us) | p95 (us) | p99 (us) | p99.9 (us) | Throughput (ops/s) |
|---|---|---|---:|---:|---:|---:|---:|
| Corrected sequential, depth 1 | Redis 8.8.2 | SQRing / io_uring | 37.625 | 46.333 | 66.542 | 179.750 | 25,909.5 |
| Corrected sequential, depth 1 | Redis 8.8.2 | redis / Tokio epoll | 38.458 | 46.125 | 61.416 | 145.584 | 25,777.7 |
| **High-concurrency/batched**, N=1,000, pipeline depth 1 | Redis 8.8.2 | SQRing / io_uring | 4,964.834 | 6,311.875 | 7,336.083 | 11,223.584 | 193,197.2 |
| **High-concurrency/batched**, N=1,000, pipeline depth 1 | Redis 8.8.2 | redis / Tokio epoll | 3,868.750 | 5,735.584 | 6,157.042 | 6,561.125 | 238,498.0 |
| Corrected sequential, depth 1 | Dragonfly 1.40.0 | SQRing / io_uring | 46.000 | 75.292 | 100.250 | 223.292 | 18,727.5 |
| Corrected sequential, depth 1 | Dragonfly 1.40.0 | redis / Tokio epoll | 56.208 | 76.792 | 114.333 | 433.083 | 17,694.8 |
| **High-concurrency/batched**, N=1,000, pipeline depth 1 | Dragonfly 1.40.0 | SQRing / io_uring | 5,438.750 | 6,017.417 | 6,168.625 | 6,319.459 | 182,505.3 |
| **High-concurrency/batched**, N=1,000, pipeline depth 1 | Dragonfly 1.40.0 | redis / Tokio epoll | 5,539.084 | 7,280.750 | 7,945.625 | 9,102.417 | 176,777.0 |

**Interpretation:** Redis still favors epoll at p99.9 in both regimes; under
high concurrency epoll also has higher throughput and lower p50/p95/p99.
Sequential Redis throughput is slightly higher for SQRing, not evidence of
a statistically established advantage. The first Dragonfly run favored
SQRing on the reported percentiles and throughput in both regimes, but its
sequential result failed the predeclared stability check below. Thus neither
client wins universally, and higher concurrency did **not**
automatically make io_uring win on Redis. The large latency increase in the
high-concurrency condition accompanies increased aggregate throughput; it
must not be presented as improved single-request latency. No syscall-count
instrumentation was collected, so the results do not prove batching occurred
or identify it as the cause of any difference. These compare complete client
implementations, not the kernel APIs in isolation. Different hardware/kernel,
network path, and shared-VM noise also mean changes versus the historical
Azure table cannot be attributed solely to the timer correction.

Raw artifacts: [Redis](../crates/sqring-bench/results/goal11-timing-2026-09-14-redis.json)
and [Dragonfly](../crates/sqring-bench/results/goal11-timing-2026-09-14-dragonfly.json).
Their SHA-256s are respectively
`992814dae03703e409e76ef24ff806ff95f6c569660e8e79160f5702b16bbdb8` and
`467fa2a299891b5130acec0b06bad1eb80c8f9812a969a9a780533c7b9c6984d`.
They record base checkout `ad83450b8689f3c663ea697d78b34474851726c4`, but the
harness was uncommitted at measurement: its authoritative source SHA-256 is
`c7e67a4770a1b669dd040ef0a91b27767243c95c01335f83b0ed3350664d8073`.
The measured binary SHA-256 was
`9431e9f20d5d09f9dfdb0a33f302b6c9cae73967c9e93c08aa41756f4034e8c0`.

#### Predeclared Dragonfly sequential stability check

Only the Dragonfly sequential row was repeated, once, using the same backend
image, limits, Linux VM, input construction, timer boundaries, 1,000 warmups,
and 100,000 samples. The `--sequential-only` execution mode skips the
high-concurrency condition; it does not change the shared sequential path.
No Redis or high-concurrency row was rerun. The mode addition changes the
harness source/binary hashes, recorded below.

| Run | Client | p50 (us) | p95 (us) | p99 (us) | p99.9 (us) | Throughput (ops/s) |
|---|---|---:|---:|---:|---:|---:|
| First | SQRing / io_uring | 46.000 | 75.292 | 100.250 | 223.292 | 18,727.5 |
| First | redis / Tokio epoll | 56.208 | 76.792 | 114.333 | 433.083 | 17,694.8 |
| Stability repeat | SQRing / io_uring | 46.000 | 76.542 | 119.000 | 286.166 | 18,498.6 |
| Stability repeat | redis / Tokio epoll | 51.833 | 77.417 | 115.125 | 258.125 | 18,001.2 |

Tokio/epoll p99.9 changed by **40.4%** relative to the first run, exceeding
the predeclared 15% threshold. The apparent winner also reversed at p99.9:
the repeat favored epoll by 28.041 us. **High variance observed on shared
ARM64 VM; treat as a single-point observation, not a stable measurement.**
Neither Dragonfly sequential run is evidence that either kernel interface is
reliably faster. The first high-concurrency row was not repeated and remains
a single-point observation subject to the same shared-VM caveat.

Raw repeat artifact:
[Dragonfly sequential stability repeat](../crates/sqring-bench/results/goal11-timing-2026-09-14-dragonfly-sequential-rerun.json),
SHA-256 `d6f1a9d24110e2eafdfe7a965039d4ae71197251c30e579756a4617e52c8822a`.
Its harness source SHA-256 is
`ff1f896e2ca0591221527ccbce7413de17f4b97a984119db480482798f1ef31a`;
the measured binary SHA-256 is
`aa9daeea5ce0e949c0d93e2405461939fba0480441d61ed3ea20a555e642ea1b`.

Reproduction inside the specified Linux build container (only use disposable
backends: the harness issues `FLUSHDB`):

```sh
CC=clang-19 CXX=clang++-19 CARGO_TARGET_DIR=/tmp/bench-target \
  CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo rustc --locked --release -j 2 -p sqring-bench --bin goal11-benchmark -- \
  -C linker=clang-19 \
  -C link-arg=/usr/lib/llvm-19/lib/clang/19/lib/linux/libclang_rt.builtins-aarch64.a
timeout 300 /tmp/bench-target/release/goal11-benchmark \
  redis sqring-methodology-redis-20260913:6379 /tmp/methodology-redis.json
# Stop the disposable Redis server, then start the specified Dragonfly image.
timeout 300 /tmp/bench-target/release/goal11-benchmark \
  dragonfly sqring-methodology-dragonfly-20260913:6379 /tmp/methodology-dragonfly.json
# The stability repeat used the same Dragonfly command with an additional
# `--sequential-only`; it was run only once after the full experiment.
```

Set `SQRING_BENCH_IMAGE`, `SQRING_BENCH_IMAGE_ID`, `SQRING_BENCH_CPU_LIMIT=2`,
and `SQRING_BENCH_MEMORY_LIMIT=1g` to record each backend's provenance as above.
The existing CI workflow has automatic suspicious-result confirmation steps;
it was **not** used to execute this one-run experiment and was not modified.
Validation passed: `cargo fmt -p sqring-bench --check`,
`cargo test --locked -p sqring-bench --all-targets` (25 tests), and
`cargo clippy --locked -p sqring-bench --all-targets -- -D warnings`.
Tests check the fixed input dimensions/unique keys/sample counts and enforce
that both sequential paths construct inputs after starting their timer.
The temporary benchmark containers/network were removed after preserving
both artifacts; unrelated containers were not stopped or modified.

### Historical RESP results — asymmetric timer boundaries

These rows are the unretried result from successful fixed-environment job
[`32926235201`](https://github.com/somuai/SQRing/actions/runs/32926235201),
commit `72dc2935590f98ad12f6ecac88a5ca96c107b305`. The pinned runner label was
`ubuntu-24.04`; the realized machine was Linux x86-64, kernel
`6.17.0-1022-azure`, Intel Xeon Platinum 8370C at 2.80 GHz, two logical CPUs,
8,127,868 KiB memory, and Rust 1.98.0. Each RESP server ran alone with two CPUs
and 1 GiB RAM. Redis 8.8.2 used image ID
`sha256:dd2137874a0a40eeada9667818ec7cb1f753ea2f4ca945b74b429beda9a3f904`;
Dragonfly 1.40.0 used
`sha256:908b0387bf663ca41a43f85b5ca266b5f70647a7c5afc21c19474045fe67de4a`.

RESP rows contain 100,000 observations after 1,000 warmups. They use persistent
connections, sequential 32-byte keys, 128-byte values, and counterbalanced
1,000-operation batches. SQRing is a forced Monoio `IoUringDriver`; the
baseline is the `redis` crate on Tokio/epoll. Neither backend showed the
predeclared greater-than-2x suspicious advantage, so no confirmation row was
triggered.

| Backend | Client | p50 | p95 | p99 | p99.9 | Throughput |
|---|---|---:|---:|---:|---:|---:|
| Redis 8.8.2 | SQRing / io_uring | 73.214 us | 80.874 us | 89.004 us | 203.889 us | 13,419.4 ops/s |
| Redis 8.8.2 | `redis` / Tokio epoll | 74.898 us | 82.567 us | 90.494 us | 144.859 us | 13,244.1 ops/s |
| Dragonfly 1.40.0 | SQRing / io_uring | 88.026 us | 107.525 us | 115.465 us | 236.592 us | 11,193.0 ops/s |
| Dragonfly 1.40.0 | `redis` / Tokio epoll | 90.764 us | 109.662 us | 117.451 us | 229.032 us | 11,080.3 ops/s |

Native steady-state rows contain 100,000 observations after 1,000 warmups,
except semantic retrieval, WAL, and snapshot publication, which contain 10,000
observations after 100 warmups. The 32 agent IDs are interleaved. Snapshot
throughput sums exactly the publication intervals represented by its latency
samples; setup WAL appends are excluded.

| Native operation | p50 | p95 | p99 | p99.9 | Throughput |
|---|---:|---:|---:|---:|---:|
| Episodic append, no vector | 0.674 us | 1.935 us | 3.053 us | 7.608 us | 1,057,929.0 ops/s |
| Recent retrieve, limit 10 | 1.924 us | 3.704 us | 3.738 us | 9.038 us | 429,101.1 ops/s |
| ANN semantic retrieve, 1,024 records/agent | 0.958 ms | 1.115 ms | 1.311 ms | 1.398 ms | 1,028.0 ops/s |
| Tool-cache put | 226.644 us | 437.625 us | 456.077 us | 578.575 us | 4,056.4 ops/s |
| Tool-cache hot hit | 1.066 us | 1.129 us | 2.008 us | 5.774 us | 883,146.6 ops/s |
| Tool-cache delete | 314.073 us | 438.697 us | 457.530 us | 551.529 us | 3,532.2 ops/s |
| Durable WAL append including `fdatasync` | 0.445 ms | 0.538 ms | 0.621 ms | 0.861 ms | 2,194.9 ops/s |
| Atomic snapshot publication | 1.315 ms | 1.485 ms | 1.679 ms | 2.218 ms | 753.2 ops/s |

The same CI run's official MCP Inspector 2.3.0 job passed on both stdio and
Streamable HTTP. Benchmark and conformance passage do not imply retrieval-
quality superiority over memory-intelligence systems.

### Goal 11 soak result

The same unretried run completed a 60-second warmup followed by exactly 900
measured seconds with 100 HTTP workers, 32 agents, and a separate native-memory
worker. It completed 89,874 HTTP and 89,363 native operations with zero errors.
Server and harness fd deltas were both zero. Least-squares RSS slopes were
14.714 and 25.543 KiB/min respectively, so the safety gate passed.

| Soak window | HTTP p50 | HTTP p99 | HTTP p99.9 | Server RSS | Server fds |
|---|---:|---:|---:|---:|---:|
| Minute 1 | 0.107 ms | 0.321 ms | 0.388 ms | 9,532 KiB | 12 |
| Minute 15 | 0.387 ms | 0.946 ms | 1.259 ms | 9,752 KiB | 12 |

HTTP p99.9 increased 3.246x, an absolute 0.871 ms. The artifact's predeclared
material classifier requires both greater than 2x and greater than 1 ms, so its
flag is false; the relative drift is nevertheless reported rather than called
flat. Two rejected preliminary trials observed 2.192x and 2.450x p99.9 growth.
The repeated drift is a negative latency-stability observation whose cause was
not isolated by this goal. It did not coincide with errors, fd growth, or an
unbounded RSS slope. Every one-minute sample is committed in
[`docs/benchmarks/goal11-soak-72dc293.json`](benchmarks/goal11-soak-72dc293.json).

## Goal 10: exact KNN ceiling and ANN decision

The workload is one single-owner store, one agent, 1,536-dimensional finite
vectors, `k=10`, five warmup queries, 100 measured queries, and 20 deterministic
queries checked against exact ground truth for recall. A row passes only at
p99 no greater than 10 ms, throughput at least 100 queries/s, and recall@10 at
least 0.95. Latencies use nearest-rank percentiles. These are infrastructure
criteria for this declared workload, not a retrieval-quality comparison with
Mem0, Zep, or another memory-intelligence system.

The pre-ANN exact artifact came from unretried Linux run
[`32738350707`](https://github.com/somuai/SQRing/actions/runs/32738350707),
commit `5573e0e83c93155165bd3573ac9465959ebe816b`. The final artifact came
from successful run
[`32741907802`](https://github.com/somuai/SQRing/actions/runs/32741907802),
exact commit `1af852cfb7175f282d91ecd23310319cadac07df`. Both used Linux x86-64,
kernel `6.17.0-1022-azure`, and two logical CPUs.

| Implementation | Records | Build | p50 | p95 | p99 | Throughput | Recall@10 | ANN memory | Decision |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| Exact brute force, pre-ANN | 1,000 | 7 ms | 1.936 ms | 2.011 ms | 2.160 ms | 507.1 q/s | 1.000 (oracle) | n/a | pass |
| Exact brute force, pre-ANN | 5,000 | 36 ms | 10.379 ms | 11.188 ms | 11.528 ms | 94.0 q/s | 1.000 (oracle) | n/a | fail |
| Exact brute force, final | 1,000 | 15 ms | 1.898 ms | 1.966 ms | 1.988 ms | 520.0 q/s | 1.000 | n/a | pass |
| USearch HNSW + exact rerank | 5,000 | 11,399 ms | 4.326 ms | 4.547 ms | 4.639 ms | 230.2 q/s | 0.990 | 67,149,184 B | pass |
| USearch HNSW + exact rerank | 10,000 | 34,748 ms | 6.479 ms | 6.684 ms | 6.855 ms | 154.0 q/s | 0.855 | 134,298,048 B | fail: recall |

The exact implementation's measured ceiling was at least 1,000 and less than
5,000 records. That result justified the ANN evaluation. The first local ANN
trial—connectivity 16, add/search expansion 128, and 64 reranked candidates—was
rejected and retained in the evidence history because 5,000-record recall@10
was only 0.62. The accepted configuration uses connectivity 16, add expansion
256, search expansion 512, and exact reranking of up to 512 candidates. Its
measured ceiling is at least 5,000 and less than 10,000 records: the 10,000 row
fails the predeclared recall gate even though its latency and throughput pass.
Brute force remains the only path through 1,000 records and the safe fallback
if the derived ANN accelerator fails.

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
