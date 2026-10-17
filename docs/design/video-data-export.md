# Video data export (Goal 14 draft, 2026-10-16)

The video must not contain manually copied performance or quality numbers.
`scripts/export-video-data.py` will read only compact repository artifacts,
verify that their claim anchors exist in `docs/claims-ledger.md`, and emit a
small JSON file for a Remotion project. Each value carries a source path and
SHA-256. Missing sources or ledger anchors fail the export. Uncommitted raw
sources remain labelled provisional, and no T9 timing is exported while T9
is pending. The exporter does not read or redistribute licensed Goal 12 rows.

Alternative: type figures into React components. Rejected because those
copies can silently diverge from reviewed artifacts. Alternative: parse the
ledger's Markdown prose for values. Rejected because it mixes caveats and
units; compact JSON artifacts are the numerical authority, while the ledger
provides the claim and qualification anchor.
