# Phase A Linux allocator metric linkage

The Oct 14 exact-commit Linux CI run failed before tests: the root production
binary references `libc::mallinfo2()` in `src/production.rs`, but `libc` is a
root dev-dependency only. macOS excludes that `cfg` branch, so its local build
could not catch this. The metric is Linux GNU-specific; non-Linux production
builds must not gain an unnecessary allocator dependency.

Add `libc` as a normal dependency under `cfg(all(target_os = "linux",
target_env = "gnu"))`, keeping the existing dev-dependency for test code.
This changes dependency linkage only; it does not change metric semantics,
admission, persistence, or the io_uring policy. The lockfile already resolves
the same `libc` version.

Alternatives: remove the allocator metric (would lose the declared Linux soak
observation), make `libc` unconditional (unnecessary on macOS), or obtain a
transitive crate's private dependency (Cargo does not expose it as a direct
dependency). The target-specific normal dependency is the narrow fix.

Verification: `cargo build --locked --workspace --all-targets` and the full
local suite, then an exact-commit Linux CI build and forced-driver tests. A
macOS pass alone cannot close the original failure.

Follow-up compatibility check (2026-10-14): `target_env = "gnu"` is broader
than glibc 2.33+. Directly linking `mallinfo2` could prevent the binary from
starting on an older glibc even though the allocator gauges are optional.
Resolve `mallinfo2` at runtime through `dlsym`, and register the gauges only
when that symbol exists. On musl/macOS or older glibc, omit the allocator
metric families entirely: absence means unavailable, never a fabricated
zero. A test forces the unsupported branch and asserts both families are
absent. A direct link is smaller but breaks older GNU targets; treating a
missing symbol as zero is rejected because it would contaminate soak data.
