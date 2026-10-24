# W2 macOS exploratory run — 2026-10-23

## Outcome

The pilot completed. Both full-size A/A repetitions also completed with ten
paired trials each, 1,000 excluded warmups per arm, and 300,000 measured calls
per arm. The macOS A/A noise gate **failed** because gateway p95 CV was 6.04%
and gateway p99 CV was 8.49%, above the 5% investigation threshold. The runner
therefore stopped before the W2 comparison stage. There are no W2 paired
latency results from this run.

This is exploratory macOS evidence only. The preregistered Linux W2 gate remains
pending; this run says nothing about io_uring-versus-epoll performance.

## Pilot

The two-repetition pilot took 41 seconds for 240,000 measured calls total. Its
linear scheduling projection for two full A/A repetitions plus one full W2
run was 0.854 hours. This is a planning estimate only; it does not separate
fixed setup from per-call cost and is not a measured full-run duration.

## Full-size A/A summary

CV is the sample standard deviation divided by the mean across the 20
per-trial percentile summaries from both repetitions. Run-to-run difference is
the second repetition's median divided by the first repetition's median, minus
one.

| Arm | Metric | CV | Run 2 vs run 1 median |
|---|---:|---:|---:|
| Direct | p50 | 1.13% | +0.51% |
| Direct | p95 | 0.73% | -0.41% |
| Direct | p99 | 3.10% | -1.50% |
| Direct | p99.9 | 1.20% | +0.36% |
| Gateway | p50 | 0.66% | +0.25% |
| Gateway | p95 | 6.04% | -1.07% |
| Gateway | p99 | 8.49% | -1.39% |
| Gateway | p99.9 | 3.67% | +1.63% |

The A/A gate is about repeatability, not whether gateway latency is acceptable.
Because two gateway tail metrics exceeded 5% CV, no stable W2 comparison was
started and no pass/fail claim is made against the W2 latency targets.

The original W2 CV rule is: "Investigate CV>5%; do not name a stable winner until
the cause is resolved." The runner is stricter: it blocks W2 if any of p50,
p95, p99 or p99.9 for either arm has CV above 5% (or an invalid metric).
This hard stop was already applied to attempt 1 and is preserved.

| Host attempt | A/A outcome | W2 execution |
|---|---|---|
| 1, 2026-10-23 | Failed: gateway p95 6.04%, p99 8.49% | Not started |
| 2, 2026-10-24 | [Failed: six CVs above 5%](../w2-macos-exploratory-2026-10-24-attempt2/RESULTS.md) | Not started |
| 3, 2026-10-24 | [Failed: direct/gateway p99 7.26%/6.77%](../w2-macos-exploratory-2026-10-24-attempt3/RESULTS.md) | Not started |

All three permitted A/A attempts on this host failed; W2 never started.
The external attempt registry counts interruptions and prevents a fourth
attempt. W2 is not measurable on this host under this procedure. There is no
overhead claim. The registered Linux gate remains pending.

See [the per-trial noise diagnosis](NOISE-REPORT.md) and
[`noise-summary.json`](noise-summary.json) for recomputed raw-sample aggregates
and exactly two plots. No specific cause of the variation has been established.

## Platform and limitations

- Apple M4 Pro, macOS 27.0 / Darwin 27.0.0, arm64, 12 logical CPUs.
- AC power was connected; the battery was charging. `caffeinate -dimsu` was
  active during the run and was stopped afterward.
- CPU affinity was not applied. The Linux-only `taskset`/`sched_getaffinity`
  assumptions were replaced with an explicit `affinity_mode: none`; this is not
  a core-isolated condition.
- Low Power Mode could not be independently verified by the available
  `pmset` output. Spotlight indexing was enabled; disabling it required an
  administrator password, which was not available to the runner. Initial
  three-minute system load average was 9.66 / 7.72 / 5.20.
- Both full-size A/A repetitions had no recorded protocol errors and each
  retained 20 arm records at 300,000 calls per arm. Raw CSVs, stderr and logs
  now live outside Git; compact manifests and checksum lists remain here.
- Source revision recorded: `9d1355d6254cf12d244b6e1a5ff4ca7dbfbd69bb`.
  Protocol revision recorded: `452f8e6e7c82191525872c8a8411bfd40f6258cf`
  (`prereg-2026-10-14`). The benchmark client has an uncommitted macOS
  affinity adapter; its SHA-256 is in `platform.json`. The working tree was
  already dirty with unrelated report edits, so this result is not a clean
  checkout execution.

## Reproduction and integrity

The full A/A gate summary is `full/aa-noise-summary.json`; compact per-run
manifests are under `full/gateway-aa-1/` and `full/gateway-aa-2/`. The pilot
estimate and compact manifests are under `pilot/`. Set `W2_RAW_ROOT` to the
external directory named `w2-macos-exploratory-2026-10-23` (retained locally
under `~/SQRing-private-evidence/`). Raw files were moved once, without
duplicating samples. `RAW-SHA256SUMS` preserves the original checksum list;
`raw-artifacts-manifest.json` lists the external raw files, sizes and hashes.
Verify the compact artifacts from this directory with:

```sh
shasum -a 256 -c SHA256SUMS
# Verify original raw evidence separately, at the external root:
(cd "$W2_RAW_ROOT" && shasum -a 256 -c SHA256SUMS)
```

## Preparation between attempts 1 and 2

The user confirmed preparation on 2026-10-23. The new readiness manifest
records root Spotlight indexing disabled, AC power at 100%, nominal thermal
state, and Time Machine inactive. Low Power Mode off is user-attested; the
probe still returns an unknown value for that setting. Running application
names are retained instead of assuming every application process exited.
No scheduling-priority policy has been changed. The dated amendment was
subsequently committed as `0fbc1648a22fb35cbfeaf56dc8db045261da8557` before
attempt 2, which also failed its noise gate; see the linked attempt-2 report.

## Text for the project report

We completed macOS exploratory A/A attempt 1 using two repetitions of ten
paired trials, with 300,000 measured calls per arm and 1,000 excluded warmups.
Gateway p95 and p99 CVs were 6.04% and 8.49%, exceeding the preserved 5% noise
gate, so the W2 overhead experiment did not start. Attempt 2 subsequently also
failed; attempt 3 also failed and the three-attempt limit is exhausted. No W2
execution qualified. We make no overhead claim unless a permitted W2 execution passes
the noise, latency and correctness gates. The registered Linux W2 gate remains
pending. The per-trial analysis identifies clustering and a particularly
influential first gateway trial; the causes remain hypotheses.
