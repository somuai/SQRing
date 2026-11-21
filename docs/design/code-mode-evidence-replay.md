# Offline replay of the Code Mode tuning evidence

Generate the reviewer-facing table from an explicit inventory of the five
model-action tuning receipts. Hash the raw bytes before parsing, then use the
same oracle and accounting verifier used for individual receipts. Report every
attempt and keep the screen and expanded advancement gates distinct. The
command only reads local synthetic data; it neither runs a model nor executes
stored JavaScript.

An explicit inventory is preferable to globbing: an extra experiment should
not silently enter the table, and a missing file must fail the replay. The
checksums establish byte identity, not authenticity, independent review, or a
preregistration timestamp. This index deliberately excludes unretained runtime
logs and private authored programs. It does not replace the Linux attestation,
CI results, or the separately registered holdout evidence package.

Reviewers can pin the inventory itself with `--inventory-sha256`. This closes
a gap in per-receipt verification: removing a row from a valid inventory
otherwise makes the table smaller without touching any receipt. Obtain the
digest from the publication record, not by hashing the reviewer copy you are
trying to verify. This optional check does not pin separately supplied private
receipts as a set. The CLI is the test boundary: altered inventory bytes must
yield a nonzero exit and no table, even when all remaining receipts are valid.

From the repository root:

```sh
python3 -B demo/code_mode/evidence_replay.py \
  --inventory-sha256 76239659523d732b78f7ce46ed8862e1f7e983e6d2adf084e1bbcb6d6ef14625 \
  docs/benchmarks/code-mode-action-tuning.sha256
```

An offline reviewer with the private Linux receipts can add one or more
`--authored-receipt SHA256 RECEIPT PROGRAM_STORE` triples. Verify the raw
receipt hash, frozen schedule, accounting, and exact program files before
extending the table. Never execute or print the saved JavaScript. Do not
make private evidence a requirement for the public five-receipt replay.

For a completeness-checked nine-receipt replay, pin both inventories and
require the supplied private receipt basenames and digests to match the
authored inventory in order. Reuse the existing CLI seam: a missing or extra
private input must fail without a partial table. A single combined manifest
would stop public reviewers from replaying the shareable subset. The authored
inventory contains only basenames and checksums, not programs, raw data or
machine paths. The table still requires authorized access to the actual inputs.
Use `--authored-inventory docs/benchmarks/code-mode-authored-tuning.sha256`
followed by `77cdc860a2c00dc702f319cb2ef5cc746996a4518fb2c68e25e7c8d1c7707120`,
then supply the four triples in the order listed. Both sets were replayed
together against the pinned inventories on 2026-11-21 IST.
