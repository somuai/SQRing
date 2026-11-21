# Typed terminal selection for Code Mode tuning

The latest [tuning run](../benchmarks/code-mode-answer-status-tuning-2026-11-21.md)
showed that explaining result statuses more clearly did not resolve ambiguity.
For a distinct experimental policy, the model proposes an ordered list of
record IDs. The controller checks type, size, uniqueness and membership in
actually observed rows, then takes metadata from those rows. It derives the
terminal status from mode and the proposal's cardinality, or from an observed
upstream failure with an empty proposal. No free-form status can override
these facts.

Do not complete omitted matches, sort the proposal, substitute an oracle ID,
or filter a wrong but observed ID out after the fact. An omitted or selected
nonmatch remains a model error under the independent oracle. This boundary
separates formatting from selection, not correctness from the model. Use it
equally for A/B/C/D only on a separately pinned tuning bank. The authored
mode still requires Linux namespace execution and exact page checks; existing
profiles, their receipts, and the holdout stay unchanged.

Use the [Linux authored tuning procedure](code-mode-authored-tuning.md)
with `--profile authored-selection`. Its independent `selection-tuning/0`
bank has manifest SHA-256
`462913576b65e2290856ab6d3830e884ccacdd7feb68e6c81fad54c30af7d63e`.
The manifest includes the expected ordered pre-format IDs, so an
ambiguous result is not credited for selecting the wrong pair. The verifier
requires both exact IDs and the exact terminal answer and trace. The all-32
advancement gate is unchanged; this profile changes the agent's answer
interface and is not a causal comparison with earlier tuning results.

The [verified tuning result](../benchmarks/code-mode-selection-tuning-2026-11-21.md)
records the complete schedule and failed advancement gate.
