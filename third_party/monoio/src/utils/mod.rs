//! Common utils

pub(crate) mod box_into_inner;
pub(crate) mod linked_list;
#[allow(dead_code)]
pub(crate) mod slab;
#[allow(dead_code)]
pub(crate) mod thread_id;
pub(crate) mod uring_detect;

mod rand;
mod operation_stats;
pub use rand::thread_rng_n;
pub use operation_stats::{runtime_operation_stats, RuntimeOperationStats};
#[cfg(all(target_os = "linux", feature = "iouring"))]
pub(crate) use operation_stats::record_iouring_operation;
pub(crate) use operation_stats::record_legacy_operation;
pub use uring_detect::{detect_uring, uring_capability, UringCapability};

#[cfg(all(
    target_os = "linux",
    feature = "iouring",
    feature = "sqring-security-test"
))]
pub use crate::driver::uring::security::SubmissionPolicyStats;

#[cfg(all(
    target_os = "linux",
    feature = "iouring",
    feature = "sqring-security-test"
))]
/// Return application-side accepted and rejected SQE counts.
pub fn submission_policy_stats() -> SubmissionPolicyStats {
    crate::driver::uring::security::submission_policy_stats()
}

#[cfg(all(
    target_os = "linux",
    feature = "iouring",
    feature = "sqring-security-test"
))]
/// Return the exact build-specific SQE allowlist.
pub fn restricted_sqe_ops() -> &'static [u8] {
    crate::driver::uring::security::SQE_OPS
}

#[cfg(all(
    target_os = "linux",
    feature = "iouring",
    feature = "sqring-security-test"
))]
/// Return the exact build-specific io_uring register-command allowlist.
pub fn restricted_register_ops() -> &'static [u8] {
    crate::driver::uring::security::REGISTER_OPS
}

/// Construct a real NOP SQE and attempt to pass it through the production
/// submission guard of the current runtime.
#[cfg(all(
    target_os = "linux",
    feature = "iouring",
    feature = "sqring-security-test"
))]
pub fn attempt_disallowed_nop() -> std::io::Result<()> {
    crate::driver::CURRENT.with(|driver| match driver {
        crate::driver::Inner::Uring(inner) => {
            let inner = unsafe { &mut *inner.get() };
            let mut queue = inner.uring.submission();
            crate::driver::uring::security::attempt_disallowed_nop(&mut queue)
        }
        #[cfg(feature = "legacy")]
        crate::driver::Inner::Legacy(_) => Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "the current Monoio runtime is using the legacy driver",
        )),
    })
}

/// Bypass the application guard with a real NOP SQE and verify that the
/// kernel's installed restricted-ring policy independently rejects it.
#[cfg(all(
    target_os = "linux",
    feature = "iouring",
    feature = "sqring-security-test"
))]
pub fn attempt_kernel_bypass_nop() -> std::io::Result<()> {
    crate::driver::CURRENT.with(|driver| match driver {
        crate::driver::Inner::Uring(inner) => {
            let inner = unsafe { &mut *inner.get() };
            let entry = io_uring::opcode::Nop::new()
                .build()
                .user_data(u64::MAX);
            {
                let mut queue = inner.uring.submission();
                unsafe { queue.push(&entry) }.map_err(|_| {
                    std::io::Error::new(
                        std::io::ErrorKind::WouldBlock,
                        "io_uring submission queue is full",
                    )
                })?;
            }
            inner.uring.submit_and_wait(1)?;
            let mut completions = inner.uring.completion();
            let completion = completions
                .find(|completion| completion.user_data() == u64::MAX)
                .ok_or_else(|| std::io::Error::other("missing NOP policy-probe completion"))?;
            let result = completion.result();
            if result < 0 {
                Err(std::io::Error::from_raw_os_error(-result))
            } else {
                Err(std::io::Error::other(format!(
                    "restricted kernel ring unexpectedly executed NOP with result {result}"
                )))
            }
        }
        #[cfg(feature = "legacy")]
        crate::driver::Inner::Legacy(_) => Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "the current Monoio runtime is using the legacy driver",
        )),
    })
}

pub use crate::driver::op::is_legacy;

#[cfg(feature = "signal")]
mod ctrlc;
#[cfg(feature = "signal")]
pub use self::ctrlc::{CtrlC, Error as CtrlCError};

#[cfg(feature = "utils")]
mod bind_to_cpu_set;
#[cfg(feature = "utils")]
pub use bind_to_cpu_set::{bind_to_cpu_set, BindError};
