# Submission merge gate (2026-10-18)

Build a user-run, fail-closed integration script. It checks the target branch and a
completely clean checkout, then creates a non-fast-forward merge of the green CI
repair branch. It runs the repository's formatting, build, test, Clippy and report
claims checks before checking ancestry for commit-shaped references extracted from
the ledger and report. Dry-run prints the intended commands without merging or
running tests.

The merged tree is also checked for high-confidence credential patterns and the
specifically forbidden raw capture, preview, local config, cache/dataset and
portfolio paths. The reviewed, redacted `s3-s4-review/` evidence and the
hash-only parent `manifest.json` are explicit exceptions; the gate continues
to reject every other file in that capture directory. This keeps the
evidence clone-accessible without committing the private captures. Only
matching filenames are printed, never secret values.

Cherry-picking/rebasing was rejected because evidence cites immutable source SHAs.
An automatic stash or cleanup was rejected because the current checkout contains
mixed user work and private captures. A merge conflict or failed gate requires a
human review; the script does not resolve, reset, stage, commit, push or publish.

This is a local verification aid, not CI evidence. Both CI workflows still must
pass on the eventual final pushed SHA.
