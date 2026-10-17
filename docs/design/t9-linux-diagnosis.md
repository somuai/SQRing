# T9 Linux diagnostic design

## Read-only Azure quota gate (2026-10-16)

The T9 VM must not be created from SKU visibility alone. A read-only regional
usage query checks five policy-allowed regions for both Total Regional vCPUs
and the relevant Arm family quotas. Azure CLI may serialize usage and limits
as strings, so the parser converts explicit decimal integers before computing
headroom. A missing row, missing value, or non-numeric value fails closed and
prints the raw offending value. A saved sample exercises both string-typed
numbers and the missing-field failure before any live result is trusted.
This gate changes no pre-registered workload or threshold. Rejected
alternatives: treating absent values as zero (could conceal an API problem)
and relying on the portal's adjustable flag (not an actual grant).

Status: harness preparation only. No T9 result exists until a qualified Linux
host runs the scripts and its raw artifacts are reviewed.

## Scope and boundary

Prepare an Ubuntu 24.04 host, reject unsuitable hosts before any benchmark,
then execute the declared sequence: two unchanged-build A/A repetitions of
the W2 direct/gateway workload and Redis comparison; a 1/16/64/256-connection
RESP2 sweep with the same SQRing `io_uring` and Tokio/epoll clients; profiling;
and a 10,000-record HNSW recall sweep. Changes here instrument the benchmark,
not the gateway, memory store, RESP client, or production HNSW defaults. Do not
use macOS or a shared CI runner to substitute for the qualified VM.
The initial host plan selected EC2 `c7g.xlarge` in `eu-north-1`: four Graviton3
cores with one hardware thread per core in a **shared-tenancy cloud VM**,
not an exclusive Dedicated Host. Since virtualization can still add host
noise, the unchanged A/A CV gate qualifies the instance or stops T9.
Azure D4ps is a conditional alternative only if the student's subscription
actually permits the size and the same preflight passes on that VM.

The HNSW sweep has two separate input conditions with identical predeclared
parameter tuples and exact-cosine recall@10 scoring. The original synthetic
Goal 10 fixture remains unchanged. The additional condition reads the first
10,020 **distinct** cache rows in file order from the external Goal 12 v3
`embedding-cache.jsonl`: 10,000 indexed vectors followed by 20 disjoint query
vectors. The v3 manifest must identify `sqring-goal12-v3`, Qwen3-Embedding-0.6B,
and 1,024 dimensions. Hash both cache and manifest in the raw output. Do not
copy the cache or any dataset-derived vectors into Git. This diagnostic uses
cached vectors as a geometric workload, not LongMemEval/LoCoMo labels or a
retrieval-quality estimate. It cannot replace W3's pre-registered evaluation.

## Mac-only recall check (2026-10-15)

While a qualifying Linux host is unavailable, run the same fixed HNSW parameter
grid locally for **recall only**. An explicit `--exploratory-local` mode omits
build and query timings from its artifact and labels the macOS condition. The
Linux T9 invocation and four-core preflight remain unchanged. This check can
validate the exact-cosine oracle and inspect geometric recall on both inputs;
it cannot establish QPS, latency, A/A noise, an `io_uring`/epoll comparison,
or a production tuning decision. Rejected alternatives: weakening the Linux
preflight (would mislabel evidence) and publishing Mac timing columns (would
invite an invalid cross-platform performance comparison).

T9 is exploratory. It does not amend any registered hypothesis or threshold.
If it motivates a fix, re-measure that fix under the original conditions.

## Azure adapter and stage disk guard (2026-10-15)

The existing T9 runner is AWS-only because its deadline assumes EC2
instance-initiated shutdown with Terminate behavior. An Azure guest shutdown
does not provide the same billing guard. Keep the benchmark stages and gates
in one runner, but select a provider-specific deadline source: the existing
EC2 timer/boot-ID record for AWS, or an operator-attested Azure portal
Auto-shutdown deadline. For Azure, reject a missing, expired, or implausibly
distant deadline; cap each stage at the earlier of `--max-hours` and 30 minutes
before that deadline. Record the guard type and deadline in the manifest.
The operator must verify Auto-shutdown in the portal, set a local reminder
to pull results, and delete the resource group afterward. These manual
attestations cannot prove the portal schedule is active; the VM and all
cost-control details remain unverified until the operator inspects a real
Azure VM. Never call an AWS API or invoke an OS shutdown in the Azure path.

Replace the coarse 20-GiB preflight disk check with per-stage free-space
floors on the actual build and output filesystems, checked immediately before
the stage begins. Preserve a 20-GiB combined floor for `prepare` when those
filesystems are shared; later stages have their own smaller, freshly checked
floors rather than inheriting a stale once-per-run check. The floors are
conservative planning allowances, **not**
measurements of stage output size or a guarantee the stage will fit. Keep
the same CPU/kernel/driver/governor checks, the A/A CV hard gate, stage time
budgets, and raw-stage archiving. If a stage exceeds its disk allowance at
runtime, preserve partial artifacts and fail closed. A clean Azure pilot must
precede a full run; the pilot is not publishable evidence. Rejected
alternatives: spoofing `T9_PROVIDER=aws` on Azure (false provenance and unsafe
shutdown assumption), a blanket 20-GiB gate at preflight (cannot distinguish
stage needs), and silently deleting prior raw output to make space.

