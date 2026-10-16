# W3 LongMemEval session-retrieval baselines (2026-10-15)

The committed `docs/preregistration.md` governs this measurement. Use the
official Goal 12 v3 LongMemEval release and embedding cache, not generated
answers or a new model. Verify 500 questions, exactly 470 with relevant
sessions and 30 abstentions before evaluating. Keep all licensed text and
per-query results on the external SSD; commit only compact metrics and hashes.

Each question is evaluated against its own authoritative haystack sessions.
Each session can contain several Goal 12 memory units. Exact dense assigns a
session the **maximum** exact cosine score among its cached unit embeddings;
this makes the session ranking unique without changing the embedded inputs.
BM25 concatenates that session's unit texts in chronological order, tokenizes
both query and session by Unicode lowercase followed by whitespace splitting,
and uses fixed k1=1.2, b=0.75 and positive IDF
`ln(1 + (N - df + 0.5)/(df + 0.5))`. No stemming or answer features. Ties
break by session ID. RRF adds `1/(60+rank)` for each baseline's top 100
sessions, with rank starting at one; absent ranks contribute zero. Rank all
sessions once for scoring, with session ID ties.

For each answerable question and k=5/10/20, report recovered relevant-session
fraction (Recall), any/all indicators, and binary-relevance nDCG with ideal
DCG over `min(k, relevant_count)` positions. The 30 abstentions are reported
separately and never counted as retrieval successes. Retain per-query paired
scores and rankings on SSD. Use the registered 10,000-resample paired-query
bootstrap (seed 20261014) for confidence intervals and the registered k=20
gate. No parameter tuning after inspecting labels.

The harness constructs a one-shard native store per question with explicit
limits: one agent, 1,000 records, 1 GiB accounted bytes, and per-agent
retention 1,000. It fails on any write rejection, count mismatch or eviction;
the store validates that the fixed corpus fits the declared limits while the
three rankings use the same parsed texts/vectors. The per-shard quotas equal
the process caps because shard count is one. These are large *test fixtures*,
not recommended server defaults or a proof of bounded process RSS.

Alternatives rejected: scoring individual memory units instead of sessions
(would duplicate evidence sessions and break the stated metric), averaging
unit vectors (would create new embeddings outside Goal 12's cache), using
the historical top-200 retrieval checkpoint as a corpus (omits candidate
sessions), and using an ANN result as the dense baseline (confounds the
method comparison with approximation error).
