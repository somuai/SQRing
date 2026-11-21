# Bounded fixture-session transport

Keep this transport local and fixture-only. One session owns a dedicated stdio
process group, a reviewed tool catalog and at most one in-flight request.
An optional caller-owned cancellation event is polled on nonblocking pipe
reads and writes. One monotonic deadline covers negotiation, discovery and
all tool calls; the JS worker shares the budget when run through the adapter.
Cancellation or timeout closes the connection without replay and aborts its
process group. Admission is fail-fast with no unbounded queue; callers hold
the lease until process cleanup completes.

Record a parent-side terminal receipt for each attempted dispatch. Interrupted
calls report an **unknown** upstream outcome, never a successful completion or
proof of a gateway audit record. Existing gateway stderr is separately captured
under a byte limit; it can legitimately lack the interrupted call if the process
dies before emitting its audit. Bound aggregate request framing, response bytes,
diagnostics, call count and concurrent sessions. This is not an OS sandbox,
tenant isolation, or a production process supervisor.

Alternatives: leave the existing benchmark client unchanged because it uses a
per-RPC timeout and blocking writes; it is still useful as the independent
functional oracle. Do not multiplex on one gateway process for this milestone:
aborting one workflow must not kill another's subprocess.
