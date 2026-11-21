# SQRing Code Mode release gates

This is the post-submission roadmap. Ordinary MCP stays the default. The earlier W2/T9 evidence and gates are unchanged.

| Gate | Evidence required | Starting status |
|---|---|---|
| Fixture correctness | Direct oracle and JS-assisted gateway agree on unique, missing and ambiguous inputs; exact audit call trace | Passed on macOS arm64; [local evidence](../benchmarks/code-mode-functional-2026-11-20.md) and [JS reproduction](../../demo/code_mode/README.md) |
| Fault handling | Admission, timeout and cancellation release capacity; interrupted operations distinguished from completed ones; complete metadata-only audit; at least 100 seeded repetitions | Cooperative local lifecycle and strict gateway audit 100/100. Durable broker recovery after SIGKILL 100/100 locally; no gateway receipt is inferred after a hard kill. [Receipt](../benchmarks/code-mode-fault-local-2026-11-20.md). |
| Protocol compatibility | Independent client tests for native stdio, proxied stdio and Streamable HTTP; negotiated versions recorded; negative negotiation tests | [Legacy SDK and modern SDK v2 HTTP fixture](../design/code-mode-mcp-compatibility.md) passed locally. Default build remains legacy. Broader conformance and remote CI are not qualified. |
| OS isolation and Linux | Demonstrate denied host capabilities, no cross-principal data, and fault gate under restricted io_uring and fallback; standard CI and dedicated workflow green on exact candidate | [Local Linux VM evidence](../benchmarks/code-mode-lima-correctness-2026-11-21.md): denied host capabilities, 100/100 fault trials and 100/100 concurrent synthetic scope pairs per attested driver. The scope result covers separate gateway processes, not principals sharing a production gateway. Exact-commit CI remains unverified. |
| Comparison | Register thresholds, workload manifest, hardware/model setup and sample design before the holdout; run all four arms and account for failures and unreported usage | The [model pilot](../design/code-mode-model-actions.md) passed the 8/8 short screen, but no broader tuning profile advanced: [original authoring](../benchmarks/code-mode-authored-tuning-2026-11-21.md) 15/32, [interface contract](../benchmarks/code-mode-author-contract-tuning-2026-11-21.md) 20/32, [answer status](../benchmarks/code-mode-answer-status-tuning-2026-11-21.md) 22/32, [typed selection](../benchmarks/code-mode-selection-tuning-2026-11-21.md) 24/32. On the latest bank C/D each passed 8/8 and A/B each passed 4/8. Registration and holdout remain open. |
| Publication | Reproduce tables from redacted observations and checksums; state adoption decision and limitations with independent review | [Offline replay](../design/code-mode-evidence-replay.md) regenerated a single table from five shareable receipts and four private authored receipts using checksums and program evidence. Final holdout evidence and independent review remain pending; no performance claim. |

Advance gates in order of risk. On a shutdown, emit a terminal broker disposition; do not imply this proves whether an already-dispatched upstream action completed. Disable a composition adapter if it cannot supply the required containment. A cheaper declarative workflow remains a first-class comparison, not an afterthought.

The [pre-execution precision check](../benchmarks/code-mode-registration-precision.md)
limits the current bank to fixed-fixture conclusions. Review the intended
claim scope before signing the registration. A zero-width bootstrap interval
on tied outcomes is not sufficient evidence of population noninferiority.

**Current decision: keep MCP as the default; do not promote Code Mode.**
An independent internal evidence review confirmed that authored and declarative
projection tied on the latest tuning bank and that the broader all-arm gate
failed. This is not evidence that either is superior on new workloads. The
review flagged a remaining omission risk in the combined tuning table; the
replay now verifies both inventories and requires all nine expected receipts
for the complete table. The review was not publication sign-off: qualified
holdout evidence and both hosted workflows on one candidate are still absent.
