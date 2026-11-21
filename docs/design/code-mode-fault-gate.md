# Code Mode fixture fault gate

Run synthetic read-only stdio fixtures with the real gateway: a delayed search records acceptance before sleeping, then the controller cancels or allows its bounded deadline to expire. Verify admission denies a third lease while the two configured seats are occupied. Run a healthy search in the second seat; after abort, refill the first seat and run another healthy search. Verify process cleanup, a single upstream acceptance and no retry. Randomize fault selection from a fixed seed and publish counts and OS/driver only as correctness evidence, not performance.

Stop the session on abort rather than trying to reuse its byte stream: a later response cannot be trusted as the response for a new request. Process-tree destruction is deliberately not classified as an upstream terminal audit: a killed gateway may not flush a record. Count observed records separately and fail the audit qualification if any were missing. Hosted defaults, W2 and T9 are unchanged. Real tenant inputs are excluded. See [existing related-work discussion](goal-3.md) for engines, gateways, agent memory and MCP security.

## Separate cooperative cancellation from hard loss

The current gateway stdio loop waits on signals between requests, then awaits
`gateway.handle` without selecting on signals. A hard kill cannot execute
`PendingAudit::drop`. Do not extend a fixture's deadline until an upstream
timeout and claim that as cancellation. Do not change ordinary SIGTERM drain
semantics to make this test green.

For the next implementation, add a bounded cooperative cancellation path for
one in-flight read and make shutdown acknowledgement observable. Keep the
existing pending-response guard and interruption audit as the source of
truth. Record “upstream outcome unknown” unless completion was observed;
cancellation does not undo the remote action. The supervisor must use a hard
kill as a last resort after a fixed cleanup interval. For hard crashes, record
a durable broker dispatch receipt before sending and reconcile unresolved
receipts as unknown at restart. Do not fabricate a gateway record or replay
an unresolved request. Test these paths separately.

The first cooperative seam is process-scoped: an explicit
`--gateway-abort-on-signal` switch, accepted only for ephemeral uncached
stdio gateways. A supervisor sends SIGTERM to that one gateway process,
not the whole group, so it can drop the pending request and emit the
interruption record. The supervisor drains diagnostics for up to 500 ms
and then kills any remaining process group. This is not an MCP
`notifications/cancelled` implementation, does not share a gateway across
tenants, and leaves default signal handling unchanged.

## Broker crash ledger

For the local POSIX fixture broker, use one exclusive advisory lock per
journal and SQLite with FULL synchronous mode. Commit an intent before a
validated call is handed to the transport, and a terminal observation
before returning a result. An intent means a dispatch was *possible*, not
that the upstream received it. On restart under the exclusive lock, mark
unresolved intents `restart_unknown` without contacting the gateway.
Keep only opaque local IDs, fixed tool names and dispositions. Stop
admitting at the configured row cap; use a new private directory for a
new experiment. This tests process loss on a local filesystem; it is not
a power-loss, multi-host or multi-tenant durability claim.