## Credit and interruption guard (2026-10-14)

Before adding runtime controls, the T9 runner has a single unbounded full-run
command, while a Paid-plan EC2 instance can spend past credits. The chosen
defense is layered: an EC2 instance-initiated shutdown set to **Terminate**,
an operator-started shutdown timer, a required runner `--max-hours`, and
operator-supplied per-stage **upper time allocations**. Before each stage,
the runner compares the allocation with remaining runtime and refuses to
start if it cannot fit. Every external stage command is also bounded by the
remaining stage time. On completion, raw outputs move immediately into that
stage's directory with compatibility symlinks left at the established paths.
An hourly pull copies partial and complete results off the host.
Because an OS-scheduled shutdown is lost on reboot, the timer also records
the current Linux boot ID. The runner refuses to start if that boot ID no
longer matches. The operator must re-arm the timer after a reboot; a stale
deadline file cannot stand in for an active shutdown schedule.

The allocations are safety budgets, **not measured runtime forecasts**.
Only the pilot can supply an observed gateway A/A projection; Redis,
profiling, and HNSW remain unmeasured until run. The timer and software
guards reduce risk but are not billing hard caps: AWS Budgets can lag,
instance termination can fail, and EBS/public IPv4/transfer may bill
separately. The operator must verify credits, plan, and termination state.
Alternatives rejected: a Budgets alert alone (delayed, non-enforcing),
one global `timeout` without per-stage checks (can begin work that cannot
finish), and keeping all raw files only on the EC2 disk (termination could
delete them before review).

The gateway A/A workload follows `docs/preregistration.md`: pinned Everything
server 2026.7.4, echo, 256 ASCII characters, one request outstanding, caching
off, 1,000 warmups and 300,000 measurements for each arm of ten paired trials.
Each full protocol run is repeated unchanged. Preserve individual timings and
errors. The Redis comparison is a distinct historical Goal 11 condition; its
two A/A repetitions use the same binary, configuration, affinity and host.
The concurrency sweep is a new, explicitly labelled closed-loop, depth-one
diagnostic condition unless a separately validated open-loop generator is
available. Do not relabel depth-one results as batching or open-loop capacity.

## Alternatives considered

- Run on GitHub-hosted CI: rejected for the requested diagnosis because shared
  runners do not establish this VM's noise floor or stable core affinity.
- Reuse the fixed 1,000-connection Goal 11 row for the sweep: rejected because
  it cannot identify a crossover at 1/16/64/256 and its sample counts differ.
- Tune production `ANN_EXPANSION_*` or `ANN_CONNECTIVITY` while sweeping: rejected
  because T9 is diagnostic; variants must be isolated in a bench-only binary.
- Hide unavailable `io_uring` behind fallback: rejected. Forced-driver smoke
  fails closed. Hidden VM hardware PMU counters are different: preserve their
  absence explicitly and use available software counters, `strace`, and an
  attempted software-event flamegraph. A missing counter is never recorded
  as zero or used to infer an implementation cost.

## Artifact requirements and interpretation

Every JSON output records provider (AWS or Azure), instance type, Region, shared tenancy,
the operator-supplied hourly USD compute quote, and the label `cloud VM,
shared host`, together with
vCPU count, kernel/architecture/CPU model, governor, turbo control availability,
tool and source versions, CPU assignments, raw samples, process exit statuses,
and timestamps. Freeze source and binaries for both A/A repetitions; hash them.
The script computes trial CV and run-to-run differences before sweep. If the
A/A CV exceeds 5%, retain the raw data and stop before the sweep unless the
operator explicitly overrides for exploration; no overridden run can support
a stable winner. Dragonfly is optional and not run when the A/A gate fails.

`strace -c`, `perf stat`, and flamegraphs add overhead; collect them in separate
profiling runs, not as latency trials. Divide counters by completed requests,
not attempted requests. A flamegraph is a profile of the measured gateway path
only; it is not itself proof of a latency cause. The final diagnosis must
separate measured facts from hypotheses about environment noise, workload
shape, and implementation cost.

## Prior art and claim boundary

Dragonfly is the fast thread-per-core `io_uring` KV comparison; gateway/proxy
prior art includes Kong, Traefik Hub, IBM ContextForge, Supergateway,
mcp-proxy and MetaMCP. Agent-memory prior art includes Mem0, Zep/Graphiti,
Letta, LangMem and Redis Agent Memory Server. T9 measures SQRing's runtime
cost and ANN recall, not superiority over these memory-intelligence systems.
The OWASP MCP Top 10, Vulnerable MCP Project, Docker MCP Gateway, Runlayer,
agentgateway and MintMCP are security context; T9 does not add or validate
their controls.
