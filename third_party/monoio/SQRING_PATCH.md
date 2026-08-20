# SQRing's Monoio 0.2.4 patch

This directory is the unmodified crates.io release of Monoio 0.2.4 except for
small, source-reviewed additions required by SQRing Goals 6 and 7:

- crates.io archive SHA-256:
  `3bd0f8bcde87b1949f95338b547543fcab187bc7e7a5024247e359a5e828ba6a`;
- packaged upstream source commit:
  `f7827ddd54e0a6c7e9d1805109df041fd101994b`.

1. correct the independent `renameat` feature's missing `Op` import;
2. remove an obsolete `#[must_use]` attribute on the `Default` trait impl that
   is rejected by the workspace's warnings-as-errors gate;
3. expose registered-buffer lifetime management bound to an exact driver ID,
   so a safe buffer cannot use or unregister a sequential runtime's table;
4. select `ReadFixed`/`WriteFixed` for file buffers registered on the current
   ring, while retaining `SEND | MSG_NOSIGNAL` for sockets;
5. expose counters that prove fixed operations were submitted.
6. build io_uring runtimes disabled, install SQRing's closed SQE/register
   allowlist, and enable the ring only after kernel restrictions succeed;
7. reject every disallowed SQE at a common application submission boundary and
   expose a real-NOP test seam proving rejection precedes submission;
8. return a classified Fusion capability result and log the explicit legacy
   fallback when `io_uring_setup` is denied by seccomp.

Fusion detection is also tightened to Linux 5.11+ and probes only SQRing's
build-specific restricted operation set. The registered-buffer opt-in performs
a real 64-by-16-KiB registration probe matching the largest production table;
the default does not request that capability. Preflight failure chooses
Monoio's existing legacy runtime. A later transient registration failure keeps
the runtime available and submits ordinary owned-buffer I/O instead of failing
the RESP client or WAL writer.

The public owned-buffer API remains the ownership boundary. The additions are
kept here because upstream issue monoio-rs/monoio#38 remains open and stock
Monoio has no public fixed-buffer API. The original license files and source
history metadata shipped in the crate are retained.

SQRing selects ordinary buffers by default. The patched registration and fixed
operations are activated only by the workspace's explicit
`registered-buffers` feature. Cargo's path override is workspace-wide, so even
an ordinary-buffer build compiles this checked-in source tree; the runtime path
is non-default, but the source dependency remains until the API is upstreamed
or the opt-in implementation is removed.
