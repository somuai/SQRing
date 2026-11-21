# Code Mode correctness on a local Linux VM — 2026-11-21 IST

This is correctness evidence only. The Ubuntu arm64 Lima guest ran kernel
`6.8.0-142-generic` and Rust `1.99.0`. Lima reported four virtual CPUs and
6 GiB of guest memory; Mac shared mounts were disabled. This is not a
dedicated performance host or a remote CI result. No model, holdout,
W2 or T9 performance measurement ran.

The tested source was a scoped working-tree snapshot based on
`5b531dd86c90bc280078ba2bcee411eeb7b9622f`, not the contents of that commit.
The guest verified source tar SHA-256
`51c7014ed1b39bd173585c2647025f5885be00f84e2f1b55e8b8a6a3bdae4f61`.
The initial Python smoke run exposed two omitted tracked helper scripts;
they were copied and checked separately before repeating the suite. The
supplement tar SHA-256 was
`b72e374fc9228dc8075de0f48f523f7414d6b301a57e889ceefceef15155cc07`.
The initial gateway binary SHA-256 was
`ccf185a424a1fdd5ed04b44d0daf51240f2153432be0f6918c14c1b3cb1c094a`.

| Check | Result | Scope |
|---|---|---|
| Locked Linux workspace build | Pass | All targets in the default configuration |
| Locked Linux workspace tests | 259 passed, 16 ignored | All targets after a clean offline reinstall of the pinned Node fixtures; ignored diagnostics are not credited |
| Independent MCP SDK matrix | Pass | On the same guest, the default build fell back to legacy; the opt-in build passed the modern version pin and exact read |
| Linux Clippy | Pass | Default workspace/all targets and opt-in HTTP binary, warnings denied |
| Existing kernel policy suite | 3 passed per configuration | Ordinary and registered buffers; real restricted submission, kernel restriction, and setup-denied fallback |
| Existing shard and persistence parity | Both driver configurations passed | 100-restart shard test and 2,000-case persistence differential test in each configuration; separate from Code Mode namespace qualification |
| Code Mode Python suite | 44 passed, 1 skipped | Real gateway where required; non-Linux-only guard test skipped |
| Broker restart with live driver attestation | 3 passed per driver | Restricted io_uring and forced legacy; one real broker-kill test in each lane |
| Initial Linux namespace isolation | Refused | Bubblewrap 0.9.0 refused UID-map setup before a launcher profile was loaded; no unrestricted fallback used |
| Scoped Linux namespace probe | Pass | All four synthetic host capabilities were denied with Ubuntu's optional Bubblewrap profile. The profile was unloaded after the probe. |
| Driver-plus-namespace fault gate | 100/100 per driver | Same seed (`20261120`), 45 cancellations and 55 timeouts per lane; all 100 expected gateway abort audit records per lane. The reviewed isolated workflow and restart suite also passed on both attested drivers. |
| Concurrent synthetic fixture scopes | 100/100 pairs per driver | Per lane: 400 correct scoped results, 200 foreign-title lookups correctly returned missing, and 1,000 exact gateway audit events. Separate gateways, not production authorization. |

The first workspace test invocation hit the guest shell's open-file soft
limit during the Goal 3 HTTP concurrency sweep (`EMFILE`). The retry used
an inherited, process-local soft limit of 16,384 rather than changing the
test load or system-wide defaults. All 11 Goal 3 tests then passed. That
invocation next stopped at Goal 5 because the pinned Node fixture had not
been installed on the guest. QuickJS source installation in the
scratch Python prefix also initially failed because its C headers were
absent; matching Ubuntu headers recovered the pinned source build.

The scoped rerun used the unmodified package profile from the Noble
`apparmor-profiles` package, rather than a generic `userns` grant. Its
profile SHA-256 was
`11d39094f044f0cda0febb3ad517b830301da6b2ce929664af09ee9e4dd264f9`.
Both profiles were in enforce mode during the probe, and the guest's
global unprivileged-user-namespace restriction remained `1` after cleanup.
The profile was loaded separately for the two-lane qualification and removed
afterward; the log records successful cleanup. This verifies the local
synthetic fixture, not production multi-tenant or cross-principal isolation.
See [policy choice and limits](../design/code-mode-ubuntu-apparmor.md).

A follow-up run exercised the [CI wrapper](../../scripts/run-code-mode-linux-qualification.sh)
on the same default Rust binary. The stock launcher was denied when
configuring namespace loopback; the guest kernel audit attributed this to
`unprivileged_userns` denying `net_admin`. The wrapper selected the same
Ubuntu package profile, passed the isolation and restart checks, and
recorded 100/100 forced-legacy fault trials with the expected gateway
audit records. It removed the profiles and verified the global setting was
still `1`. This tests the workflow's wrapper in Lima, not the hosted job.

The [scope harness](../design/code-mode-fixture-scope.md) ran against the
same default Rust binary with the same Ubuntu package profile. Its Python
fixture and wrapper supplement tar SHA-256 was
`2ded3ab367e164f3ea000bfcd598ef53ee1203c66a8c4bda5bb6fb01db88f6d7`.
Both fixture scopes used independent gateway processes with caching off.
The foreign-title result was a normal no-match response, not a server-side
authorization error. The policy was unloaded again after both lanes.

The private SSD retains logs and input tar files. Selected log SHA-256s:

| Log | SHA-256 |
|---|---|
| `linux-python.log` | `30573295f780a54160e8733ecfffbc17f18b05909f0c3527af5e71c6f56bf7b1` |
| `linux-driver-restart.log` | `ab9f5fd9bfb398171e94dd005624163fad19dd3db04b8af5073ab960dfd4daa5` |
| `linux-clippy.log` | `9b6b60250b6af1c02218101511231f643043f9397dac4d715aca956f0e356edd` |
| `linux-kernel-policy.log` | `c3fdf4dd8a9fccb14f3dcda336a7d92bfbf1d4996a9dbd3a80f4726f87a238bd` |
| `linux-driver-parity.log` | `664b004b6c33bfeb872143f2b05f2d1c0c9e2649135d7b1495d8410f5b8807bc` |
| `namespace-diagnostic.log` | `6722ac7f6d5dd369bd7fe48142072295d4894a41818c22da36804bd329388bbc` |
| `linux-sdk-clean.log` | `803b8095b07d40a449409d0820a7b9b770c06269f165a11ef228ca1525560046` |
| `namespace-scoped-probe.log` | `e9771077e76ff823062c1fef172356436535d43ac92cb4f4d1d76491f0789671` |
| `linux-scoped-qualification.log` | `446f3c85a3219c58cb8f183d5db88f54935420bc0407d8e0ab723db880ca0cb6` |
| `linux-workflow-wrapper-retry.log` | `7c43559bccf9495461589d83a03de71088631e700a053d52a76b2e584de857e1` |
| `linux-fixture-scopes.log` | `038c657e023ffd98bb2d30ac02cfdd6ad3cbafaf606cc32528e72208e6576773` |
