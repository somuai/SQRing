//! Crash-safe, per-shard persistence for SQRing's native memory state.
//!
//! The crate deliberately has no knowledge of Redis or Dragonfly. A
//! `PersistentMemory` is owned by exactly one existing shard runtime.

use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use monoio::buf::FixedBufferRegistry;
use monoio::fs::{self, File, OpenOptions};
use prometheus::{exponential_buckets, HistogramOpts, HistogramVec};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqring_memory::{
    CacheLookup, CacheWrite, MemoryCapacityLimits, MemoryError, MemoryImageSize, MemoryRecord,
    MemoryStore, MemoryStoreConfig, MemoryStoreImage, RecordId, RecordInput, RetrievedRecord,
    StoredCacheEntry, ToolCallCacheKey,
};
use thiserror::Error;
use time::OffsetDateTime;

const WAL_MAGIC: &[u8; 8] = b"SQRWAL01";
const SNAPSHOT_MAGIC: &[u8; 8] = b"SQRSNP01";
const FORMAT_VERSION: u16 = 1;
const HEADER_LEN: usize = 8 + 2 + 4 + 8 + 4;
const TRAILER_LEN: usize = 4;
pub const MAX_FRAME_PAYLOAD: usize = 8 * 1024 * 1024;
pub const MAX_SNAPSHOT_PAYLOAD: usize = 512 * 1024 * 1024;
const WAL_FIXED_BUFFER_SIZE: usize = 64 * 1024;
const AUTO_CHECKPOINT_WAL_BYTES: u64 = 64 * 1024 * 1024;

#[cfg(all(test, unix))]
fn diagnostic_process_high_water_bytes() -> usize {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: getrusage initializes the output when it returns zero.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
        return 0;
    }
    // SAFETY: the successful call initialized the output above.
    let units = usize::try_from(unsafe { usage.assume_init() }.ru_maxrss).unwrap_or(0);
    if cfg!(target_os = "macos") {
        units
    } else {
        units.saturating_mul(1024)
    }
}

static PERSISTENCE_METRICS: std::sync::OnceLock<PersistenceMetrics> = std::sync::OnceLock::new();

#[derive(Clone)]
pub struct PersistenceMetrics {
    pub wal_write_latency: HistogramVec,
    pub snapshot_duration: HistogramVec,
}

pub fn persistence_metrics() -> &'static PersistenceMetrics {
    PERSISTENCE_METRICS.get_or_init(|| {
        let buckets = exponential_buckets(0.000_01, 2.0, 20).expect("valid histogram buckets");
        PersistenceMetrics {
            wal_write_latency: HistogramVec::new(
                HistogramOpts::new(
                    "sqring_wal_write_latency_seconds",
                    "WAL append and durability-barrier latency",
                )
                .buckets(buckets.clone()),
                &["shard"],
            )
            .expect("static WAL metric definition is valid"),
            snapshot_duration: HistogramVec::new(
                HistogramOpts::new(
                    "sqring_snapshot_duration_seconds",
                    "Atomic snapshot publication duration",
                )
                .buckets(buckets),
                &["shard"],
            )
            .expect("static snapshot metric definition is valid"),
        }
    })
}
const MAX_WAL_FILE_BYTES: u64 =
    AUTO_CHECKPOINT_WAL_BYTES + MAX_FRAME_PAYLOAD as u64 + HEADER_LEN as u64 + TRAILER_LEN as u64;
const MAX_SNAPSHOT_FILE_BYTES: u64 =
    MAX_SNAPSHOT_PAYLOAD as u64 + HEADER_LEN as u64 + TRAILER_LEN as u64;
