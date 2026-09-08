# Goal 12 — retrieval-quality baseline

## Decision

Goal 12 will measure SQRing's existing native vector retrieval using the
official **LongMemEval-S cleaned** release and the official **LoCoMo** release.
The evaluation will run entirely from locally hosted, open-weight Qwen models:

- The official `Qwen/Qwen3-Embedding-0.6B-GGUF` Q8_0 release supplies the
  record and query vectors. It is used
  directly with SQRing's existing `MemoryStore::record` and
  `MemoryStore::retrieve` API; no reranker, graph, fact extractor,
  deduplicator, or consolidation stage is introduced.
- A quantized `Qwen/Qwen3-8B` instruction model answers from the retrieved
  records and separately judges the answer at temperature zero. It is served
  through a local OpenAI-compatible endpoint, so the harness does not require
  an OpenAI API key or send benchmark content to a third party.

The model names, immutable model revisions, quantization files, file hashes,
stable llama.cpp version, prompt hashes, pinned evaluator revision, retrieval
cutoffs, hardware, generation settings, and every raw per-question output will
be recorded with the final result. A required manifest beside the checkpoint
files binds those values plus vector dimension and protocol version to the run.
Resume fails closed if the manifest is absent or differs, so caches or question
rows from two models, runtimes, hardware profiles, or protocols cannot be mixed
silently. The
external SSD root is passed explicitly as a command-line argument; dataset downloads, model weights,
embedding cache, and raw outputs are never committed to the repository.

## Scope and honest comparison

SQRing is evaluated as a minimal infrastructure-layer memory store. It indexes
raw chronological turns/pairs, retrieves one native semantic ranking, and gives
that ranking to a reader. It has **no fact extraction, deduplication,
consolidation, temporal invalidation, entity graph, or cross-encoder
reranking**. Therefore these results describe where a minimal native-memory
implementation lands; they are not a competitive claim against Mem0, Zep,
Graphiti, Letta, or Redis Agent Memory Server.

The dataset coverage matches the public benchmark releases. LoCoMo ingestion,
answering, and judging are aligned to the Apache-2.0-licensed
`mem0ai/memory-benchmarks` protocol at revision
`4b61c5d31b9c668a12b4f5e78064248a02c82d2b`: one released turn per raw memory,
the released image query/caption text, top-200 memories sorted chronologically,
the same answer and no-evidence judge prompts, and category-3 gold-answer
preprocessing. The answerer and judge are local Qwen3-8B rather than the
proprietary models behind vendor headline rows, and SQRing indexes raw turns
instead of Mem0's extracted memories. Qwen3-8B was selected because this student
project has no OpenAI API balance and the OpenAI Researcher Access Program is
not available to the team in India. The resulting answer-quality scores are a
**within-project baseline only**: they are not directly comparable to published
GPT-4, GPT-4o, or supported 70B-judge rows, and they are not a controlled claim
that score differences are caused by the memory layer alone. The results table
names the exact pinned prompt, judge model, self-judging limitation, and system
deltas beside every score.

## Official releases and license decision

