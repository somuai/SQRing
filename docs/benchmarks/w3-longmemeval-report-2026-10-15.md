# W3 LongMemEval session-retrieval report

Status: local, exploratory release-candidate evidence. The evaluator source
was uncommitted during measurement; rerun on a reviewed committed source SHA
before treating this as release evidence. No generated answers, judge, cloud
host, or `io_uring` performance path was used.

## Protocol and denominators

All 500 pre-registered LongMemEval-S questions were processed: 470 have
annotated relevant sessions and form the retrieval denominator; 30 have no
annotated relevant session and are reported separately, never counted as
retrieval success. Across the 470 answerable questions there were 22,407
candidate sessions in question-specific haystacks: 38 minimum, 47 median, 52
90th percentile, 62 maximum. The 30 unanswerable cases had 1,447 candidate
sessions total (43 minimum, 49 median, 52 p90, 53 maximum). Thus k=20 is
about 42.6% of the median answerable haystack (20/47), and at most 52.6% of
the smallest one (20/38); the exact fraction varies per question.
“Unanswerable” here means no annotated
relevant session for this retrieval task, not that a generative model was
evaluated for abstention quality.

Conditions: Apple M4 Pro / macOS 27.0.0, offline exact cosine over cached
Goal 12 v3 vectors, BM25 over the same authoritative session text, and equal-
weight RRF (constant 60, top 100 from each baseline). Explicit one-shard
limits: 1 agent, 1,000 records, 1 GiB accounted bytes, retention 1,000; zero
rejections and zero evictions. The registered paired-question bootstrap used
10,000 resamples and seed 20261014. The compact JSON contains all method and
pairwise confidence intervals for Recall, RecallAny, RecallAll, and nDCG at
k=5/10/20, along with dataset/cache/manifest/raw hashes. Licensed raw rows
remain off-repository on the external SSD.

## Per-method results

All intervals are percentile 95% paired-question bootstrap intervals. Values
are means over the 470 answerable questions.

| Method | k | Recall | RecallAny | RecallAll | nDCG |
|---|---:|---:|---:|---:|---:|
| BM25 | 5 | .8540 [.8271,.8799] | .9298 [.9064,.9511] | .7638 [.7255,.8021] | .8159 [.7881,.8429] |
| BM25 | 10 | .9170 [.8965,.9363] | .9681 [.9511,.9830] | .8511 [.8191,.8830] | .8412 [.8165,.8648] |
| BM25 | 20 | .9615 [.9465,.9749] | .9851 [.9723,.9957] | .9277 [.9021,.9511] | .8556 [.8330,.8772] |
| Dense | 5 | .9313 [.9113,.9498] | .9681 [.9511,.9830] | .8766 [.8447,.9064] | .9024 [.8810,.9222] |
| Dense | 10 | .9713 [.9582,.9830] | .9872 [.9766,.9957] | .9468 [.9255,.9660] | .9184 [.8999,.9356] |
| Dense | 20 | .9876 [.9787,.9947] | .9957 [.9894,1.0000] | .9766 [.9617,.9894] | .9237 [.9069,.9397] |
| Hybrid RRF | 5 | .9219 [.9014,.9408] | .9681 [.9511,.9830] | .8553 [.8234,.8872] | .8923 [.8710,.9122] |
| Hybrid RRF | 10 | .9672 [.9533,.9795] | .9894 [.9787,.9979] | .9383 [.9149,.9596] | .9110 [.8926,.9283] |
| Hybrid RRF | 20 | .9938 [.9883,.9980] | 1.0000 [1.0000,1.0000] | .9851 [.9723,.9957] | .9195 [.9032,.9348] |

## Paired method differences

Each cell is `left − right [95% CI]`; a CI crossing zero does not establish a
directional difference. These are paired by question. They are the complete
three pairwise comparisons; exact unrounded values are in the compact JSON.

