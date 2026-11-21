# Linux worker containment

Use [Bubblewrap](https://github.com/containers/bubblewrap) as a separate,
explicit execution backend. Mount a dedicated, trusted Python installation,
read-only system libraries, and just the pinned QuickJS files and reviewed
worker source. Do not mount the repository, home, procfs, device tree, or
host sockets. Require separate user, PID, IPC and network namespaces,
clear environment, drop capabilities, and keep existing JS memory/CPU and
controller wall limits. Fail closed when the platform, runtime layout or
launcher cannot satisfy the contract.

Prove the boundary with a trusted Python probe inside the same launcher:
read a synthetic host marker and connect to a synthetic host loopback
listener as negative controls, then require both to be unreachable inside.
Check workspace, procfs and credential-marker visibility. Run the reviewed
JS workflow after the probe. Do not claim resistance to engine or kernel
exploits, general production isolation, or OS-level resource accounting.

On hosted run `44868133923`, the policy-enabled probe failed with child
exit 127 on both driver lanes, but the CLI dropped the child's captured
stderr. Report a bounded printable diagnostic from this trusted probe and
retain the retry stderr as a qualification artifact. Do not turn an
unrecognized child failure into a namespace-policy retry or mount additional
paths on the strength of exit 127 alone. The regression seam is the probe
CLI with a controlled launcher exit, not a reproduction of the hosted
runtime failure itself.

The [Ubuntu build recipe for the hosted Python version](https://github.com/actions/python-versions/blob/3.11.18-40260280589/builders/ubuntu-python-builder.psm1)
links shared Python with an absolute tool-cache library search path. The
sandbox relocates the prefix to `/runtime` and clears the host environment,
so supply exactly `/runtime/lib` as the loader search path after clearing
the environment. Reject inheriting the host `LD_LIBRARY_PATH` or bind-mounting
the original tool-cache path: neither is necessary, and both broaden the
paths the sandbox can resolve. This explains a mechanism consistent with
exit 127; the original hosted stderr was not retained, so the exact-host
cause remains to be confirmed by CI.

Static inspection of `libpython3.11.so.1.0` from the Ubuntu 24.04 x64
release asset corroborates the build recipe: its ELF `RUNPATH` is
`/opt/hostedtoolcache/Python/3.11.18/x64/lib`. The extracted library matches
the tar member's declared size, 23,050,048 bytes; its SHA-256 is
`bb41a7ec12bb82772ffb9099b944d2d338a357318548a260a58385f7e802730f`.
This is a static observation about the shared library, not the executable's
own linker metadata or a verified identity match to the CI cache.

The SSD-backed Ubuntu arm64 guest reproduced this loader mechanism with a
synthetic dynamically linked executable bearing an absolute pre-relocation
RUNPATH. Under the same launcher, it exited 127 without the private library
path and exited 0 with it. The real denied-capability probe then passed all
four checks; the temporary AppArmor profiles were removed and the global
restriction remained enabled. This is not an execution of the hosted x64
interpreter.

The patched qualification wrapper also completed on Linux arm64 kernel
`6.8.0-149-generic` with both attested drivers. Each lane passed 100 fixture
scope pairs, three restart and receipt tests, and all 100 seeded cancellation
and timeout trials, including the matching 100 gateway abort audit events.
Both temporary profiles were unloaded. The private lane archive SHA-256 is
`e0257b28049fcb2b6b8a5b022f7d34c5e2afdc2cfbe0f2185ff2d53753a6e794`.
This was a scoped working-tree fixture run, not hosted verification of an
exact candidate commit.
