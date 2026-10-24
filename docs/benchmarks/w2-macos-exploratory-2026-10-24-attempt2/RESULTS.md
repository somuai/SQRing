# W2 macOS exploratory A/A attempt 2 — 2026-10-24

## Outcome: failed noise gate; W2 did not run

Both complete repetitions ran under `caffeinate`, with ten paired measured
trials per repetition, 1,000 excluded warmups and 300,000 measured calls per
arm/trial. Before each repetition we ran one additional discarded full-length
trial per arm, direct then gateway. The totals are 12,000,000 measured calls
and 1,200,000 discarded calls, plus the excluded within-trial warmups.
All forty measured arm-trials completed without a recorded protocol error.

The preserved gate requires every CV below to be finite and at most 5%.
Six of eight failed. The runner exited with status 3 before starting W2;
there is no overhead estimate or paired-bootstrap W2 result from this attempt.
Attempt 3 subsequently ran with approval and also failed; see the
[final three-attempt report](../w2-macos-exploratory-2026-10-24-attempt3/RESULTS.md).
The registered Linux
gate remains pending; these are exploratory macOS legacy-runtime diagnostics,
not io_uring-versus-epoll measurements.

| Percentile | Direct CV | Gateway CV | At most 5% for both? |
|---|---:|---:|---|
| p50 | 1.46% | 2.48% | Yes |
| p95 | 11.92% | 14.26% | No |
| p99 | 20.00% | 20.05% | No |
| p99.9 | 10.71% | 32.61% | No |

CV is sample standard deviation divided by the arithmetic mean of twenty
trial-percentile values per arm, across the two repetitions. Discarded pairs
are excluded. The original rule says: “Investigate CV>5%; do not name a stable
winner until the cause is resolved.” The runner's eight-CV hard gate is
stricter and is retained by the committed amendment.

## Elapsed time and provenance

- Measured execution window: **36 minutes 10.465 seconds** (2,170.464586 s),
  from attempt-registry begin to recorded failed gate, including the discarded
  pairs and histogram processing, excluding initial builds and final checksum
  writing. Started 2026-10-24 00:20:50 IST; gate recorded 00:57:00 IST.
- Protocol commit and source HEAD:
  `0fbc1648a22fb35cbfeaf56dc8db045261da8557`. The protocol file was clean.
  Runner/client changes and unrelated report edits remained uncommitted;
  this was **not a clean-checkout source execution**. The manifest records
  the dirty worktree and the benchmark-client, gateway and fixture hashes.
- macOS 27.0 / Darwin 27.0.0, Apple M4 Pro, arm64, 12 logical CPUs, legacy
  runtime, no CPU pinning or core isolation. Readiness passed: AC power,
  Spotlight disabled, nominal thermal state, Time Machine inactive.
  Low Power Mode off remains user-attested; the probe returned unknown.
  Numerous application/helper processes remained present in the manifest.
- No scheduling-priority change was made. The additional discarded trials
  were a disclosed data-motivated procedure change; they do not keep each
  subsequently measured child process alive and cannot prove it is warmed.

## Trials contributing to failed CVs

For each failed condition we rank `(trial percentile - twenty-trial mean)^2`.
Percentages below are shares of the total squared deviation for that arm and
percentile. They explain the arithmetic dispersion, not its physical cause.
R denotes repetition and T denotes paired trial number.

| Failed condition | Largest contributors (share of squared deviations) |
|---|---|
| Direct p95 | R2/T9 16.42%; R2/T8 12.71%; R1/T10 11.91% |
| Direct p99 | R1/T10 28.40%; R2/T6 8.01%; R2/T9 7.86% |
| Direct p99.9 | R2/T8 18.55%; R2/T9 12.10%; R2/T6 9.43% |
| Gateway p95 | R2/T2 22.35%; R2/T5 16.32%; R1/T3 6.20% |
| Gateway p99 | R2/T5 18.53%; R1/T10 12.75%; R2/T4 9.67% |
| Gateway p99.9 | R2/T5 20.02%; R2/T4 19.35%; R1/T10 16.79% |

Unlike attempt 1's dominant first gateway trial, attempt 2's dispersion is
spread across multiple trials. Repetition-2 medians increased relative to
repetition 1 for direct p95/p99/p99.9 by 21.23%/37.55%/17.31%, and for gateway
by 26.25%/40.84%/54.50%. A changing host/load/thermal condition is a hypothesis,
not a confirmed cause: we did not collect aligned continuous host telemetry.
The discarded warm-up procedure did not produce a qualifying A/A result.

## Evidence and reproduction

`attempt-summary.json` contains all eight exact CVs, the top contributors and
the recorded elapsed-time calculation. `aa-noise-summary.json` is the runner
gate output; measured manifests are in `gateway-aa-1/` and `gateway-aa-2/`.
Discarded manifests/histograms are separate under `discarded-warmup/`.

Raw CSVs, logs and stderr remain outside Git in the external directory named
`w2-macos-attempt2-2026-10-24-dCX56f`, under the private-evidence root.
`raw-artifacts-manifest.json` binds their relative names, byte sizes and hashes;
`RAW-SHA256SUMS` preserves the original external checksum list. The raw checksum
verification passed for every listed file. No CSV, stderr or log was exported
to this summary directory.

```sh
python3 scripts/summarize-w2-macos-attempt.py "$W2_RAW_ROOT" /tmp/w2-attempt2-check.json --attempt 2
(cd docs/benchmarks/w2-macos-exploratory-2026-10-24-attempt2 && shasum -a 256 -c SHA256SUMS)
(cd "$W2_RAW_ROOT" && shasum -a 256 -c SHA256SUMS)
```

## Report wording

We attempted the macOS exploratory W2 qualification twice. Attempt 1 failed
on gateway p95/p99 CVs of 6.04%/8.49%. After a committed, disclosed amendment
added discarded full-length warm-up pairs and recorded environment
preparation, attempt 2 failed six of eight CVs: direct p95/p99/p99.9 were
11.92%/20.00%/10.71%; gateway were 14.26%/20.05%/32.61%. We stopped before W2
in both cases and make no stable gateway-overhead claim. The third permitted
A/A attempt subsequently also failed; the registered Linux W2 gate remains pending.
