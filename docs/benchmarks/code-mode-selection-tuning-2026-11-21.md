# Typed terminal selection tuning — 2026-11-21 IST

**Outcome: 24/32 correct; advancement gate failed.** Both projected arms
answered all eight cases, but direct MCP and ordinary SQRing each answered
four. The holdout remains sealed. This tuning bank does not justify
preferring authored code over the declarative alternative.

We used the [separate pinned selection bank](../design/code-mode-selection-boundary.md)
and the same Ubuntu controller/worker and cloud-disabled Mac Ollama topology
as the [previous run](code-mode-answer-status-tuning-2026-11-21.md).
The cached `qwen2.5:3b-instruct` digest was verified before generation,
and all eight C attempts passed the Linux interface canaries. They
referenced one distinct, privately retained program. We independently
verified the exact proposal IDs, answers, and traces outside the guest.

| Arm | Correct | Invalid | Error | Timeout |
|---|---:|---:|---:|---:|
| A — direct MCP | 4 | 2 | 2 | 0 |
| B — ordinary gateway | 4 | 2 | 1 | 1 |
| C — model-authored projection | 8 | 0 | 0 | 0 |
| D — declarative projection | 8 | 0 | 0 | 0 |
| Total | 24 | 4 | 3 | 1 |

All arms correctly selected both IDs in the ambiguous case. The eight
failed A/B attempts nevertheless had exact page traces. Four produced
wrong selections (wide and empty, both arms), three hit the provider's
output length stop (four pages in both arms, sixteen pages in A), and one
timed out on the final model call (sixteen pages in B). Those are separate
terminal outcomes, not evidence that MCP transport or routing failed.
No choices were repaired, dropped, or retried. The tuning bank changed
alongside the selection interface; the observed accuracy is not a causal
effect or a latency, cost, or token comparison.

The next candidate should address full-context selection on the ordinary
arms without adding a hidden filter or changing the all-32 gate. A stronger
local model or a separately defined page-by-page model selection policy
would be a new experiment, not a reason to reopen this run or the holdout.

| Private SSD evidence | SHA-256 |
|---|---|
| `selection-source.tar` | `2f98963fe9250ae4010f7422a9313e77c5621de5b4f279d55addc85e2a136965` |
| `authored-selection.jsonl` | `55902e983e8332979aedd3b803f3066746f20ba8c438dbef3b11c7b6ef076886` |
| `verification.json` | `68bc60bcf99d02a930af531f67a3f27a637facef608f9260cc7ef6768affea0a` |
