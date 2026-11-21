# Local model-directed tool pilot

Unlike the one-turn payload rehearsal, the model chooses whether to read
or finish before any page is fetched. A/B expose a fixed next-page
operation; C/D expose a reviewed read-and-project operation. All paths use
the same synthetic tool through MCP and the same independent oracle.
The controller owns the cursor and page budget. No action can name an
endpoint, supply arguments, run arbitrary code, or retry a failed page.
For C the projection runs the reviewed guest; D uses the declarative
equality filter. These two arms test a capability composition interface,
not model-authored code. Preserve this distinction from the
[registered study design](../benchmarks/code-mode-evaluation.md).

Use tuning data only and the cached local model, with an increased output
cap to diagnose the earlier truncation. Record every model turn and note
whether the cap still binds; mark missing counters as missing. Early
finish, invalid output, incomplete page receipts, and deadline failures
are failures, never substituted with a host-authored answer.

## Observations, macOS arm64

Cached Qwen2.5 0.5B Instruct via loopback Ollama 0.33.3, cloud disabled.
Two tuning cases × four routes, 512-token cap per generation. The
[open-action receipt](../benchmarks/code-mode-action-open-2026-11-20.jsonl)
retains all eight attempts: each made the expected page reads but ended
without a valid answer. There was no output-cap hit. That first variant
did not log chosen actions; do not infer which final action the model tried.

The separately labelled [masked-action variant](../benchmarks/code-mode-action-masked-2026-11-20.jsonl)
withdraws the read action once no page is available. It logged a valid
read/finish sequence in all eight attempts; four single-page answers
matched. In the four-page case A/B selected a distractor and C/D omitted
the last-page match. Both paths failed correctness. The provider counted
13,222 input tokens each on A/B and 1,050 each on C/D for that case,
across five model turns per arm; these are **failed attempts**, not evidence
of a useful efficiency gain. None reached the output cap.

Next, compare with a cached stronger model on tuning data, keeping this
variant intact and setting a task capability threshold before opening
the holdout. No Linux, production sandbox or model-authored code claim.

### Stronger-model tuning gate

Before running the same two cases with the cached Qwen2.5 3B Instruct:
require eight exact answers, traces and applicable audits out of eight
to advance this model to broader tuning. Keep the masked action schema,
schedule, context size and generation cap unchanged. This is a tuning
progression rule only, not a holdout acceptance threshold.

The cached 3B run passed **8/8** with exact answer and page trace, and
with matched audits on all gateway arms. The [recorded receipt](../benchmarks/code-mode-action-qwen3b-2026-11-20.jsonl)
verified under `python3 -B demo/code_mode/verify_action_pilot.py RECEIPT`.
Receipt SHA-256:
`3ba7300414c4c11935c5b9dea66ee81c30aca63d071a5b128a91b864a0506d1b`.

| Case | A/B input → output tokens, each | C/D input → output tokens, each | Turns / page reads per arm |
|---|---:|---:|---:|
| Single page | 412 → 114 | 397 → 93 | 2 / 1 |
| Four pages | 13,222 → 293 | 1,050 → 436 | 5 / 4 |

Projection reduced prompt input for the four-page case, but increased
generated tokens; C and D tied. These are one observation per route and
case, no savings claim unique to JavaScript, no inference on harder
fixtures, and not a holdout decision. Prior 0.5B failures remain part of
the tuning record. The local-only service was shut down.

## Expanded tuning screen

Exercise variant 1 of all eight recipes once per route (32 attempts).
Planning uses the same 3B tag, action masking, 8,192-token context,
512-token cap per generation, 90-second fixture deadline and seeded
within-case order. Include failures without retries. Advance toward
registration only if every route passes every recipe in this screen;
this gate does not define a confirmatory sample size. If the provider
context cap truncates a long prompt, retain that as a limitation rather
than silently dropping the case or counting the truncated usage as
full-context input. Keep the holdout closed.

The [expanded receipt](../benchmarks/code-mode-action-expanded-qwen3b-2026-11-20.jsonl)
verified **18/32 exact passes** (10 invalid answers, 4 errors). A and B
each passed 3/8; C and D each passed 6/8. All routes passed single-page,
four-page and late-failure cases. Only projected routes passed the narrow,
wide and 16-page projection cases. No route passed empty or ambiguous.

The four output-cap stops were on A/B: both 16-page attempts stopped
before the first read, and both empty attempts stopped after two reads.
The provider separately logged two input truncations during the run;
those log entries were not joined reliably to specific attempts.
Keep those effects distinct. No aggregate token or latency comparison
on this failed screen is an adoption result. The local server was stopped.
Receipt SHA-256: `671880e3b93c2357e2f59af2331ab5b0d3afa4c05ae8fcce46c3b751c9fa407b`.

The progression gate failed. Before model or execution comparisons,
separate terminal decision/output budgets from tool-selection budgets,
add an explicit empty/ambiguous answer check and verify long-input
context accounting in a new tuning configuration. Do not edit the frozen
fixtures or rerun the same schedule as a confirmatory result.

## Staged action/answer screen

Run a separate variant (variant 2, all eight tuning recipes). Keep the 3B
model and 90-second fixture deadline. Send action decisions only the task
and read/failure counters, not raw page data. After the model chooses
`finish`, run one separate generation containing the collected evidence;
check read trace and final answer independently. Cap actions at 64 output
tokens and answers at 512; increase the context budget to 32,768 for both.
An early finish or invalid decision still fails without replay. All routes
receive the same selection state. Check Ollama truncation warnings for the
whole isolated run; even one warning prevents interpreting reported token
counts as untruncated. Keep the existing all-32 progression bar and
preserve the previous receipts.

The [staged receipt](../benchmarks/code-mode-action-staged-qwen3b-2026-11-20.jsonl)
verified **20/32** (10 invalid, 2 errors). A/B each passed 4/8; C/D each
passed 6/8. Both full-input routes now passed narrow projection but
still failed wide and 16-page cases. No route passed empty or ambiguous.
The Ollama log had no input-truncation warnings for this run; two
generations still reached the output cap. The result is not a causal
18→20 improvement estimate because it used a different tuning variant,
context size, and prompt procedure.

The staged gate failed. Keep the holdout sealed. Separate cardinality and
status mistakes from runtime budget failures when selecting the next
model or constrained answer design. Receipt SHA-256:
`a70dfe05bf844230be7e4b1720f70f4c1b421e2c96c34590a7fe3`.

## Provider deadline accounting

Pass the remaining attempt budget into each generation, including authoring
and the final answer. Use an absolute monotonic deadline as well as a socket
timeout: continuing to receive a partial response cannot reset the overall
deadline. Interrupt the local socket at expiry and retain any incomplete turn
with unknown usage. Timeout reaches the terminal attempt record as a timeout,
not invalid model output. This measures how long the client waits; closing
its connection is not proof the provider stopped inference. A local slow-HTTP
fixture can check this without a provider, model, or holdout run.
