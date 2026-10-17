# Privacy gate for each before/after take

Make a separate checked copy of this list for **every** S1, S3, S4 and S2
capture. A pattern scan is not a substitute for watching the entire footage.

Clip ID: __________  Arm: BEFORE / AFTER  Scenario: S1 / S3 / S4  Date: __________
Raw screen SHA-256: __________  Raw `script` SHA-256: __________
Released screen SHA-256: __________  Reviewer: __________

- [ ] Confirm this is the intended Codex 0.147.0 direct/gateway task, not an
  account, browser, editor, notifications, or unrelated terminal window.
- [ ] Confirm no account email, username, home path, SSH address, IP, auth
  token, API key, bearer value, cookie, environment dump, or billing view is
  visible or audible. Check both panes, title bar, prompt, error output, and
  any OBS scene transition.
- [ ] Confirm the fixture fact is synthetic; no private memory, repository
  source, customer data, or other personal fact appears in a tool response.
- [ ] Check JSONL and terminal text for `/Users/`, `/home/`, email addresses,
  UUID/session identifiers, `Bearer`, `sk-`, `api_key`, `access_token`,
  `refresh_token`, `password`, `secret`, and `token=`. Classify harmless
  `input_tokens`/`output_tokens` fields separately from credentials.
- [ ] Check the screen recording visually at the beginning, end, every tool
  output, every modal/approval prompt, and at regular intervals between.
  Crop or blur a **released copy**, never overwrite the raw original.
- [ ] Ensure every scripted-client segment has a continuous visible
  “SCRIPTED MCP CLIENT — NOT LIVE CODEX” label. Do not overlay reconstructed
  terminal text over a real Codex panel.
- [ ] Verify captions and numeric overlays against the committed claims
  ledger, exact artifact SHA-256, and source commit; mark missing usage or
  timing as “not measured.”
- [ ] Record raw and redacted SHA-256 hashes, redaction categories/counts,
  reviewer name/date, clip duration, source SHA, Codex/fixture versions, and
  the filenames approved for staging. Human reviewer signs off before any
  capture is committed or shown publicly.

Scenario-specific checks (tick only the applicable row):

- [ ] S1 session 1: only the synthetic “Paper Kite” fact is visible; BEFORE
  does not claim a successful memory write; AFTER's record ID is a fixture
  identifier, not a personal identifier.
- [ ] S1 session 2: there is a real process restart between takes; the
  recorded AFTER tool result actually contains the synthetic fact. If not,
  mark the clip failed rather than supplying reconstructed text.
- [ ] S3: the same tool and arguments are visible in both arms; any audit
  overlay uses the reviewed capture's counts; token or timing numbers are
  not described as end-to-end savings.
- [ ] S4 description/annotations: the fixture mode and catalog change are
  visible or independently logged; `stable` and `mutable` outcomes match
  the raw capture. If the second discovery did not occur, mark inconclusive.
