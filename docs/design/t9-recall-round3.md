# T9 exploratory recall round 3 (2026-10-15)

This is a local macOS control, not the qualified Linux T9 performance run.
Keep the round-2 10,000-index-vector/300-held-out-query exact-cosine oracle
and four predeclared HNSW tuples. Add random synthetic 1,024-dimensional
vectors with the same deterministic seed generator used for 1,536 dimensions.
The two synthetic dimensions isolate dimension under this generator; the
Goal 12 condition still differs in distribution and source material.

Report recall@10 and query-bootstrap 95% intervals. For each tuple, measure
process RSS immediately before and after building the index in a **fresh
process**. The baseline is taken after the input vectors and exact oracle are
loaded. Process isolation prevents retained allocator pages from the prior
tuple contaminating the next RSS delta. Report signed RSS delta and both
absolute readings; RSS is not exclusive index memory and is not a peak.
Keep the USearch `memory_usage()` field only as a separately labelled API
value, not an index-memory claim. Do not report query latency or QPS or
change production settings.

Alternatives rejected: subtracting sequential builds' RSS in one process
(allocator retention confounds later settings), treating the reserved
USearch API value as real resident memory, and changing HNSW settings after
the round-2 recall values were seen. The new dimension control is diagnostic
only; it does not change the pre-registered W3 retrieval protocol.
