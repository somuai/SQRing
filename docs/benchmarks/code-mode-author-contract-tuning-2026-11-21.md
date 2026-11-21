# Authored interface-contract tuning — 2026-11-21 IST

**Outcome: 20/32 answered; advancement gate failed.** The sandboxed authored
arm passed both interface canaries on all eight attempts and answered six;
the declarative arm answered the same six. The holdout stays sealed. This is
not evidence of a speedup, a token saving, or an advantage over declarative
projection.

We ran the [pinned, separate tuning bank](../design/code-mode-author-contract-tuning.md)
with the earlier Ubuntu arm64 controller/worker and the same Mac provider
topology. Ollama 0.33.3 used cached `qwen2.5:3b-instruct` with cloud features
disabled. The Linux probe passed before inference; both canaries and every
authored page projection used the namespace worker. The same default
gateway binary was requested in forced-legacy mode; individual PIDs were not
attested in this tuning run. No source was repaired or resampled.

| Arm | Answered | Error | Invalid | Timeout |
|---|---:|---:|---:|---:|
| A — direct MCP | 4 | 1 | 2 | 1 |
| B — ordinary gateway | 4 | 1 | 2 | 1 |
| C — isolated model-authored projection | 6 | 0 | 2 | 0 |
| D — declarative projection | 6 | 0 | 2 | 0 |
| Total | 20 | 2 | 8 | 2 |

Each of the eight C author turns referenced the same retained program.
C and D each read both required pages and had the expected upstream audit
records in the empty and ambiguous cases. Both returned `unavailable` for
the empty case (expected `missing`) and `ok` with two records for the
ambiguous case (expected `ambiguous` with no records). Those cases failed
at final-answer semantics, not at the callable interface or page trace.
The original authored run used a different tuning bank as well as different
instructions; the results do not estimate the causal effect of the edit.

The exact source, raw attempts, and independent verification were retained
privately on the SSD. Both local services were stopped and the temporary
guest profile unloaded. No provider charges were incurred.

| Evidence file | SHA-256 |
|---|---|
| `contract-source.tar` | `34ab1d34a4b8d98cc8f14dc9bfcce564632b43dfaf87a423765efea03590f19a` |
| `authored-contract.jsonl` | `881d17577af1678c1efc2910d2da4e11b3e6a19522e45ab4df1639adbd075c45` |
| `verification.json` | `20fac5ec6e18b3c713018c1e0be7f0fd278e985c1bc447545b68d3b9b5d9a3f1` |

Any further tuning must deal with answer semantics and the full-context
baselines without treating this run as a holdout. MCP remains the default.
