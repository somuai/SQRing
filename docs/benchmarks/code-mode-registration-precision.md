# What the Code Mode holdout can establish

**Pre-execution design check, not a result.** The [frozen generator](../../demo/code_mode/evaluation_fixtures.py)
has eight workload recipes and four variants per recipe. The registered
analysis treats a fixture case as its resampling unit and nests repetitions
within it. The scheduled holdout can compare the four arms on this fixed
bank. It cannot establish a narrow population-level correctness margin
from the number of scheduled attempts alone. We did not execute any holdout
case to reach this conclusion.

## Why a zero-width interval is not enough

Consider a hypothetical stratum in which both arms achieve exactly the same
correctness on each of its four variants. The four case-level differences
are all zero. Each of the `4^4 = 256` possible ordered resamples of length
four has mean zero, so the percentile interval is `[0, 0]` however many
bootstrap draws we request. Equal paired correctness is evidence about those
observations, not evidence that novel fixtures cannot expose a regression.
Additional attempts on the same four fixtures address run-to-run variability,
not coverage of unseen fixture cases.

For scale, suppose independent cases really were sampled from a defined
target population and the event was “C loses to the comparator on this
case.” If its probability is `p`, the probability of zero losses in `n`
independent cases is `(1-p)^n`. Setting this to `0.05` yields the one-sided
95% upper bound `1 - 0.05^(1/n)` for zero observed losses. It is **52.71% at
four cases**. Even 32 independent cases from one population would give
**8.94%**. We do not pool the eight fixed recipes to claim the latter bound.

| Illustrative upper bound on case-loss probability | Independently sampled cases with zero observed losses |
|---|---:|
| At most 10% | 29 |
| At most 5% | 59 |
| At most 2% | 149 |

These counts are calculated by rounding `log(0.05) / log(1 - p)` up. They
are not adoption thresholds, a power calculation, or exact bounds on the
mean paired difference when there are both wins and losses. The case-loss
event is deliberately stricter than a net correctness contrast. The table
illustrates why a fixed bank and a target-population noninferiority study
answer different questions.

## Registration requirement

Before the first measured holdout attempt, declare the estimand. For the
existing bank, report exactly what happened on its cases, label the
case-resampling interval as a sensitivity to case composition, and limit the
adoption decision to the evaluated scope. If a broad workload claim is
required, define the population and sampling procedure, gather disjoint pilot
variance, size that study before collecting outcomes, and use a separately
versioned manifest. Do not promote the diagnostic threshold checks into
population claims. The existing fixture hash, tuning bar, and W2/T9 gates
are unchanged.
