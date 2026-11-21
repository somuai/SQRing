# Code Mode answer-status tuning

The [interface-contract pilot](../benchmarks/code-mode-author-contract-tuning-2026-11-21.md)
passed all authored callable canaries but repeatedly answered empty and
ambiguous lookups with the wrong final status. The original task text
describes those statuses and then also tells the model to use `ok` if no
page failed. Keep that prompt and its evidence intact for prior profiles.

Open a distinct tuning-only bank `answer-status-tuning/0` with a pinned
corpus-oracle digest. For all four arms, replace only the final prompt with
an ordered rule: upstream failure wins; exact matches determine missing or
ambiguous in unique mode; projection mode returns every exact match. Use
the published task mode and query and the actually observed read state;
do not provide match counts, expected status, oracle records, or fix model
answers after the call. Keep the same output schema, input rows per arm,
authored interface canaries, model limits, and all-32 advancement gate.
This tuning result cannot isolate the prompt effect from the bank change
and cannot establish latency, token, or adoption claims.

Use the [Linux authored tuning procedure](code-mode-authored-tuning.md)
with `--profile authored-status`. The bank manifest SHA-256 is
`3b35a5d7ddf052aa97cc25cac1d5f56ac23088f50f4867e55f3447ecd4accd1d`.

[Verified run results](../benchmarks/code-mode-answer-status-tuning-2026-11-21.md)
record the still-failed gate and show that the remaining ambiguity error
occurred after the expected read trace.
