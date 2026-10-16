# CI disk and Goal 11 fixture capacity closeout (2026-10-16)

At commit `0a0f95f6`, standard CI failed in two independent jobs. `cargo
llvm-cov` ran after the large workspace build on one hosted runner and C
dependency `numkong` failed with `No space left on device`. The Goal 11
Redis benchmark's 101,000 native record appends hit the new 100,000-record
per-shard cap. Neither failure is a measured benchmark result.

Move the unchanged 90% line-coverage command to a fresh Ubuntu job and
record filesystem space before and after it. Keep the clean coverage command
before the threshold command. If this job still runs out of disk, inspect
its disk evidence before changing the build again. Do not lower the gate.

For the Goal 11 fixture, explicitly set per-agent retention and shard caps.
Thirty-two agents at 3,000 records each cap live records at 96,000, below
the 100,000-record shard limit, while still exercising 101,000 append
operations. Record the fixture limits in the benchmark artifact. Do not
change sample counts or timed regions, and do not represent historical
Goal 11 measurements as reproduced by this change.

Alternatives rejected: increasing the global cap to mask a fixture mismatch,
lowering coverage, or deleting arbitrary runner files without disk evidence.
