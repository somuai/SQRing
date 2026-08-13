//! Crash-safe, per-shard persistence for SQRing's native memory state.
//!
//! The crate deliberately has no knowledge of Redis or Dragonfly. A
//! `PersistentMemory` is owned by exactly one existing shard runtime.

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use monoio::buf::FixedBufferRegistry;
use monoio::fs::{self, File, OpenOptions};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqring_memory::{
    CacheWrite, MemoryError, MemoryRecord, MemoryStore, MemoryStoreConfig, MemoryStoreImage,
    RecordId, RecordInput, StoredCacheEntry, ToolCallCacheKey,
};
use thiserror::Error;
use time::OffsetDateTime;

const WAL_MAGIC: &[u8; 8] = b"SQRWAL01";
const SNAPSHOT_MAGIC: &[u8; 8] = b"SQRSNP01";
const FORMAT_VERSION: u16 = 1;
const HEADER_LEN: usize = 8 + 2 + 4 + 8 + 4;
const TRAILER_LEN: usize = 4;
pub const MAX_FRAME_PAYLOAD: usize = 8 * 1024 * 1024;
const WAL_FIXED_BUFFER_SIZE: usize = 64 * 1024;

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

#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotPlan {
    pub shard_id: u32,
    pub sequence: u64,
    pub image: MemoryStoreImage,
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
        let snapshot = read_optional(&snapshot_path).await?;
        let (mut store, snapshot_sequence) = match snapshot {
            Some(bytes) => {
                let payload = decode_snapshot(&bytes, shard_id)?;
                (
                    MemoryStore::from_image(config.clone(), payload.image, now)?,
                    payload.sequence,
                )
            }
            None => (MemoryStore::new(config.clone())?, 0),
        };

        let path = wal_path(&directory, shard_id);
        let bytes = read_optional(&path).await?.unwrap_or_default();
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
        store = MemoryStore::from_image(config.clone(), recovered_image, now)?;
        if replay.discarded_tail {
            rewrite_file_atomically(&path, &bytes[..replay.valid_len], false).await?;
        }
        let last_sequence = replay
            .frames
            .last()
            .map_or(snapshot_sequence, |frame| frame.sequence);
        let wal = WalWriter::open(path, shard_id, last_sequence, replay.valid_len as u64).await?;

        Ok(Self {
            store,
            wal,
            config,
            directory,
        })
    }

    pub fn store(&self) -> &MemoryStore {
        &self.store
    }

    pub fn store_mut(&mut self) -> &mut MemoryStore {
        &mut self.store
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

    /// Whether this shard's WAL slab is registered with its io_uring instance.
    pub fn wal_uses_kernel_registered_buffers(&self) -> bool {
        self.wal.fixed_buffers.is_kernel_registered()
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
        // The reference implementation is intentionally correctness-first:
        // validate the complete mutation against a reconstructed image before
        // making it durable. This ensures invalid requests never enter the WAL.
        let image = self.store.export_image_at(now);
        let mut preflight = MemoryStore::from_image(self.config.clone(), image, now)?;
        let expected = apply_operation(&mut preflight, &operation)?;

        self.wal.append(&operation).await?;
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
            sequence: self.wal.last_sequence,
            image: self.store.export_image_at(now),
        }
    }

    pub async fn publish_snapshot(&mut self, plan: SnapshotPlan) -> Result<(), PersistError> {
        if plan.shard_id != self.wal.shard_id {
            return Err(PersistError::WrongSnapshotShard {
                expected: self.wal.shard_id,
                actual: plan.shard_id,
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
        Ok(())
    }
}

struct WalWriter {
    file: Option<File>,
    fixed_buffers: FixedBufferRegistry,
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
        let fixed_buffers = FixedBufferRegistry::new(1, WAL_FIXED_BUFFER_SIZE)?;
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
        if written_len <= WAL_FIXED_BUFFER_SIZE {
            let mut fixed = self
                .fixed_buffers
                .acquire(0)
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
        let file = self.file.take().expect("open WAL file");
        file.close().await?;
        let bytes = read_optional(&self.path).await?.unwrap_or_default();
        let first_sequence = wal_first_sequence(&bytes)?.unwrap_or(cutoff.saturating_add(1));
        let replay = decode_wal(&bytes, self.shard_id, first_sequence)?;
        let mut suffix = Vec::new();
        for frame in replay.frames.iter().filter(|frame| frame.sequence > cutoff) {
            suffix.extend_from_slice(&encode_wal_frame(frame)?);
        }
        rewrite_file_atomically(&self.path, &suffix, true).await?;
        self.offset = suffix.len() as u64;
        self.file = Some(
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .open(&self.path)
                .await?,
        );
        Ok(())
    }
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
        let actual_crc = crc32fast::hash(&remaining[8..HEADER_LEN + payload_len]);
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
        expected_sequence = expected_sequence
            .checked_add(1)
            .ok_or(PersistError::SequenceExhausted)?;
    }
    Ok(WalReplay {
        frames,
        valid_len: offset,
        discarded_tail: false,
    })
}

fn encode_snapshot(shard_id: u32, payload: &SnapshotPayload) -> Result<Vec<u8>, PersistError> {
    let body = serde_json::to_vec(payload)?;
    encode_frame(SNAPSHOT_MAGIC, shard_id, payload.sequence, &body)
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
    if payload_len > MAX_FRAME_PAYLOAD || bytes.len() != HEADER_LEN + payload_len + TRAILER_LEN {
        return Err(PersistError::CorruptSnapshot(
            "snapshot length is invalid".to_owned(),
        ));
    }
    let expected_crc = read_u32(bytes, HEADER_LEN + payload_len);
    let actual_crc = crc32fast::hash(&bytes[8..HEADER_LEN + payload_len]);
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
    if payload.len() > MAX_FRAME_PAYLOAD {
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
    let crc = crc32fast::hash(&bytes[8..]);
    bytes.extend_from_slice(&crc.to_le_bytes());
    Ok(bytes)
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

async fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, PersistError> {
    match fs::read(path).await {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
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

    #[monoio::test_all]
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
        persistent
            .record_delete("agent-a", first.id, instant(13))
            .await
            .unwrap();
        let expected = persistent.store().export_image_at(instant(14));
        drop(persistent);

        let recovered = PersistentMemory::recover(config(), directory.path(), 7, instant(14))
            .await
            .unwrap();
        assert_eq!(recovered.store().export_image_at(instant(14)), expected);
        assert_eq!(recovered.last_sequence(), 4);
    }

    #[monoio::test_all]
    async fn wal_fixed_buffer_status_and_counters_match_the_selected_driver() {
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

        if native {
            assert_eq!(after.registrations, before.registrations + 1);
            assert!(after.fixed_writes > before.fixed_writes);
        } else {
            assert_eq!(after.registrations, before.registrations);
            assert_eq!(after.fixed_writes, before.fixed_writes);
        }
    }

    #[monoio::test_all]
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
        persistent.publish_snapshot(plan.clone()).await.unwrap();

        let snapshot_bytes = fs::read(snapshot_path(directory.path(), 9)).await.unwrap();
        let snapshot = decode_snapshot(&snapshot_bytes, 9).unwrap();
        assert_eq!(snapshot.sequence, plan.sequence);
        assert_eq!(snapshot.image, plan.image);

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
}
