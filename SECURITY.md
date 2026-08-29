# Security policy

## Reporting a vulnerability

Do not disclose a suspected vulnerability, exploit, or sensitive reproduction
details in a public issue. This repository has no security email configured.
Prefer GitHub's private vulnerability reporting flow from the repository's
**Security** tab (**Advisories** → **Report a vulnerability**) when that option
is available. If it is unavailable, open a minimal
[GitHub issue](https://github.com/somuai/SQRing/issues/new) that contains no
sensitive details and asks the maintainer to arrange a private channel.

Include the affected revision, platform and kernel, deployment mode, whether
native `io_uring` or a legacy driver was selected, and the smallest safe
reproduction you can provide. Please allow time for triage before public
disclosure.

## Security boundaries

SQRing's native `io_uring` path uses the two-layer closed policy documented in
[`docs/design/goal-7.md`](docs/design/goal-7.md): the patched Monoio driver
rejects operations outside the build-specific allowlist before submission, and
supported kernels receive the same policy through
`IORING_REGISTER_RESTRICTIONS` on an `IORING_SETUP_R_DISABLED` ring before it
is enabled. This narrows the admitted operation surface; it is not a claim that
SQRing, Monoio, the kernel, or an upstream MCP server is vulnerability-free.

For general-purpose or untrusted container deployments, follow
[`docs/security/seccomp.md`](docs/security/seccomp.md): retain the container
runtime's maintained default seccomp profile and allow SQRing to fall back to
its tested legacy driver. Native `io_uring` deployments should add only
`io_uring_setup`, `io_uring_enter`, and `io_uring_register` to that exact
profile. The documented overlay is not standalone, and `seccomp=unconfined` is
not recommended.

The workspace depends on a checked-in, source-reviewed patch to Monoio 0.2.4.
Its upstream provenance, checksum, behavior changes, and fixed-buffer opt-in
are documented in
[`third_party/monoio/SQRING_PATCH.md`](third_party/monoio/SQRING_PATCH.md).
Ordinary buffers are the default, but Cargo's workspace-wide path override
means default builds still compile the patched source tree.

Security reports should distinguish tested controls from assumptions. In
particular, do not infer retrieval-quality guarantees, authorization, complete
MCP threat coverage, power-loss durability, or properties of third-party
upstreams from the current test evidence.
