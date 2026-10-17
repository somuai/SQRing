# Benchmark claim reconciliation (2026-10-14)

## Change

Keep the historical asymmetric-timer RESP client comparison, the corrected
depth-one and 1,000-connection comparisons, the Dragonfly stability repeat,
and the separate memtier server characterization as distinct conditions in
the claims ledger and README. Name the date, platform, sample/trial count,
source artifact, and limitations of each. No new performance measurement is
made by this documentation change.

## Alternatives considered

- Retain only the old Goal 11 headline: rejected because its client timer
  boundaries differed, and it conceals the corrected measurements.
- Replace the old headline with only the corrected result: rejected because
  that erases a relevant historical negative result and the shared-VM
  Dragonfly reversal.
- Pool or average across environments: rejected because Azure x86-64 and
  Docker Desktop ARM64, as well as depth-one and high-concurrency load, are
  different conditions. The memtier server benchmark is not a client-runtime
  comparison at all.

The main protocol document and committed raw artifacts remain authoritative.
