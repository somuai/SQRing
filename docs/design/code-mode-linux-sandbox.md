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
