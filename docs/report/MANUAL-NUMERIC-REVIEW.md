# Report numeric claims not yet checked against raw artifacts

The current `scripts/check-report-claims.py` resolves source tags and links,
and compares selected preflight, W3 k=20, and HNSW round-3 table cells to
local raw files. It does **not** validate every numerical claim or ensure the
raw files are committed. Review the following against the exact cited
artifact and source SHA before submission; record reviewer/date and any
correction in the claims ledger. This is a checklist, not a claim that the
numbers are false.

| Draft location | Exact numbers requiring independent check |
|---|---|
| §4 soak paragraph | `44e0812f` hosted-run first/last p99.9 **1.285/1.201 ms**, earlier **0.388/1.259 ms**, and the approximate **3.3×** first-window difference. The checker does not parse both soak JSON artifacts or assess cross-run comparability. |
| §4 local quality note | **95.66%** sqring-memory line coverage; compare with the saved local command output, not just the ledger row. |
| §6.2 recovery | ANN rebuild **16.981 s of 19.047 s**, approximately **89%**; earlier/later 10k **11.526/19.047 s** and 50k **49.306/78.344 s**. Raw traces and different fixtures/runs require manual reconciliation. |
| §6.3 checkpoint | JSON serialization **70.754%**, sync/close **24.048%**, same-shard read median **756.272 ms**, other-shard **40.5 µs**; these arise from separate measurements. |
| §7 gate table | W3 hybrid−dense Recall **+0.0062**, nDCG **−0.0042**, paired interval **[−0.0170,+0.0083]** and threshold arithmetic. The checker verifies table values of each method at k=20, not these differences, intervals, or gate logic. |
| §7.2 Goal 12 | **2,486** total rows, dataset split **500/1,986**, exact match **0.086/0.0398**; inspect the committed aggregate, hashes and local-judge qualification. |
| §7.3 W3 prose | **470/30** answerable/unanswerable, k=5/10/20 figures and bootstrap intervals in the linked W3 report. The checker currently checks only k=20 table Recall/nDCG. |
| §7.4 HNSW prose | Historical Goal 10 **0.855** recall, index tuple M=16/efC=256/efS=512, **10,000** vectors and **300** queries. The round-3 table cells are checked, but these prose/config/historical details are not. |
| §7.5 live demo | **Three** fresh sessions per arm, **two** S3 calls per session, **one** upstream success and **five** cache hits; S4 description/annotation results. The checker does not parse the event/audit JSONL or validate session independence. |
| §8 Goal 11 table | Historical and corrected Redis/Dragonfly p99.9 values **203.889/144.859**, **179.750/145.584**, **11,223.584/6,561.125**, **223.292/433.083**, **286.166/258.125 µs**. Confirm each condition, host and timing boundary against its own raw file; they are not one controlled series. |
| §10 and bibliography | The approved pitch is **not provided**, so no pitch-to-result comparison can be verified. External product statements and primary URLs require final manual re-check; vendor descriptions are not comparative measurements. |

The W3 compact JSON and HNSW round-3 summary are currently **untracked**.
Passing the checker against local files is not yet a committed-evidence gate.
