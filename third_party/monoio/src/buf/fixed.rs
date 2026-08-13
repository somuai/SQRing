use std::{
    cell::{Cell, RefCell, UnsafeCell},
    io,
    ops::Deref,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

thread_local! {
    static SHARED_REGISTRY: RefCell<std::rc::Weak<RegistryInner>> = const {
        RefCell::new(std::rc::Weak::new())
    };
}

use super::{IoBuf, IoBufMut};

static FIXED_READS: AtomicU64 = AtomicU64::new(0);
static FIXED_WRITES: AtomicU64 = AtomicU64::new(0);
static REGISTRATIONS: AtomicU64 = AtomicU64::new(0);
static UNREGISTRATIONS: AtomicU64 = AtomicU64::new(0);

/// Cumulative process counters proving which registered operations ran.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FixedIoStats {
    /// Submitted `ReadFixed` operations.
    pub fixed_reads: u64,
    /// Submitted `WriteFixed` operations.
    pub fixed_writes: u64,
    /// Successful kernel buffer-table registrations.
    pub registrations: u64,
    /// Successful kernel buffer-table unregistrations.
    pub unregistrations: u64,
}

/// Returns cumulative registered-buffer activity counters.
pub fn fixed_io_stats() -> FixedIoStats {
    FixedIoStats {
        fixed_reads: FIXED_READS.load(Ordering::Relaxed),
        fixed_writes: FIXED_WRITES.load(Ordering::Relaxed),
        registrations: REGISTRATIONS.load(Ordering::Relaxed),
        unregistrations: UNREGISTRATIONS.load(Ordering::Relaxed),
    }
}

#[allow(dead_code)]
pub(crate) fn count_fixed_read() {
    FIXED_READS.fetch_add(1, Ordering::Relaxed);
}

#[allow(dead_code)]
pub(crate) fn count_fixed_write() {
    FIXED_WRITES.fetch_add(1, Ordering::Relaxed);
}

struct RegistryInner {
    allocations: Vec<UnsafeCell<Box<[u8]>>>,
    leased: Vec<Cell<bool>>,
    driver_id: u64,
    native: bool,
}

impl Drop for RegistryInner {
    fn drop(&mut self) {
        if self.native {
            if crate::driver::unregister_fixed_buffers(self.driver_id).is_ok() {
                UNREGISTRATIONS.fetch_add(1, Ordering::Relaxed);
            } else {
                // The kernel still references these pages. Leaking only on
                // this exceptional teardown path is required for safety; ring
                // destruction subsequently releases the kernel references.
                for allocation in self.allocations.drain(..) {
                    std::mem::forget(allocation.into_inner());
                }
            }
        }
    }
}

/// Ring-local owned fixed-buffer table.
///
/// Construct and drop it inside the runtime that performs the I/O. At most one
/// table can be registered on one io_uring instance. Legacy runtimes retain the
/// same allocations but submit ordinary operations.
#[derive(Clone)]
pub struct FixedBufferRegistry {
    inner: Rc<RegistryInner>,
}

impl FixedBufferRegistry {
    /// Allocates `count` equal-sized buffers and registers them when the
    /// current runtime is backed by io_uring.
    pub fn new(count: u16, buffer_size: usize) -> io::Result<Self> {
        if count == 0 || buffer_size == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "fixed buffer count and size must be positive",
            ));
        }
        let allocations = (0..count)
            .map(|_| UnsafeCell::new(vec![0_u8; buffer_size].into_boxed_slice()))
            .collect::<Vec<_>>();
        let iovecs = allocations
            .iter()
            .map(|allocation| {
                // The boxed allocations are stable and remain owned by the Rc
                // until the table is unregistered in RegistryInner::drop.
                let allocation = unsafe { &mut *allocation.get() };
                libc::iovec {
                    iov_base: allocation.as_mut_ptr().cast(),
                    iov_len: allocation.len(),
                }
            })
            .collect::<Vec<_>>();
        let registration = crate::driver::register_fixed_buffers(&iovecs)?;
        if registration.native {
            REGISTRATIONS.fetch_add(1, Ordering::Relaxed);
        }
        Ok(Self {
            inner: Rc::new(RegistryInner {
                allocations,
                leased: (0..count).map(|_| Cell::new(false)).collect(),
                driver_id: registration.driver_id,
                native: registration.native,
            }),
        })
    }

    /// Returns a thread/runtime-local shared table, creating and registering it
    /// on first use. This lets independent clients lease distinct entries from
    /// the one buffer table an io_uring instance supports.
    pub fn shared(count: u16, buffer_size: usize) -> io::Result<Self> {
        SHARED_REGISTRY.with(|slot| {
            if let Some(inner) = slot.borrow().upgrade() {
                if crate::driver::current_driver_id() != Some(inner.driver_id) {
                    // The thread may host sequential runtime generations. A
                    // table belongs to the exact driver that registered it,
                    // not merely to its OS thread.
                } else if inner.allocations.len() < usize::from(count)
                    || inner
                        .allocations
                        .first()
                        .is_none_or(|allocation| unsafe { (&*allocation.get()).len() < buffer_size })
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "existing shared fixed-buffer table is smaller than requested",
                    ));
                } else {
                    return Ok(Self { inner });
                }
            }
            let registry = Self::new(count, buffer_size)?;
            *slot.borrow_mut() = Rc::downgrade(&registry.inner);
            Ok(registry)
        })
    }

    /// Whether this table was registered with the kernel rather than retained
    /// only for the legacy fallback.
    pub fn is_kernel_registered(&self) -> bool {
        self.inner.native
    }

    /// Number of buffers in the table.
    pub fn count(&self) -> usize {
        self.inner.allocations.len()
    }

    /// Exclusively checks out one buffer until its returned handle is dropped.
    pub fn acquire(&self, index: u16) -> Option<FixedBuf> {
        let leased = self.inner.leased.get(usize::from(index))?;
        if leased.replace(true) {
            return None;
        }
        Some(FixedBuf {
            inner: self.inner.clone(),
            index,
            initialized: 0,
        })
    }

    /// Checks out the first currently available entry.
    pub fn acquire_any(&self) -> Option<FixedBuf> {
        (0..self.count())
            .find_map(|index| self.acquire(u16::try_from(index).expect("table count is u16")))
    }
}

