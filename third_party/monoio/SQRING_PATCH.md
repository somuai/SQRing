# SQRing's Monoio 0.2.4 patch

This directory is the unmodified crates.io release of Monoio 0.2.4 except for
small, source-reviewed additions required by SQRing Goal 6:

1. correct the independent `renameat` feature's missing `Op` import;
2. remove an obsolete `#[must_use]` attribute on the `Default` trait impl that
   is rejected by the workspace's warnings-as-errors gate;
3. expose ring-local registered-buffer lifetime management;
4. select `ReadFixed`/`WriteFixed` for buffers registered on the current ring;
5. expose counters that prove fixed operations were submitted.

Fusion detection is also tightened to Linux 5.11+, probes `RenameAt`,
`ReadFixed`, and `WriteFixed`, and performs a real 1 MiB registration probe.
Failure chooses Monoio's existing legacy runtime rather than leaving an
apparently-supported io_uring path to fail on first application I/O.

The public owned-buffer API remains the ownership boundary. The additions are
kept here because upstream issue monoio-rs/monoio#38 remains open and stock
Monoio has no public fixed-buffer API. The original license files and source
history metadata shipped in the crate are retained.