| Comparison | k | Recall | RecallAny | RecallAll | nDCG |
|---|---:|---:|---:|---:|---:|
| Dense − BM25 | 5 | +.0772 [.0514,.1037] | +.0383 [.0149,.0638] | +.1128 [.0745,.1511] | +.0865 [.0616,.1124] |
| Dense − BM25 | 10 | +.0543 [.0337,.0756] | +.0191 [.0021,.0383] | +.0957 [.0638,.1298] | +.0772 [.0549,.1005] |
| Dense − BM25 | 20 | +.0261 [.0107,.0421] | +.0106 [−.0021,.0234] | +.0489 [.0234,.0745] | +.0681 [.0478,.0892] |
| Hybrid − BM25 | 5 | +.0678 [.0487,.0875] | +.0383 [.0213,.0574] | +.0915 [.0638,.1213] | +.0765 [.0604,.0930] |
| Hybrid − BM25 | 10 | +.0502 [.0343,.0673] | +.0213 [.0085,.0362] | +.0872 [.0596,.1149] | +.0698 [.0559,.0838] |
| Hybrid − BM25 | 20 | +.0323 [.0194,.0466] | +.0149 [.0043,.0277] | +.0574 [.0362,.0787] | +.0639 [.0510,.0770] |
| Hybrid − Dense | 5 | −.0094 [−.0274,.0083] | .0000 [−.0170,.0170] | −.0213 [−.0489,.0064] | −.0101 [−.0270,.0064] |
| Hybrid − Dense | 10 | −.0041 [−.0175,.0091] | +.0021 [−.0085,.0128] | −.0085 [−.0298,.0128] | −.0074 [−.0216,.0063] |
| Hybrid − Dense | 20 | +.0062 [.0000,.0140] | +.0043 [.0000,.0106] | +.0085 [−.0021,.0213] | −.0042 [−.0170,.0083] |

## Registered decision

At the primary k=20 gate, the stronger baseline is dense. Hybrid Recall is
0.0062 higher and hybrid nDCG is 0.0042 lower than dense; both point
differences are within the registered 0.01 non-inferiority margin. The
**primary non-inferiority gate passes**. The separate improvement claim
requires nDCG gain >=0.02 with a paired 95% CI above zero. Against dense,
hybrid nDCG is −0.0042 [−0.0170,+0.0083]; the **improvement claim fails**.
Do not describe hybrid as better than dense. Dense exceeds BM25 on Recall and
nDCG at k=5/10/20, with paired intervals above zero for both measures at all
three cutoffs. Hybrid exceeds BM25 on those measures too, but is not an
improvement over the strongest dense baseline under the registered criteria.

This is labelled session retrieval, not generated-answer quality, ANN recall,
end-to-end agent speed, or a comparison against Mem0/Zep/Letta. Goal 12's local
Qwen exact-match scores have a different task and a non-comparable local
answerer/judge; juxtaposition does not establish that answer generation was
the only cause of those scores.

## Reproduction and provenance

```sh
cargo test --locked -p sqring-bench --bin w3-longmemeval-retrieval
cargo run --locked --release -p sqring-bench --bin w3-longmemeval-retrieval -- \
  '/Volumes/T7 Shield/SQRing-goal12/datasets/longmemeval/longmemeval_s_cleaned.json' \
  '/Volumes/T7 Shield/SQRing-goal12/results/qwen3-embedding-0.6b-v3/embedding-cache.jsonl' \
  '/Volumes/T7 Shield/SQRing-goal12/results/qwen3-embedding-0.6b-v3/run-manifest.json' \
  '/Volumes/T7 Shield/SQRing-goal12/w3-2026-10-15-raw-round3' \
  docs/benchmarks/w3-longmemeval-macos-2026-10-15.json
```

Current raw-row SHA-256: `a21f818bd12a319872816351733161337224d9c462143c7d2494b7082ab38349`.
The source SHA recorded by the artifact is `e0c01f71dd3adcd390b03f9bd57b6d19f14fcc2f`,
but the W3 source itself was uncommitted and separately SHA-bound at the time;
the source-uncommitted flag remains true. No CI or Linux run is claimed.
