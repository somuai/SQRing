# Report path portability (2026-10-18)

Report files should cite repository-relative sources, not one contributor's
absolute home directory. A narrow script scans only Markdown below
`docs/report/`, defaults to dry-run, and rewrites only paths rooted at this
repository's known local checkout. Paths elsewhere under the user's home are
reported but never guessed into a repository path. The script makes no Git
changes and never scans or rewrites private captures.

Alternatives rejected: a repository-wide search/replace could corrupt raw
evidence and configuration examples; rewriting Git history would invalidate
already cited commit SHAs. The current report scan has zero such absolute
paths, so the script is primarily a reproducible guard for later edits.
