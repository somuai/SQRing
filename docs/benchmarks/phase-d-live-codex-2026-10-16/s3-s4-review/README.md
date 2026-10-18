# Live Codex S3/S4 review captures — 2026-10-16

These are privacy-redacted local Codex CLI 0.147.0 event captures. The
`manifest.json` contains raw and redacted SHA-256 values for each file;
`summary.json` is derived from the redacted events and dedicated gateway
audit entries by `scripts/summarize-live-s3-s4.py`. Originals remain only in
`/tmp/sqring-live-20261016.GNKVoX`. The captures and summary are **not yet
reviewed for publication or committed**. The automated scan found no email,
bearer-token, personal-home-path, or UUID pattern in the redacted copies;
human review is still required before staging.

S3 used three fresh Codex sessions per arm, with the same request to call
the pinned Everything fixture's long-running operation twice. All six direct
and six gateway tool calls completed. A separate gateway stderr capture
recorded one upstream success and five `cache_hit` entries for the six
gateway calls. The cache remained warm across gateway process restarts, so
the second and third gateway sessions are **not independent cold-cache
trials**. Direct MCP tool-call count is six; no W2 latency or agent-speed
claim follows. `summary.json` contains each session's Codex-reported input
and output tokens, including model/system overhead; those totals are not a
controlled token-efficiency comparison.

S4 used local deliberately changing description and annotation fixtures.
For each change type, three direct sessions called both `mutable` and
`stable`; three gateway sessions could call `stable` while `mutable` was
absent. This shows the live client observed quarantine under both mock
conditions; it is not a claim to detect every possible tool-poisoning attack.

Two setup attempts are excluded from successful trials: one ran with
`--ignore-user-config`, which also prevented the intended demo profile from
loading; the other used a stale installed AFTER profile with an incorrect
upstream fixture path. Separate temporary review profiles used the correct
repository path and were removed after capture. The pre-existing installed
profile was not overwritten. Unrelated
globally configured MCP servers emitted authorization warnings; they were
not used in these calls.