static NEXT_PERSISTENT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WalOperation {
    Record {
        expected_id: RecordId,
        input: RecordInput,
        created_at: OffsetDateTime,
    },
    RecordDelete {
        agent_id: String,
        record_id: RecordId,
    },
    CachePut {
        key: ToolCallCacheKey,
        result: Value,
        ttl_nanos: u64,
        now: OffsetDateTime,
    },
    CacheDelete {
        key: ToolCallCacheKey,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct WalFrame {
    pub shard_id: u32,
    pub sequence: u64,
    pub operation: WalOperation,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WalReplay {
    pub frames: Vec<WalFrame>,
    pub valid_len: usize,
    pub discarded_tail: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SnapshotPayload {
    sequence: u64,
    image: MemoryStoreImage,
}

#[derive(Serialize)]
struct SnapshotPayloadRef<'a> {
    sequence: u64,
    image: &'a MemoryStoreImage,
}

/// An opaque snapshot captured by one specific [`PersistentMemory`] instance.
///
/// Plans are intentionally neither constructible nor cloneable by callers: a
/// cut may be published at most once, and only by the instance that captured
/// it. Use [`SnapshotPlan::sequence`] to observe its WAL cutoff.
#[derive(Debug)]
pub struct SnapshotPlan {
    shard_id: u32,
    instance_id: u64,
    sequence: u64,
    image: MemoryStoreImage,
}

impl SnapshotPlan {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MutationResult {
    Record(MemoryRecord),
    RecordDeleted(bool),
    CachePut(CacheWrite),
    CacheDeleted(bool),
}

#[derive(Debug, Error)]
pub enum PersistError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("memory error: {0}")]
    Memory(#[from] MemoryError),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("WAL corruption at byte {offset}: {reason}")]
    CorruptWal { offset: usize, reason: String },
    #[error("snapshot corruption: {0}")]
    CorruptSnapshot(String),
    #[error("WAL sequence exhausted")]
    SequenceExhausted,
    #[error("persisted record ID {actual} did not match expected ID {expected}")]
    RecordIdMismatch {
        expected: RecordId,
        actual: RecordId,
    },
    #[error("duration cannot be represented as nanoseconds")]
    DurationOutOfRange,
    #[error("snapshot plan belongs to shard {actual}, expected {expected}")]
    WrongSnapshotShard { expected: u32, actual: u32 },
    #[error("snapshot plan belongs to another persistent-memory instance")]
    WrongSnapshotInstance,
    #[error("snapshot cutoff {plan} is older than already-published cutoff {published}")]
    StaleSnapshotPlan { plan: u64, published: u64 },
    #[error("snapshot cutoff {plan} is ahead of WAL sequence {current}")]
    FutureSnapshotPlan { plan: u64, current: u64 },
    #[error("native-memory snapshot requires {actual} bytes, limit is {limit} bytes")]
    SnapshotCapacityExceeded { actual: usize, limit: usize },
    #[error("WAL operation requires {actual} bytes, limit is {limit} bytes")]
    WalOperationCapacityExceeded { actual: usize, limit: usize },
    #[error("persistent-state invariant failed after durable WAL append: {0}")]
    Invariant(String),
}

impl PartialEq for PersistError {
    fn eq(&self, other: &Self) -> bool {
        self.to_string() == other.to_string()
    }
}

/// A shard-local memory store with write-ahead durability.
pub struct PersistentMemory {
    store: MemoryStore,
    wal: WalWriter,
    directory: PathBuf,
    instance_id: u64,
    published_snapshot_sequence: Option<u64>,
    last_commit_timings: PersistCommitTimings,
}

/// Stage timings for the most recent persistent mutation. Exposed so focused
/// diagnostics can separate validation/preflight, durability I/O, and derived
/// ANN maintenance rather than attributing total write latency to one stage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PersistCommitTimings {
    pub preflight: Duration,
    pub wal_sync: Duration,
    pub authoritative_apply: Duration,
    pub ann_update: Duration,
}

impl PersistentMemory {
    pub async fn recover(
        config: MemoryStoreConfig,
        directory: impl AsRef<Path>,
        shard_id: u32,
        now: OffsetDateTime,
    ) -> Result<Self, PersistError> {
        Self::recover_with_capacity_limits(
            config,
            MemoryCapacityLimits::default(),
            directory,
            shard_id,
            now,
        )
        .await
    }

    pub async fn recover_with_capacity_limits(
        config: MemoryStoreConfig,
        capacity_limits: MemoryCapacityLimits,
        directory: impl AsRef<Path>,
        shard_id: u32,
        now: OffsetDateTime,
    ) -> Result<Self, PersistError> {
        let directory = directory.as_ref().to_path_buf();
        if !directory.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "persistence directory must exist before starting its shard runtime",
            )
            .into());
        }

        let snapshot_path = snapshot_path(&directory, shard_id);
        #[cfg(test)]
        if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
            eprintln!(
                "recovery_hwm stage=start bytes={}",
                diagnostic_process_high_water_bytes()
            );
        }
        let snapshot_read_started = Instant::now();
        let snapshot = read_optional_bounded(&snapshot_path, MAX_SNAPSHOT_FILE_BYTES).await?;
        let snapshot_read_elapsed = snapshot_read_started.elapsed();
        #[cfg(test)]
        if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
            eprintln!(
                "recovery_hwm stage=snapshot_read bytes={}",
                diagnostic_process_high_water_bytes()
            );
        }
        let snapshot_decode_started = Instant::now();
        let (mut store, snapshot_sequence, has_snapshot) = match snapshot {
            Some(bytes) => {
                let payload = decode_snapshot(&bytes, shard_id)?;
                #[cfg(test)]
                if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
                    eprintln!(
                        "recovery_hwm stage=snapshot_decode bytes={}",
                        diagnostic_process_high_water_bytes()
                    );
                }
                if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
                    eprintln!(
                        "recovery_stage snapshot_read_us={} snapshot_decode_us={}",
                        snapshot_read_elapsed.as_micros(),
                        snapshot_decode_started.elapsed().as_micros()
                    );
                }
                (
                    // This temporary store exists only to validate and replay
                    // the WAL. Its derived ANN graph would be discarded by the
                    // final time-cut import below, so do not build it twice.
                    MemoryStore::from_image_for_validation_with_capacity_limits(
                        config.clone(),
                        payload.image,
                        now,
                        capacity_limits,
                    )?,
                    payload.sequence,
                    true,
                )
            }
            None => (
                MemoryStore::new_with_capacity_limits(config.clone(), capacity_limits)?,
                0,
                false,
            ),
        };
        let first_import_elapsed = snapshot_decode_started.elapsed();
        #[cfg(test)]
        if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
            eprintln!(
                "recovery_hwm stage=validation_import bytes={}",
                diagnostic_process_high_water_bytes()
            );
        }

        let path = wal_path(&directory, shard_id);
        let wal_read_started = Instant::now();
        let bytes = read_optional_bounded(&path, MAX_WAL_FILE_BYTES)
            .await?
            .unwrap_or_default();
        let wal_read_elapsed = wal_read_started.elapsed();
        let first_sequence = wal_first_sequence(&bytes)?.unwrap_or_else(|| {
            snapshot_sequence
                .checked_add(1)
                .unwrap_or(snapshot_sequence)
        });
        if snapshot_sequence == 0 && !bytes.is_empty() && first_sequence != 1 {
            return Err(corrupt(
                0,
                "WAL without a snapshot must start at sequence 1",
            ));
        }
        if first_sequence > snapshot_sequence.saturating_add(1) {
            return Err(corrupt(0, "WAL starts after the snapshot replay boundary"));
        }
        let wal_decode_started = Instant::now();
        let replay = decode_wal(&bytes, shard_id, first_sequence)?;
        let wal_decode_elapsed = wal_decode_started.elapsed();
        let wal_apply_started = Instant::now();
        let mut applied_frames = 0usize;
        for frame in &replay.frames {
            if frame.sequence > snapshot_sequence {
                apply_operation(&mut store, &frame.operation)?;
                applied_frames += 1;
            }
        }
        let wal_apply_elapsed = wal_apply_started.elapsed();
        #[cfg(test)]
        if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
            eprintln!(
                "recovery_hwm stage=wal_apply bytes={}",
                diagnostic_process_high_water_bytes()
            );
        }
        // Replay uses the original operation timestamps to reproduce absolute
        // expiries. Re-importing at recovery time removes entries whose
        // deadline passed while the process was down and rebuilds hot state.
        let export_started = Instant::now();
        let recovered_image = store.export_image_at(now);
        let export_elapsed = export_started.elapsed();
        #[cfg(test)]
        if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
            eprintln!(
                "recovery_hwm stage=image_export bytes={}",
                diagnostic_process_high_water_bytes()
            );
        }
        let last_sequence = replay
            .frames
            .last()
            .map_or(snapshot_sequence, |frame| frame.sequence);
        let capacity_started = Instant::now();
        ensure_snapshot_capacity(last_sequence, &recovered_image)?;
        let capacity_elapsed = capacity_started.elapsed();
        let second_import_started = Instant::now();
        store = MemoryStore::from_image_with_capacity_limits(
            config.clone(),
            recovered_image,
            now,
            capacity_limits,
        )?;
        let second_import_elapsed = second_import_started.elapsed();
        #[cfg(test)]
        if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
            eprintln!(
                "recovery_hwm stage=serving_ann_import bytes={}",
                diagnostic_process_high_water_bytes()
            );
        }
        if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
            eprintln!(
                "recovery_stage first_import_total_us={} wal_read_us={} wal_decode_us={} wal_apply_us={} wal_applied_frames={} export_us={} capacity_check_us={} second_import_us={}",
                first_import_elapsed.as_micros(),
                wal_read_elapsed.as_micros(),
                wal_decode_elapsed.as_micros(),
                wal_apply_elapsed.as_micros(),
                applied_frames,
                export_elapsed.as_micros(),
                capacity_elapsed.as_micros(),
                second_import_elapsed.as_micros()
            );
        }
        if replay.discarded_tail {
            rewrite_file_atomically(&path, &bytes[..replay.valid_len], true).await?;
        }
        let wal = WalWriter::open(path, shard_id, last_sequence, replay.valid_len as u64).await?;

        Ok(Self {
            store,
            wal,
            directory,
            instance_id: next_persistent_instance_id(),
            published_snapshot_sequence: has_snapshot.then_some(snapshot_sequence),
            last_commit_timings: PersistCommitTimings::default(),
        })
    }

    pub fn store(&self) -> &MemoryStore {
        &self.store
    }

    pub fn shard_id(&self) -> u32 {
        self.wal.shard_id
    }

    pub fn last_commit_timings(&self) -> PersistCommitTimings {
        self.last_commit_timings
    }

    pub fn last_sequence(&self) -> u64 {
        self.wal.last_sequence
    }

    pub fn next_record_id(&self) -> RecordId {
        self.store.next_record_id()
    }

    /// Reads episodic state without exposing a mutable WAL-bypass handle.
    pub fn retrieve(
        &mut self,
        agent_id: &str,
        query_vector: Option<&[f32]>,
        limit: usize,
    ) -> Result<Vec<RetrievedRecord>, PersistError> {
        self.store
            .retrieve(agent_id, query_vector, limit)
            .map_err(Into::into)
    }

    /// Reads the authoritative cache while preserving its normal expiry
    /// cleanup, without exposing a mutable WAL-bypass handle.
    pub fn cache_get_at(
        &mut self,
        key: &ToolCallCacheKey,
        now: OffsetDateTime,
    ) -> Result<CacheLookup, PersistError> {
        self.store.cache_get_at(key, now).map_err(Into::into)
    }

    /// Whether this shard's WAL slab is registered with its io_uring instance.
    pub fn wal_uses_kernel_registered_buffers(&self) -> bool {
        self.wal
            .fixed_buffers
            .as_ref()
            .is_some_and(FixedBufferRegistry::is_kernel_registered)
    }

    pub async fn record_at(
        &mut self,
        input: RecordInput,
        created_at: OffsetDateTime,
    ) -> Result<MemoryRecord, PersistError> {
        let expected_id = self.store.next_record_id();
        let operation = WalOperation::Record {
            expected_id,
            input,
            created_at,
        };
        match self.commit(operation, created_at).await? {
            MutationResult::Record(record) => Ok(record),
            _ => unreachable!("record operation returns a record"),
        }
    }

    pub async fn record_delete(
        &mut self,
        agent_id: impl Into<String>,
        record_id: RecordId,
        now: OffsetDateTime,
    ) -> Result<bool, PersistError> {
        let operation = WalOperation::RecordDelete {
            agent_id: agent_id.into(),
            record_id,
        };
        match self.commit(operation, now).await? {
            MutationResult::RecordDeleted(deleted) => Ok(deleted),
            _ => unreachable!("record-delete operation returns a boolean"),
        }
    }

    pub async fn cache_put_at(
        &mut self,
        key: ToolCallCacheKey,
        result: Value,
        ttl: Duration,
        now: OffsetDateTime,
    ) -> Result<CacheWrite, PersistError> {
        let ttl_nanos =
            u64::try_from(ttl.as_nanos()).map_err(|_| PersistError::DurationOutOfRange)?;
        let operation = WalOperation::CachePut {
            key,
            result,
            ttl_nanos,
            now,
        };
        match self.commit(operation, now).await? {
            MutationResult::CachePut(write) => Ok(write),
            _ => unreachable!("cache-put operation returns CacheWrite"),
        }
    }

    pub async fn cache_delete(
        &mut self,
        key: ToolCallCacheKey,
        now: OffsetDateTime,
    ) -> Result<bool, PersistError> {
        match self.commit(WalOperation::CacheDelete { key }, now).await? {
            MutationResult::CacheDeleted(deleted) => Ok(deleted),
            _ => unreachable!("cache-delete operation returns a boolean"),
        }
    }

    async fn commit(
        &mut self,
        operation: WalOperation,
        now: OffsetDateTime,
    ) -> Result<MutationResult, PersistError> {
        self.commit_with_checkpoint_threshold(operation, now, AUTO_CHECKPOINT_WAL_BYTES)
            .await
    }

    async fn commit_with_checkpoint_threshold(
        &mut self,
        operation: WalOperation,
        now: OffsetDateTime,
        checkpoint_threshold: u64,
    ) -> Result<MutationResult, PersistError> {
        self.commit_with_limits(operation, now, checkpoint_threshold, MAX_SNAPSHOT_PAYLOAD)
            .await
    }

    async fn commit_with_limits(
        &mut self,
        operation: WalOperation,
        now: OffsetDateTime,
        checkpoint_threshold: u64,
        snapshot_limit: usize,
    ) -> Result<MutationResult, PersistError> {
        self.last_commit_timings = PersistCommitTimings::default();
        let preflight_started = Instant::now();
        // The store was fully validated at recovery. Preview the affected delta
        // without mutation; rejected operations never reach the durable WAL.
        self.store.purge_expired_at(now);
        let (expected, image_size) = preview_operation(&self.store, &operation)?;
        let operation_bytes = serde_json::to_vec(&operation)?;
        if operation_bytes.len() > MAX_FRAME_PAYLOAD {
            return Err(PersistError::WalOperationCapacityExceeded {
                actual: operation_bytes.len(),
                limit: MAX_FRAME_PAYLOAD,
            });
        }
        let next_sequence = self
            .wal
            .last_sequence
            .checked_add(1)
            .ok_or(PersistError::SequenceExhausted)?;
        let snapshot_bytes = snapshot_payload_len(next_sequence, image_size)?;
        if snapshot_bytes > snapshot_limit {
            return Err(PersistError::SnapshotCapacityExceeded {
                actual: snapshot_bytes,
                limit: snapshot_limit,
            });
        }
        self.last_commit_timings.preflight = preflight_started.elapsed();

        // Checkpoint the already-acknowledged prefix before appending the new
        // operation. A snapshot failure therefore cannot return an error for a
        // mutation that was nevertheless durably appended and applied.
        if self.wal.offset >= checkpoint_threshold {
            let plan = self.begin_snapshot(now);
            self.publish_snapshot(plan).await?;
        }

        let wal_started = Instant::now();
        self.wal.append(&operation).await?;
        self.last_commit_timings.wal_sync = wal_started.elapsed();
        persistence_metrics()
            .wal_write_latency
            .with_label_values(&[&self.wal.shard_id.to_string()])
            .observe(wal_started.elapsed().as_secs_f64());
        let apply_started = Instant::now();
        let actual = apply_operation(&mut self.store, &operation)
            .map_err(|error| PersistError::Invariant(error.to_string()))?;
        self.last_commit_timings.authoritative_apply = apply_started.elapsed();
        self.last_commit_timings.ann_update = self.store.last_ann_update_duration();
        if actual != expected {
            return Err(PersistError::Invariant(
                "preflight result did not match authoritative application".to_owned(),
            ));
        }
        Ok(actual)
    }

    pub fn begin_snapshot(&self, now: OffsetDateTime) -> SnapshotPlan {
        SnapshotPlan {
            shard_id: self.wal.shard_id,
            instance_id: self.instance_id,
            sequence: self.wal.last_sequence,
            image: self.store.export_image_at(now),
        }
    }

    pub async fn publish_snapshot(&mut self, plan: SnapshotPlan) -> Result<(), PersistError> {
        let snapshot_started = std::time::Instant::now();
        if plan.shard_id != self.wal.shard_id {
            return Err(PersistError::WrongSnapshotShard {
                expected: self.wal.shard_id,
                actual: plan.shard_id,
            });
        }
        if plan.instance_id != self.instance_id {
            return Err(PersistError::WrongSnapshotInstance);
        }
        if let Some(published) = self.published_snapshot_sequence {
            if plan.sequence <= published {
                return Err(PersistError::StaleSnapshotPlan {
                    plan: plan.sequence,
                    published,
                });
            }
        }
        if plan.sequence > self.wal.last_sequence {
            return Err(PersistError::FutureSnapshotPlan {
                plan: plan.sequence,
                current: self.wal.last_sequence,
            });
        }
        let payload = SnapshotPayload {
            sequence: plan.sequence,
            image: plan.image,
        };
        let encode_started = Instant::now();
        let bytes = encode_snapshot(self.wal.shard_id, &payload)?;
        let encode_us = encode_started.elapsed().as_micros();
        let path = snapshot_path(&self.directory, self.wal.shard_id);
        let publish_io_started = Instant::now();
        rewrite_file_atomically(&path, &bytes, true).await?;
        let publish_io_us = publish_io_started.elapsed().as_micros();
        let compact_started = Instant::now();
        self.wal.compact_after(plan.sequence).await?;
        if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
            eprintln!(
                "checkpoint_stage encode_us={encode_us} publish_io_us={publish_io_us} wal_compact_us={} total_us={}",
                compact_started.elapsed().as_micros(), snapshot_started.elapsed().as_micros()
            );
        }
        self.published_snapshot_sequence = Some(plan.sequence);
        persistence_metrics()
            .snapshot_duration
            .with_label_values(&[&self.wal.shard_id.to_string()])
            .observe(snapshot_started.elapsed().as_secs_f64());
        Ok(())
    }
}

struct WalWriter {
    file: Option<File>,
    fixed_buffers: Option<FixedBufferRegistry>,
    path: PathBuf,
    shard_id: u32,
    last_sequence: u64,
    offset: u64,
}

