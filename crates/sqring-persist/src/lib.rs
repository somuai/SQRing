//! Crash-safe, per-shard persistence for SQRing's native memory state.
//!
//! The crate deliberately has no knowledge of Redis or Dragonfly. A
//! `PersistentMemory` is owned by exactly one existing shard runtime.

use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use monoio::buf::FixedBufferRegistry;
use monoio::fs::{self, File, OpenOptions};
use prometheus::{exponential_buckets, HistogramOpts, HistogramVec};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqring_memory::{
    CacheLookup, CacheWrite, MemoryError, MemoryRecord, MemoryStore, MemoryStoreConfig,
    MemoryStoreImage, RecordId, RecordInput, RetrievedRecord, StoredCacheEntry, ToolCallCacheKey,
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
    config: MemoryStoreConfig,
    directory: PathBuf,
    instance_id: u64,
    published_snapshot_sequence: Option<u64>,
}

impl PersistentMemory {
    pub async fn recover(
        config: MemoryStoreConfig,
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
        let snapshot = read_optional_bounded(&snapshot_path, MAX_SNAPSHOT_FILE_BYTES).await?;
        let (mut store, snapshot_sequence, has_snapshot) = match snapshot {
            Some(bytes) => {
                let payload = decode_snapshot(&bytes, shard_id)?;
                (
                    MemoryStore::from_image(config.clone(), payload.image, now)?,
                    payload.sequence,
                    true,
                )
            }
            None => (MemoryStore::new(config.clone())?, 0, false),
        };

        let path = wal_path(&directory, shard_id);
        let bytes = read_optional_bounded(&path, MAX_WAL_FILE_BYTES)
            .await?
            .unwrap_or_default();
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
        let replay = decode_wal(&bytes, shard_id, first_sequence)?;
        for frame in &replay.frames {
            if frame.sequence > snapshot_sequence {
                apply_operation(&mut store, &frame.operation)?;
            }
        }
        // Replay uses the original operation timestamps to reproduce absolute
        // expiries. Re-importing at recovery time removes entries whose
        // deadline passed while the process was down and rebuilds hot state.
        let recovered_image = store.export_image_at(now);
        let last_sequence = replay
            .frames
            .last()
            .map_or(snapshot_sequence, |frame| frame.sequence);
        ensure_snapshot_capacity(last_sequence, &recovered_image)?;
        store = MemoryStore::from_image(config.clone(), recovered_image, now)?;
        if replay.discarded_tail {
            rewrite_file_atomically(&path, &bytes[..replay.valid_len], true).await?;
        }
        let wal = WalWriter::open(path, shard_id, last_sequence, replay.valid_len as u64).await?;

        Ok(Self {
            store,
            wal,
            config,
            directory,
            instance_id: next_persistent_instance_id(),
            published_snapshot_sequence: has_snapshot.then_some(snapshot_sequence),
        })
    }

    pub fn store(&self) -> &MemoryStore {
        &self.store
    }

    pub fn shard_id(&self) -> u32 {
        self.wal.shard_id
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
        let expected_id = self.store.export_image_at(created_at).next_record_id;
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
        // The reference implementation is intentionally correctness-first:
        // validate the complete mutation against a reconstructed image before
        // making it durable. This ensures invalid requests never enter the WAL.
        self.store.purge_expired_at(now);
        let image = self.store.export_image_at(now);
        let mut preflight =
            MemoryStore::from_image_for_validation(self.config.clone(), image, now)?;
        let expected = apply_operation(&mut preflight, &operation)?;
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
        ensure_snapshot_capacity(next_sequence, &preflight.export_image_at(now))?;

        // Checkpoint the already-acknowledged prefix before appending the new
        // operation. A snapshot failure therefore cannot return an error for a
        // mutation that was nevertheless durably appended and applied.
        if self.wal.offset >= checkpoint_threshold {
            let plan = self.begin_snapshot(now);
            self.publish_snapshot(plan).await?;
        }

        let wal_started = std::time::Instant::now();
        self.wal.append(&operation).await?;
        persistence_metrics()
            .wal_write_latency
            .with_label_values(&[&self.wal.shard_id.to_string()])
            .observe(wal_started.elapsed().as_secs_f64());
        let actual = apply_operation(&mut self.store, &operation)
            .map_err(|error| PersistError::Invariant(error.to_string()))?;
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
        let bytes = encode_snapshot(self.wal.shard_id, &payload)?;
        let path = snapshot_path(&self.directory, self.wal.shard_id);
        rewrite_file_atomically(&path, &bytes, true).await?;
        self.wal.compact_after(plan.sequence).await?;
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
    let body = serde_json::to_vec(payload)?;
    encode_frame_with_limit(
        SNAPSHOT_MAGIC,
        shard_id,
        payload.sequence,
        &body,
        MAX_SNAPSHOT_PAYLOAD,
    )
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
    let payload: SnapshotPayload =
        serde_json::from_slice(&bytes[HEADER_LEN..HEADER_LEN + payload_len])?;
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
    let temporary = path.with_extension("tmp");
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temporary)
        .await?;
    let (result, _) = file.write_all_at(bytes.to_vec(), 0).await;
    result?;
    file.sync_all().await?;
    file.close().await?;
    fs::rename(&temporary, path).await?;
    if sync_parent {
        sync_parent_directory(path).await?;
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