- **LongMemEval:** use
  [`xiaowu0162/longmemeval-cleaned`](https://huggingface.co/datasets/xiaowu0162/longmemeval-cleaned)
  revision `98d7416c24c778c2fee6e6f3006e7a073259d48f`, file
  `longmemeval_s_cleaned.json` (SHA-256
  `d6f21ea9d60a0d56f34a05b609c79c88a451d2ae03597821ea3d5a9678c3a442`).
  The official [LongMemEval repository](https://github.com/xiaowu0162/LongMemEval)
  identifies this as the current official release; the dataset card declares
  MIT. The benchmark has 500 questions, including 30 abstentions. This is the
  cleaned LongMemEval-S variant used by current public memory benchmarks;
  LongMemEval-M is a different scale variant over the same question set and is
  not pooled into this score.
- **LoCoMo:** use
  [`snap-research/locomo`](https://github.com/snap-research/locomo) revision
  `3eb6f2c585f5e1699204e3c3bdf7adc5c28cb376`, file
  `data/locomo10.json` (SHA-256
  `79fa87e90f04081343b8c8debecb80a9a6842b76a7aa537dc9fdf651ea698ff4`).
  It contains all 10 conversations and 1,986 QA items. Its `CC BY-NC 4.0`
  license permits this non-commercial student research run with attribution;
  it does not grant commercial product or marketing reuse. The dataset itself
  is not redistributed or committed here.

This licensing decision permits the planned non-commercial baseline only. Any
commercial use of the LoCoMo data or results derived for product marketing
requires separate permission from the licensor.

## Protocol

1. Each LongMemEval-S question receives an isolated agent/memory store, as in
   the public retrieval protocol. Timestamped user/assistant session pairs are
   appended chronologically. Each LoCoMo conversation receives its own isolated
   agent; all 5,882 released turn rows are appended chronologically. For the
   1,226 turns carrying `query` and/or `blip_caption`, the released textual
   annotation is appended using the pinned Mem0 protocol's exact photo-tag
   forms; no image model is run and no released annotation is discarded.
2. Every stored unit and question is embedded locally. SQRing retrieves once at
   `k=200`. LongMemEval pair-chunks are mapped to their session ID and duplicate
   session IDs are removed by first rank before the same session ranking is
   sliced at the official LongMemEval
   cutoffs `k=1`, `3`, `5`, `10`, `30`, and `50`, plus the reader cutoff
   `k=20` and diagnostic cutoff `k=200`. Per-agent capacity is set
   above the corpus size so retention never removes benchmark history. Records
   use the raw timestamped text. Queries use Qwen's documented instruction
   form with the fixed task: “Given a question about an agent's past
   interactions, retrieve memory records that contain evidence needed to
   answer it.” Endpoint requests contain at most eight independent texts. This
   is a conservative starting batch bound, not a measured throughput optimum;
   retrieval quality is invariant to this transport batching choice.
   A complete token-count audit with Qwen's official tokenizer (base-model
   revision `97b0c614be4d77ee51c0cef4e5f07c00f9eb65b3`, `tokenizer.json`
   SHA-256 `def76fb086971c7867b829c23a26261e38d9d74e02139253b38aeb9df8b4b50a`)
   found 10 of 124,345 LongMemEval units above 8,192 tokens. The shortest of
   those units is 14,372 characters, while every unit below 14,000 characters
   is at most 5,467 tokens. Normal inputs therefore use Metal with physical
   batch 8,192; the 63 units at or above 14,000 characters use the CPU backend
   with physical batch 8,192. Both paths load the exact same verified Q8_0 weight
   file. The split is recorded in the run manifest and does not truncate,
   summarize, split, or otherwise change any benchmark text.
   The measured 18,920-token maximum completed on the CPU path in 853.440
   seconds, so model requests use a 1,800-second bound. The reproducible
   672-token cross-backend check took 0.288 seconds on Metal and 2.911 seconds
   on CPU; its two normalized vectors had cosine similarity
   `0.999525838452`. Backend arithmetic is therefore not claimed to be bit
   identical, and this measured difference is disclosed with the final row.
3. The reader receives only selected raw records plus timestamp and question.
   LongMemEval answer quality uses the first 20 pair-chunks from the single
   ranking. LoCoMo follows the pinned Mem0 protocol: first select the top 200 by
   similarity, then sort those selected turns chronologically and use its exact
   answer prompt and latest-session reference date. A deterministic
   60,000-character ceiling bounds input size. Before every answer, the harness
   calls the same local model server's `/tokenize` endpoint and rejects the row
   unless prompt tokens plus the declared output budget and a 256-token chat
   template reserve fit the 32,768-token context; every measured prompt-token
   count is retained in `answers.jsonl`. It produces one answer and does not
   invoke tools or a second retrieval loop.
   The local Qwen judge then evaluates it at temperature zero. LongMemEval
   answer labels use the official evaluator's category-specific rules,
   including its temporal off-by-one allowance, updated-answer rule,
   preference-rubric rule, and separate abstention instruction. The local Qwen
   model replaces the official supported proprietary/70B judge, and the same
   Qwen checkpoint answers and judges, so self-judging bias is an explicit
   limitation and the score is not directly comparable to proprietary-judge
   literature. LoCoMo uses the pinned Mem0 binary judge prompt without optional
   gold evidence, preprocesses category-3 gold at the first semicolon, and also
   reports deterministic normalized exact-match and token-F1; categories 1–4
   and category-5 abstention are kept separate.
4. The harness emits checkpointed JSONL after embedding, retrieval, answering,
   and judging, then atomically publishes an aggregate JSON artifact. Each model command is
   also given the local weight path and verifies its SHA-256 before making a
   request. Resuming never repeats a completed model request silently and
   never accepts a checkpoint with different provenance. An unterminated final
   JSONL row is truncated back to the last newline on resume; malformed
   newline-terminated rows still fail closed. Retrieval emits its local
   completion signal only after session-level rescoring and atomic manifest
   finalization.

For LongMemEval, report all 500 answer-quality questions, including
abstentions; also report official retrieval-location metrics over the 470
non-abstention questions. For LoCoMo, process all 1,986 questions and report:

- categories 1–4: 1,540 questions, the denominator used by published
  Mem0/Zep-style QA rows;
- category 5: 446 adversarial/unanswerable questions, separately; and
- all categories: 1,986 questions, explicitly labelled non-vendor-comparable.

## Alternatives rejected

- **OpenAI reader/judge:** cannot run because this student project has no API
  balance. The OpenAI Researcher Access Program is not available to this team
  in India. Replacing it with a local model is disclosed in every result rather
  than hidden behind a vendor comparison.
- **Kimi K2 or GLM-4.5 locally:** rejected for this workstation. Kimi K2 has
  one trillion total parameters, and GLM-4.5's own guidance requires multiple
  H100 GPUs. Neither is a reproducible local baseline on the 24 GB Apple M4
  Pro host.
- **Qwen3-Embedding-4B for the complete run:** measured locally before the
  final run. It completed all 1,986 LoCoMo retrievals and cached 7,968 unique
  texts, but sustained only about 0.55 texts/second on this 24 GB M4 Pro. At
  that measured rate the remaining LongMemEval embeddings alone would take
  roughly 63 hours. Those completed LoCoMo artifacts are retained on the
  external SSD as feasibility evidence, but are not mixed into the final
  full-release result. The final run uses Qwen's own official 0.6B Q8_0 GGUF
  from the same embedding family, revision
  `370f27d7550e0def9b39c1f16d3fbaa13aa67728`, file SHA-256
  `06507c7b42688469c4e7298b0a1e16deff06caf291cf0a5b278c308249c3e439`.
- **One Metal microbatch setting for every input:** rejected after the full
  release crossed from LoCoMo into LongMemEval. With llama.cpp build
  `8950 (4414c04b9)`, Qwen's hybrid Gated Delta Net path closed the server
  process whenever one prompt crossed a physical-microbatch boundary: the
  same 672-token record failed reproducibly with `ubatch=512` and succeeded
  with `ubatch=2048`. A 32,768-token physical batch reserved about 23 GiB of
  CPU compute buffer and did not complete the measured 18,920-token maximum
  within five minutes, so it is not a viable universal workaround on this
  24 GB host. The measured GPU/CPU routing above retains full text and one
  model while avoiding both failure modes.
- **A reranker, fact extractor, graph, or summarizer:** rejected because they
  would change the native embedding-retrieval system being measured and obscure
  SQRing's intended infrastructure-layer baseline.
- **The initial text-only LoCoMo draft protocol:** rejected during evidence
  review before answering began. It omitted released image query/caption text,
  used top-20 relevance order, omitted the latest-session reference date, and
  used an unpinned custom judge. Its checkpoint remains on the external SSD as
  superseded diagnostic evidence and contributes no row to the final result.
  The final `sqring-goal12-v3` run regenerates every LoCoMo ranking under the
  pinned Mem0 revision named above.
- **Counting every relevant LongMemEval pair-chunk in DCG:** rejected after an
  audit found 121 draft nDCG values above 1.0 (maximum
  `3.3046663059874146`). The bug credited repeated chunks from one evidence
  session while ideal DCG credited the session once. The final scorer credits
  each evidence session once, a direct regression test bounds nDCG at 1.0, and
  all retained rankings are deterministically rescored before completion.
- **A subset or synthetic replacement:** rejected. The full official releases
  and their exact denominators are required.

## Verification plan

- Parser/example tests cover the official schemas, chronological ingestion,
  LoCoMo multimodal annotations, and category accounting using small
  non-official fixtures. Property tests bound retrieval scores and content
  hashes. Direct regression tests cover duplicate-session nDCG, strict
  hardware/runtime provenance, unique result IDs, and torn-final-row resume.
- A local smoke run verifies the embeddings are finite, the model endpoint is
  local, retrieval never evicts benchmark history, and all result files are
  reproducible from their recorded inputs.
- The final full run verifies exactly 500 LongMemEval answers and 1,986 LoCoMo
  answers before reporting any score. The committed protocol table links the
  immutable result artifact and states any low score exactly as measured.
- Existing workspace build, tests, clippy, formatting, and the pre-existing
  coverage gate remain required before the goal is complete.

## Execution tuning note (measured, without changing the protocol)

To reduce external-volume stalls without changing any evaluation input or
scoring rule, the immutable datasets and both Qwen model files were copied to
the internal SSD and verified against the manifest SHA-256 values. The v3
results directory remains the canonical checkpoint location. On one official
15,446-character LongMemEval record, the same Qwen3-Embedding-0.6B model
returned identical 1,024-dimensional vectors (cosine `1.000000000000`, maximum
absolute difference `0`) with CPU `ubatch=4096` and `ubatch=8192`. The measured
request times were 56.450 s versus 49.049 s on the first request and 6.314 s
versus 1.035 s after warm-up. These are a tuning fixture, not a claim about
full-run throughput; the complete official datasets, model revisions, prompt
hashes, limits, and scoring remain unchanged.

The retained v3 checkpoint spans this measured execution-only change: rows
created before the tuning check used CPU `ubatch=4096`, while the resumed tail
used `ubatch=8192`. The run manifest records the final setting. This is not
presented as full-corpus bit-equivalence; the evidence is the single official
15,446-character fixture above, on which all 1,024 vector components were
identical. The mixed execution setting is therefore disclosed with the final
result rather than hidden as if the entire cache had been generated in one
process configuration.

## Final full-release result

The `sqring-goal12-v3` run completed all 500 LongMemEval-S cleaned questions
and all 1,986 LoCoMo questions. It produced 2,486 retrieval rows, 2,486
answers, and 2,486 judgements with zero error rows. The exact measured scores,
retrieval cutoffs, provenance hashes, and limitations are in the committed
[`docs/benchmarks/goal12-v3-summary.json`](../benchmarks/goal12-v3-summary.json)
and in the Goal 12 section of `docs/benchmark-protocol.md`; raw JSONL remains
on the external SSD and is not committed.

The answer-quality results are LongMemEval all: exact match `0.086000`, token
F1 `0.191367`, local-judge accuracy `0.606000`; LoCoMo categories 1–4: exact
match `0.051299`, token F1 `0.285297`, local-judge accuracy `0.910390`; LoCoMo
category 5: exact match `0.000000`, token F1 `0.000299`, local-judge accuracy
`0.883408`; and LoCoMo all categories: exact match `0.039778`, token F1
`0.221294`, local-judge accuracy `0.904330`. These are within-project scores,
not comparisons to published GPT-4/GPT-4o-judged rows: the answerer and judge
were local Qwen3-8B at temperature zero. SQRing has no fact extraction,
deduplication, consolidation, temporal invalidation, entity graph, or
cross-encoder reranking layer, so the results describe a minimal
infrastructure-layer implementation rather than a competitive claim against
Mem0, Zep, Graphiti, Letta, or Redis Agent Memory Server.
