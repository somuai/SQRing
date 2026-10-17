# Professor demo: evidence-first storyboard (draft)

Target: 4–5 minutes. The rendered 46-second `out/sqring-before-after-preview.mp4`
is a reconstructed visual proof-of-concept, **not** the final evidence.
Record real Codex 0.147.0 footage using
[`RECORDING-RUNBOOK.md`](RECORDING-RUNBOOK.md) and preserve the raw logs.
Record matched BEFORE and AFTER takes separately with macOS screen recording
and `script -q`, then place their **real footage** side-by-side. Remotion adds
only layout, cropping, captions, evidence-tier labels, and
ledger-derived numbers. It must not draw substitute terminal responses.
Review every take for account UI, tokens, personal paths, and private memory.

| Time | Picture | Narration and evidence rule |
|---|---|---|
| 0:00–0:25 | Title and diagram `docs/report/figures/architecture.mmd`. | “The same MCP client task takes two paths: direct to an upstream server, or through SQRing.” Describe SQRing as a gateway and native memory substrate, not a replacement for Mem0/Zep retrieval intelligence. |
| 0:25–1:35 | Two matched real Codex recordings laid out side-by-side: left direct, right gateway. Run the same S1 memory-record prompt, exit both clients, restart, then the same retrieval prompt. | Show only actual tool responses from the recorded Codex take. If using `demo/scripted-scenarios-2026-10-15.json`, burn in “SCRIPTED MCP CLIENT — NOT LIVE CODEX” for the whole scene. The current short preview uses that scripted tier and is not final footage. |
| 1:35–2:20 | Same split screen, two calls to the fixture's explicitly cacheable tool. Overlay gateway audit lines and upstream-call counts from an approved capture. | “Caching is opt-in. In the recorded local Codex sessions, the gateway audit shows one upstream call and five hits over six calls. The cache remained warm across sessions; this is not a controlled speed or token comparison.” [Ledger: provisional live Codex S3/S4 row.] |
| 2:20–3:05 | Changed-tool mock fixture, direct versus gateway catalogs. Show unchanged `stable` still callable. | “The fixture changed a tool's description or annotations between discovery calls. SQRing quarantined that tool in this local test; this is a scoped integrity control, not proof against all prompt injection.” [Ledger: provisional live Codex S3/S4 row.] |
| 3:05–3:45 | Architecture, Phase A preflight and retrieval figures generated from raw artifacts. | Use only rows that pass `scripts/check-report-claims.py`. State that the Mac preflight diagnostics were differently sampled, and hybrid retrieval did not clear the improvement bar. Do not imply HNSW geometric recall is answer quality. |
| 3:45–4:20 | Limits slide. | “The historical Redis p99.9 condition favored the Tokio/epoll client; Dragonfly repeated results were unstable. T9 and registered Linux gateway-overhead measurements remain pending without a qualified host. We make no io_uring speed claim.” |
| 4:20–4:45 | Install/publish plan and QR/link to repo, only after approval. | Do not say the package is published until crates.io and registry entries are live. |

## Reproducible terminal shots

The recording runbook's actual commands are the source of truth. It uses
`codex -p sqring-before` / `codex -p sqring-after` in identical 100×40
Terminal windows with matched prompts. The before profile points directly to the
Everything fixture; the after profile points to SQRing wrapping that fixture.
Keep native state stable across the restart; clear it only *before* a new
controlled take, and do not splice different takes together.

Use macOS `Shift-Command-5` for real screen captures and `script -q` for
raw terminal logs. Tmux, OBS, and VHS are optional, not prerequisites. The
current Remotion reconstruction is acceptable only as a clearly labelled
preview or scripted fallback.
Neither output is a statistical benchmark. Preserve the recording source,
exact source SHA, client/fixture versions, redaction log, and SHA-256 alongside
the final video. A reviewer must inspect both footage and raw captures before
they are committed or shown publicly.

## Release gate

1. Review redacted captures manually, then commit the approved source artifacts.
2. Re-run the data exporter and claims checker from that exact commit.
3. Record literal live Codex S1/S3/S4 before/after scenes; where a live scene
   fails, use a permanently scripted-labelled fallback rather than implying
   a live-agent result.
4. Re-render the final video from committed data, inspect opening/middle/end
   frames and audio, and record its SHA-256.
5. Do not publish the video until final standard and dedicated Linux CI both
   pass on the submitted source SHA, or disclose their exact failure in the
   submission instead of calling the project fully verified.
