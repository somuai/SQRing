# Code Mode fault qualification: local receipt

macOS arm64 (Darwin 27.0.0), working tree based on `5b531dd`, with uncommitted fixture changes. Binary SHA-256: `10b29b30e17a40d681c83cb4a51bf07e72470fc57f0fc6205669747e81046e94`.

Command (Python environment with the fixture's pinned QuickJS dependency):

    python3 -B demo/code_mode/fault_gate.py --gateway /path/to/iouring-mcp-redis --trials 100 --seed 20261120 --require-gateway-audit

Observed: **45/45 cancellation and 55/55 timeout lifecycle cases passed; 0/100 interrupted calls had terminal gateway receipts. The strict command exited 1.** Each trial waited for synthetic upstream acceptance; demonstrated a bounded second slot, denied a third, and recovered capacity without retry. These were broker-local observations. Killing the gateway process cannot establish that the upstream action finished or was undone.

An earlier invocation lacked the pinned QuickJS module on the import path and exited on trial 1; it is a setup failure, not counted in the 100-case qualification run. No Linux or throughput claim. The proposed remediation is to separate cooperative cancellation from crash reconciliation; see [fault design](../design/code-mode-fault-gate.md).

## Cooperative retest

Same host and seed, with the opt-in cooperative gateway switch (selected by
the harness). Rebuilt binary SHA-256
`826cc17df1e4a867d24674b198c7236730ebcde6f2ecb7f994b8549cc37d4125`.
The same strict command exited 0: 45 cancellations and 55 timeouts passed
lifecycle checks, and **100/100** had exactly one gateway record explicitly
marked interrupted. The receipt describes a dropped pending operation, not
an observed upstream outcome. A smoke test with `--trials 6 --hard-stop`
had six lifecycle passes and zero interruption receipts, as expected.
Initial cooperative debugging also exposed a Darwin process-group EPERM
after clean exit; qualification used the corrected supervisor that requires
the explicit acknowledgement and zero exit status before accepting that case.

## Durable broker restart

Ran `ReceiptJournalTest.test_real_gateway_broker_loss_after_upstream_acceptance`
100 times on the same binary and host, with fresh directories and sessions.
**100/100 passed**: after the synthetic upstream recorded acceptance, the
test sent SIGKILL to the Python broker. A fresh journal opener saw precisely
one `restart_unknown` row and the upstream log contained precisely one read.
The test controller cleaned up the fixture process group separately. This
does not establish autonomous process cleanup after broker loss. No replay
or gateway completion is inferred. A separate test checks that the live
writer excludes restart recovery, committed receipts survive and repeated
reopening is idempotent. The focused suite passed 17 tests with the binary
supplied via `SQRING_FIXTURE_GATEWAY`.

The cooperative gate was rerun with durable terminal receipts required as
well as the gateway audit. It passed **100/100** (45 cancellations,
55 timeouts); the six-case hard-stop smoke preserved broker receipts and
correctly had no gateway interruption records.
