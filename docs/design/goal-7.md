# Goal 7: restricted io_uring operation policy and seccomp fallback

## Decision

SQRing will enforce one closed io_uring policy twice. Before any submission
queue entry is made visible to the kernel, the patched Monoio driver extracts
its real opcode and rejects it unless it is in SQRing's build-specific
allowlist. When the kernel supports restricted rings, the same allowlist is
installed with `IORING_REGISTER_RESTRICTIONS` on an
`IORING_SETUP_R_DISABLED` ring before that ring is enabled. The first check
gives the application a deterministic error before a disallowed operation can
reach `io_uring_enter`; the kernel restriction is defense in depth if a future
code path accidentally bypasses that check.

The default build permits only these submission opcodes:

| Opcode | Reachable SQRing use |
| --- | --- |
| `ACCEPT` | MCP Streamable HTTP listener |
| `CONNECT` | Redis/Dragonfly RESP2 and gateway HTTP upstream connections |
| `RECV` | MCP, gateway, and RESP2 socket reads |
| `SEND` | MCP, gateway, and RESP2 socket writes; preserves `MSG_NOSIGNAL` |
| `OPENAT` | per-shard WAL and snapshot files |
| `CLOSE` | asynchronous file/socket close |
| `READ` | WAL/snapshot reads and Goal 4's eventfd cross-thread wake read |
| `WRITE` | ordinary-buffer WAL/snapshot writes |
| `FSYNC` | WAL durability and snapshot publication |
| `RENAMEAT` | atomic snapshot and WAL replacement |
| `STATX` | bounded WAL/snapshot file-length validation before allocation |
| `TIMEOUT` | Monoio timers, transport leases, and bounded shutdown |
| `ASYNC_CANCEL` | cancellation of a dropped in-flight Monoio operation |

The opt-in `registered-buffers` build adds `READ_FIXED` and `WRITE_FIXED`.
Its register-command allowlist additionally permits only
`IORING_REGISTER_BUFFERS`, `IORING_UNREGISTER_BUFFERS`, and the one-time
`IORING_REGISTER_ENABLE_RINGS` command required to activate a restricted
ring. The default build permits only `IORING_REGISTER_ENABLE_RINGS`; it no
longer probes or registers fixed buffers. `NOP`, `POLL_ADD`,
`PROVIDE_BUFFERS`, vectored I/O, message I/O, splice, filesystem mutation
other than `RENAMEAT`, and every opcode or register command not named above
are denied.

`IORING_REGISTER_PROBE` and `IORING_REGISTER_RESTRICTIONS` are trusted
construction-time bootstrap commands used before the restriction is installed;
they cannot be invoked through a running SQRing driver. The register-command
allowlist above describes what the enabled ring can accept afterward.

This inventory is intentionally broader than the handoff at the end
of Goal 6. That handoff correctly named the persistence and registered-buffer
delta, but it omitted the existing `STATX` length check and a restriction
applied to the whole Monoio ring must also retain the already-shipped transport,
timer, cancellation, and eventfd-wake paths. The
policy is still minimum-necessary because every permitted item above maps to a
reachable SQRing operation; merely compiled but unused Monoio facilities are
not admitted.

## Capability detection and fallback

The capability detector returns a reason, not only a boolean. It checks the
Linux 5.11 minimum from Goal 6, creates a disabled ring, probes exactly the
build-specific submission opcodes, installs the exact restrictions, enables
the ring, and, only for the registered-buffer build, exercises the production
64-by-16-KiB registration shape. Any failed kernel/version/opcode/restriction
probe selects the legacy driver in `FusionDriver` mode.

A test-only process environment seam simulates `io_uring_setup` being rejected
with `EPERM`, the result produced by a default container seccomp profile. The
real server binary must start on the legacy driver and emit this exact class of
diagnostic to stderr:

```text
SQRing: io_uring_setup blocked by seccomp; falling back to legacy driver
```

The seam is read before the process-local capability result is cached and is
tested only in a fresh child process. Forced `IoUringDriver` construction still
fails rather than silently changing the caller's explicit driver choice.

