# Tuning the authored projection interface

The [original authored pilot](../benchmarks/code-mode-authored-tuning-2026-11-21.md)
failed because the generated programs did not meet the single-object callable
contract. Add a separate `authored-contract` profile on a disjoint synthetic
bank, preserving the original profile and the registered fixture digest.
Pin its separate corpus/oracle digest before execution. Run all four arms
under the same 32-attempt advancement gate, model budgets and terminal
accounting. Keep the holdout unopened.

Give C an explicit function signature and a page-only authoring instruction.
Do not send the final-answer or transport instructions to the code-authoring
turn. After saving the exact source, use the existing Linux namespace worker
to check an empty and a nonempty unscored canary. Both are fixed fixtures held
by the broker, not examples or answers sent to the model. A rejection stops
before any page read; retain its disposition and charge the author turn.
Do not repair, retry, replace the source with reviewed code, or skip failed
attempts. Successful probes do not certify the program: keep the independent
exact projection check on every scored page. This is a tuning experiment,
not a comparison against the historical pilot or a deployment decision.

Run the [Linux authored tuning procedure](code-mode-authored-tuning.md)
with `--profile authored-contract`. The separate eight-case bank is
`author-contract-tuning`, variant `0`, with manifest SHA-256
`96179db28768dfe82fea6462dccfd0cef8c805cd97b358c90741031277a96e4f`.
The verifier requires this digest, a complete schedule, the private
program store and an interface-canary disposition for each C attempt.
An observed page after a rejected canary invalidates the receipt. No
model or scored case is consulted by the canary itself.

[Run results](../benchmarks/code-mode-author-contract-tuning-2026-11-21.md)
record the verified complete schedule and its failed advancement gate.
