# Recommended seccomp posture

SQRing recommends two explicit deployment postures.

## Default: container-runtime default profile

Run SQRing without a seccomp override. Docker's maintained default profile
does not admit `io_uring_setup`, `io_uring_enter`, or `io_uring_register`.
SQRing detects the resulting `EPERM`, logs the fallback, and starts on its
tested legacy epoll driver. This is the recommended profile for untrusted or
general-purpose deployments because it exposes no io_uring syscall surface.

Do not copy Docker's current full JSON profile into this repository. The
runtime's default evolves with its release and architecture support; a copied
profile would silently become a less-maintained security boundary.

## Native io_uring: three-syscall overlay

When native io_uring is an explicit operational requirement, start from the
exact default profile shipped by the deployed container runtime version and
add only the following names to its existing allow rule:

```json
{
  "names": ["io_uring_setup", "io_uring_enter", "io_uring_register"],
  "action": "SCMP_ACT_ALLOW"
}
```

This fragment is an overlay, not a standalone seccomp profile. Retain the
default profile's `defaultAction`, architecture map, conditional rules, and
all other syscall entries unchanged. Validate the merged file with the same
container-runtime release that will enforce it. Do not use
`seccomp=unconfined` to enable io_uring.

Seccomp can distinguish these syscalls but cannot express SQRing's internal
SQE allowlist. The process therefore also creates every io_uring instance with
`IORING_SETUP_R_DISABLED`, installs its build-specific opcode/register-command
restrictions, and only then enables the ring. The exact default and
`registered-buffers` inventories, fallback evidence, and public security
history are documented in [Goal 7](../design/goal-7.md).

Goal 8 owns the production container artifact and will bake and smoke-test the
chosen runtime-specific merged profile. This document defines the security
contract; it does not claim that the overlay alone is runnable.
