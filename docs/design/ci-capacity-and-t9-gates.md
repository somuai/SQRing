# CI capacity and T9 execution gates (2026-10-14)

## Evidence and scope

At source commit `0a0f95f6`, the standard Linux CI `Rust checks` job failed
while C dependency `numkong` attempted to write an assembly file under `/tmp`
for `cargo llvm-cov`: `No space left on device`. The log does not contain a
`df` reading, so the exact free-space trajectory is unknown. The same run's
Goal 11 benchmark hit the new per-shard 100,000-record cap during its native
episodic append fixture. Neither failure is a benchmark measurement.

Keep the 90% memory coverage threshold. Move coverage to a fresh CI runner
instead of accumulating the earlier workspace build, tests, and release
artifacts in one runner; print disk space before and after coverage. This
isolates the gate without deleting arbitrary runner paths or changing
instrumentation. If the fresh runner still fills, use its recorded `df`
figures to choose a bounded follow-up.

The Goal 11 fixture must declare per-agent retention and shard capacities
explicitly. Set retention below the shard record cap so 101,000 append
operations roll over rather than reject. Record those fixture limits in its
artifact; leave workload counts and timed regions unchanged. Existing
historical Goal 11 numbers remain historical, not re-measured by this fix.

T9 A/A noise is a qualification gate, not a warning: any CV above 5% exits
nonzero before the sweep unless the operator explicitly overrides it. A
smaller pilot may estimate the gateway A/A stage's duration and compute-only
cost, but cannot replace the preregistered 10-trial, 300,000-call conditions
or infer unmeasured HNSW/profiler duration. The pilot is not publishable.

## Alternatives considered

- Lowering the coverage threshold or excluding C dependencies: rejected;
  this changes the quality gate rather than resolving runner capacity.
- Deleting broad hosted-runner directories: rejected without a `df`/du
  record and exact target assessment.
- Raising Goal 11's global record cap above 100,000: rejected because the
  benchmark only needs bounded rollover, and this would hide a fixture
  mismatch behind a larger memory budget.
- Rewriting preregistered T9 sample sizes to fit credits: rejected; a
  separate, labeled pilot is the appropriate feasibility check.
