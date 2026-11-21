# Code Mode Linux driver qualification

Do not infer the driver from a feature flag or a host capability probe:
the gateway's fusion runtime can fall back. In the dedicated Linux
workflow require the existing restricted-ring policy test, then inspect
the live child gateway's Linux file descriptors after negotiation and
before each fault. A restricted-ring arm must hold a ring; a forced-legacy
arm must hold epoll but no ring and must set the existing legacy override. A denied or
unreadable descriptor check is an error, not evidence of fallback.

Use only local synthetic upstreams. Run the same 100-case seeded schedule
for both drivers with durable broker and strict gateway receipts, plus a
direct real-gateway broker-loss test. Archive only metadata alongside the
exact source revision, binary hash and host identity. This qualifies
fixture reliability, not performance, OS sandboxing or either W2/T9 gate.

The isolated workflow and the real gateway restart test also attest their
own gateway PID before dispatch. Do not reuse the fault loop's driver
receipt as evidence about another process. On the Linux fault lane, the
post-recovery composition check uses the namespace worker rather than the
local process-only worker; namespace failure fails the trial. This checks
the two capabilities together without broadening the claim to tenant
isolation. Keep local macOS smoke tests available without a Linux label.

## Ubuntu runner policy

Use the stock namespace probe first. Only a recognized Bubblewrap namespace
setup permission refusal (UID mapping or namespace loopback setup) on
Ubuntu 24.04 with AppArmor's user-namespace restriction enabled can select
the distro's optional `bwrap-userns-restrict` policy. Hash the
package and profile into the private qualification metadata, require the
capability-denying child profile to be in enforce mode, and run the same
probe again. Never replace an existing profile, set a global sysctl, or
retry an unrelated probe failure with looser policy. Use the unchanged
policy from Ubuntu's signed APT archive; see [the policy decision](code-mode-ubuntu-apparmor.md).
Load it in memory only for the fixture checks and verify removal and the
unchanged global setting before treating the step as green. Other runner
setups fail closed. Existing kernel, persistence and benchmark gates remain
separate and unchanged.

## Exact-candidate workflow routing

Keep the existing `codex/phase-a-recovery-checkpoint` trigger and add only
`codex/code-mode-candidate` for the isolated Code Mode integration line.
Standard CI already runs on pushes and pull requests. Running the dedicated
workflow on every branch would add unrelated Linux qualification work;
relying on a manual dispatch would allow the two run SHAs to diverge.
Verify both workflow `headSha` values against the candidate and require
every job to pass. A local snapshot check is not evidence of either hosted run.

The candidate needs the root Rust diffs, both workflows, the Python Code
Mode fixture tree, both SDK fixture checks and the Linux qualification
script. The Python tests also read the five receipts listed in
`docs/benchmarks/code-mode-action-tuning.sha256` and the list itself. Preserve
tracked helpers such as `scripts/t9-gateway-bench.py` and
`demo/mock_rug_pull.py` in the baseline. Do not carry report edits, video
outputs, raw private receipts or program stores into the CI candidate.

Standard CI run `44868133978` rejected the kqueue job before any steps
started: GitHub's check annotation reports unsupported runner configuration
`macos-14-arm64-us-default`. Pin the replacement to `macos-15` Arm64, as
recommended in [GitHub's macOS 14 retirement notice](https://github.blog/changelog/2026-10-01-github-actions-macos-14-runner-image-retirement/).
Do not use the moving `macos-latest` alias, remove the kqueue lane, or change
the persistence test, serial execution, or 30-minute timeout. Only an actual
run on the replacement label verifies hosted scheduling and test execution.
