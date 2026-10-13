# Deadline-scoped capacity defaults

Decision recorded 2026-10-14 IST, before changing defaults. The user set a
2026-10-20 23:59 IST code freeze and a zero-duration S1 performance timebox.
Retain snapshot format v1 and synchronous ANN recovery. Do not implement binary
v2 or background recovery in this pass. Preserve the duplicate-build removal.

Set the server's default process record budget to 1,000, partitioned across
shards. This covers configured production mode and the available-core server
constructors used by gateway/standalone HTTP mode. Explicit library callers and
explicit deployment overrides retain their chosen budgets. Keep the library's
reference-store default unchanged so recorded larger benchmark conditions stay
explicitly distinguishable from the server deployment default.

At 1,000 dense 1,536-d records the recorded single-build recovery was 0.539 s
without a WAL tail and 5.095 s with 1,000 additional replayed records. The latter
ends at more records than the new server cap and is evidence for selecting a
conservative small-store condition, not proof of an RTO for every input. A
sub-10-second time-to-ready is a target, not a guaranteed bound. Larger records,
cache state, more dimensions, slower disks, Linux, and other hardware remain
unmeasured. At 10,000 records a fresh-process diagnostic took 19.047 s with a
1,000-frame tail; do not imply the target holds at that size.

Alternatives: keep 100,000 records (contradicts the desired measured small-store
recovery target), select a cap by linear extrapolation (unsupported), or change
the snapshot/index architecture (outside the user-selected timebox). Choose a
1,000-record default and publish measured limits instead.

Verification: assert configuration/convenience defaults agree; fill a persistent
store with 1,000 dense vector records, reject an extra record without consuming
a WAL sequence, snapshot, replace one record, and recover the snapshot plus WAL
tail at the cap. The existing exact pre-WAL serialized-size and byte checks
remain authoritative for admitting recoverable state. Startup validates positive
per-shard budgets; it does not estimate a universal RTO from record count.

Changing a default can make an existing larger persistent deployment fail closed
on restart if it omitted an explicit budget. Such operators must retain their
reviewed old budget explicitly. Tests must preserve recovery at explicit larger
budgets; do not silently delete existing records to meet the new default.
