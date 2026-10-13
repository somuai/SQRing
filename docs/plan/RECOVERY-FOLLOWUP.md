# Recovery follow-up prompt (archived requirements)

Saved 2026-10-14 IST. The user's later S1 timebox is zero; tasks 2 and 3 are cut
and remaining costs are disclosed. Preserve these original requirements for
understanding why the limits remain, not as an instruction to reopen the cut.

H1: time checkpoint serialization, CRC, write and fsync at 10k; fractions of total.
H2/H3: read, parse, record import, ANN build, WAL replay at 10k/50k; memory stage
high-water from fresh runs so fixture/recovery/checkpoint are not conflated.

Original task 2: versioned binary snapshot v2 using a JSON skeleton and length-
prefixed fp32, CRC/length, atomic publication and same WAL cut. Accept v1/v2;
migrate v1 to v2; reject truncation/bit flips/unknown versions; crash/replay/
consistency/differential tests. Measure queue stall, recovery and size.

Original task 3: serve exact after import/replay; background ANN from an immutable
generation with bounded deltas/barrier for writes and deletes; no stale/missed
results; crash and clean shutdown during build; time-to-ready/ANN-ready.

Task 4 retained in narrowed form: defaults based on recorded small-store data,
sub-10-second readiness target with disclosed scope; full configured-cap snapshot/
recovery/WAL test and startup positive budget validation; README limits table.

Task 5 retained: verified repo slug, manual dispatch requires workflow on default
branch; push-trigger or Linux host alternatives; forced driver/security jobs and
one-hour persistent-write soak under deadline revision.

Task 6: distinguish demo blockers from measured scale limits. Do not start
measurement re-baselining or harness work outside the revised calendar approval.

Correction: high-water differences alone do not bound allocations attributable
to checkpointing. A previous process peak can mask a later allocation peak, so
zero/small delta does not prove low checkpoint memory. Use fresh recovery-only
runs and retain limitations on stage attribution.
