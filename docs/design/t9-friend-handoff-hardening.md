# T9 friend-host handoff hardening

The friend-host handoff must expose every planned command before it changes a
borrowed PC, reject incomplete hardware evidence, and avoid accidentally
sharing secrets or uncommitted source. This is operational preparation, not a
change to the preregistered benchmark condition or its thresholds.

## Choices

- `--dry-run` is a static, non-executing command preview. It prints the runner's
  full shell source (including both conditional branches), the
  setup/preflight/stage-check scripts, and the invoked gateway client's source with
  an explicit warning that runtime expansions and conditional branches cannot
  be resolved without execution. A trace-mode dry run was rejected because
  shell expansion, command substitution, and sourced scripts can themselves
  execute commands or mutate the machine.
- `friend-host-check.sh` consumes saved, pasted host diagnostics, reports each
  gate separately, and fails closed on missing or malformed fields. Counting
  four vCPUs alone was rejected: the pinned CPUs must map to four distinct
  socket/core pairs, and any online SMT siblings need isolation.
- On SMT hosts, the operator may offline only the siblings of the four pinned
  cores after saving their prior online states. The runner preflight refuses
  online siblings. The operator restores the exact saved states afterward.
  Merely asking background processes to stay idle cannot guarantee isolation.
- The Git bundle remains the reproducible transfer format because it retains
  the preregistration tag and source commit identity. An optional single-commit
  `git archive` is for source inspection only; it cannot be used by the current
  runner because it has no Git history or tag. An automated reachable-history
  path/key scan and an optional scanner or manual grep review are both shown
  before sharing. Neither scan proves absence of secrets, so manual inspection
  of the file list remains mandatory.

## Verification

Unit fixtures cover pass, SMT isolation, missing input, and malformed input;
`--dry-run` must not create an output directory or change host state. A local
bundle/clone/dry-run round trip verifies packaging, but cannot verify Linux
`io_uring`, CPU topology, governor restoration, or benchmark performance.
