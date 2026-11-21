# Local four-route tuning pilot

The [full evaluation](../benchmarks/code-mode-evaluation.md) needs a provider
runner and qualified host. First exercise the run-recording contract on
frozen tuning data only. Use fixed direct MCP, fixed SQRing, reviewed JS
projection through SQRing, and a declarative projection through SQRing.
The declarative arm uses a static equality predicate and field list, not
arbitrary code evaluation. Every arm fetches the same pages; the guest has
no tool bindings. This contrasts local implementations, not model-facing
turns or whole-agent cost.

Randomize arms within blocks and start fresh fixture and gateway processes
for every attempt. Use one monotonic wall clock around session initialization,
work and shutdown, after corpus materialization. Keep failure rows and record
the independent upstream receipt count and route audit status. Missing
provider tokens, cost and model turns remain null. Do not touch the holdout
or choose final adoption thresholds from these host-only observations.

## Verified rehearsal

The [macOS arm64 tuning receipt](../benchmarks/code-mode-runtime-tuning-2026-11-20.jsonl)
verified 128/128 terminal answers across 32 matched four-arm blocks. Each
arm attempted precisely 124 pages; all gateway arms matched the gateway audit.
Receipt SHA-256: `705bbdd5f3c144644fa51a5e05474fdb4e693999f7e704129459052a726f2228`.
Measured wall-time records are local instrumentation checks; no Linux or
model-performance conclusion follows. The record retains synthetic answers
and page numbers only, never page payloads.
