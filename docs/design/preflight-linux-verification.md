# Linux verification before Phase B

The implementation and raw diagnostics in `preflight-incremental.md` are local
macOS 27.0 / Darwin 27.0.0 / Apple M4 Pro / aarch64 / Monoio legacy evidence.
They do not test Linux SQEs, restricted rings, registered-buffer I/O, or epoll.

## Linux VM or host commands

Use a Linux guest/host with a kernel supporting the existing required op set
(including RENAMEAT; Linux 5.11+), and the source tree containing the reviewed
local checkpoint plus the later uncommitted follow-up. On Apple Silicon, a Lima/UTM Linux guest is normally aarch64;
an x86_64 machine is a distinct platform. Record the actual values instead of
assuming architecture or driver selection. Run in the guest on its native
filesystem, preferably outside Docker, with Rust 1.99.0 and the compiler/C++
toolchain required by USearch installed.

```sh
uname -a
lscpu
rustc --version --verbose
if [ -f /proc/sys/kernel/io_uring_disabled ]; then
  cat /proc/sys/kernel/io_uring_disabled
fi
bash scripts/linux-verify.sh
```

The script runs forced io_uring shard/persistence suites, 100-run shard chaos,
50-run SIGKILL recovery on each driver, 2,000 differential sequences on each
driver, the persistent ANN scaling diagnostic, and the queued
same-shard read diagnostic. It then checks both ordinary/registered-buffer
kernel restriction configurations and legacy epoll parity. Forced-driver
startup must succeed; a fallback is not a forced-io_uring pass. Optional size
selection uses `SQRING_ANN_DIAGNOSTIC_SIZES=100,1000,5000,10000,50000` (the
default). The dense 50,000-record diagnostic snapshot exceeds the existing
512 MiB serialized snapshot bound and prints an explicit infeasible row.
100,000 of those vectors exceeds the bound too; no timing is extrapolated.
The script also measures recovery with a 1,000-frame WAL tail and checkpoint
queue isolation on each driver. The 50,000-record recovery condition uses a
two-decimal compact fixture and may need a host with substantial RAM and free
disk. All temporary snapshot files are removed by the test on completion.
The additional compact-vector condition is runnable as:

```sh
SQRING_ANN_DIAGNOSTIC_SIZES=50000,100000 SQRING_ANN_DIAGNOSTIC_COMPACT=1 \
  cargo test --locked --release -p sqring-persist --no-default-features \
  --features io-uring-runtime --lib \
  persistent_ann_writes_scale_at_100_1000_and_5000_records -- --ignored --nocapture
```

This labels two-decimal float fixtures explicitly; it does not raise the
512 MiB snapshot limit. Local macOS evidence has 20 writes at 50,000 and an
infeasible fixture at 100,000. Do not conflate it with the dense-vector rows.

For the deadline-scoped one-hour Goal 11 soak rerun on Linux, after checking the
source and output directory, use:

```sh
bash scripts/phase-a-soak-linux.sh ../sqring-phase-a-soak-output
```

The script requires `jq`, makes an output-local persistent-memory directory,
and derives a server config from the pinned Goal 11 fixture. It preserves the
original 60-second warmup, 100 `tools/list` HTTP workers, one-minute windows,
and one-second per-worker pacing, while adding one HTTP `memory_record` writer
at a declared 100 ms interval. The writer uses 1,536-d vectors to exercise
the production WAL and automatic checkpoint threshold. The separate volatile
native worker remains in the harness and is not mislabeled as persistence.
The output directory contains the server log, host/commit record, before/after
metrics, and a schema-v3 JSON artifact with raw per-window latency samples,
separate persistent-write counts, shard queue depth, GNU/Linux `mallinfo2`
allocator gauges, and CPU ticks. The latter are not hard RSS limits. This
command has not been run on this Mac; the binary itself requires Linux. A
successful syntax check and local unit tests do not replace the one-hour run.
The declared per-agent retention is 512 records, so the persistent lane exercises
WAL and checkpoints but does not cross the 1,001-record ANN threshold. Do not
describe it as an ANN soak. The original thirty-minute preparation was revised
to 3,600 measured seconds on 2026-10-14 before execution.

Docker's default seccomp profile can deny `io_uring_setup`, `io_uring_enter`,
and `io_uring_register`. Run native forced-driver tests outside Docker or use
the reviewed three-syscall overlay in `docs/security/seccomp.md`. Do not use
`seccomp=unconfined`. Separately, the ordinary Docker default must still produce
the expected clean legacy fallback in the standard CI container smoke test.

## GitHub Actions commands for the human operator

No command below has been dispatched. After the human commits and pushes the
reviewed changes onto `codex/phase-a-recovery-checkpoint` (or another reviewed branch),
the added workflow can be dispatched with:

```sh
gh workflow run preflight-linux-verify.yml --repo somuai/SQRing --ref codex/phase-a-recovery-checkpoint
gh run list --repo somuai/SQRing --workflow preflight-linux-verify.yml --branch codex/phase-a-recovery-checkpoint
gh run view <run-id> --repo somuai/SQRing --log
```

Replace the branch argument if the reviewed changes are on another branch.
The workflow must exist on GitHub's default branch to enable manual dispatch;
if it is not present there yet, the existing `ci.yml` push trigger on the
human-pushed branch is the available standard Linux verification path. The live
GitHub API confirmed on 2026-10-14 that the default branch is `main` and the
dedicated workflow is absent there (HTTP 404). Standard push CI does not run
every ignored diagnostic in the dedicated workflow. The supplied
workflow has not been executed/validated by Actions in this pass.

Required green jobs before Phase B:

- `Preflight Linux verification / linux-drivers (io-uring-runtime)` and
  `linux-drivers (legacy-runtime)`: scaling, queued-read, recovery with WAL
  tail, checkpoint queue isolation, and chaos.
- `Preflight Linux verification / kernel-policy`: application/kernel guards,
  setup-blocked fallback, and registered-buffer SIGKILL recovery.
- The exact reviewed commit's standard `CI / Rust checks`: fmt, build, full
  tests, clippy, clean memory coverage >=90%, gateway tests, forced driver
  parity, and restricted-SQE checks in both buffer configurations.
- Standard `CI / Goal 8 production container smoke` (job ID `goal8-container`):
  real default-seccomp container fallback.
- Standard `CI / Goal 6 kqueue parity` (job ID `goal6-kqueue`): macOS
  crash-recovery parity.

Use `gh run view <run-id> --repo somuai/SQRing --json headSha,conclusion,jobs`
to bind results to the actual reviewed commit. A pending job or a successful
legacy fallback cannot establish a passed io_uring gate. Hosted Actions
machines provide correctness evidence; Phase B performance claims still
require a declared dedicated Linux host and its measurement protocol.

Primary command/policy references checked 2026-10-13:
[GitHub manual workflow runs](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow),
[GitHub CLI workflow run](https://cli.github.com/manual/gh_workflow_run), and
[Docker seccomp defaults](https://docs.docker.com/engine/security/seccomp/).