## Seccomp recommendation

For untrusted/default deployments, use the container runtime's maintained
default seccomp profile and allow SQRing to select its tested legacy epoll
path. Docker's default profile does not admit `io_uring_setup`,
`io_uring_enter`, or `io_uring_register`, so this is the narrowest deployment
surface and requires no hand-maintained copy of Docker's evolving syscall
list.

For an explicitly selected native deployment, start from that maintained
default profile and add only those three io_uring syscalls. Do not use an
unconfined container and do not treat the submission-opcode allowlist as
seccomp syntax: seccomp sees the three io_uring syscalls, while SQRing and the
kernel restricted-ring mechanism constrain the SQE and register operations
inside them. Goal 8's container artifact will bake and smoke-test the selected
profile; this goal documents the exact delta rather than publishing a stale
standalone clone of a runtime-owned default profile.

## Why this matters

Linux added registered restrictions specifically so an application can create
a disabled ring, install an allowlist, and receive `EACCES` for a forbidden
operation before enabling it. The kernel API has been available since Linux
5.10 and explicitly treats unlisted SQE and registration opcodes as denied
([`io_uring_register(2)`](https://man7.org/linux/man-pages/man2/io_uring_register.2.html),
[Linux restriction implementation](https://linux.googlesource.com/linux/kernel/git/torvalds/linux/%2B/54ac9ff8f1196afc49d644a1625e0af1c9fcf7f5/io_uring/register.c)).

The restriction is motivated by public exploitation history, not a generic
claim that asynchronous I/O is unsafe. Google's 2023 kernelCTF review reported
that 60% of submitted Linux kernel exploits used io_uring and described
disabling or restricting it across Google products
([Google Security Blog](https://security.googleblog.com/2023/06/learnings-from-kctf-vrps-42-linux.html)).
Public records continue to include io_uring-specific memory-safety issues such
as `CVE-2025-39816` in the provided-buffer path
([NVD](https://nvd.nist.gov/vuln/detail/CVE-2025-39816)) and
`CVE-2025-40364`, also involving provided buffers
([CVE Program](https://www.cve.org/CVERecord?id=CVE-2025-40364)). SQRing does
not permit `PROVIDE_BUFFERS`. Docker's maintained default seccomp profile also
blocks io_uring setup in practice, returning `EPERM`
([Moby issue #47532](https://github.com/moby/moby/issues/47532)); graceful
fallback is therefore a production compatibility requirement as well as a
security choice.

## Alternatives rejected

- **A configuration-only allowlist:** it cannot prevent a new Monoio call site
  from submitting a forbidden entry and would not satisfy the before-kernel
  rejection requirement.
- **Kernel restrictions without an application check:** useful defense in
  depth, but failure would be observed only after an SQE crossed the
  application boundary.
- **Application checking without kernel restrictions:** leaves a bypass in the
  vendored runtime with no second enforcement boundary.
- **Keeping Monoio's upstream capability inventory:** that inventory includes
  facilities such as provided buffers, vectored I/O, and message I/O that
  SQRing does not use.
- **Failing startup whenever setup is blocked:** discards the already-tested
  legacy implementation and makes the default container posture unusable.
- **Shipping a complete copied Docker profile here:** it would quickly drift
  from the container runtime's maintained baseline. The auditable artifact is
  the three-syscall overlay described above.

## Verification plan

- Under forced io_uring, construct a real `IORING_OP_NOP` SQE and route it
  through the production submission guard. Assert a typed `PermissionDenied`
  result, a rejected counter increment, no accepted-submission increment, and
  no kernel submission. Run this once with default features and once with
  `registered-buffers`.
- In a separate defense-in-depth test, deliberately bypass the application
  guard on a fresh runtime and submit the same real NOP to the restricted ring;
  assert the kernel completion is `EACCES`.
- Start the actual server binary in a child process with the setup-blocked seam,
  close stdin, and assert clean legacy startup, clean exit, and the explicit
  fallback log. A bounded watchdog prevents a fallback regression from hanging
  CI.
- Run the complete Goals 1–6 workspace suite under the default configuration,
  then the forced io_uring persistence/RESP suites with registered buffers,
  plus forced legacy and macOS kqueue parity. Each newly admitted opcode must
  be justified by a failing existing test rather than added speculatively.
- Unit tests compare the capability probe's opcode and register-command sets to
  the policy constants, so default and registered-buffer builds cannot silently
  diverge.

The adversarial NOP and rejected-policy-counter APIs exist only under the dedicated
`goal7-security-test`/`sqring-security-test` feature used by those CI jobs.
Normal and production builds contain the guard and kernel restrictions but do
not expose a callable bypass. Goal 8 subsequently added a relaxed per-operation
driver counter for its required Prometheus io_uring/fallback metrics; it does
not weaken or bypass this policy.

## Goal 3 sweep anomaly investigation

The preliminary 7,999/8,000 run on 2026-08-21 did contain the Goal 7 source
changes, but it ran on macOS. The SQE guard is compiled only with Monoio's
Linux `iouring` implementation; this process used `LegacyDriver`/kqueue, so no
guard check executed in the failed connection's path. The historical harness
retained only the aggregate count, collapsing non-200 responses and every I/O
error into the same counter, so the exact error for that one connection cannot
be reconstructed.

The investigation first made diagnostics bounded and explicit: the first 16
failures now retain their phase, `io::ErrorKind`, and message. Ten predeclared
runs of that original harness produced 7 complete passes and 3 failures. The
failures were 140 `EADDRNOTAVAIL` errors at N=8,000 during `tools/list`, six
connection resets at N=2,000 during `tools/list`, and seven connection resets
at N=8,000 during initialization. No failed trial was retried or removed from
that count.

This established a host/harness cause. The original full sweep opened 30,220
client connections toward one destination, while this host's ephemeral range
is only 49,152–65,535 (16,384 ports), `net.inet.tcp.msl` is 15 seconds, and
`kern.ipc.somaxconn` is 128. `EADDRNOTAVAIL` is a client-side port-allocation
failure before any SQRing SQE policy could inspect an operation; the reset
bursts were produced while the harness also synchronized thousands of fresh
connection attempts against that bounded listen queue. Two intermediate
harness revisions were rejected rather than reported as fixes: one still
passed only 7/10, and one that removed the second per-client connection but
retained the synchronized SYN burst passed only 5/10. A later preconnected
revision passed 9/10 but still launched connection setup concurrently; its one
failure was 28 resets at N=8,000.

The accepted harness now creates one valid MCP session outside the measured
region, establishes all N real client sockets before synchronization, then
starts N concurrent `tools/list` requests. It uses a fresh destination at each
level and retains bounded error details. Ten predeclared, immediately
consecutive runs on the current Goal 7 checkout passed **10/10**, including
**80,000/80,000** requests at N=8,000. These macOS runs exercise the required
legacy/kqueue path, not the Linux SQE guard. CI therefore has a separate set of
ten fixed Linux trials with `SQRING_ASSERT_IO_URING_SWEEP=1`; the test fails
before starting unless the exact current capability probe selects
`IoUringDriver`, preventing Fusion fallback from hiding a guard-path failure.

## Honest positioning

Dragonfly remains the relevant thread-per-core, io_uring-backed engine prior
art. Kong, Traefik Hub, IBM ContextForge, Supergateway, `mcp-proxy`, and MetaMCP
are gateway/aggregation prior art. Mem0, Zep/Graphiti, Letta/MemGPT, LangMem,
and Redis Agent Memory Server provide richer agent-memory intelligence; this
kernel policy makes no retrieval-quality claim. The OWASP MCP Top 10,
Vulnerable MCP Project, Docker MCP Gateway, Runlayer, agentgateway, and MintMCP
frame the wider MCP security landscape. This goal narrows SQRing's local kernel
attack surface and proves fallback only; it does not claim the tool-integrity,
audit, or context controls assigned to Goal 13.
