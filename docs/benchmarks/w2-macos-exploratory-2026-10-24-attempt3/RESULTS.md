# W2 macOS exploratory A/A attempt 3 — 2026-10-24

## Final outcome: not measurable on this host under this procedure

The third and final permitted A/A attempt completed both repetitions but
failed the unchanged eight-CV gate. Direct p99 CV was **7.26%** and gateway
p99 CV was **6.77%**, both above 5%. The other six conditions passed.
The runner exited with status 3 before W2. There is no W2 overhead estimate,
paired-bootstrap W2 interval or io_uring-performance result from this attempt.
All three permitted attempts are exhausted; no fourth attempt is authorized.
The registered Linux W2 gate remains pending.

| Percentile | Direct CV | Gateway CV | Both at most 5%? |
|---|---:|---:|---|
| p50 | 1.47% | 0.44% | Yes |
| p95 | 1.54% | 1.27% | Yes |
| p99 | 7.26% | 6.77% | No |
| p99.9 | 2.72% | 3.73% | Yes |

CV is sample standard deviation divided by the arithmetic mean of twenty
measured trial-percentile values per arm across both repetitions. All forty
measured arm-trials completed without a recorded protocol error. Each had
300,000 measured calls after 1,000 excluded warmups: **12,000,000 measured
calls** total. One discarded full-length trial per arm preceded each
repetition: **1,200,000 additional calls**, excluded from the CV calculation.
No trial was replaced, dropped or selectively rerun.

## Elapsed time, protocol and storage condition

- A/A execution window: **1,627.878290 seconds (27 min 7.878 s)**, from
  registry begin to failed gate. This includes discarded pairs and histogram
  processing, but excludes initial builds and final checksum writing.
  Start: 2026-10-24 09:47:24 IST; failed gate: 10:14:32 IST.
- Source HEAD and protocol commit:
  `0fbc1648a22fb35cbfeaf56dc8db045261da8557`. The protocol file was clean.
  Runner/client changes and unrelated edits remained uncommitted; this is
  not clean-checkout execution evidence. Gateway, benchmark client, fixture
  lock and upstream-entry hashes match the earlier attempts.
- Apple M4 Pro, arm64, macOS 27.0 / Darwin 27.0.0, legacy runtime, no CPU
  isolation. Initial readiness passed: AC power, Spotlight disabled, nominal
  thermal state and no active Time Machine backup. Low Power Mode off is
  user-attested, not independently verified. The Mac had recently restarted;
  running application/helper processes remained listed in the manifest.
- Raw CSVs and synchronous gateway audit stderr were written directly to
  the **T7 Shield USB SSD, ExFAT**, rather than the internal system volume.
  This user-authorized output-storage change is recorded separately in
  `storage-condition.json`. The volume had approximately 611 GiB free before
  execution. It does not expand the Mac's system-volume/swap headroom.
  This was not a controlled experiment isolating SSD effects: do not attribute
  differences from previous attempts solely to the output device or restart.
- No benchmark logic, audit policy, thresholds, sample counts or analysis
  changed. No new continuous telemetry was added. The runner used
  `caffeinate` during the workload and stopped its own process on exit.

## Failed-CV trial contributions

Shares are squared deviations from the twenty-trial mean divided by the
total squared deviations for that arm/percentile. They identify arithmetic
contributors, not causes. R denotes repetition; T denotes paired trial.

| Failed condition | Largest contributors |
|---|---|
| Direct p99 | R2/T2: 63.81% (94.791 microseconds); R1/T8: 8.65%; R2/T10: 7.28% |
| Gateway p99 | R1/T5: 44.10% (327.000 microseconds); R1/T10: 15.01%; R1/T4: 10.90% |

The remaining failures are not evidence of a gateway-only issue: direct
also failed. No aligned continuous CPU/scheduler/thermal trace is available
to establish a physical cause. We make no stable gateway-overhead claim.

## All permitted attempts

CV order below is p50 / p95 / p99 / p99.9.

| Attempt | Direct CVs (%) | Gateway CVs (%) | Outcome |
|---|---|---|---|
| 1 | 1.13 / 0.73 / 3.10 / 1.20 | 0.66 / 6.04 / 8.49 / 3.67 | Failed; W2 not started |
| 2 | 1.46 / 11.92 / 20.00 / 10.71 | 2.48 / 14.26 / 20.05 / 32.61 | Failed; W2 not started |
| 3 | 1.47 / 1.54 / 7.26 / 2.72 | 0.44 / 1.27 / 6.77 / 3.73 | Failed; W2 not started |

Attempt 1 used the original procedure. Attempts 2 and 3 used the committed,
disclosed discarded-pair amendment. Attempt 3 also used external output
storage and followed a restart. These are recorded environmental/procedure
differences, not three exchangeable repetitions of a controlled intervention.

## Evidence and reproduction

Raw evidence remains on the SSD at:
`/Volumes/T7 Shield/w2-macos-attempt3-2026-10-24-7wKfrJ/raw`.
The parent directory retains the runner log and pre-launch disk information.
Do not disconnect the drive during verification or copy raw samples into Git.
`RAW-SHA256SUMS` preserves the raw checksum list; verification passed for all
listed files. The ExFAT volume also retains macOS AppleDouble companion
metadata files; these are not additional benchmark trials.

This directory contains only compact results, manifests, histogram summaries
and hashes. `attempt-summary.json` independently reconciles all eight CVs
against the measured-trial manifests and records exact trial contributions.

```sh
python3 scripts/summarize-w2-macos-attempt.py "$W2_RAW_ROOT" /tmp/w2-attempt3-check.json --attempt 3
(cd docs/benchmarks/w2-macos-exploratory-2026-10-24-attempt3 && shasum -a 256 -c SHA256SUMS)
(cd "$W2_RAW_ROOT" && shasum -a 256 -c SHA256SUMS)
```

Bookkeeping limitation: `w2-macos-attempts.py` prints the final-host label
prematurely when attempt 3 begins because its aggregate condition includes
the running third attempt. The attempt status remained `running` until the
actual failed gate; the gate itself uses computed CVs and did not depend on
that label. The final failure and exhausted-attempt conclusion are supported
by the completed measurements, not the premature startup message. No registry
or measurement code was changed during this run.

## Report wording

We prepared an exploratory macOS W2 measurement and executed the three
permitted A/A qualification attempts. Each failed the preserved eight-CV
repeatability gate. The final attempt, with raw output on an external SSD,
failed direct and gateway p99 CVs at 7.26% and 6.77%, respectively. We stopped
before W2 in every attempt and report W2 as not measurable on this host under
this procedure. No stable gateway-overhead or io_uring-versus-epoll performance
claim is made. The registered dedicated-Linux W2 gate remains pending.