/// Exclusive owned handle to one registered allocation.
pub struct FixedBuf {
    inner: Rc<RegistryInner>,
    index: u16,
    initialized: usize,
}

impl FixedBuf {
    /// Registered allocation size.
    pub fn capacity(&self) -> usize {
        self.allocation().len()
    }

    /// Marks the allocation empty before a read.
    pub fn clear(&mut self) {
        self.initialized = 0;
    }

    /// Copies initialized write bytes into the stable allocation.
    pub fn copy_from_slice(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > self.capacity() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "payload exceeds fixed buffer capacity",
            ));
        }
        self.allocation_mut()[..bytes.len()].copy_from_slice(bytes);
        self.initialized = bytes.len();
        Ok(())
    }

    fn allocation(&self) -> &[u8] {
        unsafe { &*self.inner.allocations[usize::from(self.index)].get() }
    }

    fn allocation_mut(&mut self) -> &mut [u8] {
        unsafe { &mut *self.inner.allocations[usize::from(self.index)].get() }
    }
}

impl Deref for FixedBuf {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        &self.allocation()[..self.initialized]
    }
}

impl Drop for FixedBuf {
    fn drop(&mut self) {
        self.inner.leased[usize::from(self.index)].set(false);
    }
}

unsafe impl IoBuf for FixedBuf {
    fn read_ptr(&self) -> *const u8 {
        self.allocation().as_ptr()
    }

    fn bytes_init(&self) -> usize {
        self.initialized
    }

    fn fixed_index(&self) -> Option<u16> {
        (self.inner.native
            && crate::driver::current_driver_id() == Some(self.inner.driver_id))
        .then_some(self.index)
    }
}

unsafe impl IoBufMut for FixedBuf {
    fn write_ptr(&mut self) -> *mut u8 {
        self.allocation_mut().as_mut_ptr()
    }

    fn bytes_total(&mut self) -> usize {
        self.capacity()
    }

    unsafe fn set_init(&mut self, pos: usize) {
        self.initialized = pos;
    }

    fn fixed_index(&self) -> Option<u16> {
        (self.inner.native
            && crate::driver::current_driver_id() == Some(self.inner.driver_id))
        .then_some(self.index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_tables_and_fixed_indices_are_bound_to_one_runtime_instance() {
        let mut first_runtime = crate::RuntimeBuilder::<crate::FusionDriver>::new()
            .build()
            .unwrap();
        let (first_registry, first_buffer) = first_runtime.block_on(async {
            let registry = FixedBufferRegistry::shared(1, 64).unwrap();
            let buffer = registry.acquire(0).unwrap();
            assert_eq!(
                IoBuf::fixed_index(&buffer).is_some(),
                registry.inner.native
            );
            (registry, buffer)
        });
        let first_driver_id = first_registry.inner.driver_id;

        let mut second_runtime = crate::RuntimeBuilder::<crate::FusionDriver>::new()
            .build()
            .unwrap();
        let (second_registry, first_buffer) = second_runtime.block_on(async move {
            assert_eq!(IoBuf::fixed_index(&first_buffer), None);
            let registry = FixedBufferRegistry::shared(1, 64).unwrap();
            assert_ne!(registry.inner.driver_id, first_driver_id);
            (registry, first_buffer)
        });

        second_runtime.block_on(async move { drop(second_registry) });
        first_runtime.block_on(async move {
            drop(first_buffer);
            drop(first_registry);
        });
    }
}
