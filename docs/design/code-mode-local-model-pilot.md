# Local model-visible payload pilot

Use a private loopback Ollama instance with cloud disabled, an already
cached fixed local tag, and no model downloads. Run only two tuning cases
with a deterministic four-route order. The host fetches all pages via
ordinary MCP, independently observes page receipts, and sends full page
rows to the model in A/B or exact projections from the reviewed JS /
declarative implementations in C/D. The model produces only a structured
answer; it cannot send tool requests or executable code. Validate every
answer against the oracle, record Ollama usage counters per terminal
response, and never replace failed attempts or unknown counters.

This measures the effect of changing the model-visible payload in a
one-turn local rehearsal. It does **not** test a model choosing MCP
tools, Code Mode writing its own program, or savings in the registered
four-arm agent study. Do not use it to infer deployment costs, latency
speedup or adoption readiness.

## First local pilot

Mac arm64, Ollama 0.33.3, cached Qwen2.5 0.5B Instruct, randomized arm
order (seed 20261120), 160-token output cap. Eight attempts were retained.
The [receipt](../benchmarks/code-mode-local-model-tuning-2026-11-20.jsonl)
records the model, binary and runner hashes as well as reported usage.
The server logged local-only mode and was stopped afterward.

| Case | Full input A/B, each | Projected input C/D, each | Correct | Page reads per arm |
|---|---:|---:|---|---:|
| Narrow projection | 1,171 prompt tokens | 150 prompt tokens | A/B 0/2; C/D 2/2 | 1 |
| Four-page projection | 5,020 prompt tokens | 150 prompt tokens | A/B 0/2; C/D 2/2 | 4 |

All four full-input runs hit the output cap (`done_reason: length`).
The projected arms completed at 83 output tokens each. These are single
observations per case and route; the intervention includes host-side
answer selection, so this is not a controlled whole-agent token or
accuracy comparison. JavaScript and the declarative baseline were tied
on correctness, counts and prompt payload. No Code Mode adoption claim.
Receipt SHA-256: `fb4b70cf68fe1e803593aeb555bea286057816ca2f823d9766f74eca6173c775`.
