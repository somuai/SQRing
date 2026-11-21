# Frozen V1 tuning replay: correctness only

macOS arm64; frozen manifest SHA-256
`49f8b6f4a51291be820c15678a04770454041239dc644117aef8a08ad766d8de`.
Gateway binary SHA-256
`826cc17df1e4a867d24674b198c7236730ebcde6f2ecb7f994b8549cc37d4125`.
Invocation: `python3 -B demo/code_mode/paged_replay.py --gateway /path/to/iouring-mcp-redis --split tuning`
with the pinned fixture QuickJS dependency.

All 32 tuning cases passed on each of direct stdio with fixed code, real
gateway with fixed code, and real gateway with reviewed JS projection:
**96/96** oracle answers and independently observed page traces. The upstream
logged **372** total page attempts across those runs; the gateway logged
**248** matching upstream dispositions across its two routes, with no cache
hits. The injected final-page application error was successfully delivered
by MCP and scored as unavailable with no partial results or retries.

During development, the first wider replay stalled while handing a payload
larger than the pipe buffer to the JS worker. The corrected broker uses
bounded anonymous input for deadline-controlled workers. Seven executor
checks and 19 fixture/analysis tests passed. Holdout, Linux CI, runtime
performance and agent cost remain unmeasured.
