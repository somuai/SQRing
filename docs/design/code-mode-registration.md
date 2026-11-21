# Code Mode registration artifact

Use a canonical JSON artifact with the frozen workload hash, equipment and
runner/model identities, explicit resource/quality thresholds, seed,
repetitions and a schedule. Counterbalance arms within each case in randomized
cycles of four. In every complete cycle, each arm appears once per position
and each ordered pair of distinct arms occurs once as adjacent attempts within
a block. A partial cycle uses a prefix and is not necessarily balanced. Simple
rotations were rejected because they repeat the same adjacent pairs, leaving
first-order carryover confounded with arm choice even with session resets.
Randomize case order; a frozen schedule records the exact trial order even if the random
library later changes. The independent resampling unit is the fixture case;
repetitions within a case are not independent.

The revised, not-yet-registered scheduler balances positions and immediate
predecessors. Balance does not
cover transitions between blocks or replace the fresh-session and fixture reset
requirements. We test the emitted schedule, not the permutation implementation.

Version 3 also binds `inference_scope: fixed-fixture-bank` into the canonical
registration. The scorer copies that scope to every reported stratum and
identifies its intervals as case-resampling sensitivity, so a standalone
stratum does not imply a population claim. An altered scope is invalid even
if the registration's digest is recomputed. A target-population study needs
a different registration design, not a caller override. The seam is the
existing registration builder and scorer; this protects the interpretation
of the output without changing threshold calculations or certifying adoption.

Holdout scoring requires the digest of a previously registered artifact,
separate from the attempt file. Require exactly one observation per scheduled
arm, in sequential schedule order, including failed attempts. Compute
correctness from the independent fixture oracle and upstream page receipts,
not self-reported success. The digest proves artifact identity, not when it
was published or whether a tool trace is authentic. Final registration still
requires a disjoint pilot, reviewed thresholds, externally dated digest,
qualified environment, and measured accounting under the
[full protocol](../benchmarks/code-mode-evaluation.md).

The scoring interface reports all-attempt output-token and cost contrasts
alongside input tokens and elapsed time. Each arm shows terminal and
oracle-correct counts, accounting coverage, and observed deadline, cost and
elapsed-time exceedances. A missing counter is unknown, never zero. A
reported zero cost is valid and distinct from missing cost. Paired intervals
are withheld when either arm has incomplete accounting for that metric.
The scorer does not infer prices, use only successful runs, or automatically
promote an arm. Exceedance counts are diagnostics, not a substitute for a
registered decision rule specifying which workloads and cost/latency
estimands the ceilings govern.

The scorecard separates the proposed C-minus-B statistical checks from
absolute observations on C. For each stratum, the correctness interval
must lie strictly above the negative noninferiority margin; the input
token interval must lie at or below the negative minimum useful saving.
An interval entirely on the wrong side fails; overlap or unavailable
accounting is inconclusive. Both diagnostics are computed for every
stratum, without assigning pooled weights or declaring all strata primary.
The C deadline and elapsed-time columns are literal per-attempt checks,
including failed attempts, not tail-latency estimators. Unknown C cost
makes its per-attempt cost check inconclusive unless an observed attempt
already exceeded the ceiling. No check authorizes adoption; that decision
also needs a reviewed preregistration, qualified environment, C-vs-D
comparison, and external provenance.

Before execution, check the independently recorded registration digest and
verify the candidate gateway, runner artifact and host-manifest bytes
against the setup digests. Emit a path-free receipt only after all three
match. This read-only preflight verifies identity, not freshness, actual
execution, CI status, or Linux qualification. It regenerates the synthetic
fixture digest in memory but never opens a fixture session or contacts a
provider. Use the validated artifacts from a read-only snapshot when
running; a preflight does not prevent later replacement. A production study
must additionally retain a complete source/dependency inventory, not just
its runner entry point.

Bind each attempt to the exact case and route in the frozen schedule. For
gateway arms, independently replay the redacted, ordered audit metadata
against the fixture's observed page attempts. A correct answer with missing,
cached, interrupted, extra or inconsistent audit entries does not count as
correct, but remains in the scheduled denominator. A wrong route or case
invalidates the input instead of silently moving an observation to another
arm. Arm A must not carry gateway audit entries. This check is stronger than
trusting a reported `audit_ok` boolean, but published metadata still needs
provenance linking it to independently retained gateway and fixture logs.

The schedule recorder creates an exclusive private JSONL receipt after
setup verification. It flushes a start record before every adapter call,
followed by its terminal observation. A full receipt ends with the planned
attempt count; interrupted or incomplete receipts must be retained and
cannot be scored or resumed in place. Expected trial failures belong in
the adapter's terminal observation; unexpected exceptions stop the run
and leave an unmatched start record. This preserves the distinction
between a failed trial and a controller interruption. It records no actual
holdout until a separately qualified adapter and externally approved
registration are provided.
