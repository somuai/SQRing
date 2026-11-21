# Model-authored Code Mode tuning — 2026-11-21 IST

**Outcome: advancement gate failed.** Keep ordinary MCP as the default
and the holdout sealed. This is variant 3 of the synthetic tuning set, a
single observed schedule, not a performance, token-saving or production
readiness comparison. Earlier profiles used different tuning variants and
procedures; the answer counts are not causal effects between profiles.

The controller, gateway and isolated QuickJS worker ran inside Ubuntu arm64
Lima on the T7. Ollama 0.33.3 ran on the Mac with cloud features disabled.
The authenticated local SSH connection exposed the inference server only on
guest loopback; there was no provider network binding inside the JavaScript
worker. The trusted probe denied all four host capabilities before any
inference. The cached `qwen2.5:3b-instruct` digest matched the earlier
pilot: `357c53fb659c5076de1d65ccb0b397446227b71a42be9d1603d46168015c9e4b`.
The gateway received the forced-legacy override; this run did not attest
each gateway PID or independently measure performance.

| Arm | Answered | Error | Invalid | Timeout |
|---|---:|---:|---:|---:|
| A — direct MCP | 4 | 1 | 2 | 1 |
| B — ordinary gateway | 5 | 1 | 1 | 1 |
| C — isolated model-authored projection | 0 | 8 | 0 | 0 |
| D — declarative projection | 6 | 0 | 2 | 0 |
| Total | 15 | 10 | 5 | 2 |

All eight C author calls produced stored source and reached the first page.
The eight author turns referenced two distinct programs: six used an
immediately invoked two-argument form inconsistent with the single-object
fixture interface, and two used an incomplete function expression despite
the provider reporting `stop`. Replaying the exact stored programs on their
respective first pages in the same Linux namespace rejected all eight.
The reviewed projection passed on all eight identical inputs in that same
sandbox. No program was repaired or resampled. The rejection does not
indicate a sandbox outage or prove that every model would fail the task.

The exact raw receipts and both private program files were copied to the SSD.
We verified them independently outside the guest without executing the
programs. No raw authored source is published here. The replay log was
collected with a temporary Ubuntu package profile that was removed at the
end; the VM and separate Ollama listener were stopped.

| Evidence file | SHA-256 |
|---|---|
| `authored.jsonl` | `1f01de38b9770de350ee48157a59cd8d92b42990734e15cf3b1abe5227fb0503` |
| `verification.json` | `800337f55500b2ce18c86889f5a5a0d72b00439a763f8b2f9497a518abf5b7db` |
| `sandbox-replay.log` | `f4d2c5989a33d5ab19c7a8f7ddb6da7474c2086f637373365f29b1506ff47f0d` |

The tested [runner](../../demo/code_mode/model_action_pilot.py) SHA-256 was
`533f98599ee0f0e3e2561e9e2137b2ecde008a34f0d258c794c108a4aa181965`.
Use the [authored tuning runbook](../design/code-mode-authored-tuning.md)
for exact profile and verifier commands. A subsequent tuning design would
need to address the generated-program interface and the baseline output
errors on disjoint cases before any preregistered comparison can proceed.
