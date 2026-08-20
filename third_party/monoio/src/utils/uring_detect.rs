//! Detect whether the current platform supports SQRing's restricted io_uring
//! policy, and retain the reason when it does not.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Result of probing the complete SQRing restricted-ring contract.
pub enum UringCapability {
    /// Every required operation and restriction is available.
    Available,
    /// The operator explicitly selected the legacy driver.
    ForcedLegacy,
    /// This target cannot use io_uring.
    UnsupportedPlatform,
    /// The kernel predates SQRing's Linux 5.11 minimum.
    KernelTooOld,
    /// `io_uring_setup` was denied with `EPERM`, normally by seccomp.
    SetupBlocked,
    /// `io_uring_setup` failed for another reason.
    SetupFailed,
    /// The kernel operation probe could not be read.
    ProbeFailed,
    /// A required SQE opcode was absent from the kernel probe.
    MissingOpcode(u8),
    /// The kernel could not install or enable SQRing's restrictions.
    RestrictionsUnavailable,
    /// The opt-in production-shape fixed-buffer probe failed.
    BufferRegistrationUnavailable,
}

impl UringCapability {
    /// Returns true only when the restricted native driver can start.
    pub const fn is_available(self) -> bool {
        matches!(self, Self::Available)
    }
}

#[cfg(all(target_os = "linux", feature = "iouring"))]
fn detect_uring_inner() -> UringCapability {
    if std::env::var("MONOIO_FORCE_LEGACY_DRIVER")
        .is_ok_and(|value| matches!(value.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
    {
        return UringCapability::ForcedLegacy;
    }

    #[cfg(feature = "sqring-security-test")]
    {
        // Test-only process seam. It is absent from production builds and each
        // test invokes it in a fresh child before capability caching.
        if std::env::var("SQRING_TEST_BLOCK_IO_URING_SETUP").is_ok_and(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        }) {
            return UringCapability::SetupBlocked;
        }
    }

    // SQRing's atomic snapshot publication requires RenameAt, introduced in
    // Linux 5.11. Older Linux hosts deliberately use the legacy path.
    if !linux_kernel_at_least(5, 11) {
        return UringCapability::KernelTooOld;
    }

    let mut builder = io_uring::IoUring::builder();
    builder.setup_r_disabled();
    let ring = match builder.build(2) {
        Ok(ring) => ring,
        Err(error) if error.raw_os_error() == Some(libc::EPERM) => {
            return UringCapability::SetupBlocked;
        }
        Err(_) => return UringCapability::SetupFailed,
    };

    let mut probe = io_uring::Probe::new();
    if ring.submitter().register_probe(&mut probe).is_err() {
        return UringCapability::ProbeFailed;
    }
    if let Some(opcode) = crate::driver::uring::security::SQE_OPS
        .iter()
        .copied()
        .find(|opcode| !probe.is_supported(*opcode))
    {
        return UringCapability::MissingOpcode(opcode);
    }
    if crate::driver::uring::security::enable_restricted_ring(&ring).is_err() {
        return UringCapability::RestrictionsUnavailable;
    }

    #[cfg(feature = "sqring-registered-buffers")]
    {
        // Probe the largest production table shape (RESP: 64 x 16 KiB).
        let mut allocations = (0..64)
            .map(|_| vec![0_u8; 16 * 1024].into_boxed_slice())
            .collect::<Vec<_>>();
        let iovecs = allocations
            .iter_mut()
            .map(|allocation| libc::iovec {
                iov_base: allocation.as_mut_ptr().cast(),
                iov_len: allocation.len(),
            })
            .collect::<Vec<_>>();
        if unsafe { ring.submitter().register_buffers(&iovecs) }.is_err()
            || ring.submitter().unregister_buffers().is_err()
        {
            return UringCapability::BufferRegistrationUnavailable;
        }
    }

    UringCapability::Available
}

#[cfg(all(target_os = "linux", feature = "iouring"))]
fn linux_kernel_at_least(required_major: u64, required_minor: u64) -> bool {
    let mut uts = std::mem::MaybeUninit::<libc::utsname>::zeroed();
    if unsafe { libc::uname(uts.as_mut_ptr()) } != 0 {
        return false;
    }
    let uts = unsafe { uts.assume_init() };
    let release = unsafe { std::ffi::CStr::from_ptr(uts.release.as_ptr()) };
    let Ok(release) = release.to_str() else {
        return false;
    };
    let mut numbers = release.split('.').filter_map(|part| {
        part.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u64>()
            .ok()
    });
    let Some(major) = numbers.next() else {
        return false;
    };
    let minor = numbers.next().unwrap_or(0);
    (major, minor) >= (required_major, required_minor)
}

#[cfg(all(target_os = "linux", feature = "iouring"))]
/// Return the cached restricted-ring capability for this process.
pub fn uring_capability() -> UringCapability {
    static CAPABILITY: std::sync::OnceLock<UringCapability> = std::sync::OnceLock::new();
    *CAPABILITY.get_or_init(detect_uring_inner)
}

#[cfg(not(all(target_os = "linux", feature = "iouring")))]
/// Return the cached restricted-ring capability for this process.
pub const fn uring_capability() -> UringCapability {
    UringCapability::UnsupportedPlatform
}

/// Detect if the current platform supports SQRing's needed restricted ring.
pub fn detect_uring() -> bool {
    uring_capability().is_available()
}

#[cfg(test)]
mod tests {
    #[cfg(all(target_os = "linux", feature = "iouring"))]
    #[test]
    fn test_detect() {
        assert_eq!(
            super::uring_capability(),
            super::UringCapability::Available,
            "restricted io_uring or its required operations are unavailable"
        )
    }
}
