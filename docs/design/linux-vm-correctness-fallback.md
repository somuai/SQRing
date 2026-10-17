# Linux VM correctness fallback

## Scope

Provide a local Ubuntu 24.04/aarch64 VM route for the Linux-only correctness
checks while a dedicated benchmark host is unavailable. Results from this VM
are explicitly non-performance evidence: the guest shares the Mac's CPU,
memory, storage, and thermal limits. This does not run or alter T9 and cannot
establish an A/A noise floor, a driver latency winner, or a soak SLO.

The host script archives the **committed HEAD** rather than copying the working
tree. This keeps uncommitted T9 work, unrelated files, and the Goal 12 cache out
of the guest, and records the exact source commit. The guest script uses the
repository's pinned Rust toolchain and runs the Linux CI correctness commands
for both forced io_uring and legacy drivers, plus the kernel-policy tests. A
forced io_uring setup failure must fail the check rather than silently count as
fallback evidence.

## Alternatives considered

- Run T9 on macOS: rejected because macOS has no Linux io_uring path and its
  noise floor cannot qualify a Linux host.
- Use a shared Linux VM for T9: rejected as publication evidence because
  physical-core isolation, CPU-governor control, and profiler access may be
  unavailable even when the guest advertises four vCPUs.
- Copy the live checkout into Lima: rejected because it would mix uncommitted
  work and large local benchmark artifacts with the exact-commit check.

The dedicated-host preflight and T9 measurements remain separate work. No
performance or security conclusion is implied by merely preparing this script.