impl WalWriter {
    async fn open(
        path: PathBuf,
        shard_id: u32,
        last_sequence: u64,
        offset: u64,
    ) -> Result<Self, PersistError> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&path)
            .await?;
        if offset == 0 {
            file.sync_all().await?;
            sync_parent_directory(&path).await?;
        }
        #[cfg(feature = "registered-buffers")]
        let fixed_buffers = Some(FixedBufferRegistry::new(1, WAL_FIXED_BUFFER_SIZE)?);
        #[cfg(not(feature = "registered-buffers"))]
        let fixed_buffers = None;
        Ok(Self {
            file: Some(file),
            fixed_buffers,
            path,
            shard_id,
            last_sequence,
            offset,
        })
    }

    async fn append(&mut self, operation: &WalOperation) -> Result<u64, PersistError> {
        let sequence = self
            .last_sequence
            .checked_add(1)
            .ok_or(PersistError::SequenceExhausted)?;
        let frame = WalFrame {
            shard_id: self.shard_id,
            sequence,
            operation: operation.clone(),
        };
        let bytes = encode_wal_frame(&frame)?;
        let file = self.file.as_ref().expect("open WAL file");
        let written_len = bytes.len();
        if written_len <= WAL_FIXED_BUFFER_SIZE && self.fixed_buffers.is_some() {
            let mut fixed = self
                .fixed_buffers
                .as_ref()
                .and_then(|registry| registry.acquire(0))
                .expect("serialized shard writes cannot overlap their fixed buffer");
            fixed.copy_from_slice(&bytes)?;
            let (result, _) = file.write_all_at(fixed, self.offset).await;
            result?;
        } else {
            let (result, _) = file.write_all_at(bytes, self.offset).await;
            result?;
        }
        file.sync_data().await?;
        self.offset += written_len as u64;
        self.last_sequence = sequence;
        Ok(sequence)
    }

    async fn compact_after(&mut self, cutoff: u64) -> Result<(), PersistError> {
        let bytes = read_optional_bounded(&self.path, MAX_WAL_FILE_BYTES)
            .await?
            .unwrap_or_default();
        let first_sequence = wal_first_sequence(&bytes)?.unwrap_or(cutoff.saturating_add(1));
        let replay = decode_wal(&bytes, self.shard_id, first_sequence)?;
        let mut suffix = Vec::new();
        for frame in replay.frames.iter().filter(|frame| frame.sequence > cutoff) {
            suffix.extend_from_slice(&encode_wal_frame(frame)?);
        }
        rewrite_file_atomically(&self.path, &suffix, true).await?;
        let replacement = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&self.path)
            .await?;
        let previous = self.file.replace(replacement).expect("open WAL file");
        self.offset = suffix.len() as u64;
        previous.close().await?;
        Ok(())
    }
}

fn next_persistent_instance_id() -> u64 {
    let id = NEXT_PERSISTENT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
    assert_ne!(id, 0, "persistent-memory instance ID space exhausted");
    id
}

pub fn encode_wal_frame(frame: &WalFrame) -> Result<Vec<u8>, PersistError> {
    let payload = serde_json::to_vec(&frame.operation)?;
    encode_frame(WAL_MAGIC, frame.shard_id, frame.sequence, &payload)
}

pub fn decode_wal(
    bytes: &[u8],
    expected_shard: u32,
    expected_first_sequence: u64,
) -> Result<WalReplay, PersistError> {
    let mut frames = Vec::new();
    let mut offset = 0;
    let mut expected_sequence = expected_first_sequence;
    while offset < bytes.len() {
        let remaining = &bytes[offset..];
        if remaining.len() < HEADER_LEN {
            return Ok(WalReplay {
                frames,
                valid_len: offset,
                discarded_tail: true,
            });
        }
        if &remaining[..8] != WAL_MAGIC {
            return Err(corrupt(offset, "invalid frame magic"));
        }
        let version = read_u16(remaining, 8);
        if version != FORMAT_VERSION {
            return Err(corrupt(offset, "unsupported frame version"));
        }
        let shard_id = read_u32(remaining, 10);
        if shard_id != expected_shard {
            return Err(corrupt(offset, "frame belongs to another shard"));
        }
        let sequence = read_u64(remaining, 14);
        if sequence != expected_sequence {
            return Err(corrupt(offset, "WAL sequence gap or duplicate"));
        }
        let payload_len = read_u32(remaining, 22) as usize;
        if payload_len > MAX_FRAME_PAYLOAD {
            return Err(corrupt(offset, "frame payload exceeds configured limit"));
        }
        let frame_len = HEADER_LEN + payload_len + TRAILER_LEN;
        if remaining.len() < frame_len {
            return Ok(WalReplay {
                frames,
                valid_len: offset,
                discarded_tail: true,
            });
        }
        let expected_crc = read_u32(remaining, HEADER_LEN + payload_len);
        let actual_crc = crc32c::crc32c(&remaining[8..HEADER_LEN + payload_len]);
        if expected_crc != actual_crc {
            if remaining.len() == frame_len {
                return Ok(WalReplay {
                    frames,
                    valid_len: offset,
                    discarded_tail: true,
                });
            }
            return Err(corrupt(offset, "interior frame checksum mismatch"));
        }
        let operation = serde_json::from_slice(&remaining[HEADER_LEN..HEADER_LEN + payload_len])?;
        frames.push(WalFrame {
            shard_id,
            sequence,
            operation,
        });
        offset += frame_len;
        if offset < bytes.len() {
            expected_sequence = expected_sequence
                .checked_add(1)
                .ok_or(PersistError::SequenceExhausted)?;
        }
    }
    Ok(WalReplay {
        frames,
        valid_len: offset,
        discarded_tail: false,
    })
}

fn encode_snapshot(shard_id: u32, payload: &SnapshotPayload) -> Result<Vec<u8>, PersistError> {
    let serialize_started = Instant::now();
    let body = serde_json::to_vec(payload)?;
    let serialize_us = serialize_started.elapsed().as_micros();
    if body.len() > MAX_SNAPSHOT_PAYLOAD {
        return Err(PersistError::SnapshotCapacityExceeded {
            actual: body.len(),
            limit: MAX_SNAPSHOT_PAYLOAD,
        });
    }
    let frame_started = Instant::now();
    let result = encode_frame_with_limit(
        SNAPSHOT_MAGIC,
        shard_id,
        payload.sequence,
        &body,
        MAX_SNAPSHOT_PAYLOAD,
    );
    if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
        eprintln!(
            "checkpoint_encode serialize_us={serialize_us} frame_crc_us={} body_bytes={}",
            frame_started.elapsed().as_micros(),
            body.len()
        );
    }
    result
}

fn ensure_snapshot_capacity(sequence: u64, image: &MemoryStoreImage) -> Result<(), PersistError> {
    ensure_snapshot_capacity_with_limit(sequence, image, MAX_SNAPSHOT_PAYLOAD)
}

fn ensure_snapshot_capacity_with_limit(
    sequence: u64,
    image: &MemoryStoreImage,
    limit: usize,
) -> Result<(), PersistError> {
    #[derive(Default)]
    struct ByteCounter(usize);

    impl io::Write for ByteCounter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self
                .0
                .checked_add(bytes.len())
                .ok_or_else(|| io::Error::other("serialized snapshot length overflow"))?;
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut counter = ByteCounter::default();
    serde_json::to_writer(&mut counter, &SnapshotPayloadRef { sequence, image })?;
    if counter.0 > limit {
        return Err(PersistError::SnapshotCapacityExceeded {
            actual: counter.0,
            limit,
        });
    }
    Ok(())
}

fn decode_snapshot(bytes: &[u8], expected_shard: u32) -> Result<SnapshotPayload, PersistError> {
    if bytes.len() < HEADER_LEN + TRAILER_LEN || &bytes[..8] != SNAPSHOT_MAGIC {
        return Err(PersistError::CorruptSnapshot(
            "missing or invalid snapshot header".to_owned(),
        ));
    }
    if read_u16(bytes, 8) != FORMAT_VERSION {
        return Err(PersistError::CorruptSnapshot(
            "unsupported snapshot version".to_owned(),
        ));
    }
    if read_u32(bytes, 10) != expected_shard {
        return Err(PersistError::CorruptSnapshot(
            "snapshot belongs to another shard".to_owned(),
        ));
    }
    let sequence = read_u64(bytes, 14);
    let payload_len = read_u32(bytes, 22) as usize;
    if payload_len > MAX_SNAPSHOT_PAYLOAD || bytes.len() != HEADER_LEN + payload_len + TRAILER_LEN {
        return Err(PersistError::CorruptSnapshot(
            "snapshot length is invalid".to_owned(),
        ));
    }
    let expected_crc = read_u32(bytes, HEADER_LEN + payload_len);
    let actual_crc = crc32c::crc32c(&bytes[8..HEADER_LEN + payload_len]);
    if expected_crc != actual_crc {
        return Err(PersistError::CorruptSnapshot(
            "snapshot checksum mismatch".to_owned(),
        ));
    }
    let parse_started = Instant::now();
    let payload: SnapshotPayload =
        serde_json::from_slice(&bytes[HEADER_LEN..HEADER_LEN + payload_len])?;
    if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
        eprintln!(
            "recovery_snapshot_parse_us={} payload_bytes={payload_len}",
            parse_started.elapsed().as_micros()
        );
    }
    if payload.sequence != sequence {
        return Err(PersistError::CorruptSnapshot(
            "snapshot sequence does not match its header".to_owned(),
        ));
    }
    Ok(payload)
}

fn encode_frame(
    magic: &[u8; 8],
    shard_id: u32,
    sequence: u64,
    payload: &[u8],
) -> Result<Vec<u8>, PersistError> {
    encode_frame_with_limit(magic, shard_id, sequence, payload, MAX_FRAME_PAYLOAD)
}

fn encode_frame_with_limit(
    magic: &[u8; 8],
    shard_id: u32,
    sequence: u64,
    payload: &[u8],
    limit: usize,
) -> Result<Vec<u8>, PersistError> {
    if payload.len() > limit {
        return Err(PersistError::CorruptWal {
            offset: 0,
            reason: "frame payload exceeds configured limit".to_owned(),
        });
    }
    let payload_len = u32::try_from(payload.len()).map_err(|_| PersistError::CorruptWal {
        offset: 0,
        reason: "frame payload cannot be represented".to_owned(),
    })?;
    let mut bytes = Vec::with_capacity(HEADER_LEN + payload.len() + TRAILER_LEN);
    bytes.extend_from_slice(magic);
    bytes.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    bytes.extend_from_slice(&shard_id.to_le_bytes());
    bytes.extend_from_slice(&sequence.to_le_bytes());
    bytes.extend_from_slice(&payload_len.to_le_bytes());
    bytes.extend_from_slice(payload);
    let crc = crc32c::crc32c(&bytes[8..]);
    bytes.extend_from_slice(&crc.to_le_bytes());
    Ok(bytes)
}

/// Produce actual format-v1 WAL and snapshot payloads for Goal 9's isolated
/// network-send benchmark. This is deliberately a measurement seam: the
/// returned bytes go through the same encoders as production persistence and
/// do not change the persistence API or runtime path.
#[doc(hidden)]
pub fn goal9_benchmark_payloads() -> Result<(Vec<u8>, Vec<u8>), PersistError> {
    let created_at = OffsetDateTime::UNIX_EPOCH;
    let mut wal_input = RecordInput::new("goal9-agent", "w".repeat(1024));
    wal_input.vector = Some(vec![0.25, 0.5, 0.75]);
    let wal_operation = WalOperation::Record {
        expected_id: 1,
        input: wal_input,
        created_at,
    };
    let wal_body = serde_json::to_vec(&wal_operation)?;
    let wal = encode_frame(WAL_MAGIC, 0, 1, &wal_body)?;

    let mut store = MemoryStore::new(MemoryStoreConfig {
        max_records: 256,
        max_cache_entries: 16,
        max_vector_dimensions: 8,
        max_retrieve_limit: 256,
        hot_tier: None,
    })?;
    for index in 0..256_u64 {
        let mut input = RecordInput::new("goal9-agent", format!("{index:04}:{}", "s".repeat(4096)));
        input.vector = Some(vec![0.25, 0.5, 0.75]);
        store.record_at(input, created_at + time::Duration::seconds(index as i64))?;
    }
    let snapshot = encode_snapshot(
        0,
        &SnapshotPayload {
            sequence: 256,
            image: store.export_image_at(created_at + time::Duration::seconds(257)),
        },
    )?;
    Ok((wal, snapshot))
}

