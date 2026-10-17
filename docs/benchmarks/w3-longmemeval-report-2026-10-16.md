# W3 committed-evaluator rerun — 2026-10-16

Status: measured locally on macOS; compact artifact and this note remain
uncommitted pending review. This is session-retrieval quality, not answer
accuracy, agent speed, ANN QPS, or a Linux `io_uring` performance result.

Evaluator source commit: `4de77fd9b1c381fa273f82e9e831cc0b70cde7ca`.
The evaluator verified its own path was tracked and clean against HEAD before
running; the compact artifact has `source_uncommitted=false`. The protocol
is the already-committed `docs/preregistration.md`, SHA-256
`e2c9bf64f002fd535aacbc5b908f0fb7f79f8dcc3d89164858b8243726db1c2c`.
The evaluator source SHA-256 is
`11f91c2670e69075fa355f3ae8b5f945d5b22fec2cab6943d4d31f0a6945cafb`.

All 500 cases were processed: 470 answerable, 30 unanswerable reported
separately. Answerable haystacks had 38–62 candidate sessions (median 47),
22,407 candidate sessions in aggregate. Explicit one-shard caps were one
agent, 1,000 records, 1 GiB accounted bytes, and 1,000 per-agent retention;
zero rejections and zero evictions were reported.

At k=20, with 10,000 paired-question bootstrap resamples (seed 20261014):

| Method | Relevant-session recall | nDCG |
| --- | ---: | ---: |
| Exact dense | 0.98759 [0.97872, 0.99468] | 0.92372 [0.90686, 0.93966] |
| BM25 | 0.96152 [0.94645, 0.97493] | 0.85558 [0.83299, 0.87716] |
| RRF hybrid | 0.99379 [0.98830, 0.99805] | 0.91948 [0.90316, 0.93475] |

The registered k=20 hybrid non-inferiority gate passes on both recall and
nDCG. The hybrid-minus-dense nDCG difference is -0.00424 with paired 95% CI
[-0.01699, 0.00833]; the preregistered hybrid improvement claim fails.
The k=5 and k=10 metrics, Recall Any/All, and all paired differences are in
the [compact JSON](w3-longmemeval-macos-2026-10-16.json). No tuning followed
label inspection. The 30 unanswerable cases are not counted as successes.

Raw per-question JSONL remains off Git at
`/Volumes/T7 Shield/SQRing-goal12/w3-2026-10-16-committed-4de77fd-raw/per-question.jsonl`.
Its verified SHA-256 is
`841fa2e073d5b3852579a74c2bc025fac3dc8091df8237a1f35f8e13d98b4925`.
The Goal 12 dataset/cache/manifest hashes are in the compact artifact.
Reproduction command (requires the licensed external dataset and mounted SSD):

```sh
cargo test --locked -p sqring-bench --bin w3-longmemeval-retrieval
cargo run --locked --release -p sqring-bench --bin w3-longmemeval-retrieval -- \
  '/Volumes/T7 Shield/SQRing-goal12/datasets/longmemeval/longmemeval_s_cleaned.json' \
  '/Volumes/T7 Shield/SQRing-goal12/results/qwen3-embedding-0.6b-v3/embedding-cache.jsonl' \
  '/Volumes/T7 Shield/SQRing-goal12/results/qwen3-embedding-0.6b-v3/run-manifest.json' \
  '/Volumes/T7 Shield/SQRing-goal12/w3-2026-10-16-committed-4de77fd-raw' \
  docs/benchmarks/w3-longmemeval-macos-2026-10-16.json
```

The raw directory must be empty for reruns; use a new directory rather than
overwriting this evidence. The output is macOS/aarch64/Apple M4 Pro and does
not establish Linux performance. Exact source and protocol hashes are part
of the compact artifact.
