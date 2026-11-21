# Cached model candidate for the selection pilot

The [typed-selection pilot](../benchmarks/code-mode-selection-tuning-2026-11-21.md)
passed C/D but missed on both ordinary arms after they read the correct
pages. Test the cached `qwen3-vl:8b-instruct` artifact on the **same** tuning
bank with the same budgets, order and four arms. Unlike the earlier
prompt tuning runs, this holds the bank fixed and changes the model.
This is tuning only: no holdout, adoption decision, or claim about the
model's quality before it completes. Keep all outcomes and the 32/32 bar.

Require the precise local artifact identity from the release controller's
loopback `/api/tags` response before creating a source store or generating
anything. Reject duplicates, remote entries and drift in the named digest.
The offline verifier also rejects receipts claiming this model without the
same pin. A digest match does not attest inference or disable cloud by
itself; use the existing cloud-disabled local endpoint and Linux isolation
probe, not a pull or a remote provider. The local cached manifest SHA-256 is
`0533d74300e4f9bc367d675d4e64ffd073d50ff16a2b4096cc2e8a1cf8c96319`.

Do not start the VM and larger model together while the Mac system volume
is critically full. Logs on the SSD do not move macOS swap off the system
volume. Check system-volume space and memory pressure before running; use
at least 4 GiB of free system-volume headroom as a local safety floor, not a
benchmark criterion. Keep the runner, schedules and result labels unchanged
if the host is unsuitable; a non-run does not score the gate.

Once the host is ready, use the existing [isolated run procedure](code-mode-authored-tuning.md)
with `--profile authored-selection --model qwen3-vl:8b-instruct`. Do not
change the selection-bank manifest or substitute another model under this name.
