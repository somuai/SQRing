use std::sync::atomic::{AtomicU64, Ordering};

static IO_URING_OPERATIONS: AtomicU64 = AtomicU64::new(0);
static LEGACY_OPERATIONS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
/// Process-wide counts of operations attempted by each runtime driver.
pub struct RuntimeOperationStats {
    /// SQEs accepted by SQRing's application policy for io_uring submission.
    pub io_uring: u64,
    /// Legacy epoll/kqueue-backed syscall attempts.
    pub legacy: u64,
}

/// Return process-wide runtime operation counters.
pub fn runtime_operation_stats() -> RuntimeOperationStats {
    RuntimeOperationStats {
        io_uring: IO_URING_OPERATIONS.load(Ordering::Relaxed),
        legacy: LEGACY_OPERATIONS.load(Ordering::Relaxed),
    }
}

#[cfg(all(target_os = "linux", feature = "iouring"))]
pub(crate) fn record_iouring_operation() {
    IO_URING_OPERATIONS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn record_legacy_operation() {
    LEGACY_OPERATIONS.fetch_add(1, Ordering::Relaxed);
}
