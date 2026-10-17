# SQRing before/after video — real-footage plan and provisional preview

The existing Remotion composition is a short split-screen **reconstruction**,
not footage of the Codex terminal. It is only a visual review cut. The final
professor-facing BEFORE/AFTER scenes must use literal Codex 0.147.0 screen
recordings made with built-in macOS screen recording and `script -q`, following
[RECORDING-RUNBOOK.md](RECORDING-RUNBOOK.md), with raw
terminal/protocol logs saved and each take checked using
[CAPTURE-PRIVACY-CHECKLIST.md](CAPTURE-PRIVACY-CHECKLIST.md). S1 currently has
scripted MCP evidence; S3/S4 have local live-Codex JSONL captures awaiting
human privacy review. Any scripted footage must say so continuously on screen.
No gateway latency, agent-speed, or io_uring advantage is claimed.

Refresh the data from compact artifacts and ledger anchors, then preview:

```sh
python3 scripts/export-video-data.py
cd video/remotion
npm ci
npm run lint
npm run dev
```

`video/data.json` carries source paths, SHA-256 hashes, and tracked/untracked
status. T9 and W2 Linux performance remain unmeasured. The rendered preview is
`video/out/sqring-before-after-preview.mp4`; regenerate it with:

```sh
cd video/remotion
npx remotion render MyComp ../out/sqring-before-after-preview.mp4 --codec h264
```

Before submission, record and review literal Codex clips and their raw logs;
keep unredacted originals outside Git and commit only approved release copies
and manifests. Commit their ledger-backed sources, then run
`python3 scripts/export-video-data.py --require-committed` and re-render from
that exact source commit. The strict export currently fails as intended
because several sources and the claims ledger are uncommitted. A direct
Remotion render of the reconstruction is **not** a final build.
