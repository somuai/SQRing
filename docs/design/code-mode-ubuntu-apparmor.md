# Ubuntu 24.04 AppArmor policy for the Code Mode fixture

Use Ubuntu's release-matched `bwrap-userns-restrict` policy on the disposable
correctness guest only. Keep the guest's unprivileged-user-namespace restriction
enabled; execute the fixture as an unprivileged user and use a root-owned,
non-setuid Bubblewrap executable. This note is a deployment decision, not
evidence that the profile worked on a particular guest.

## Policy choice

Noble's fallback profile can let an unprivileged, unconfined process create a
user namespace but deny the capabilities it needs to set up that namespace.
That distinction matters for Bubblewrap: a failed setup does not by itself
prove that the kernel cannot create user namespaces. Check AppArmor's kernel
audit records for the actual denial before attributing a failure to AppArmor.
See Canonical's [Noble release notes](https://documentation.ubuntu.com/release-notes/24.04/#unprivileged-user-namespace-restrictions).

Canonical recommends the purpose-built profile for Bubblewrap. The
[AppArmor v4.0.1 policy](https://gitlab.com/apparmor/apparmor/-/raw/v4.0.1/profiles/apparmor/profiles/extras/bwrap-userns-restrict)
uses ABI 4.0 and grants namespace setup capabilities to `bwrap`, then stacks a
profile that denies capabilities when it executes the payload. It is not a
least-privilege profile for every operation. Noble's
[update record](https://bugs.launchpad.net/bugs/2064672) says the policy moved
to the optional `apparmor-profiles` package after enabling it by default caused
compatibility regressions. Inspect the guest's own package version and policy;
do not assume either default activation or compatibility with the upstream
development branch. See Canonical's
[security advisory](https://discourse.ubuntu.com/t/understanding-apparmor-user-namespace-restriction/58007)
for limitations and packaging caveats.

Reject a generic unconfined `userns` grant for Bubblewrap: it is an
arbitrary-command launcher, so a path match alone does not isolate its payload
from the granted authority. Also reject disabling the system-wide mitigation,
running the fixture as root, changing Bubblewrap to setuid, or making an
unsandboxed fallback appear to pass. The upstream
[Bubblewrap security notes](https://github.com/containers/bubblewrap#sandbox-security)
make clear that the calling application still defines the sandbox through its
arguments.

## Guest verification

- Record the Ubuntu/kernel and relevant package versions, active AppArmor
  state, exact executable path and permissions, and selected policy source.
  The [fixture launcher](../../demo/code_mode/linux_sandbox.py) resolves
  `bwrap` to its canonical path before execution. If the package executable is
  copied to an admin-controlled fixture location, scope the attachment to that
  exact path, check for policy-name conflicts, and preserve the capability
  denial on child execution. Root ownership protects the file from replacement;
  it does not restrict execution. Restrict execute and directory access to the
  dedicated fixture account and administrators when using a separate location.
- Keep the mitigation enabled before, during and after the test. Verify that
  AppArmor actually loaded the policy, then run the exact launcher path as the
  fixture account. Require the existing [file and network isolation probes](code-mode-linux-sandbox.md)
  and the reviewed workflow to pass. Record the outcomes independently of the
  [gateway's driver attestation](code-mode-linux-qualification.md); policy
  availability does not prove AppArmor attachment or sandbox behavior.
- Restore any temporary guest policy after the checks, or destroy the
  disposable guest. An AppArmor profile that loads but fails the exact fixture
  command is a failed qualification. This procedure does not qualify production
  or multi-tenant isolation, prove resistance to engine/kernel defects, or
  produce performance evidence.
