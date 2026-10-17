# Evidence-led before/after demo video

This demo positions SQRing beneath, not above, three adjacent categories:
[Dragonfly](https://www.dragonflydb.io/docs) as a fast in-memory engine;
[Kong's MCP gateway](https://developer.konghq.com/ai-gateway/mcp/) and
[IBM ContextForge](https://github.com/IBM/mcp-context-forge) as gateway prior
art; and [Redis Agent Memory Server](https://github.com/redis/agent-memory-server),
[Mem0](https://github.com/mem0ai/mem0), and
[Zep/Graphiti](https://github.com/getzep/graphiti) as agent-memory prior art.
None of their performance or retrieval claims is compared by this video.

## Decision (2026-10-17 recording revision)

The professor-facing BEFORE/AFTER scenes must use **literal screen/terminal
recordings** of Codex CLI 0.147.0 doing the same task: direct to the pinned
upstream fixture, then through SQRing. Preserve the raw screen files and
terminal/protocol logs with hashes. Remotion may crop/arrange the two recordings
and add captions, evidence-tier labels, and numbers exported from committed
ledger-backed artifacts; it must not recreate terminal text or tool responses.
The current reconstructed 46-second composition is a provisional design
preview only and cannot be submitted as a live-agent recording.

Attempt live Codex S1, S3, and S4 using matched prompts and the two checked
profiles. Existing S1 evidence is scripted MCP-level only; if live S1 does not
work, use its scripted footage only with a permanent on-screen “scripted MCP
client; not live Codex” label. S2's second client is likewise scripted until a
real OpenCode run is verified. S3/S4 Codex logs are local and provisional until
privacy review and commit. T9 and registered Linux W2 timing remain pending;
no latency or io_uring win enters narration.

## Alternatives

- Reconstructed terminal panels as final evidence: controlled layout, but
  could be mistaken for a literal client run. Rejected; retained only as a
  clearly labelled preview while footage is captured and privacy-reviewed.
- Raw full-desktop recording without framing: authentic, but can expose
  accounts and unrelated windows. Record an isolated terminal window or
  selected portion, retain untouched raw footage privately, then crop and review the released
  copy. Accepted with a per-capture privacy gate.
- Fully scripted marketing animation: visually simple but can imply measured
  speed or agent-level success that was not observed. Rejected.
- A REA-powered runtime feature: REA is a developer inspection tool, not a
  gateway requirement. Adding it to the product would enlarge trust and
  release scope without customer evidence. Rejected for this video.

## Acceptance

The recording runbook fixes terminal geometry and prompts; raw clips and logs
are hashed, and a human approves each redaction before staging. The exported
numbers resolve to committed artifacts and ledger rows. `npm run lint`, a
Studio visual check, and a full render inspection are required. The final
video visibly distinguishes live Codex from scripted segments and says Linux
performance remains unmeasured. `scripts/export-video-data.py
--require-committed` must succeed at the final source commit; a preview render
or a direct Remotion invocation does not satisfy this final-build gate. No
publish or push is implied.

### 2026-10-17 capture-tool choice

Use macOS built-in `Shift-Command-5` selected-portion screen recording and
macOS `script -q` for the raw terminal typescript. Record BEFORE and AFTER as
separate, identically framed Codex 0.147.0 takes; place those *real clips*
side-by-side later. This removes the unnecessary tmux/OBS dependency and
reduces the desktop area exposed in one take. The older tmux/OBS layout is an
optional operator variant, not the required path. S4 uses Codex `-c`
overrides pointing both arms to the same checked mock fixture; failure to
observe a changed catalog is a failed take, not evidence of a pass.
