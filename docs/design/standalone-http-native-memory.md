# Standalone HTTP native-memory routing repair

## Scope and decision

Standalone HTTP currently dispatches every tool to the Redis-oriented handler,
which returns `Unknown tool: memory_record`. Create one long-lived sharded store
before accepting standalone HTTP connections. Configured HTTP must use a clone
of the same facade already owned by startup, readiness, and shutdown, never a
second store. All six native tool schemas are appended to the existing Redis
tool list. Only those exact native names are intercepted; Redis and unknown-tool
behavior remains in the existing handler. Batch order and response-free
notifications stay in the transport dispatcher.

Keep the gateway crate and its tests unchanged. Add a server-local native tool
adapter, reusing the gateway's public schema function and matching its argument
and result contract. Contract tests will compare the two adapters. This limited
duplication avoids refactoring the demo gateway path during the repair. Moving
the gateway adapter to a common crate would be a larger change; constructing a
fake upstream to use Gateway in standalone mode would conflate two modes.

No new runtime, persistence format, routing algorithm, transaction behavior, or
automatic caching policy is introduced. Each call has one agent ID and uses
ShardedMemory's existing queue and owner runtime. Standalone stdio is unchanged.
The separate audit findings about backend health, session bounds, snapshot
republication, and benchmark methodology are not addressed by this repair.

## Verification

- Reproduce initialize -> memory_record -> retrieve over a real standalone HTTP
  socket, including later connections/sessions seeing the same store.
- Exercise all six tools, malformed arguments, batches/notifications, and tenant
  isolation; compare schemas/results with the unchanged gateway contract.
- Prove configured HTTP uses startup shards using configured retention and
  persistence recovery, not merely successful in-memory writes.
- Rerun the full unchanged Goal 3 live sweep after structural changes. Record
  actual counts and latency; adding six schemas changes tools/list payload size,
  so do not pretend the new sweep is payload-identical to historical numbers.
- Run workspace build/test/clippy/fmt, both buffer configurations, and unchanged
  gateway tests. Linux driver evidence requires CI, not macOS inference.

## Evidence

Verified on 2026-09-10 from a detached worktree containing commit `3cc95d0`
plus only this repair:

- The live standalone HTTP reproduction returned record ID `1` with
  `vector_indexed: true`; retrieval from a second MCP session returned the same
  record, and all six native tools completed through the sharded facade.
- Configured HTTP with one-record per-agent retention evicted the older record,
  shut down cleanly on `SIGTERM`, and returned byte-for-byte equal retrieval
  results after restart from the startup shard persistence directory.
- The Goal 3 live sweep completed with zero errors at every level:
  `10/10`, `100/100`, `1,000/1,000`, `2,000/2,000`, `4,000/4,000`, and
  `8,000/8,000`. The measured 8,000-client row was 1,641 ms elapsed,
  792.784 ms p50, 1,498.319 ms p95, and 1,560.251 ms p99 on this machine.
- `cargo build --locked --workspace --all-targets`, the full default and
  registered-buffer workspace test suites, `cargo clippy --locked --workspace
  --all-targets -- -D warnings`, and `cargo fmt --all -- --check` passed.
  The unchanged gateway suite passed all 15 unit, four real-upstream, and three
  CLI tests. The macOS legacy/kqueue persistence run passed all 50 predeclared
  `SIGKILL` trials without retries.
- The existing `sqring-memory` coverage gate passed at 98.72% line coverage
  (1,853/1,877 lines). Linux-only forced-io_uring, seccomp, Inspector, soak,
  benchmark, and container jobs remain subject to exact-commit CI rather than
  being inferred from the macOS run.

One first attempt to run the full suite immediately after a separate
15,110-connection sweep failed with macOS `EADDRNOTAVAIL`; the machine exposes
the 16,384-port range 49152-65535 and had not yet cleared the preceding sockets.
No retry or tolerance was added. After `TIME_WAIT` returned to its pre-sweep
level, the complete suite passed in one run.
