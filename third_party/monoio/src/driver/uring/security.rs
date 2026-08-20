use std::io;

#[cfg(feature = "sqring-security-test")]
use std::sync::atomic::{AtomicU64, Ordering};

use io_uring::{opcode, register::Restriction, squeue, IoUring};

#[cfg(feature = "sqring-registered-buffers")]
pub(crate) const SQE_OPS: &[u8] = &[
    opcode::Accept::CODE,
    opcode::AsyncCancel::CODE,
    opcode::Close::CODE,
    opcode::Connect::CODE,
    opcode::Fsync::CODE,
    opcode::OpenAt::CODE,
    opcode::Read::CODE,
    opcode::ReadFixed::CODE,
    opcode::Recv::CODE,
    opcode::RenameAt::CODE,
    opcode::Send::CODE,
    opcode::Statx::CODE,
    opcode::Timeout::CODE,
    opcode::Write::CODE,
    opcode::WriteFixed::CODE,
];

#[cfg(not(feature = "sqring-registered-buffers"))]
pub(crate) const SQE_OPS: &[u8] = &[
    opcode::Accept::CODE,
    opcode::AsyncCancel::CODE,
    opcode::Close::CODE,
    opcode::Connect::CODE,
    opcode::Fsync::CODE,
    opcode::OpenAt::CODE,
    opcode::Read::CODE,
    opcode::Recv::CODE,
    opcode::RenameAt::CODE,
    opcode::Send::CODE,
    opcode::Statx::CODE,
    opcode::Timeout::CODE,
    opcode::Write::CODE,
];

// Linux UAPI enum io_uring_register_op values. io-uring 0.6 keeps its sys
// constants private, while Restriction::register_op intentionally accepts the
// stable UAPI number.
pub(crate) const REGISTER_BUFFERS: u8 = 0;
pub(crate) const UNREGISTER_BUFFERS: u8 = 1;
pub(crate) const REGISTER_ENABLE_RINGS: u8 = 12;

#[cfg(feature = "sqring-registered-buffers")]
pub(crate) const REGISTER_OPS: &[u8] = &[
    REGISTER_BUFFERS,
    UNREGISTER_BUFFERS,
    REGISTER_ENABLE_RINGS,
];

#[cfg(not(feature = "sqring-registered-buffers"))]
pub(crate) const REGISTER_OPS: &[u8] = &[REGISTER_ENABLE_RINGS];

#[cfg(feature = "sqring-security-test")]
static ACCEPTED_SUBMISSIONS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "sqring-security-test")]
static REJECTED_SUBMISSIONS: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "sqring-security-test")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
/// Process-local evidence from SQRing's pre-submission SQE guard.
pub struct SubmissionPolicyStats {
    /// SQEs accepted by the application policy.
    pub accepted: u64,
    /// SQEs rejected before reaching the submission queue.
    pub rejected: u64,
}

#[cfg(feature = "sqring-security-test")]
pub(crate) fn submission_policy_stats() -> SubmissionPolicyStats {
    SubmissionPolicyStats {
        accepted: ACCEPTED_SUBMISSIONS.load(Ordering::Relaxed),
        rejected: REJECTED_SUBMISSIONS.load(Ordering::Relaxed),
    }
}

pub(crate) fn validate_sqe(opcode: u8) -> io::Result<()> {
    if SQE_OPS.contains(&opcode) {
        crate::utils::record_iouring_operation();
        #[cfg(feature = "sqring-security-test")]
        ACCEPTED_SUBMISSIONS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    } else {
        #[cfg(feature = "sqring-security-test")]
        REJECTED_SUBMISSIONS.fetch_add(1, Ordering::Relaxed);
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("io_uring opcode {opcode} is outside SQRing's restricted operation set"),
        ))
    }
}

pub(crate) fn validate_register(opcode: u8) -> io::Result<()> {
    if REGISTER_OPS.contains(&opcode) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "io_uring register command {opcode} is outside SQRing's restricted operation set"
            ),
        ))
    }
}

pub(crate) unsafe fn push_checked(
    queue: &mut squeue::SubmissionQueue<'_, squeue::Entry>,
    entry: &squeue::Entry,
    opcode: u8,
) -> io::Result<()> {
    validate_sqe(opcode)?;
    queue.push(entry).map_err(|_| {
        io::Error::new(
            io::ErrorKind::WouldBlock,
            "io_uring submission queue is full",
        )
    })
}

pub(crate) fn restrictions() -> Vec<Restriction> {
    SQE_OPS
        .iter()
        .copied()
        .map(Restriction::sqe_op)
        .chain(
            REGISTER_OPS
                .iter()
                .copied()
                .map(Restriction::register_op),
        )
        .collect()
}

pub(crate) fn enable_restricted_ring(ring: &IoUring) -> io::Result<()> {
    let mut policy = restrictions();
    ring.submitter().register_restrictions(&mut policy)?;
    ring.submitter().register_enable_rings()
}

#[cfg(feature = "sqring-security-test")]
pub(crate) fn attempt_disallowed_nop(
    queue: &mut squeue::SubmissionQueue<'_, squeue::Entry>,
) -> io::Result<()> {
    let nop = opcode::Nop::new().build();
    unsafe { push_checked(queue, &nop, opcode::Nop::CODE) }
}
