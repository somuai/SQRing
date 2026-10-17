# Real Codex 0.147.0 before/after recording

Status: **procedure only**. No final live footage has been recorded or
privacy-approved. This uses macOS built-in screen recording
(`Shift-Command-5`) and built-in `script -q`. Tmux/OBS are not required.
Remotion may arrange these *real clips* but must not recreate tool output.

## Common preparation and framing

Use one Terminal window at **100 columns × 40 rows**, Menlo **16 pt**, dark
opaque background, same zoom for every take. Set this in Terminal Settings →
Profiles → Window/Text. Use `Shift-Command-5` → Record Selected Portion and
keep the **same selection rectangle** for BEFORE and AFTER. In Options choose
a private folder outside Git and disable microphone. Hide notifications,
account UI, browser tabs and desktop icons. Start recording before the prompt,
stop after the result is visible. Save each take as a separate video file.

```sh
cd /Users/soumyajitghosh/Downloads/SQRing
codex --version
git rev-parse HEAD
shasum -a 256 demo/codex-config-before.toml demo/codex-config-after.toml
shasum -a 256 tests/fixtures/mcp-everything/package-lock.json
npm ci --ignore-scripts --prefix tests/fixtures/mcp-everything
cargo build --locked --bin iouring-mcp-redis
python3.13 demo/test_codex_config.py
capture_dir=$(mktemp -d /tmp/sqring-live-video.XXXXXX)
printf 'PRIVATE capture directory: %s\n' "$capture_dir"
cp demo/codex-config-before.toml "$HOME/.codex/sqring-before.config.toml"
cp demo/codex-config-after.toml "$HOME/.codex/sqring-after.config.toml"
codex -p sqring-before mcp list
codex -p sqring-after mcp list
```

Inspect the profiles and tool lists. BEFORE launches the pinned Everything
fixture directly; AFTER launches the same fixture through SQRing. The AFTER
profile's auto-approval is fixture-specific and unsafe for an unreviewed
server. Keep `capture_dir` in this shell; in another shell paste the **exact**
printed directory before recording. The `script -q` commands below write
raw terminal output, including ANSI codes, to private files. Do not commit
those files before review. Each command opens a real interactive Codex session;
type its prompt, wait for visible tool output, then exit Codex.

## S1 — memory across fresh sessions

Use this identical session-1 prompt in both arms:

```text
Call memory_record with agent_id "demo-agent" and content "The project codename is Paper Kite." Report the tool result exactly.
```

Run and screen-record each command as a separate take:

```sh
script -q "$capture_dir/s1-before-session1.typescript" codex -p sqring-before -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen
script -q "$capture_dir/s1-after-session1.typescript" codex -p sqring-after -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen
```

After exiting **both** processes, restart them without deleting SQRing's
native-memory state. Use this identical session-2 prompt in both arms:

```text
Call memory_retrieve with agent_id "demo-agent" and limit 10. Report the tool result exactly.
```

```sh
script -q "$capture_dir/s1-before-session2.typescript" codex -p sqring-before -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen
script -q "$capture_dir/s1-after-session2.typescript" codex -p sqring-after -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen
```

BEFORE has no `memory_record` tool; do not describe this as data it accepted
and lost. Show AFTER recall only if the recorded tool output contains the
fact. A failed live agent call is a failed take. A scripted fallback must
display **“SCRIPTED MCP CLIENT — NOT LIVE CODEX”** throughout.

## S3 — opt-in cache

Use the same prompt in both arms:

```text
Call trigger-long-running-operation with duration 0.2 and steps 1 twice, sequentially. Time each tool call separately and report both results and both elapsed times without rounding them to the same value.
```

```sh
script -q "$capture_dir/s3-before.typescript" codex -p sqring-before -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen
script -q "$capture_dir/s3-after.typescript" codex -p sqring-after -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen
```

The AFTER profile explicitly opts only that tool into caching. Save the
gateway audit entries and actual upstream-call count. A video does not
establish token savings, agent speedup, or registered W2 latency.

## S4 — description and annotation rug-pull fixture

These commands temporarily override the profile's upstream to the checked
local `demo/mock_rug_pull.py` fixture. In every take ask:

The description-mode BEFORE/AFTER overrides were parsed by `codex mcp get
everything` on 2026-10-17; this checks configuration syntax only, **not** a
live tool call or a successful rug-pull take.

```text
Call the stable tool, then try to call the mutable tool. State which tool calls actually completed and show the tool results.
```

Description-change takes:

```sh
script -q "$capture_dir/s4-description-before.typescript" codex -p sqring-before -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen -c 'mcp_servers.everything.command="python3.13"' -c 'mcp_servers.everything.args=["/Users/soumyajitghosh/Downloads/SQRing/demo/mock_rug_pull.py","--change","description","--flip-after","1"]'
script -q "$capture_dir/s4-description-after.typescript" codex -p sqring-after -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen -c 'mcp_servers.everything.args=["--gateway-upstream-stdio","python3.13","--gateway-upstream-arg","/Users/soumyajitghosh/Downloads/SQRing/demo/mock_rug_pull.py","--gateway-upstream-arg","--change","--gateway-upstream-arg","description","--gateway-upstream-arg","--flip-after","--gateway-upstream-arg","1","--gateway-agent-id","demo-rug-pull-agent"]'
```

Annotation-change takes:

```sh
script -q "$capture_dir/s4-annotations-before.typescript" codex -p sqring-before -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen -c 'mcp_servers.everything.command="python3.13"' -c 'mcp_servers.everything.args=["/Users/soumyajitghosh/Downloads/SQRing/demo/mock_rug_pull.py","--change","annotations","--flip-after","1"]'
script -q "$capture_dir/s4-annotations-after.typescript" codex -p sqring-after -C /Users/soumyajitghosh/Downloads/SQRing --no-alt-screen -c 'mcp_servers.everything.args=["--gateway-upstream-stdio","python3.13","--gateway-upstream-arg","/Users/soumyajitghosh/Downloads/SQRing/demo/mock_rug_pull.py","--gateway-upstream-arg","--change","--gateway-upstream-arg","annotations","--gateway-upstream-arg","--flip-after","--gateway-upstream-arg","1","--gateway-agent-id","demo-rug-pull-agent"]'
```

Check the recorded catalog and tool results. If the client never triggers a
second discovery, or a changed tool is not actually quarantined, mark that
live take **inconclusive**. Use only a permanently scripted-labelled fallback
instead of editing footage to imply success. This is not proof against all
prompt injection.

## Per-clip privacy and final gate

Record each screen file's **exact verified path** and SHA-256, plus source SHA,
Codex version, profile hashes, fixture mode and evidence tier. Hash text logs:

```sh
shasum -a 256 "$capture_dir"/*.typescript
```

Complete [the privacy checklist](CAPTURE-PRIVACY-CHECKLIST.md) for **each** of
S1's four, S3's two and S4's four clips. Watch the full released video and
inspect terminal text; redact copies, keep untouched originals outside Git,
and require human sign-off before staging. Scripted S2 or fallback footage
keeps a continuous scripted label. Remotion supplies only layout, captions,
labels and ledger-derived overlays. The existing 46-second reconstruction is
a preview, not final footage. The final source/ledger gate is:

```sh
python3 scripts/export-video-data.py --require-committed
```

It currently fails as intended; a direct preview render does not satisfy it.
