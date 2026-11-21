# Deterministic evaluation fixtures

The first offline artifact freezes data, not the performance protocol in
[Code Mode evaluation](../benchmarks/code-mode-evaluation.md). It emits canonical
JSON Lines recipes, synthetic read-only corpora, and a separate oracle. The
corpus can be exposed by a single transport-neutral page adapter; each arm must
get the same rows in the same order and must learn each continuation only from
the preceding response. Do not put corpus metadata, oracle, or generator source
in the model context. This publicly reproducible validation split is not a
secret leaderboard test, and tuning must be limited to the tuning IDs.

V1 freezes 64 cases: eight workload cells, two splits (tuning and holdout),
four deterministic variants per split. Cases cover one-call control, ordered
projection at narrow and wide distractor widths, multi-page projection with a
last-page match, empty and ambiguous exact-title lookups, and a deterministic
last-page failure that must not appear as a successful partial result. A title
containing the requested title is a distractor, not an exact match. Successful
multi-page results require complete traversal; no retries or parallel pages.

The generator assembles rows from fixed target-slot recipes; the independent
oracle uses literal expected records and per-case disposition from those
recipes, never scans the emitted corpus or calls the candidate algorithm.
Scoring matches exact JSON types and ordered records, and checks total page
attempts separately using broker/fixture receipts. Self-reported call counts
are not evidence. A frozen, tested manifest SHA-256 binds prompts, policies,
split, ordered corpus contents, and oracle. The CLI refuses V1 digest drift; a
change requires a schema/version bump rather than replacing the V1 checksum.

Alternatives rejected: using a live API (state and pagination can drift); and
using Python's random ordering (version dependence). SHA-256-derived ASCII
identifiers and distractor bytes avoid dependencies. This fixture defines no
wall-time, token, hardware or quality thresholds; those are preregistered
separately, before any confirmatory run. Fan-out, discovery and live-provider
variants are not supplied by V1.

From the repo root, run `python3 -B demo/code_mode/evaluation_fixtures.py manifest`
for the complete integrity manifest. Run the same command with `tasks`,
`corpora` or `oracles` instead of `manifest` for JSONL, optionally adding
`--split tuning` or `--split holdout`. The canonical manifest without its
terminal LF hashes to
`49f8b6f4a51291be820c15678a04770454041239dc644117aef8a08ad766d8de`.
Give the candidate only its task prompt, provision corpus data server-side,
and reserve the oracle and broker receipts for scoring.
