//! Detect if current platform support io_uring.

#[cfg(all(target_os = "linux", feature = "iouring"))]
macro_rules! err_to_false {
    ($e: expr) => {
        match $e {
            Ok(x) => x,
            Err(_) => {
                return false;
            }
        }
    };
}
#[cfg(all(target_os = "linux", feature = "iouring"))]
fn detect_uring_inner() -> bool {
    let val = std::env::var("MONOIO_FORCE_LEGACY_DRIVER");
    match val {
        Ok(v) if matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes") => {
            return false;
        }
        _ => {}
    }

    // SQRing's atomic snapshot publication requires RenameAt, introduced in
    // Linux 5.11. Version-gating before io_uring_setup also gives older Linux
    // hosts the same deliberate legacy path as other Unix platforms.
    if !linux_kernel_at_least(5, 11) {
        return false;
    }

    use io_uring::opcode::*;
    auto_const_array::auto_const_array! {
        const USED_OP: [u8; _] = [
            Accept::CODE,
            AsyncCancel::CODE,
            Close::CODE,
            Connect::CODE,
            Fsync::CODE,
            OpenAt::CODE,
            PollAdd::CODE,
            ProvideBuffers::CODE,
            Read::CODE,
            ReadFixed::CODE,
            Readv::CODE,
            Recv::CODE,
            Send::CODE,
            SendMsg::CODE,
            RecvMsg::CODE,
            #[cfg(feature = "splice")]
            Splice::CODE,
            Timeout::CODE,
            Write::CODE,
            WriteFixed::CODE,
            Writev::CODE,
            RenameAt::CODE,
        ];
    }

    let uring = err_to_false!(io_uring::IoUring::new(2));
    let mut probe = io_uring::Probe::new();
    err_to_false!(uring.submitter().register_probe(&mut probe));
    if !USED_OP.iter().all(|op| probe.is_supported(*op)) {
        return false;
    }

    // A supported fixed opcode is not enough: seccomp, memlock, or resource
    // policy may still reject buffer registration. Probe the largest table
    // shape SQRing creates (the RESP pool: 64 x 16 KiB), not merely the same
    // aggregate byte count in one iovec.
    let mut registration_probe = (0..64)
        .map(|_| vec![0_u8; 16 * 1024].into_boxed_slice())
        .collect::<Vec<_>>();
    let iovecs = registration_probe
        .iter_mut()
        .map(|allocation| libc::iovec {
            iov_base: allocation.as_mut_ptr().cast(),
            iov_len: allocation.len(),
        })
        .collect::<Vec<_>>();
    if unsafe { uring.submitter().register_buffers(&iovecs) }.is_err() {
        return false;
    }
    uring.submitter().unregister_buffers().is_ok()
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

/// Detect if current platform supports our needed uring ops.
#[cfg(all(target_os = "linux", feature = "iouring"))]
pub fn detect_uring() -> bool {
    static mut URING_SUPPORTED: bool = false;
    static INIT: std::sync::Once = std::sync::Once::new();

    unsafe {
        INIT.call_once(|| {
            URING_SUPPORTED = detect_uring_inner();
        });
        URING_SUPPORTED
    }
}

/// Detect if current platform supports our needed uring ops.
#[cfg(not(all(target_os = "linux", feature = "iouring")))]
pub fn detect_uring() -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[cfg(all(target_os = "linux", feature = "iouring"))]
    #[test]
    fn test_detect() {
        assert!(
            super::detect_uring(),
            "io_uring or ops not supported on current platform"
        )
    }
}