fn snapshot_payload_len(sequence: u64, size: MemoryImageSize) -> Result<usize, PersistError> {
    let empty = MemoryStoreImage {
        format_version: MemoryStoreImage::FORMAT_VERSION,
        next_record_id: size.next_record_id,
        records: Vec::new(),
        cache: Vec::new(),
    };
    let envelope = serde_json::to_vec(&SnapshotPayloadRef {
        sequence,
        image: &empty,
    })?
    .len();
    envelope
        .checked_add(size.record_entry_bytes)
        .and_then(|value| value.checked_add(size.cache_entry_bytes))
        .and_then(|value| value.checked_add(size.record_count.saturating_sub(1)))
        .and_then(|value| value.checked_add(size.cache_count.saturating_sub(1)))
        .ok_or_else(|| PersistError::Invariant("snapshot size accounting overflow".into()))
}

fn preview_operation(
    store: &MemoryStore,
    operation: &WalOperation,
) -> Result<(MutationResult, MemoryImageSize), PersistError> {
    Ok(match operation {
        WalOperation::Record {
            expected_id,
            input,
            created_at,
        } => {
            let preview = store.preview_record_at(input, *created_at)?;
            if preview.result.id != *expected_id {
                return Err(PersistError::RecordIdMismatch {
                    expected: *expected_id,
                    actual: preview.result.id,
                });
            }
            (MutationResult::Record(preview.result), preview.image_size)
        }
        WalOperation::RecordDelete {
            agent_id,
            record_id,
        } => {
            let preview = store.preview_record_delete(agent_id, *record_id)?;
            (
                MutationResult::RecordDeleted(preview.result),
                preview.image_size,
            )
        }
        WalOperation::CachePut {
            key,
            result,
            ttl_nanos,
            now,
        } => {
            let preview =
                store.preview_cache_put_at(key, result, Duration::from_nanos(*ttl_nanos), *now)?;
            (MutationResult::CachePut(preview.result), preview.image_size)
        }
        WalOperation::CacheDelete { key } => {
            let preview = store.preview_cache_delete(key)?;
            (
                MutationResult::CacheDeleted(preview.result),
                preview.image_size,
            )
        }
    })
}

fn apply_operation(
    store: &mut MemoryStore,
    operation: &WalOperation,
) -> Result<MutationResult, PersistError> {
    match operation {
        WalOperation::Record {
            expected_id,
            input,
            created_at,
        } => {
            let record = store.record_at(input.clone(), *created_at)?;
            if record.id != *expected_id {
                return Err(PersistError::RecordIdMismatch {
                    expected: *expected_id,
                    actual: record.id,
                });
            }
            Ok(MutationResult::Record(record))
        }
        WalOperation::RecordDelete {
            agent_id,
            record_id,
        } => Ok(MutationResult::RecordDeleted(
            store.record_delete(agent_id, *record_id)?,
        )),
        WalOperation::CachePut {
            key,
            result,
            ttl_nanos,
            now,
        } => Ok(MutationResult::CachePut(store.cache_put_at(
            key.clone(),
            result.clone(),
            Duration::from_nanos(*ttl_nanos),
            *now,
        )?)),
        WalOperation::CacheDelete { key } => {
            Ok(MutationResult::CacheDeleted(store.cache_delete(key)?))
        }
    }
}

async fn read_optional_bounded(
    path: &Path,
    max_bytes: u64,
) -> Result<Option<Vec<u8>>, PersistError> {
    let file = match OpenOptions::new().read(true).open(path).await {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let length = file.metadata().await?.len();
    if length > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "persistent file {} is {length} bytes, limit is {max_bytes} bytes",
                path.display()
            ),
        )
        .into());
    }
    let buffer_length = usize::try_from(length).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "persistent file length cannot be represented in memory",
        )
    })?;
    let (result, bytes) = file.read_exact_at(vec![0_u8; buffer_length], 0).await;
    result?;
    file.close().await?;
    Ok(Some(bytes))
}

async fn rewrite_file_atomically(
    path: &Path,
    bytes: &[u8],
    sync_parent: bool,
) -> Result<(), PersistError> {
    let total_started = Instant::now();
    let temporary = path.with_extension("tmp");
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temporary)
        .await?;
    let write_started = Instant::now();
    let (result, _) = file.write_all_at(bytes.to_vec(), 0).await;
    result?;
    let write_us = write_started.elapsed().as_micros();
    let sync_started = Instant::now();
    file.sync_all().await?;
    file.close().await?;
    let sync_us = sync_started.elapsed().as_micros();
    let rename_started = Instant::now();
    fs::rename(&temporary, path).await?;
    let rename_us = rename_started.elapsed().as_micros();
    let parent_started = Instant::now();
    if sync_parent {
        sync_parent_directory(path).await?;
    }
    if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
        eprintln!(
            "atomic_rewrite path={} write_us={write_us} file_sync_close_us={sync_us} rename_us={rename_us} parent_sync_us={} total_us={}",
            path.display(), parent_started.elapsed().as_micros(), total_started.elapsed().as_micros()
        );
    }
    Ok(())
}

async fn sync_parent_directory(path: &Path) -> Result<(), PersistError> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "path has no parent directory")
    })?;
    let directory = OpenOptions::new().read(true).open(parent).await?;
    directory.sync_all().await?;
    directory.close().await?;
    Ok(())
}

fn wal_path(directory: &Path, shard_id: u32) -> PathBuf {
    directory.join(format!("shard-{shard_id}.wal"))
}

fn snapshot_path(directory: &Path, shard_id: u32) -> PathBuf {
    directory.join(format!("shard-{shard_id}.snapshot"))
}

fn corrupt(offset: usize, reason: impl Into<String>) -> PersistError {
    PersistError::CorruptWal {
        offset,
        reason: reason.into(),
    }
}

fn wal_first_sequence(bytes: &[u8]) -> Result<Option<u64>, PersistError> {
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.len() < HEADER_LEN {
        // A short file is a torn first frame. Sequence 1 is the only valid
        // starting point when no snapshot can establish an earlier prefix.
        return Ok(Some(1));
    }
    if &bytes[..8] != WAL_MAGIC {
        return Err(corrupt(0, "invalid frame magic"));
    }
    Ok(Some(read_u64(bytes, 14)))
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("checked frame"))
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("checked frame"))
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("checked frame"))
}

