# Frozen workload replay over MCP

The replay connects the frozen corpus to a fresh synthetic MCP upstream per
case. The fixture, not the controller, records each one-based page attempt.
All routes see the same page tool and use sequential reads with no cache or
retry. A typed page failure discards prior partial output. The broker checks
exact schemas, page order, maximum calls and byte limits. The JS guest projects
one bounded page at a time, cannot select upstream tools or issue I/O, and
does not change the four-arm benchmark protocol.

Replay direct transport and the real gateway using fixed Python composition,
plus a reviewed JS projection through the gateway. Compare against the
independent oracle and check gateway audit dispositions. This is a
correctness rehearsal of the plumbing for the later study, not an agent
benchmark or evidence of savings. It emits scores and identifiers only.
Prior-art and benchmark motivation are in [the existing design](code-mode.md).
