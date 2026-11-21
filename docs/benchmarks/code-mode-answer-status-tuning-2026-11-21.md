# Answer-status tuning — 2026-11-21 IST

**Outcome: 22/32 correct; advancement gate failed.** On the disjoint
[answer-status bank](../design/code-mode-answer-status-tuning.md), both
projected arms answered seven of the same eight cases, including empty.
None of the four arms handled ambiguity correctly. Do not open the holdout
or prefer generated code over the declarative projection on this evidence.

The Linux controller, namespace worker, gateway and separately cached,
cloud-disabled Mac Ollama model used the same topology as the
[interface-contract pilot](code-mode-author-contract-tuning-2026-11-21.md).
The gateway was requested in forced-legacy mode, not independently
attested on each attempt. All eight C attempts passed the two interface
canaries and referenced one distinct verified program. No program or
answer was repaired or resampled.

| Arm | Correct | Invalid | Error | Timeout |
|---|---:|---:|---:|---:|
| A — direct MCP | 4 | 4 | 0 | 0 |
| B — ordinary gateway | 4 | 4 | 0 | 0 |
| C — model-authored projection | 7 | 1 | 0 | 0 |
| D — declarative projection | 7 | 1 | 0 | 0 |
| Total | 22 | 10 | 0 | 0 |

On empty, all arms read both pages. C and D returned `missing` with no
records. A and B returned `ok` with 16 records despite the exact-match
instruction. On ambiguous, every arm read both pages, then returned `ok`
with one record instead of `ambiguous` with no records. The gateway traces
matched in these two cases. A and B also missed the wide and 16-page
projection cases. None of the model turns in this run reported an output
length stop. The observations do not identify a causal prompt effect:
both the prompt and the tuning bank changed.

The private SSD receipts were independently verified outside the guest.
The temporary profile, VM, and loopback model listener were shut down.
No holdout, performance measurement or cloud inference ran.

| Evidence file | SHA-256 |
|---|---|
| `status-source.tar` | `d7af8c30eb7a2fd3ec23781515720111bb14f393a27c01f2134f82f115aa6cd5` |
| `authored-status.jsonl` | `d4f61375db6ad6c03df4e484963b91cdc4028435cc95a4bab08dc2a9ee229eae` |
| `verification.json` | `8c6803432cbd8deef05d35a8e1da8b9cb8fd1fe0bc19ebe0ca9a8f36c9969e40` |
