# Deadline revision and win-plan scope

User revision received 2026-10-14 IST. Freeze Oct 20 23:59 IST; submit Oct 29
(time unspecified). After freeze, measurements/recording/writing only.

W1: pre-register before any new win-plan measurement. Record hypotheses, metrics,
fixed workloads/baselines/thresholds, kill criteria and dated amendments. The
earlier standalone win-plan text was not provided in full; do not fabricate its
missing thresholds. docs/preregistration.md defines this revised plan explicitly.

W2: one direct-versus-gateway overhead workload and profiling fixes. No required
competitor suite; skip a competitor not installable within one hour. Preserve
all historical negative and variance observations.

W3: minimal hybrid BM25 plus vector rank fusion; compare Recall@k/NDCG with BM25
and dense baselines. Keep generator/judge fixed when reporting answer metrics;
no comparison of the local Goal 12 scores with published GPT-4o-judged results.
No reranker, broad memory-intelligence expansion or directory submissions.

W4: Linux platform and forced driver recorded, reproducible commands/raw data,
one-hour persistent soak. io_uring claims require actual Linux evidence.

W5/G: written readiness/release roadmap only. Do not execute launch checks,
publish, submit directories or sign a release from this plan. The user
separately authorized the S0 branch push and preregistration tag.

S1: skip binary snapshot v2 and background ANN recovery; retain measurements,
set conservative defaults and prove snapshot/replay at the configured cap.
C1: only compatibility actually needed by installed Codex/OpenCode versions.
S0 and S2 are authorized for Oct 14; the two reviewed commits, tag and branch
push are explicitly authorized by the user.