/// Builds an empty image for format-level tests and recovery tools.
pub fn empty_image() -> MemoryStoreImage {
    MemoryStoreImage {
        format_version: MemoryStoreImage::FORMAT_VERSION,
        next_record_id: 1,
        records: Vec::new(),
        cache: Vec::<StoredCacheEntry>::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;
    use sqring_memory::HotTierConfig;

    // The previous write-path validator is deliberately retained here as an
    // expensive oracle. It imports the full image, applies the candidate, and
    // serializes the resulting snapshot; production never calls it.
    fn full_reconstruction_preview(
        store: &MemoryStore,
        operation: &WalOperation,
        now: OffsetDateTime,
        limits: MemoryCapacityLimits,
        sequence: u64,
    ) -> Result<(MutationResult, MemoryStoreImage), PersistError> {
        let mut reconstructed = MemoryStore::from_image_for_validation_with_capacity_limits(
            store.config().clone(),
            store.export_image_at(now),
            now,
            limits,
        )?;
        let (result, image) = if let WalOperation::Record {
            input,
            expected_id,
            created_at,
        } = operation
        {
            // Independent reference: construct the candidate image and validate
            // it using full import, without calling the new record preview.
            // Validate dimension/input rules before retention, matching the
            // original record operation's error ordering.
            if input.agent_id.is_empty() {
                return Err(MemoryError::InvalidInput("agent_id must be non-empty").into());
            }
            if input.content.is_empty() {
                return Err(MemoryError::InvalidInput("content must be non-empty").into());
            }
            let metadata = input
                .metadata
                .as_object()
                .cloned()
                .ok_or(MemoryError::InvalidInput("metadata must be a JSON object"))?;
            let mut image = reconstructed.export_image_at(now);
            if image.next_record_id == RecordId::MAX {
                return Err(MemoryError::RecordIdExhausted.into());
            }
            if let Some(vector) = &input.vector {
                if vector.is_empty() {
                    return Err(MemoryError::InvalidInput("vector must be non-empty").into());
                }
                if vector.len() > store.config().max_vector_dimensions {
                    return Err(MemoryError::CapacityExceeded {
                        resource: "vector dimensions",
                        limit: store.config().max_vector_dimensions,
                    }
                    .into());
                }
                if vector.iter().any(|value| !value.is_finite()) {
                    return Err(MemoryError::NonFiniteVector.into());
                }
                if let Some(dimension) = image
                    .records
                    .iter()
                    .filter(|entry| entry.record.agent_id == input.agent_id)
                    .find_map(|entry| entry.vector.as_ref().map(Vec::len))
                {
                    if dimension != vector.len() {
                        return Err(MemoryError::EmbeddingDimensionMismatch {
                            expected: dimension,
                            actual: vector.len(),
                        }
                        .into());
                    }
                }
            }
            let count = image
                .records
                .iter()
                .filter(|entry| entry.record.agent_id == input.agent_id)
                .count();
            if count >= store.config().max_records {
                let oldest = image
                    .records
                    .iter()
                    .position(|entry| entry.record.agent_id == input.agent_id)
                    .unwrap();
                image.records.remove(oldest);
            }
            let record = MemoryRecord {
                id: image.next_record_id,
                agent_id: input.agent_id.clone(),
                content: input.content.clone(),
                metadata,
                created_at: *created_at,
                vector_indexed: input.vector.is_some(),
            };
            image.next_record_id += 1;
            image.records.push(sqring_memory::StoredRecord {
                record: record.clone(),
                vector: input.vector.clone(),
            });
            let validated = MemoryStore::from_image_for_validation_with_capacity_limits(
                store.config().clone(),
                image,
                now,
                limits,
            )?;
            if record.id != *expected_id {
                return Err(PersistError::RecordIdMismatch {
                    expected: *expected_id,
                    actual: record.id,
                });
            }
            (
                MutationResult::Record(record),
                validated.export_image_at(now),
            )
        } else {
            // Existing cache/delete methods are independent of preview methods.
            let result = apply_operation(&mut reconstructed, operation)?;
            (result, reconstructed.export_image_at(now))
        };
        ensure_snapshot_capacity(sequence, &image)?;
        Ok((result, image))
    }

    fn incremental_differential_cases() -> u32 {
        std::env::var("SQRING_PERSIST_DIFF_CASES")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .filter(|cases| *cases > 0)
            .unwrap_or(256)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(incremental_differential_cases()))]
        #[test]
        fn incremental_preview_matches_full_reconstruction(
            steps in prop::collection::vec((0_u8..8, 0_u8..6, 0_u8..12, 0_u8..8), 1..100),
            max_records in 1_usize..6,
            max_agents in 1_usize..5,
            byte_limit in 500_usize..10_000,
        ) {
            let cfg = MemoryStoreConfig { max_records, max_cache_entries: 3,
                max_vector_dimensions: 4, max_retrieve_limit: 10, hot_tier: None };
            let limits = MemoryCapacityLimits { max_agents, max_total_records: 7,
                max_total_bytes: byte_limit };
            let mut store = MemoryStore::new_with_capacity_limits(cfg, limits).unwrap();
            for (index, (kind, agent, id, variant)) in steps.into_iter().enumerate() {
                let now = instant(index as i64 + 1);
                store.purge_expired_at(now);
                let agent = if agent == 5 { String::new() } else { format!("agent-{agent}") };
                let key = ToolCallCacheKey::new(agent.clone(), "tool", json!({"nested":{"b":id,"a":1}}));
                let operation = match kind {
                    0..=3 => {
                        let mut input = RecordInput::new(agent, if variant == 0 { String::new() }
                            else { format!("quoted\\\"unicode-λ-{}", "x".repeat(usize::from(id) * 200)) });
                        input.vector = match variant { 1 => Some(vec![1.0, 0.5]),
                            2 => Some(vec![0.5, 1.0, 0.25]), 3 => Some(vec![]),
                            4 => Some(vec![0.1;5]), _ => None };
                        if variant == 5 { input.metadata = Value::Null; }
                        WalOperation::Record { expected_id: if variant == 6 {
                            store.next_record_id().saturating_sub(1)
                        } else { store.next_record_id() }, input, created_at: now }
                    }
                    4 => WalOperation::RecordDelete { agent_id: agent, record_id: u64::from(id) },
                    5 | 6 => WalOperation::CachePut { key,
                        result: if variant == 0 { json!([]) } else { json!({"value":"x".repeat(usize::from(id)*200)}) },
                        ttl_nanos: u64::from(variant) * 1_000_000_000, now },
                    _ => WalOperation::CacheDelete { key },
                };
                let before = store.export_image_at(now);
                let preview = preview_operation(&store, &operation);
                let oracle = full_reconstruction_preview(&store, &operation, now, limits, index as u64 + 1);
                match (preview, oracle) {
                    (Ok((expected, size)), Ok((old_result, mut old_image))) => {
                        prop_assert_eq!(&expected, &old_result);
                        let actual = apply_operation(&mut store, &operation).unwrap();
                        prop_assert_eq!(actual, expected);
                        let mut image = store.export_image_at(now);
                        image.cache.sort_by(|a,b| a.canonical_key.cmp(&b.canonical_key));
                        old_image.cache.sort_by(|a,b| a.canonical_key.cmp(&b.canonical_key));
                        prop_assert_eq!(&image, &old_image);
                        prop_assert_eq!(size, store.image_size());
                        let serialized = serde_json::to_vec(&SnapshotPayloadRef { sequence:index as u64 + 1, image:&image }).unwrap();
                        prop_assert_eq!(snapshot_payload_len(index as u64 + 1, size).unwrap(), serialized.len());
                        // The next image must itself satisfy every recovery invariant.
                        prop_assert!(MemoryStore::from_image_for_validation_with_capacity_limits(
                            store.config().clone(), image, now, limits).is_ok());
                    }
                    (Err(new), Err(old)) => {
                        prop_assert_eq!(new.to_string(), old.to_string());
                        prop_assert_eq!(store.export_image_at(now), before);
                    }
                    (new, old) => prop_assert!(false, "preview/oracle disagree: {new:?} vs {old:?}"),
                }
            }
        }
    }

    fn config() -> MemoryStoreConfig {
        MemoryStoreConfig {
            max_records: 8,
            max_cache_entries: 8,
            max_vector_dimensions: 8,
            max_retrieve_limit: 8,
            hot_tier: Some(HotTierConfig {
                max_record_entries: 4,
                max_tool_entries: 4,
                time_to_live: Duration::from_secs(60),
            }),
        }
    }

    fn instant(seconds: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(seconds).unwrap()
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn incremental_snapshot_capacity_rejects_before_durable_append() {
        let directory = tempfile::tempdir().unwrap();
        let mut memory = PersistentMemory::recover(config(), directory.path(), 90, instant(0))
            .await
            .unwrap();
        let operation = WalOperation::Record {
            expected_id: 1,
            input: input("bounded", Some(vec![0.5, 1.0])),
            created_at: instant(1),
        };
        let (_, size) = preview_operation(memory.store(), &operation).unwrap();
        let expected_len = snapshot_payload_len(1, size).unwrap();
        let old = memory.store().export_image_at(instant(1));
        assert_eq!(
            memory
                .commit_with_limits(operation.clone(), instant(1), u64::MAX, expected_len - 1)
                .await,
            Err(PersistError::SnapshotCapacityExceeded {
                actual: expected_len,
                limit: expected_len - 1
            })
        );
        assert_eq!(memory.last_sequence(), 0);
        assert_eq!(memory.store().export_image_at(instant(1)), old);
        memory
            .commit_with_limits(operation, instant(1), u64::MAX, expected_len)
            .await
            .unwrap();
        assert_eq!(memory.last_sequence(), 1);
        let serialized = serde_json::to_vec(&SnapshotPayload {
            sequence: 1,
            image: memory.store().export_image_at(instant(1)),
        })
        .unwrap();
        assert_eq!(serialized.len(), expected_len);
        let plan = memory.begin_snapshot(instant(1));
        memory.publish_snapshot(plan).await.unwrap();
        drop(memory);
        let recovered = PersistentMemory::recover(config(), directory.path(), 90, instant(2))
            .await
            .unwrap();
        assert_eq!(recovered.last_sequence(), 1);
        assert_eq!(recovered.store().record_count(), 1);
        assert_eq!(recovered.store().next_record_id(), 2);
    }

    fn ann_diagnostic_record(
        id: usize,
        now: OffsetDateTime,
        compact: bool,
    ) -> sqring_memory::StoredRecord {
        use serde_json::Map;
        use sqring_memory::{MemoryRecord, StoredRecord};

        let vector = (0_usize..1_536)
            .map(|dimension| {
                let value = id
                    .wrapping_mul(1_664_525)
                    .wrapping_add(dimension.wrapping_mul(1_013_904_223));
                let value = ((value % 20_001) as f32 - 10_000.0) / 10_000.0;
                if compact {
                    (value * 100.0).round() / 100.0
                } else {
                    value
                }
            })
            .collect();
        StoredRecord {
            record: MemoryRecord {
                id: id as u64,
                agent_id: "ann-timing-agent".to_owned(),
                content: format!("record-{id}"),
                metadata: Map::new(),
                created_at: now,
                vector_indexed: true,
            },
            vector: Some(vector),
        }
    }

    fn ann_diagnostic_image(record_count: usize, now: OffsetDateTime) -> MemoryStoreImage {
        let compact = std::env::var("SQRING_ANN_DIAGNOSTIC_COMPACT").is_ok_and(|v| v == "1");
        ann_diagnostic_image_with_precision(record_count, now, compact)
    }

    fn ann_diagnostic_image_with_precision(
        record_count: usize,
        now: OffsetDateTime,
        compact: bool,
    ) -> MemoryStoreImage {
        let records = (1..=record_count)
            .map(|id| ann_diagnostic_record(id, now, compact))
            .collect();
        MemoryStoreImage {
            format_version: MemoryStoreImage::FORMAT_VERSION,
            next_record_id: record_count as u64 + 1,
            records,
            cache: Vec::new(),
        }
    }

    #[test]
    #[ignore = "exact JSON snapshot-size capacity diagnostic; run explicitly with --release"]
    fn dense_snapshot_record_ceiling_under_format_v1_limit() {
        let now = instant(1);
        let mut record_entry_bytes = 0_usize;
        let mut last_fit = 0;
        for id in 1..=100_000 {
            let entry = ann_diagnostic_record(id, now, false);
            record_entry_bytes += serde_json::to_vec(&entry).unwrap().len();
            let payload_len = snapshot_payload_len(
                0,
                MemoryImageSize {
                    next_record_id: id as u64 + 1,
                    record_count: id,
                    record_entry_bytes,
                    cache_count: 0,
                    cache_entry_bytes: 0,
                },
            )
            .unwrap();
            if [1_000, 10_000, 50_000, 100_000].contains(&id) {
                println!("dense_snapshot_capacity records={id} json_payload_bytes={payload_len}");
            }
            if payload_len <= MAX_SNAPSHOT_PAYLOAD {
                last_fit = id;
            } else if last_fit + 1 == id {
                println!("dense_snapshot_capacity first_rejected_records={id} json_payload_bytes={payload_len}");
            }
        }
        println!("dense_snapshot_capacity last_fitting_records={last_fit} limit_bytes={MAX_SNAPSHOT_PAYLOAD}");
        assert!(last_fit > 10_000 && last_fit < 50_000);
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    #[ignore = "large default-capacity snapshot/recovery verification"]
    async fn default_record_cap_with_small_records_snapshots_and_recovers() {
        use sqring_memory::{MemoryRecord, StoredRecord};

        let directory = tempfile::tempdir().unwrap();
        let now = instant(1);
        let image = MemoryStoreImage {
            format_version: MemoryStoreImage::FORMAT_VERSION,
            next_record_id: 100_001,
            records: (1..=100_000_u64)
                .map(|id| StoredRecord {
                    record: MemoryRecord {
                        id,
                        agent_id: format!("agent-{}", (id - 1) / 10),
                        content: "small".into(),
                        metadata: serde_json::Map::new(),
                        created_at: now,
                        vector_indexed: false,
                    },
                    vector: None,
                })
                .collect(),
            cache: Vec::new(),
        };
        let bytes = encode_snapshot(92, &SnapshotPayload { sequence: 0, image }).unwrap();
        println!(
            "default_cap_snapshot records=100000 file_bytes={}",
            bytes.len()
        );
        std::fs::write(snapshot_path(directory.path(), 92), bytes).unwrap();
        let mut recovered = PersistentMemory::recover_with_capacity_limits(
            MemoryStoreConfig {
                max_records: 10_000,
                max_cache_entries: 10_000,
                max_vector_dimensions: 1_536,
                max_retrieve_limit: 10,
                hot_tier: None,
            },
            MemoryCapacityLimits::default(),
            directory.path(),
            92,
            now,
        )
        .await
        .unwrap();
        assert_eq!(recovered.store().record_count(), 100_000);
        assert_eq!(recovered.next_record_id(), 100_001);
        assert_eq!(
            recovered.retrieve("agent-9999", None, 10).unwrap().len(),
            10
        );
        assert!(recovered.record_delete("agent-0", 1, now).await.unwrap());
        let replacement = recovered
            .record_at(RecordInput::new("agent-0", "replacement"), now)
            .await
            .unwrap();
        assert_eq!(recovered.store().record_count(), 100_000);
        let plan = recovered.begin_snapshot(now);
        recovered.publish_snapshot(plan).await.unwrap();
        assert!(recovered.record_delete("agent-0", 2, now).await.unwrap());
        let tail = recovered
            .record_at(RecordInput::new("agent-0", "wal tail"), now)
            .await
            .unwrap();
        drop(recovered);
        let mut replayed = PersistentMemory::recover_with_capacity_limits(
            MemoryStoreConfig {
                max_records: 10_000,
                max_cache_entries: 10_000,
                max_vector_dimensions: 1_536,
                max_retrieve_limit: 10,
                hot_tier: None,
            },
            MemoryCapacityLimits::default(),
            directory.path(),
            92,
            now,
        )
        .await
        .unwrap();
        assert_eq!(replayed.store().record_count(), 100_000);
        let agent_zero = replayed.retrieve("agent-0", None, 10).unwrap();
        assert!(agent_zero
            .iter()
            .any(|entry| entry.record.id == replacement.id));
        assert!(agent_zero.iter().any(|entry| entry.record.id == tail.id));
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    #[ignore = "separate-process recovery high-water diagnostic; requires SQRING_RECOVERY_FIXTURE_DIR and SQRING_RECOVERY_FIXTURE_MODE"]
    async fn recovery_stage_high_water_in_fresh_process() {
        let directory = PathBuf::from(std::env::var("SQRING_RECOVERY_FIXTURE_DIR").unwrap());
        let size = std::env::var("SQRING_RECOVERY_FIXTURE_SIZE")
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert!(size == 10_000 || size == 50_000);
        let mode = std::env::var("SQRING_RECOVERY_FIXTURE_MODE").unwrap();
        let now = instant(1);
        let shard_id = 94;
        let limits = MemoryCapacityLimits {
            max_total_bytes: 4 * 1024 * 1024 * 1024,
            ..MemoryCapacityLimits::default()
        };
        let config = MemoryStoreConfig {
            max_records: size + 1_001,
            max_cache_entries: 8,
            max_vector_dimensions: 1_536,
            max_retrieve_limit: 10,
            hot_tier: None,
        };
        if mode == "seed" {
            std::fs::create_dir_all(&directory).unwrap();
            assert!(!snapshot_path(&directory, shard_id).exists());
            assert!(!wal_path(&directory, shard_id).exists());
            let image = ann_diagnostic_image_with_precision(size, now, size == 50_000);
            let bytes = encode_snapshot(shard_id, &SnapshotPayload { sequence: 0, image }).unwrap();
            std::fs::write(snapshot_path(&directory, shard_id), &bytes).unwrap();
            let mut wal = Vec::new();
            for offset in 1..=1_000_u64 {
                let mut input = RecordInput::new("ann-timing-agent", "replay tail");
                input.vector = Some(vec![0.5; 1_536]);
                wal.extend_from_slice(
                    &encode_wal_frame(&WalFrame {
                        shard_id,
                        sequence: offset,
                        operation: WalOperation::Record {
                            expected_id: size as u64 + offset,
                            input,
                            created_at: now,
                        },
                    })
                    .unwrap(),
                );
            }
            std::fs::write(wal_path(&directory, shard_id), &wal).unwrap();
            println!(
                "recovery_fixture records={size} snapshot_bytes={} wal_bytes={} path={}",
                bytes.len(),
                wal.len(),
                directory.display()
            );
        } else {
            assert_eq!(mode, "recover");
            assert!(snapshot_path(&directory, shard_id).is_file());
            assert!(wal_path(&directory, shard_id).is_file());
            let started = Instant::now();
            let recovered = PersistentMemory::recover_with_capacity_limits(
                config, limits, &directory, shard_id, now,
            )
            .await
            .unwrap();
            assert_eq!(recovered.store().record_count(), size + 1_000);
            println!("recovery_fresh_process records={size} tail_frames=1000 total_us={} final_hwm_bytes={}", started.elapsed().as_micros(), diagnostic_process_high_water_bytes());
        }
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    #[ignore = "large checkpoint/recovery timing diagnostic; run explicitly"]
    async fn checkpoint_and_recovery_cost_at_declared_sizes() {
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc,
        };

        fn rss_bytes() -> usize {
            let output = std::process::Command::new("ps")
                .args(["-o", "rss=", "-p", &std::process::id().to_string()])
                .output()
                .unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout)
                .unwrap()
                .trim()
                .parse::<usize>()
                .unwrap()
                * 1024
        }

        fn process_high_water_bytes() -> usize {
            let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
            // SAFETY: getrusage initializes the output on a zero return code.
            let status = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
            assert_eq!(status, 0);
            // SAFETY: status zero confirms the output was initialized.
            let usage = unsafe { usage.assume_init() };
            let units = usize::try_from(usage.ru_maxrss).unwrap();
            if cfg!(target_os = "macos") {
                units
            } else {
                units * 1024
            }
        }

        let now = instant(1);
        for (size, compact) in [(1_000, false), (10_000, false), (50_000, true)] {
            if let Ok(selected) = std::env::var("SQRING_CHECKPOINT_DIAGNOSTIC_SIZE") {
                if selected.parse::<usize>().unwrap() != size {
                    continue;
                }
            }
            let directory = match std::env::var("SQRING_DIAGNOSTIC_TMPDIR") {
                Ok(path) => tempfile::Builder::new()
                    .prefix("sqring-checkpoint-")
                    .tempdir_in(path)
                    .unwrap(),
                Err(_) => tempfile::tempdir().unwrap(),
            };
            let image = ann_diagnostic_image_with_precision(size, now, compact);
            let seed = encode_snapshot(93, &SnapshotPayload { sequence: 0, image }).unwrap();
            let seed_bytes = seed.len();
            std::fs::write(snapshot_path(directory.path(), 93), seed).unwrap();
            let config = MemoryStoreConfig {
                max_records: size + 1_002,
                max_cache_entries: 8,
                max_vector_dimensions: 1_536,
                max_retrieve_limit: 10,
                hot_tier: None,
            };
            let limits = MemoryCapacityLimits {
                max_total_bytes: 4 * 1024 * 1024 * 1024,
                ..MemoryCapacityLimits::default()
            };
            let mut store = PersistentMemory::recover_with_capacity_limits(
                config.clone(),
                limits,
                directory.path(),
                93,
                now,
            )
            .await
            .unwrap();
            let mut extra = RecordInput::new("ann-timing-agent", "checkpoint cut");
            extra.vector = Some(vec![0.5; 1_536]);
            store.record_at(extra, now).await.unwrap();
            let rss_before_bytes = rss_bytes();
            let hwm_before_bytes = process_high_water_bytes();
            let accounted_bytes = store.store().accounted_memory_bytes();
            let sampling = Arc::new(AtomicBool::new(true));
            let sampled_peak = Arc::new(AtomicUsize::new(rss_before_bytes));
            let sampling_thread = {
                let sampling = sampling.clone();
                let sampled_peak = sampled_peak.clone();
                std::thread::spawn(move || {
                    while sampling.load(Ordering::Acquire) {
                        sampled_peak.fetch_max(rss_bytes(), Ordering::Relaxed);
                        std::thread::sleep(Duration::from_millis(10));
                    }
                })
            };
            let capture_started = Instant::now();
            let plan = store.begin_snapshot(now);
            let capture_us = capture_started.elapsed().as_micros();
            let publish_started = Instant::now();
            store.publish_snapshot(plan).await.unwrap();
            let publish_us = publish_started.elapsed().as_micros();
            sampling.store(false, Ordering::Release);
            sampling_thread.join().unwrap();
            let rss_after_bytes = rss_bytes();
            let hwm_after_bytes = process_high_water_bytes();
            let rss_sampled_peak_bytes = sampled_peak.load(Ordering::Relaxed).max(rss_after_bytes);
            drop(store);
            let recovery_started = Instant::now();
            let recovered = PersistentMemory::recover_with_capacity_limits(
                config.clone(),
                limits,
                directory.path(),
                93,
                now,
            )
            .await
            .unwrap();
            let recovery_us = recovery_started.elapsed().as_micros();
            assert_eq!(recovered.store().record_count(), size + 1);
            println!(
                "checkpoint_cost records={size} compact_two_decimals={compact} seed_file_bytes={seed_bytes} capture_us={capture_us} publish_us={publish_us} recovery_us={recovery_us} rss_before_bytes={rss_before_bytes} rss_sampled_peak_bytes={rss_sampled_peak_bytes} rss_after_bytes={rss_after_bytes} hwm_before_bytes={hwm_before_bytes} hwm_after_bytes={hwm_after_bytes} accounted_bytes={accounted_bytes}"
            );

            if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
                let mut recovered = recovered;
                for tail_index in 0..1_000 {
                    let mut input =
                        RecordInput::new("ann-timing-agent", format!("wal tail {tail_index}"));
                    input.vector = Some(vec![0.5; 1_536]);
                    recovered.record_at(input, now).await.unwrap();
                }
                drop(recovered);
                let tail_recovery_started = Instant::now();
                let replayed = PersistentMemory::recover_with_capacity_limits(
                    config,
                    limits,
                    directory.path(),
                    93,
                    now,
                )
                .await
                .unwrap();
                assert_eq!(replayed.store().record_count(), size + 1_001);
                println!(
                    "recovery_with_wal_tail records={size} tail_frames=1000 recovery_us={}",
                    tail_recovery_started.elapsed().as_micros()
                );
            }
        }
    }

    #[test]
    #[ignore = "10k binary-vector format feasibility diagnostic; not a production format"]
    fn binary_vector_prototype_size_and_encoding_cost_at_10k() {
        let image = ann_diagnostic_image_with_precision(10_000, instant(1), false);
        let json_started = Instant::now();
        let json = encode_snapshot(
            93,
            &SnapshotPayload {
                sequence: 0,
                image: image.clone(),
            },
        )
        .unwrap();
        let json_encode_us = json_started.elapsed().as_micros();

        let prototype_started = Instant::now();
        let records = image
            .records
            .iter()
            .map(|stored| &stored.record)
            .collect::<Vec<_>>();
        let skeleton =
            serde_json::to_vec(&(image.format_version, image.next_record_id, records)).unwrap();
        let mut vectors = Vec::with_capacity(10_000 * (4 + 1_536 * 4));
        for stored in &image.records {
            let vector = stored.vector.as_ref().unwrap();
            vectors.extend_from_slice(&(vector.len() as u32).to_le_bytes());
            for value in vector {
                vectors.extend_from_slice(&value.to_le_bytes());
            }
        }
        let prototype_encode_us = prototype_started.elapsed().as_micros();
        println!(
            "binary_vector_prototype records=10000 json_framed_bytes={} json_encode_us={} skeleton_json_bytes={} raw_vector_bytes={} prototype_total_bytes={} prototype_encode_us={}",
            json.len(),
            json_encode_us,
            skeleton.len(),
            vectors.len(),
            skeleton.len() + vectors.len(),
            prototype_encode_us
        );
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    #[ignore = "local timing diagnostic; run explicitly with --release --ignored"]
    async fn persistent_ann_writes_scale_at_100_1000_and_5000_records() {
        use sqring_memory::{MemoryStoreConfig, RecordInput};
        use std::io::Write;

        let sizes = std::env::var("SQRING_ANN_DIAGNOSTIC_SIZES")
            .unwrap_or_else(|_| "100,1000,5000,10000,50000".into())
            .split(',')
            .map(|value| value.parse::<usize>().expect("positive diagnostic size"))
            .collect::<Vec<_>>();
        const TIMED_WRITES: usize = 20;
        let compact = std::env::var("SQRING_ANN_DIAGNOSTIC_COMPACT").is_ok_and(|v| v == "1");
        println!("persistent_scale_condition vector_dimensions=1536 compact_two_decimals={compact} accounted_byte_quota=4294967296 snapshot_payload_limit={MAX_SNAPSHOT_PAYLOAD}");
        let now = instant(1);
        let config = MemoryStoreConfig {
            max_records: sizes.iter().max().unwrap() + TIMED_WRITES + 1,
            max_cache_entries: 8,
            max_vector_dimensions: 1_536,
            max_retrieve_limit: 10,
            hot_tier: None,
        };

        for size in sizes {
            println!("persistent_scale_fixture_begin target_records={size}");
            std::io::stdout().flush().unwrap();
            let directory = tempfile::tempdir().expect("temporary persistence directory");
            let image = ann_diagnostic_image(size, now);
            let snapshot = match encode_snapshot(91, &SnapshotPayload { sequence: 0, image }) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    println!("persistent_scale_infeasible target_records={size} error={error}");
                    continue;
                }
            };
            std::fs::write(snapshot_path(directory.path(), 91), snapshot)
                .expect("write snapshot-seeded diagnostic fixture");
            let mut memory = PersistentMemory::recover_with_capacity_limits(
                config.clone(),
                MemoryCapacityLimits {
                    max_total_bytes: 4 * 1024 * 1024 * 1024,
                    ..MemoryCapacityLimits::default()
                },
                directory.path(),
                91,
                now,
            )
            .await
            .expect("recover snapshot-seeded persistent memory");
            let ann_active_before = memory.store().ann_index_active("ann-timing-agent");
            assert_eq!(
                ann_active_before,
                size >= 1_001,
                "ANN activation state at baseline size {size}"
            );
            let mut totals = Vec::with_capacity(TIMED_WRITES);
            let mut preflight = Vec::with_capacity(TIMED_WRITES);
            let mut wal = Vec::with_capacity(TIMED_WRITES);
            let mut ann = Vec::with_capacity(TIMED_WRITES);
            for _ in 0..TIMED_WRITES {
                let sequence = memory.next_record_id() as usize;
                let vector = (0_usize..1_536)
                    .map(|dimension| {
                        let value = sequence
                            .wrapping_mul(1_664_525)
                            .wrapping_add(dimension.wrapping_mul(1_013_904_223));
                        let value = ((value % 20_001) as f32 - 10_000.0) / 10_000.0;
                        if compact {
                            (value * 100.0).round() / 100.0
                        } else {
                            value
                        }
                    })
                    .collect();
                let mut input = RecordInput::new("ann-timing-agent", format!("record-{sequence}"));
                input.vector = Some(vector);
                let started = Instant::now();
                let record = memory
                    .record_at(input, now)
                    .await
                    .expect("measured persistent write");
                let total_us = started.elapsed().as_secs_f64() * 1_000_000.0;
                let stages = memory.last_commit_timings();
                let preflight_us = stages.preflight.as_secs_f64() * 1_000_000.0;
                let wal_us = stages.wal_sync.as_secs_f64() * 1_000_000.0;
                let ann_us = stages.ann_update.as_secs_f64() * 1_000_000.0;
                totals.push(total_us);
                preflight.push(preflight_us);
                wal.push(wal_us);
                ann.push(ann_us);
                println!(
                    "persistent_scale target_records={size} actual_records={} record_id={} total_us={total_us:.3} preflight_us={preflight_us:.3} wal_write_sync_us={wal_us:.3} authoritative_apply_us={:.3} ann_update_us={ann_us:.3} ann_active={}",
                    memory.store().record_count(),
                    record.id,
                    stages.authoritative_apply.as_secs_f64() * 1_000_000.0,
                    memory.store().ann_index_active("ann-timing-agent")
                );
                std::io::stdout().flush().expect("flush diagnostic output");
            }
            let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
            let percentile = |values: &[f64], percent: usize| {
                let mut values = values.to_vec();
                values.sort_by(f64::total_cmp);
                values[(values.len() * percent).div_ceil(100) - 1]
            };
            println!(
                "persistent_scale_summary target_records={size} samples={TIMED_WRITES} total_p50_us={:.3} total_max_of_20_us={:.3} total_mean_us={:.3} preflight_mean_us={:.3} wal_write_sync_mean_us={:.3} ann_update_mean_us={:.3} ann_active_before={ann_active_before}",
                percentile(&totals, 50),
                percentile(&totals, 99),
                mean(&totals),
                mean(&preflight),
                mean(&wal),
                mean(&ann)
            );
        }
    }

    fn input(content: impl Into<String>, vector: Option<Vec<f32>>) -> RecordInput {
        RecordInput {
            agent_id: "agent-a".to_owned(),
            content: content.into(),
            vector,
            metadata: json!({"source": "persist-test"}),
        }
    }

    fn ann_vector(seed: u64) -> Vec<f32> {
        let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
        (0..4)
            .map(|_| {
                state ^= state >> 12;
                state ^= state << 25;
                state ^= state >> 27;
                let bits = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
                ((bits >> 40) as f32) / ((1_u32 << 24) as f32) * 2.0 - 1.0
            })
            .collect()
    }

    fn key(name: &str) -> ToolCallCacheKey {
        ToolCallCacheKey::new("agent-a", name, json!({"n": 1}))
    }

    fn record_frame(sequence: u64, content: &str) -> WalFrame {
        WalFrame {
            shard_id: 3,
            sequence,
            operation: WalOperation::Record {
                expected_id: sequence,
                input: input(content, None),
                created_at: instant(sequence as i64),
            },
        }
    }

    #[test]
    fn wal_replay_accepts_every_torn_tail_boundary() {
        let encoded = (1..=3)
            .map(|sequence| encode_wal_frame(&record_frame(sequence, "record")).unwrap())
            .collect::<Vec<_>>();
        let bytes = encoded.concat();
        let ends = [
            encoded[0].len(),
            encoded[0].len() + encoded[1].len(),
            bytes.len(),
        ];

        for cut in 0..bytes.len() {
            let replay = decode_wal(&bytes[..cut], 3, 1).unwrap();
            let expected = ends.iter().filter(|end| **end <= cut).count();
            assert_eq!(replay.frames.len(), expected, "cut={cut}");
            assert_eq!(
                replay.discarded_tail,
                cut != 0 && !ends.contains(&cut),
                "cut={cut}"
            );
            assert_eq!(
                replay.valid_len,
                encoded[..replay.frames.len()]
                    .iter()
                    .map(Vec::len)
                    .sum::<usize>()
            );
        }
        assert_eq!(decode_wal(&bytes, 3, 1).unwrap().frames.len(), 3);
    }

    #[test]
    fn wal_replay_rejects_interior_corruption_but_discards_a_bad_final_crc() {
        let first = encode_wal_frame(&record_frame(1, "first")).unwrap();
        let mut second = encode_wal_frame(&record_frame(2, "second")).unwrap();
        let third = encode_wal_frame(&record_frame(3, "third")).unwrap();
        second[HEADER_LEN + 1] ^= 0x40;

        let bad_final = [first.clone(), second.clone()].concat();
        let replay = decode_wal(&bad_final, 3, 1).unwrap();
        assert_eq!(replay.frames.len(), 1);
        assert!(replay.discarded_tail);

        let bad_interior = [first, second, third].concat();
        assert!(matches!(
            decode_wal(&bad_interior, 3, 1),
            Err(PersistError::CorruptWal { reason, .. })
                if reason == "interior frame checksum mismatch"
        ));
    }

    #[test]
    fn wal_replay_rejects_version_shard_sequence_and_size_errors() {
        let frame = encode_wal_frame(&record_frame(1, "one")).unwrap();
        let mut wrong_version = frame.clone();
        wrong_version[8..10].copy_from_slice(&2_u16.to_le_bytes());
        assert!(decode_wal(&wrong_version, 3, 1).is_err());
        assert!(decode_wal(&frame, 4, 1).is_err());
        assert!(decode_wal(&frame, 3, 2).is_err());

        let mut oversized = frame;
        oversized[22..26].copy_from_slice(&((MAX_FRAME_PAYLOAD as u32) + 1).to_le_bytes());
        assert!(decode_wal(&oversized, 3, 1).is_err());
    }

    #[test]
    fn wal_replay_accepts_a_terminal_maximum_sequence() {
        let frame = encode_wal_frame(&record_frame(u64::MAX, "last")).unwrap();
        let replay = decode_wal(&frame, 3, u64::MAX).unwrap();
        assert_eq!(replay.frames.len(), 1);
        assert_eq!(replay.frames[0].sequence, u64::MAX);
        assert!(!replay.discarded_tail);
    }

    #[test]
    fn snapshot_capacity_guard_rejects_a_valid_oversized_goal_one_image() {
        let mut store = MemoryStore::new(config()).unwrap();
        store.record_at(input("large", None), instant(1)).unwrap();
        let image = store.export_image_at(instant(1));
        let encoded_len = serde_json::to_vec(&SnapshotPayloadRef {
            sequence: 1,
            image: &image,
        })
        .unwrap()
        .len();
        let error = ensure_snapshot_capacity_with_limit(1, &image, encoded_len - 1).unwrap_err();
        assert!(matches!(
            error,
            PersistError::SnapshotCapacityExceeded {
                actual,
                limit
            } if actual == encoded_len && limit == encoded_len - 1
        ));
    }

    proptest! {
        #[test]
        fn wal_frame_round_trips_arbitrary_bounded_record_text(
            content in ".{0,256}",
            sequence in 1_u64..10_000,
            shard_id in any::<u16>(),
        ) {
            let frame = WalFrame {
                shard_id: u32::from(shard_id),
                sequence,
                operation: WalOperation::Record {
                    expected_id: sequence,
                    input: input(content, Some(vec![1.0, 0.0])),
                    created_at: instant(10),
                },
            };
            let encoded = encode_wal_frame(&frame).unwrap();
            let replay = decode_wal(&encoded, frame.shard_id, sequence).unwrap();
            prop_assert_eq!(replay.frames, vec![frame]);
            prop_assert!(!replay.discarded_tail);
        }
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn replay_restores_records_embeddings_deletes_and_cache() {
        let directory = tempfile::tempdir().unwrap();
        let mut persistent = PersistentMemory::recover(config(), directory.path(), 7, instant(10))
            .await
            .unwrap();
        let first = persistent
            .record_at(input("first", Some(vec![1.0, 0.0])), instant(11))
            .await
            .unwrap();
        persistent
            .record_at(input("second", None), instant(12))
            .await
            .unwrap();
        persistent
            .cache_put_at(
                key("weather"),
                json!({"temperature": 20}),
                Duration::from_secs(100),
                instant(12),
            )
            .await
            .unwrap();
        let deleted_key = key("delete-me");
        persistent
            .cache_put_at(
                deleted_key.clone(),
                json!({"stale": true}),
                Duration::from_secs(100),
                instant(12),
            )
            .await
            .unwrap();
        assert!(persistent
            .cache_delete(deleted_key, instant(13))
            .await
            .unwrap());
        persistent
            .record_delete("agent-a", first.id, instant(13))
            .await
            .unwrap();
        let expired_key = key("expired-before-delete");
        persistent
            .cache_put_at(
                expired_key.clone(),
                json!({"expired": true}),
                Duration::from_secs(1),
                instant(12),
            )
            .await
            .unwrap();
        assert!(!persistent
            .cache_delete(expired_key, instant(14))
            .await
            .unwrap());
        let expected = persistent.store().export_image_at(instant(14));
        drop(persistent);

        let recovered = PersistentMemory::recover(config(), directory.path(), 7, instant(14))
            .await
            .unwrap();
        assert_eq!(recovered.store().export_image_at(instant(14)), expected);
        assert_eq!(recovered.last_sequence(), 8);
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn recovery_fails_closed_when_wal_exceeds_assigned_shard_budget() {
        let directory = tempfile::tempdir().unwrap();
        let mut persistent = PersistentMemory::recover(config(), directory.path(), 27, instant(0))
            .await
            .unwrap();
        persistent
            .record_at(input("first", None), instant(1))
            .await
            .unwrap();
        persistent
            .record_at(RecordInput::new("agent-b", "second"), instant(2))
            .await
            .unwrap();
        drop(persistent);

        let recovered = PersistentMemory::recover_with_capacity_limits(
            config(),
            MemoryCapacityLimits {
                max_agents: 1,
                max_total_records: 2,
                max_total_bytes: 1_000_000,
            },
            directory.path(),
            27,
            instant(3),
        )
        .await;
        assert!(matches!(
            recovered,
            Err(PersistError::Memory(MemoryError::CapacityExceeded {
                resource: "agents per shard",
                limit: 1,
            }))
        ));
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn persistent_write_keeps_active_ann_and_indexes_new_record() {
        const ANN_ACTIVATION_RECORDS: usize = 1_001;
        let config = MemoryStoreConfig {
            max_records: ANN_ACTIVATION_RECORDS + 2,
            max_cache_entries: 8,
            max_vector_dimensions: 4,
            max_retrieve_limit: 10,
            hot_tier: None,
        };
        let shard_id = 71;
        let directory = tempfile::tempdir().unwrap();
        let mut source = MemoryStore::new(config.clone()).unwrap();
        for index in 0..ANN_ACTIVATION_RECORDS {
            let mut record = RecordInput::new("ann-agent", "fixture");
            record.vector = Some(ann_vector(index as u64));
            source.record_at(record, instant(1)).unwrap();
        }
        assert!(source.ann_index_active("ann-agent"));

        let snapshot = encode_snapshot(
            shard_id,
            &SnapshotPayload {
                sequence: ANN_ACTIVATION_RECORDS as u64,
                image: source.export_image_at(instant(2)),
            },
        )
        .unwrap();
        let (write_result, _) =
            fs::write(snapshot_path(directory.path(), shard_id), snapshot).await;
        write_result.unwrap();

        let mut persistent =
            PersistentMemory::recover(config, directory.path(), shard_id, instant(2))
                .await
                .unwrap();
        assert!(persistent.store().ann_index_active("ann-agent"));
        let new_vector = ann_vector(50_000);
        let mut new_input = RecordInput::new("ann-agent", "incremental");
        new_input.vector = Some(new_vector.clone());
        let added = persistent.record_at(new_input, instant(3)).await.unwrap();

        assert!(persistent.store().ann_index_active("ann-agent"));
        assert_eq!(
            persistent
                .retrieve("ann-agent", Some(&new_vector), 1)
                .unwrap()[0]
                .record
                .id,
            added.id
        );
        assert_eq!(
            persistent.last_sequence(),
            ANN_ACTIVATION_RECORDS as u64 + 1
        );
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn oversized_wal_operation_is_rejected_before_append_or_mutation() {
        let directory = tempfile::tempdir().unwrap();
        let mut persistent = PersistentMemory::recover(config(), directory.path(), 17, instant(10))
            .await
            .unwrap();
        let oversized = "x".repeat(MAX_FRAME_PAYLOAD + 1);
        assert!(matches!(
            persistent
                .record_at(input(oversized, None), instant(11))
                .await,
            Err(PersistError::WalOperationCapacityExceeded { limit, .. })
                if limit == MAX_FRAME_PAYLOAD
        ));
        assert_eq!(persistent.last_sequence(), 0);
        assert_eq!(persistent.store().record_count(), 0);
        assert_eq!(persistent.next_record_id(), 1);
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn oversized_persistent_file_is_rejected_before_body_allocation() {
        let directory = tempfile::tempdir().unwrap();
        let path = wal_path(directory.path(), 18);
        let file = std::fs::File::create(path).unwrap();
        file.set_len(MAX_WAL_FILE_BYTES + 1).unwrap();
        drop(file);

        assert!(matches!(
            PersistentMemory::recover(config(), directory.path(), 18, instant(10)).await,
            Err(PersistError::Io(error)) if error.kind() == io::ErrorKind::InvalidData
        ));
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn wal_buffer_mode_and_counters_match_the_selected_build() {
        let directory = tempfile::tempdir().unwrap();
        let before = monoio::buf::fixed_io_stats();
        let mut persistent = PersistentMemory::recover(config(), directory.path(), 11, instant(10))
            .await
            .unwrap();
        let native = persistent.wal_uses_kernel_registered_buffers();
        persistent
            .record_at(input("fixed", None), instant(11))
            .await
            .unwrap();
        let after = monoio::buf::fixed_io_stats();

        #[cfg(not(feature = "registered-buffers"))]
        assert!(!native, "ordinary buffers must be the build default");

        if native {
            assert!(after.registrations > before.registrations);
            assert!(after.fixed_writes > before.fixed_writes);
        } else {
            // Counters are process-global and the test harness may run a
            // separate io_uring variant concurrently. `native == false` is
            // the per-instance proof that this operation did not use fixed
            // I/O (either the ordinary-buffer default or a legacy driver).
            assert!(!persistent.wal_uses_kernel_registered_buffers());
        }
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn snapshot_cut_is_consistent_while_later_writes_retain_wal_suffix() {
        let directory = tempfile::tempdir().unwrap();
        let mut persistent = PersistentMemory::recover(config(), directory.path(), 9, instant(10))
            .await
            .unwrap();
        persistent
            .record_at(input("prefix-1", Some(vec![1.0, 0.0])), instant(11))
            .await
            .unwrap();
        persistent
            .record_at(input("prefix-2", None), instant(12))
            .await
            .unwrap();
        let plan = persistent.begin_snapshot(instant(12));
        let plan_sequence = plan.sequence();
        let plan_image = plan.image.clone();

        // These writes occur after capture and before snapshot publication.
        persistent
            .record_at(input("suffix", None), instant(13))
            .await
            .unwrap();
        persistent
            .cache_put_at(
                key("after-cut"),
                json!({"ok": true}),
                Duration::from_secs(100),
                instant(13),
            )
            .await
            .unwrap();
        let final_image = persistent.store().export_image_at(instant(14));
        persistent.publish_snapshot(plan).await.unwrap();

        let snapshot_bytes = fs::read(snapshot_path(directory.path(), 9)).await.unwrap();
        let snapshot = decode_snapshot(&snapshot_bytes, 9).unwrap();
        assert_eq!(snapshot.sequence, plan_sequence);
        assert_eq!(snapshot.image, plan_image);

        // Snapshot-only recovery must reproduce exactly the immutable prefix,
        // independently of the post-capture WAL suffix in the source directory.
        let snapshot_only = tempfile::tempdir().unwrap();
        let (write_result, _) = fs::write(
            snapshot_path(snapshot_only.path(), 9),
            snapshot_bytes.clone(),
        )
        .await;
        write_result.unwrap();
        let prefix = PersistentMemory::recover(config(), snapshot_only.path(), 9, instant(14))
            .await
            .unwrap();
        assert_eq!(prefix.store().export_image_at(instant(14)), plan_image);

        drop(persistent);
        let recovered = PersistentMemory::recover(config(), directory.path(), 9, instant(14))
            .await
            .unwrap();
        assert_eq!(recovered.store().export_image_at(instant(14)), final_image);
        assert_eq!(recovered.last_sequence(), 4);

        let compacted_wal = fs::read(wal_path(directory.path(), 9)).await.unwrap();
        let replay = decode_wal(&compacted_wal, 9, 3).unwrap();
        assert_eq!(
            replay
                .frames
                .iter()
                .map(|frame| frame.sequence)
                .collect::<Vec<_>>(),
            vec![3, 4]
        );
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn persistence_histograms_observe_real_wal_and_snapshot_operations() {
        let directory = tempfile::tempdir().unwrap();
        let shard = 88;
        let metrics = persistence_metrics();
        let wal = metrics
            .wal_write_latency
            .with_label_values(&[&shard.to_string()]);
        let snapshot = metrics
            .snapshot_duration
            .with_label_values(&[&shard.to_string()]);
        let wal_before = wal.get_sample_count();
        let snapshot_before = snapshot.get_sample_count();
        let mut persistent =
            PersistentMemory::recover(config(), directory.path(), shard, instant(10))
                .await
                .unwrap();
        persistent
            .record_at(input("metrics", Some(vec![1.0, 0.0])), instant(11))
            .await
            .unwrap();
        let plan = persistent.begin_snapshot(instant(11));
        persistent.publish_snapshot(plan).await.unwrap();
        assert!(wal.get_sample_count() > wal_before);
        assert!(snapshot.get_sample_count() > snapshot_before);
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn automatic_checkpoint_bounds_the_prefix_before_the_next_mutation() {
        let directory = tempfile::tempdir().unwrap();
        let mut persistent = PersistentMemory::recover(config(), directory.path(), 19, instant(10))
            .await
            .unwrap();
        persistent
            .record_at(input("prefix", None), instant(11))
            .await
            .unwrap();
        let second = WalOperation::Record {
            expected_id: 2,
            input: input("suffix", None),
            created_at: instant(12),
        };
        assert!(matches!(
            persistent
                .commit_with_checkpoint_threshold(second, instant(12), 1)
                .await
                .unwrap(),
            MutationResult::Record(MemoryRecord { id: 2, .. })
        ));

        let snapshot = decode_snapshot(
            &fs::read(snapshot_path(directory.path(), 19)).await.unwrap(),
            19,
        )
        .unwrap();
        assert_eq!(snapshot.sequence, 1);
        assert_eq!(snapshot.image.records.len(), 1);
        let wal = fs::read(wal_path(directory.path(), 19)).await.unwrap();
        let replay = decode_wal(&wal, 19, 2).unwrap();
        assert_eq!(
            replay
                .frames
                .iter()
                .map(|frame| frame.sequence)
                .collect::<Vec<_>>(),
            vec![2]
        );

        drop(persistent);
        let recovered = PersistentMemory::recover(config(), directory.path(), 19, instant(13))
            .await
            .unwrap();
        assert_eq!(recovered.store().record_count(), 2);
        assert_eq!(recovered.last_sequence(), 2);
    }

    #[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
    #[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
    #[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
    async fn snapshot_publication_rejects_stale_and_previous_instance_plans() {
        let directory = tempfile::tempdir().unwrap();
        let mut persistent = PersistentMemory::recover(config(), directory.path(), 13, instant(10))
            .await
            .unwrap();
        persistent
            .record_at(input("first", None), instant(11))
            .await
            .unwrap();
        let stale = persistent.begin_snapshot(instant(11));
        persistent
            .record_at(input("second", None), instant(12))
            .await
            .unwrap();
        let duplicate_cut = persistent.begin_snapshot(instant(12));
        let newest = persistent.begin_snapshot(instant(12));
        assert_eq!(newest.sequence(), 2);
        persistent.publish_snapshot(newest).await.unwrap();
        assert!(matches!(
            persistent.publish_snapshot(duplicate_cut).await,
            Err(PersistError::StaleSnapshotPlan {
                plan: 2,
                published: 2
            })
        ));
        assert!(matches!(
            persistent.publish_snapshot(stale).await,
            Err(PersistError::StaleSnapshotPlan {
                plan: 1,
                published: 2
            })
        ));

        persistent
            .record_at(input("third", None), instant(13))
            .await
            .unwrap();
        let previous_instance = persistent.begin_snapshot(instant(13));
        drop(persistent);

        let mut recovered = PersistentMemory::recover(config(), directory.path(), 13, instant(14))
            .await
            .unwrap();
        assert_eq!(
            recovered.publish_snapshot(previous_instance).await,
            Err(PersistError::WrongSnapshotInstance)
        );
        assert_eq!(recovered.store().record_count(), 3);
    }
}
#[test]
fn goal9_payload_fixture_uses_production_wal_and_snapshot_formats() {
    let (wal, snapshot) = goal9_benchmark_payloads().unwrap();
    let replay = decode_wal(&wal, 0, 1).unwrap();
    assert_eq!(replay.frames.len(), 1);
    assert_eq!(replay.frames[0].sequence, 1);
    let decoded = decode_snapshot(&snapshot, 0).unwrap();
    assert_eq!(decoded.sequence, 256);
    assert_eq!(decoded.image.records.len(), 256);
    assert!(wal.len() > 1_024);
    assert!(snapshot.len() > 1_000_000);
}
