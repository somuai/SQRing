# T9/W2 offline Linux handoff

The friend receives one reviewed runbook and a Git bundle pinned to a committed
source SHA and the preregistration tag. A separate local-Linux runner executes
only the existing W2 gateway A/A, Redis sweep, and profiler workloads. The
licensed Goal 12 cache and HNSW cache condition are deliberately absent; this
is a partial T9 diagnosis, not a complete T9 result. The return is raw data,
logs, manifests, deviations, and checksums, re-analysed on the owner's Mac.

The cloud runner was considered for reuse, but its provider metadata,
credit/shutdown guards, and mandatory licensed cache make it unsuitable for a
borrowed bare-metal PC. A GitHub checkout was rejected because it would expose
private-repository credentials. Sending a worktree tarball was rejected because
it would not bind the inputs to a verifiable commit/tag. The bundle builder
checks the full reachable Git history for excluded paths, oversized blobs,
and private-key material; if it cannot prove safety, it refuses to package.

The existing setup and preflight scripts can install packages and change CPU
governors. They must be reviewed and explicitly approved by the friend before
sudo is granted. The new runner does not invoke setup, change machine policy,
or use cloud APIs. It records a preflight receipt, source/tag, host state, and
per-stage artifacts. It refuses to proceed after an error, A/A CV above 5%,
or an elapsed-time budget violation. A pilot is planning evidence only.
Two full unchanged-build A/A repetitions precede a **separate** registered W2
stage, so a noisy host cannot turn an already-collected W2 row into a claim.

The preflight now allows SMT-enabled bare metal only when it pins four
distinct `(socket, core)` pairs; a mere four logical CPUs remains
insufficient. It also checks an 8-GiB RAM floor; disk remains a per-stage
check. Setup adds `tmux` for disconnect-safe operation. Both are
environment-control changes, not altered measurement workloads.

This handoff does not itself verify Linux correctness or any performance claim.
The historical io_uring, Redis, gateway, and memory-framework context remains
as cited in the existing benchmark protocol; no new superiority claim follows
from preparing the kit.
