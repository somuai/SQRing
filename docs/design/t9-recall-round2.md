# T9 exploratory recall round 2 (2026-10-15)

This is a macOS-only geometric HNSW check, not a qualified Linux T9
performance run or a LongMemEval answer/retrieval-quality score. Keep the
existing 10,000-record index and exact-cosine oracle. Increase to 300
distinct query vectors and report query-bootstrap percentile 95% intervals
(10,000 deterministic resamples of the 300 per-query recall@10 values).
Report index memory and index build time separately for each fixed setting;
do not report QPS or query latency, compare build times across platforms, or
change production defaults.

The synthetic condition uses the existing deterministic 1,536-dimensional
fixture and 300 distinct synthetic query seeds. The real condition uses the
Goal 12 v3 1,024-dimensional cache and its manifest. Parse the existing
Goal 12 v3 retrieval checkpoint to identify LongMemEval question IDs and
hash the *exact* query embedding text used by the benchmark. Exclude every
known benchmark question hash (LongMemEval and LoCoMo) from the first 10,000
distinct indexed cache rows. Select 300 distinct, cached LongMemEval
question hashes, ordered deterministically by question ID. The selected
queries cannot also be indexed vectors. Record the selection rule and
aggregate count, not question text, vectors, or IDs in the Git artifact.
No dataset-derived raw vector is committed.

Predeclare four settings: production (M=16, efConstruction=256,
efSearch=512), plus (16,512,1024), (32,256,512), and (32,512,1024).
The earlier three-point grid is retained, with one additional cross-setting
to make “production plus three grid settings” literal. Do not tune after
seeing results. Candidate count remains 512 with exact cosine reranking as
in round 1. The two datasets differ in dimensions, so their scores are not
a controlled comparison or evidence that corpus type alone caused a gap.

Alternatives rejected: selecting the next cache rows as queries (could make
queries adjacent to indexed material), using answer scores as an ANN oracle
(changes the metric), and treating 20/20 query perfection as population-level
proof. A query-bootstrap interval is descriptive of this fixed sample; even
a degenerate interval at 1.0 does not prove future recall is perfect.
