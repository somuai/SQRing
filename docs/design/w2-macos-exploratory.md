# W2 macOS exploratory runner design

## Goal

Run the already pre-registered direct-versus-SQRing stdio `echo` condition on
macOS only because the dated protocol amendment permits one exploratory Mac
condition. Preserve the 2026.7.4 fixture, 256-character payload, 1,000 warmups,
timing boundary, alternating order, ten paired trials, 300,000 measured calls
per arm, raw CSVs, manifests, and paired analysis. This does not satisfy the
registered Linux gate and cannot support an `io_uring` performance claim.

## Design

Keep the common MCP benchmark client and add an explicit affinity mode. Linux
continues to default to `taskset`; macOS selects `none` and records that CPU
pinning and `sched_getaffinity` are unavailable. A separate macOS runner builds
the same release gateway, installs the fixture from its lockfile, records the
host and source/protocol revisions, performs a small two-run pilot, and writes a
linear full-run duration projection. The projection is for scheduling only.
After pilot review, its `--full` mode repeats the unchanged ten-trial condition
twice for A/A and once for W2, preserving the three-run directory layout
consumed by the existing paired-summary script. It stops before W2 if the A/A
noise check fails its existing 5% gate.

## Alternatives considered

- A no-op `taskset` shim would make the existing manifest falsely imply
  affinity and would leave the Linux-only Python affinity query failing; reject.
- Editing the Linux runner to pretend macOS meets its host requirements would
  weaken the Linux qualification; reject.
- Changing sample counts or dropping the A/A runs would diverge from the
  pre-registration; reject.

## Limitations

The Mac uses the legacy runtime, is not CPU-pinned, and can have OS background
load and power-management variation. Results are exploratory and report these
conditions. Do not compare them as if they were Linux/io_uring results. Do not
disable system security or terminate system daemons as part of preparation.

## 2026-10-23 follow-up: readiness and bounded attempts

Recompute attempt 1 diagnostics directly from each retained CSV, including
within-trial windows, first/last measured blocks, arm order and tail-event
clustering. Durations preserve request order but do not contain request start
timestamps; reconstructed cumulative service time is a proxy. Gateway audit
timestamps can independently describe gateway completion spacing. Neither
source measures excluded warmups or time-aligned host CPU/thermal telemetry.
Keep causal interpretations as hypotheses.

Collect read-only readiness probes into the platform manifest; refuse a new
attempt when root-volume Spotlight indexing is enabled or its state is unknown.
Require user environment confirmation plus a committed, append-only amendment
before a new attempt. Keep all eight existing CV gates. Track attempts in an
external host-state file, count attempt 1, permit at most three A/A attempts and
reserve at most one W2 execution. An interrupted attempt stays counted.

Raw CSVs and stderr/logs live outside the checkout. Keep only compact manifests,
checksums, RESULTS and noise diagnostics/plots in the repository. A diagnostic
script reads raw files in place and produces aggregates without duplicating
samples. The existing Rust HdrHistogram summarizer remains the histogram
implementation for any future measurement.

## 2026-10-23 approved procedure amendment: discarded full-length trials

Before each future full A/A repetition and before W2, run one additional pair
of full-length trials (direct then gateway), each with the existing 1,000
excluded warmups and 300,000 calls. Retain these outputs outside Git under
`discarded-warmup/`; exclude them from all measured-trial statistics and CVs.
Reuse the unchanged benchmark client so timing and measured sample counts do
not change. Apply the same procedure to attempts 2 and 3 and to W2.

This is a data-motivated change: attempt 1's first gateway trial accounted for
80.9% of gateway p99 variance. It does not establish a startup cause or repair.
The client launches a fresh child per arm/trial, so this extra trial may warm
host resources but does not keep a measured child alive or prove it warmed.
Reject dropping the first measured trial or retrying individual trials: either
would select observations after seeing them. Require the exact user-supplied
protocol commit and a clean protocol file before any new measurement.
Increase the old pilot's linear scheduling projection by 10% for the three
additional discarded pairs; retain the original receipt and label this only
as a projection, not a new timing result.

## Attempt-result reporting

After the runner exits, derive all eight CVs independently from its retained
measured-trial manifests. For each failed CV, rank the largest squared
deviations from that metric's twenty-trial mean; these are arithmetic
contributors, not causes. Exclude discarded trials by selecting only the two
measured A/A directories. Use the external attempt registry's start/finish
timestamps for elapsed A/A time, and retain their meaning (including discarded
trials but excluding initial builds and final checksum writing). Write only a
compact summary; do not duplicate raw samples or modify measurement code.
