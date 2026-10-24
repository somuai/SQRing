# macOS W2 attempt 1: noise diagnosis

Analysis unit: each of 40 trial arms; 300,000 ordered samples per arm, two A/A repetitions. Raw samples were read in place outside Git. All recomputed per-trial percentiles match the original manifests.

## Observations

- **Direct:** median 5,000-request tail-count Fano factor 52.33; median adjacent-tail probability 29.19% (tail baseline approximately 1%). Largest p99 variance contributors: R1/T1 (38.9% of squared deviations), R1/T3 (20.6% of squared deviations), R1/T8 (13.0% of squared deviations).
- **Direct order/start association:** second-position median p99 differs by +0.40% from first position. Median first-5,000/rest p99 ratio is 1.348. Odd/even trial order is confounded with arm position; this is descriptive, not a randomized causal test.
- **Gateway:** median 5,000-request tail-count Fano factor 8.40; median adjacent-tail probability 18.92% (tail baseline approximately 1%). Largest p99 variance contributors: R1/T1 (80.9% of squared deviations), R1/T3 (6.0% of squared deviations), R2/T10 (2.2% of squared deviations).
- **Gateway order/start association:** second-position median p99 differs by +0.06% from first position. Median first-5,000/rest p99 ratio is 1.021. Odd/even trial order is confounded with arm position; this is descriptive, not a randomized causal test.

## Hypotheses and limits

- **Hypothesis — temporal clustering:** tail events may occur in bursts if Fano factors exceed one and adjacent-tail probabilities exceed the approximately 1% marginal rate. Request windows reveal within-trial concentration; they do not identify the responsible component.
- **Hypothesis — periodic activity:** recurring work (runtime/GC, audit I/O or OS scheduling) could produce recurring tails. Autocorrelation peaks are recorded per trial, but these request-index plots do not establish a fixed wall-clock period. No continuous, time-aligned host telemetry was captured.
- **Hypothesis — order/startup:** arm order or remaining startup effects could change tails. The reported position groups and early-block ratios test association only. Excluded warmup latency is unavailable, so warmup adequacy cannot be established.
- **Hypothesis — audit/logging cost or background load:** gateway stderr includes per-call audit output, and indexing/background activity was present. These are plausible contributors, but no logging ablation or synchronized process trace was recorded; neither is established as the cause.

Gateway audit timestamps align with 1,000 warmup plus 300,000 measured echo calls in every gateway arm. A post-hoc peak detector on the 5,000-request block p99 series (local maxima above median + 2*MAD) yields 101 inter-peak intervals: median 14.24 seconds, IQR 6.78–15.80 seconds. **Hypothesis:** recurring work contributes to gateway tails. The broad intervals and coarse, post-hoc detector do not establish a fixed periodic process. Direct-arm wall timestamps were not captured.

## Scheduling controls (verified 2026-10-23)

Apple documents nice/renice and setpriority as relative scheduling controls. The local renice(8) manual says an ordinary user cannot raise priority by lowering the nice value; that requires superuser privileges. No priority change was applied or authentication requested.
Apple's taskpolicy(8) changes I/O, background and QoS policies: -B removes Darwin background status from an already backgrounded process, -b backgrounds it, -c applies utility/background/maintenance clamps, and -a requests application resource policies. Removing background treatment does not guarantee higher priority than an ordinary foreground process. These options cannot reserve a CPU, isolate a core, prevent preemption or guarantee latency. Apple's thread affinity policy is a cache-placement hint; this runner makes no CPU-pinning claim.
Primary sources: [Apple scheduling guide](https://developer.apple.com/library/archive/documentation/Darwin/Conceptual/KernelProgramming/scheduler/scheduler.html), [Apple taskpolicy manual source](https://github.com/apple-oss-distributions/system_cmds/blob/main/taskpolicy/taskpolicy.8), [Apple XNU thread-policy header](https://github.com/apple-oss-distributions/xnu/blob/main/osfmk/mach/thread_policy.h); local man taskpolicy and man renice.

## Figures

![Block p99 by trial](noise-blocks.png)

![Trial order and early measured requests](noise-trials.png)

The original eight-metric gate remains failed (gateway p95 and p99 CV >5%). No W2 overhead comparison was executed and no overhead claim is supported.
