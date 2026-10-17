# Report figures (2026-10-16)

Generate figure values directly from benchmark artifacts, never from copied
table literals. The preflight figure combines the committed historical JSON
and committed post-fix diagnostic text; the recovery figure parses the
committed stage trace. The HNSW figure reads the round-3 compact JSON, which
is presently untracked and therefore produces a **provisional** figure only.
It must not be cited as a committed-source figure until the reviewed JSON and
source are committed and the generator is rerun. The architecture diagram is
source-only Mermaid, not a measured result.

Alternative: manually draw figures in a slide editor. Rejected because values
could drift from the ledger and are not reproducible. Alternative: omit plots.
Rejected because the preflight scaling and recovery composition are much
clearer visually than as prose, provided their different conditions stay
labelled.
