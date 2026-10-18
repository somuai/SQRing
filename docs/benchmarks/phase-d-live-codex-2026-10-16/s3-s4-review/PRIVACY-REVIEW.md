# Provisional capture privacy check — 2026-10-17 IST

Scope: the 19 redacted S3/S4 JSONL files named in `manifest.json`, not the
original `/tmp` files or the broader Phase D capture directory.

- All 19 `redacted_sha256` values matched the files on disk (`shasum -a 256
  -c` against the manifest): 19 verified, 0 mismatches.
- A case-insensitive scan of those JSONL files found no email address,
  `/Users/` home path, `sk-`-style token, `Bearer` credential, or unredacted
  UUID-shaped value. A separate exact-key scan found no `password`, `secret`,
  `api_key`, `access_token`, or `refresh_token` JSON field.
- Agent-message text was reviewed for the expected Everything and local
  rug-pull fixture prompts/results. The visible marker and fixture result
  contain no personal fact.

This is **not** an exhaustive data-loss-prevention guarantee. Token-usage
fields and the deliberate `[REDACTED_UUID]` marker remain. A human must still
review every capture intended for publication, especially any raw terminal
recording, before staging or sharing it. No source capture was modified by
this check.

## Exact category inventory for human review (2026-10-17)

Scope remains the 19 redacted JSONL files listed in `manifest.json`. Their
content hashes re-verified: **19/19** match the manifest. This does not audit
the original unredacted `/tmp` sources, the other Phase D files, or any future
OBS/video capture.

| Category sought in the 19 files | Found in released JSONL | Manifest redaction count | Disposition |
|---|---:|---:|---|
| Absolute personal paths (`/Users/`, `/home/`, `/tmp/`, `/private/`, `/var/`, `/opt/`) or relative slash-separated paths | 0 | 0 `personal_path` | No path value in these 19 contents to list. The **filenames** under `docs/benchmarks/...` are evidence paths, not captured personal paths. |
| Username or user-name field; account email/address pattern | 0 | 0 `account_email` | No username or email value found in these 19 contents. |
| `Bearer` credential, `sk-` token, token/API-key assignment, `access_token`, `refresh_token`, `password`, or `secret` | 0 | 0 `bearer_token`, 0 `sensitive_field` | No credential value found. Do not confuse token-usage telemetry with credentials. |
| Codex `input_tokens` and `output_tokens` telemetry keys | 18 files each | Not redacted | Numeric usage metadata, not auth tokens; still review before publication. |
| UUID/session-identifier values | 0 unredacted UUID-shaped values; 24 `[REDACTED_UUID]` placeholders | 24 `uuid_or_session_identifier` | One redaction in each of the 18 ordinary files; six in `s3-gateway-audit-clean.jsonl`. Do not restore the raw identifiers. |

No account path, username, email, or credential is being withheld from this
table: the scoped released files contain none matching the stated patterns.
The original source hashes are recorded in the manifest, but source values
must remain private. The pattern scan and JSON-key scan are **not** a human
visual review; the user must inspect each approved capture and future video
take before it enters Git or a presentation.
