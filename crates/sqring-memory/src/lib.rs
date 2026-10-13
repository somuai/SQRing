//! A single-threaded reference data model for SQRing's native agent memory.
//!
//! The crate intentionally owns no transport, I/O, persistence, or worker
//! threads. It is the behavior-preserving reference that later sharding and
//! persistence layers build on.

use std::{
    collections::{BTreeMap, HashMap},
    marker::PhantomData,
    mem::size_of,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant as StdInstant},
};

use mini_moka::unsync::Cache as HotCache;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;
use time::OffsetDateTime;
use usearch::{Index, IndexOptions, MetricKind, ScalarKind};

pub type RecordId = u64;

/// Hard cardinality limits owned by one memory-store shard.
///
/// A multi-shard process partitions its configured process budget into these
/// local limits before constructing stores, avoiding shared write-path state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryCapacityLimits {
    pub max_agents: usize,
    pub max_total_records: usize,
    /// Accounted logical bytes for records, metadata, embeddings, cache
    /// payloads, and a conservative estimate of ANN storage.
    pub max_total_bytes: usize,
}

impl Default for MemoryCapacityLimits {
    fn default() -> Self {
        Self {
            max_agents: 10_000,
            max_total_records: 100_000,
            max_total_bytes: 1024 * 1024 * 1024,
        }
    }
}

/// Exact search remains preferable through the largest measured passing row.
/// Goal 10's Linux baseline first failed at 5,000 records, so agents switch to
/// the derived ANN accelerator only after the 1,000-record exact-search row.
const ANN_MIN_INDEXED_RECORDS: usize = 1_001;
const ANN_CONNECTIVITY: usize = 16;
const ANN_EXPANSION_ADD: usize = 256;
const ANN_EXPANSION_SEARCH: usize = 512;
const ANN_MIN_CANDIDATES: usize = 512;
const ANN_CANDIDATE_MULTIPLIER: usize = 32;
const ANN_ESTIMATED_NODE_OVERHEAD_BYTES: usize = 128 + ANN_CONNECTIVITY * 2 * size_of::<u64>();
// Local RSS calibration (100/1,000/5,000 x 1,536-d vectors) observed up to
// 1.9954 x the original logical record estimate. Charge 3 x for headroom;
// this remains an accounting budget, not a hard allocator/RSS bound.
const RECORD_MEMORY_SAFETY_FACTOR: usize = 3;
static BYTE_CAPACITY_REJECTIONS: AtomicU64 = AtomicU64::new(0);

/// Process-local count of memory byte-budget rejections, suitable for
/// exporting through the server's Prometheus adapter.
pub fn byte_capacity_rejections_total() -> u64 {
    BYTE_CAPACITY_REJECTIONS.load(Ordering::Relaxed)
}

/// Retention and resource limits for the in-memory reference implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryStoreConfig {
    /// Maximum retained episodic records for each individual agent.
    pub max_records: usize,
    pub max_cache_entries: usize,
    pub max_vector_dimensions: usize,
    pub max_retrieve_limit: usize,
    pub hot_tier: Option<HotTierConfig>,
}

/// Bounded expiry policy for the optional in-process hot tier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotTierConfig {
    pub max_record_entries: u64,
    pub max_tool_entries: u64,
    pub time_to_live: Duration,
}

/// Observed lookups served by the hot tier since store construction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HotTierStats {
    pub record_hits: u64,
    pub record_misses: u64,
    pub tool_hits: u64,
    pub tool_misses: u64,
}

impl HotTierStats {
    pub fn lookups(self) -> u64 {
        self.record_hits + self.record_misses + self.tool_hits + self.tool_misses
    }

    pub fn hits(self) -> u64 {
        self.record_hits + self.tool_hits
    }

    pub fn hit_rate(self) -> Option<f64> {
        (self.lookups() != 0).then(|| self.hits() as f64 / self.lookups() as f64)
    }
}

/// Input to a record-oriented episodic write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordInput {
    pub agent_id: String,
    pub content: String,
    pub vector: Option<Vec<f32>>,
    pub metadata: Value,
}

impl RecordInput {
    pub fn new(agent_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            agent_id: agent_id.into(),
            content: content.into(),
            vector: None,
            metadata: Value::Object(Map::new()),
        }
    }
}

/// One bounded-retention episodic record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryRecord {
    pub id: RecordId,
    pub agent_id: String,
    pub content: String,
    pub metadata: Map<String, Value>,
    pub created_at: OffsetDateTime,
    pub vector_indexed: bool,
}

/// A retrieved record, optionally accompanied by a cosine-similarity score.
#[derive(Debug, Clone, PartialEq)]
pub struct RetrievedRecord {
    pub record: MemoryRecord,
    pub similarity: Option<f32>,
}

/// An MCP tool-call cache identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCallCacheKey {
    pub agent_id: String,
    pub tool_name: String,
    pub arguments: Value,
}

impl ToolCallCacheKey {
    pub fn new(
        agent_id: impl Into<String>,
        tool_name: impl Into<String>,
        arguments: Value,
    ) -> Self {
        Self {
            agent_id: agent_id.into(),
            tool_name: tool_name.into(),
            arguments,
        }
    }
}

/// The result of storing a cache entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheWrite {
    pub expires_at: OffsetDateTime,
    pub replaced: bool,
}

/// The result of looking up a cache entry.
#[derive(Debug, Clone, PartialEq)]
pub enum CacheLookup {
    Hit {
        result: Value,
        expires_at: OffsetDateTime,
    },
    Miss,
}

/// Stable, persistence-neutral representation of one authoritative record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredRecord {
    pub record: MemoryRecord,
    pub vector: Option<Vec<f32>>,
}

/// Stable, persistence-neutral representation of one authoritative cache item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredCacheEntry {
    pub canonical_key: String,
    pub result: Value,
    pub expires_at: OffsetDateTime,
}

/// Complete authoritative native-memory state at one per-shard snapshot cut.
///
/// Derived indexes, hot-tier copies, and cache statistics are deliberately not
/// serialized. `MemoryStore::from_image` validates and rebuilds those values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryStoreImage {
    pub format_version: u16,
    pub next_record_id: RecordId,
    pub records: Vec<StoredRecord>,
    pub cache: Vec<StoredCacheEntry>,
}

/// O(1) snapshot-size accounting state for persistence preflight. Entry byte
/// counts are exact `serde_json` lengths; punctuation/envelope bytes are added
/// by `sqring-persist` for its snapshot wrapper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryImageSize {
    pub next_record_id: RecordId,
    pub record_count: usize,
    pub record_entry_bytes: usize,
    pub cache_count: usize,
    pub cache_entry_bytes: usize,
}

/// Result of validating a mutation without changing the authoritative store.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryMutationPreview<T> {
    pub result: T,
    pub image_size: MemoryImageSize,
}

impl MemoryStoreImage {
    pub const FORMAT_VERSION: u16 = 1;
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MemoryError {
    #[error("invalid input: {0}")]
    InvalidInput(&'static str),
    #[error("capacity exceeded for {resource} (limit {limit})")]
    CapacityExceeded {
        resource: &'static str,
        limit: usize,
    },
    #[error("the record ID space is exhausted")]
    RecordIdExhausted,
    #[error("embedding vector contains NaN or infinity")]
    NonFiniteVector,
    #[error("embedding dimension mismatch: expected {expected}, got {actual}")]
    EmbeddingDimensionMismatch { expected: usize, actual: usize },
}

#[derive(Debug, Clone)]
struct CacheEntry {
    result: Value,
    expires_at: OffsetDateTime,
}

struct HotTier {
    records: HotCache<RecordId, MemoryRecord>,
    tool_results: HotCache<String, CacheEntry>,
    stats: HotTierStats,
}

struct AnnIndex {
    index: Index,
}

impl HotTier {
    fn new(config: &HotTierConfig) -> Self {
        Self {
            records: HotCache::builder()
                .max_capacity(config.max_record_entries)
                .time_to_live(config.time_to_live)
                .build(),
            tool_results: HotCache::builder()
                .max_capacity(config.max_tool_entries)
                .time_to_live(config.time_to_live)
                .build(),
            stats: HotTierStats::default(),
        }
    }
}

/// A non-`Send`, non-`Sync` single-threaded native memory store.
pub struct MemoryStore {
    config: MemoryStoreConfig,
    capacity_limits: MemoryCapacityLimits,
    next_record_id: RecordId,
    records: BTreeMap<RecordId, MemoryRecord>,
    record_bytes: HashMap<RecordId, usize>,
    record_snapshot_bytes: HashMap<RecordId, usize>,
    record_snapshot_bytes_total: usize,
    agent_records: HashMap<String, Vec<RecordId>>,
    embeddings: HashMap<RecordId, Vec<f32>>,
    agent_dimensions: HashMap<String, usize>,
    agent_indexed_counts: HashMap<String, usize>,
    ann_indexes: HashMap<String, AnnIndex>,
    cache: HashMap<String, CacheEntry>,
    cache_bytes: HashMap<String, usize>,
    cache_snapshot_bytes: HashMap<String, usize>,
    cache_snapshot_bytes_total: usize,
    accounted_bytes: usize,
    last_ann_update: Duration,
    hot_tier: Option<HotTier>,
    maintain_ann_indexes: bool,
    _single_threaded: PhantomData<Rc<()>>,
}

impl MemoryStore {
    pub fn new(config: MemoryStoreConfig) -> Result<Self, MemoryError> {
        Self::new_with_capacity_limits(config, MemoryCapacityLimits::default())
    }

    pub fn new_with_capacity_limits(
        config: MemoryStoreConfig,
        capacity_limits: MemoryCapacityLimits,
    ) -> Result<Self, MemoryError> {
        validate_config(&config)?;
        validate_capacity_limits(capacity_limits)?;
        let hot_tier = config.hot_tier.as_ref().map(HotTier::new);

        Ok(Self {
            config,
            capacity_limits,
            next_record_id: 1,
            records: BTreeMap::new(),
            record_bytes: HashMap::new(),
            record_snapshot_bytes: HashMap::new(),
            record_snapshot_bytes_total: 0,
            agent_records: HashMap::new(),
            embeddings: HashMap::new(),
            agent_dimensions: HashMap::new(),
            agent_indexed_counts: HashMap::new(),
            ann_indexes: HashMap::new(),
            cache: HashMap::new(),
            cache_bytes: HashMap::new(),
            cache_snapshot_bytes: HashMap::new(),
            cache_snapshot_bytes_total: 0,
            accounted_bytes: 0,
            last_ann_update: Duration::ZERO,
            hot_tier,
            maintain_ann_indexes: true,
            _single_threaded: PhantomData,
        })
    }

    pub fn config(&self) -> &MemoryStoreConfig {
        &self.config
    }

    pub fn hot_tier_stats(&self) -> Option<HotTierStats> {
        self.hot_tier.as_ref().map(|tier| tier.stats)
    }

    /// Captures the authoritative state at `now`, omitting expired cache
    /// entries and all rebuildable hot-tier state.
    pub fn export_image_at(&self, now: OffsetDateTime) -> MemoryStoreImage {
        MemoryStoreImage {
            format_version: MemoryStoreImage::FORMAT_VERSION,
            next_record_id: self.next_record_id,
            records: self
                .records
                .values()
                .cloned()
                .map(|record| StoredRecord {
                    vector: self.embeddings.get(&record.id).cloned(),
                    record,
                })
                .collect(),
            cache: self
                .cache
                .iter()
                .filter(|(_, entry)| entry.expires_at > now)
                .map(|(canonical_key, entry)| StoredCacheEntry {
                    canonical_key: canonical_key.clone(),
                    result: entry.result.clone(),
                    expires_at: entry.expires_at,
                })
                .collect(),
        }
    }

    /// Restores and validates an authoritative image, rebuilding every derived
    /// index and starting the optional hot tier empty.
    pub fn from_image(
        config: MemoryStoreConfig,
        image: MemoryStoreImage,
        now: OffsetDateTime,
    ) -> Result<Self, MemoryError> {
        Self::from_image_with_capacity_limits(config, image, now, MemoryCapacityLimits::default())
    }

    pub fn from_image_with_capacity_limits(
        config: MemoryStoreConfig,
        image: MemoryStoreImage,
        now: OffsetDateTime,
        capacity_limits: MemoryCapacityLimits,
    ) -> Result<Self, MemoryError> {
        Self::from_image_with_ann_maintenance(config, image, now, true, capacity_limits)
    }

    /// Reconstructs and validates authoritative state without materializing
    /// rebuildable ANN acceleration state.
    ///
    /// This is the persistence preflight seam: callers may validate and apply
    /// mutations to the returned copy, but must never use it as an
    /// authoritative serving store.
    pub fn from_image_for_validation(
        config: MemoryStoreConfig,
        image: MemoryStoreImage,
        now: OffsetDateTime,
    ) -> Result<Self, MemoryError> {
        Self::from_image_with_ann_maintenance(
            config,
            image,
            now,
            false,
            MemoryCapacityLimits::default(),
        )
    }

    pub fn from_image_for_validation_with_capacity_limits(
        config: MemoryStoreConfig,
        image: MemoryStoreImage,
        now: OffsetDateTime,
        capacity_limits: MemoryCapacityLimits,
    ) -> Result<Self, MemoryError> {
        Self::from_image_with_ann_maintenance(config, image, now, false, capacity_limits)
    }

    /// Returns exact JSON entry-size totals without walking retained records.
    /// For a snapshot at a time cut, first call `purge_expired_at(cut)` so
    /// expired cache entries are omitted just as they are by `export_image_at`.
    pub fn image_size(&self) -> MemoryImageSize {
        MemoryImageSize {
            next_record_id: self.next_record_id,
            record_count: self.records.len(),
            record_entry_bytes: self.record_snapshot_bytes_total,
            cache_count: self.cache.len(),
            cache_entry_bytes: self.cache_snapshot_bytes_total,
        }
    }

    /// Validates a record append and predicts its result and snapshot size
    /// without mutating this store. The successful WAL path uses the same
    /// invariants before making the operation durable.
    pub fn preview_record_at(
        &self,
        input: &RecordInput,
        created_at: OffsetDateTime,
    ) -> Result<MemoryMutationPreview<MemoryRecord>, MemoryError> {
        validate_non_empty(&input.agent_id, "agent_id must be non-empty")?;
        validate_non_empty(&input.content, "content must be non-empty")?;
        let metadata = metadata_object(&input.metadata)?;
        if self.next_record_id == RecordId::MAX {
            return Err(MemoryError::RecordIdExhausted);
        }
        if let Some(vector) = &input.vector {
            self.validate_vector_for_agent(&input.agent_id, vector)?;
        }

        let evict_id = self
            .agent_records
            .get(&input.agent_id)
            .filter(|records| records.len() >= self.config.max_records)
            .and_then(|records| records.first().copied());
        let creates_agent = !self.agent_records.contains_key(&input.agent_id);
        let charge = estimate_record_input_bytes(input, &metadata);
        if creates_agent && self.agent_records.len() >= self.capacity_limits.max_agents {
            return Err(MemoryError::CapacityExceeded {
                resource: "agents per shard",
                limit: self.capacity_limits.max_agents,
            });
        }
        if self.records.len() >= self.capacity_limits.max_total_records && evict_id.is_none() {
            return Err(MemoryError::CapacityExceeded {
                resource: "records per shard",
                limit: self.capacity_limits.max_total_records,
            });
        }
        let evicted_charge = evict_id
            .and_then(|id| self.record_bytes.get(&id).copied())
            .unwrap_or(0);
        if self
            .accounted_bytes
            .saturating_sub(evicted_charge)
            .saturating_add(charge)
            > self.capacity_limits.max_total_bytes
        {
            return Err(byte_capacity_exceeded(self.capacity_limits.max_total_bytes));
        }

        let record = MemoryRecord {
            id: self.next_record_id,
            agent_id: input.agent_id.clone(),
            content: input.content.clone(),
            metadata,
            created_at,
            vector_indexed: input.vector.is_some(),
        };
        let added_entry_bytes = stored_record_json_len(&record, input.vector.as_deref());
        let removed_entry_bytes = evict_id
            .and_then(|id| self.record_snapshot_bytes.get(&id).copied())
            .unwrap_or(0);
        let image_size = self.image_size_after(
            self.next_record_id + 1,
            1_isize - isize::from(evict_id.is_some()),
            added_entry_bytes as isize - removed_entry_bytes as isize,
            0,
            0,
        );
        Ok(MemoryMutationPreview {
            result: record,
            image_size,
        })
    }

    pub fn preview_record_delete(
        &self,
        agent_id: &str,
        record_id: RecordId,
    ) -> Result<MemoryMutationPreview<bool>, MemoryError> {
        validate_non_empty(agent_id, "agent_id must be non-empty")?;
        if record_id == 0 {
            return Err(MemoryError::InvalidInput("record_id must be positive"));
        }
        let deleted = self
            .records
            .get(&record_id)
            .is_some_and(|record| record.agent_id == agent_id);
        let removed_entry_bytes = if deleted {
            self.record_snapshot_bytes
                .get(&record_id)
                .copied()
                .unwrap_or(0)
        } else {
            0
        };
        Ok(MemoryMutationPreview {
            result: deleted,
            image_size: self.image_size_after(
                self.next_record_id,
                -isize::from(deleted),
                -(removed_entry_bytes as isize),
                0,
                0,
            ),
        })
    }

    /// Preview a cache write after the caller has purged expiry at `now`.
    /// Persistence establishes that shared time cut before every preview.
    pub fn preview_cache_put_at(
        &self,
        key: &ToolCallCacheKey,
        result: &Value,
        ttl: Duration,
        now: OffsetDateTime,
    ) -> Result<MemoryMutationPreview<CacheWrite>, MemoryError> {
        let canonical_key = canonical_cache_key(key)?;
        if !result.is_object() {
            return Err(MemoryError::InvalidInput("result must be a JSON object"));
        }
        let expires_at = expiry_at(now, ttl)?;
        let replaced = self.cache.contains_key(&canonical_key);
        let eviction_key = if !replaced && self.cache.len() >= self.config.max_cache_entries {
            self.cache
                .iter()
                .min_by(|(left_key, left), (right_key, right)| {
                    left.expires_at
                        .cmp(&right.expires_at)
                        .then_with(|| left_key.cmp(right_key))
                })
                .map(|(key, _)| key.as_str())
        } else {
            None
        };
        let old_charge = self.cache_bytes.get(&canonical_key).copied().unwrap_or(0);
        let evicted_charge = eviction_key
            .and_then(|key| self.cache_bytes.get(key).copied())
            .unwrap_or(0);
        let charge = estimate_cache_bytes(&canonical_key, result);
        if self
            .accounted_bytes
            .saturating_sub(old_charge)
            .saturating_sub(evicted_charge)
            .saturating_add(charge)
            > self.capacity_limits.max_total_bytes
        {
            return Err(byte_capacity_exceeded(self.capacity_limits.max_total_bytes));
        }

        let added_entry_bytes = stored_cache_entry_json_len(&canonical_key, result, expires_at);
        let old_entry_bytes = self
            .cache_snapshot_bytes
            .get(&canonical_key)
            .copied()
            .unwrap_or(0);
        let evicted_entry_bytes = eviction_key
            .and_then(|key| self.cache_snapshot_bytes.get(key).copied())
            .unwrap_or(0);
        let entries_removed = usize::from(eviction_key.is_some());
        Ok(MemoryMutationPreview {
            result: CacheWrite {
                expires_at,
                replaced,
            },
            image_size: self.image_size_after(
                self.next_record_id,
                0,
                0,
                1_isize - isize::from(replaced) - entries_removed as isize,
                added_entry_bytes as isize
                    - old_entry_bytes as isize
                    - evicted_entry_bytes as isize,
            ),
        })
    }

    pub fn preview_cache_delete(
        &self,
        key: &ToolCallCacheKey,
    ) -> Result<MemoryMutationPreview<bool>, MemoryError> {
        let canonical_key = canonical_cache_key(key)?;
        let removed = self.cache.contains_key(&canonical_key);
        let entry_bytes = if removed {
            self.cache_snapshot_bytes
                .get(&canonical_key)
                .copied()
                .unwrap_or(0)
        } else {
            0
        };
        Ok(MemoryMutationPreview {
            result: removed,
            image_size: self.image_size_after(
                self.next_record_id,
                0,
                0,
                -isize::from(removed),
                -(entry_bytes as isize),
            ),
        })
    }

    fn image_size_after(
        &self,
        next_record_id: RecordId,
        record_count_delta: isize,
        record_bytes_delta: isize,
        cache_count_delta: isize,
        cache_bytes_delta: isize,
    ) -> MemoryImageSize {
        MemoryImageSize {
            next_record_id,
            record_count: self.records.len().saturating_add_signed(record_count_delta),
            record_entry_bytes: self
                .record_snapshot_bytes_total
                .saturating_add_signed(record_bytes_delta),
            cache_count: self.cache.len().saturating_add_signed(cache_count_delta),
            cache_entry_bytes: self
                .cache_snapshot_bytes_total
                .saturating_add_signed(cache_bytes_delta),
        }
    }

    fn from_image_with_ann_maintenance(
        config: MemoryStoreConfig,
        image: MemoryStoreImage,
        now: OffsetDateTime,
        maintain_ann_indexes: bool,
        capacity_limits: MemoryCapacityLimits,
    ) -> Result<Self, MemoryError> {
        validate_config(&config)?;
        validate_capacity_limits(capacity_limits)?;
        if image.format_version != MemoryStoreImage::FORMAT_VERSION {
            return Err(MemoryError::InvalidInput(
                "unsupported memory image format version",
            ));
        }
        if image.next_record_id == 0 {
            return Err(MemoryError::InvalidInput("next_record_id must be positive"));
        }

        let mut store = Self::new_with_capacity_limits(config, capacity_limits)?;
        store.maintain_ann_indexes = maintain_ann_indexes;
        store.next_record_id = image.next_record_id;
        let record_import_started = StdInstant::now();
        for stored in image.records {
            let record = stored.record;
            let snapshot_entry_bytes = stored_record_json_len(&record, stored.vector.as_deref());
            validate_non_empty(&record.agent_id, "agent_id must be non-empty")?;
            validate_non_empty(&record.content, "content must be non-empty")?;
            if record.id == 0 || record.id >= store.next_record_id {
                return Err(MemoryError::InvalidInput(
                    "snapshot record ID is outside the allocated range",
                ));
            }
            if record.vector_indexed != stored.vector.is_some() {
                return Err(MemoryError::InvalidInput(
                    "snapshot vector_indexed flag does not match vector",
                ));
            }
            if store.records.contains_key(&record.id) {
                return Err(MemoryError::InvalidInput(
                    "snapshot contains duplicate record IDs",
                ));
            }
            if !store.agent_records.contains_key(&record.agent_id)
                && store.agent_records.len() >= store.capacity_limits.max_agents
            {
                return Err(MemoryError::CapacityExceeded {
                    resource: "agents per shard",
                    limit: store.capacity_limits.max_agents,
                });
            }
            if store.records.len() >= store.capacity_limits.max_total_records {
                return Err(MemoryError::CapacityExceeded {
                    resource: "records per shard",
                    limit: store.capacity_limits.max_total_records,
                });
            }
            if store
                .agent_records
                .get(&record.agent_id)
                .is_some_and(|records| records.len() >= store.config.max_records)
            {
                return Err(MemoryError::CapacityExceeded {
                    resource: "records per agent",
                    limit: store.config.max_records,
                });
            }
            if let Some(vector) = &stored.vector {
                store.validate_vector_for_agent(&record.agent_id, vector)?;
            }
            let charge = estimate_record_bytes(&record, stored.vector.as_deref());
            if store.accounted_bytes.saturating_add(charge) > store.capacity_limits.max_total_bytes
            {
                return Err(byte_capacity_exceeded(
                    store.capacity_limits.max_total_bytes,
                ));
            }

            store
                .agent_records
                .entry(record.agent_id.clone())
                .or_default()
                .push(record.id);
            if let Some(vector) = stored.vector {
                store
                    .agent_dimensions
                    .entry(record.agent_id.clone())
                    .or_insert(vector.len());
                store.embeddings.insert(record.id, vector);
                *store
                    .agent_indexed_counts
                    .entry(record.agent_id.clone())
                    .or_default() += 1;
            }
            store.accounted_bytes += charge;
            store.record_bytes.insert(record.id, charge);
            store
                .record_snapshot_bytes
                .insert(record.id, snapshot_entry_bytes);
            store.record_snapshot_bytes_total = store
                .record_snapshot_bytes_total
                .saturating_add(snapshot_entry_bytes);
            store.records.insert(record.id, record);
        }
        for record_ids in store.agent_records.values_mut() {
            record_ids.sort_unstable();
        }
        let record_import_elapsed = record_import_started.elapsed();

        for entry in image.cache {
            if entry.expires_at <= now {
                continue;
            }
            let snapshot_entry_bytes =
                stored_cache_entry_json_len(&entry.canonical_key, &entry.result, entry.expires_at);
            validate_stored_canonical_cache_key(&entry.canonical_key)?;
            if !entry.result.is_object() {
                return Err(MemoryError::InvalidInput("result must be a JSON object"));
            }
            if store.cache.contains_key(&entry.canonical_key) {
                return Err(MemoryError::InvalidInput(
                    "snapshot contains duplicate cache keys",
                ));
            }
            if store.cache.len() >= store.config.max_cache_entries {
                return Err(MemoryError::CapacityExceeded {
                    resource: "tool-call cache entries",
                    limit: store.config.max_cache_entries,
                });
            }
            let charge = estimate_cache_bytes(&entry.canonical_key, &entry.result);
            if store.accounted_bytes.saturating_add(charge) > store.capacity_limits.max_total_bytes
            {
                return Err(byte_capacity_exceeded(
                    store.capacity_limits.max_total_bytes,
                ));
            }
            store.accounted_bytes += charge;
            store
                .cache_bytes
                .insert(entry.canonical_key.clone(), charge);
            store
                .cache_snapshot_bytes
                .insert(entry.canonical_key.clone(), snapshot_entry_bytes);
            store.cache_snapshot_bytes_total = store
                .cache_snapshot_bytes_total
                .saturating_add(snapshot_entry_bytes);
            store.cache.insert(
                entry.canonical_key,
                CacheEntry {
                    result: entry.result,
                    expires_at: entry.expires_at,
                },
            );
        }

        let ann_rebuild_started = StdInstant::now();
        if store.maintain_ann_indexes {
            store.rebuild_all_ann_indexes();
        }
        if std::env::var_os("SQRING_RECOVERY_DIAGNOSTIC").is_some() {
            eprintln!(
                "memory_image_load records={} record_import_us={} ann_rebuild_us={} ann_enabled={}",
                store.records.len(),
                record_import_elapsed.as_micros(),
                ann_rebuild_started.elapsed().as_micros(),
                store.maintain_ann_indexes
            );
        }

        Ok(store)
    }

    pub fn record(&mut self, input: RecordInput) -> Result<MemoryRecord, MemoryError> {
        self.record_at(input, OffsetDateTime::now_utc())
    }

    /// Appends a record at a supplied instant. This is the deterministic test seam.
    pub fn record_at(
        &mut self,
        input: RecordInput,
        created_at: OffsetDateTime,
    ) -> Result<MemoryRecord, MemoryError> {
        let preview = self.preview_record_at(&input, created_at)?;
        let id = preview.result.id;
        let metadata = preview.result.metadata.clone();
        let evict_for_agent_limit = self
            .agent_records
            .get(&input.agent_id)
            .is_some_and(|records| records.len() >= self.config.max_records);
        if evict_for_agent_limit {
            self.evict_oldest_record(&input.agent_id);
        }
        let charge = estimate_record_input_bytes(&input, &metadata);
        let record = preview.result;
        let snapshot_entry_bytes = stored_record_json_len(&record, input.vector.as_deref());

        self.records.insert(id, record.clone());
        self.accounted_bytes += charge;
        self.record_bytes.insert(id, charge);
        self.record_snapshot_bytes.insert(id, snapshot_entry_bytes);
        self.record_snapshot_bytes_total = self
            .record_snapshot_bytes_total
            .saturating_add(snapshot_entry_bytes);
        self.cache_record_hot(record.clone());
        self.agent_records
            .entry(input.agent_id.clone())
            .or_default()
            .push(id);
        if let Some(vector) = input.vector {
            self.agent_dimensions
                .entry(input.agent_id)
                .or_insert(vector.len());
            self.embeddings.insert(id, vector);
            *self
                .agent_indexed_counts
                .entry(record.agent_id.clone())
                .or_default() += 1;
        }
        self.next_record_id += 1;
        self.refresh_ann_after_insert(&record.agent_id, id);

        Ok(record)
    }

    /// Deletes a record only when it belongs to the requested agent.
    pub fn record_delete(
        &mut self,
        agent_id: &str,
        record_id: RecordId,
    ) -> Result<bool, MemoryError> {
        validate_non_empty(agent_id, "agent_id must be non-empty")?;
        if record_id == 0 {
            return Err(MemoryError::InvalidInput("record_id must be positive"));
        }

        let belongs_to_agent = self
            .records
            .get(&record_id)
            .is_some_and(|record| record.agent_id == agent_id);
        if !belongs_to_agent {
            return Ok(false);
        }

        self.remove_record(record_id);
        Ok(true)
    }

    /// Retrieves semantic matches when `query_vector` is supplied, otherwise
    /// returns recent records in reverse chronological append order.
    pub fn retrieve(
        &mut self,
        agent_id: &str,
        query_vector: Option<&[f32]>,
        limit: usize,
    ) -> Result<Vec<RetrievedRecord>, MemoryError> {
        validate_non_empty(agent_id, "agent_id must be non-empty")?;
        validate_limit(limit, self.config.max_retrieve_limit)?;

        let Some(record_ids) = self.agent_records.get(agent_id) else {
            if let Some(query_vector) = query_vector {
                validate_vector(query_vector, self.config.max_vector_dimensions)?;
            }
            return Ok(Vec::new());
        };
        let record_ids = record_ids.clone();

        match query_vector {
            None => Ok(record_ids
                .into_iter()
                .rev()
                .take(limit)
                .filter_map(|id| self.resolve_record(id))
                .map(|record| RetrievedRecord {
                    record,
                    similarity: None,
                })
                .collect()),
            Some(query_vector) => {
                self.validate_vector_for_agent(agent_id, query_vector)?;
                if let Some(matches) = self.retrieve_ann(agent_id, query_vector, limit)? {
                    return Ok(matches);
                }
                self.retrieve_brute_force(record_ids, query_vector, limit)
            }
        }
    }

    fn retrieve_brute_force(
        &mut self,
        record_ids: Vec<RecordId>,
        query_vector: &[f32],
        limit: usize,
    ) -> Result<Vec<RetrievedRecord>, MemoryError> {
        let mut matches = Vec::new();
        for id in record_ids {
            let Some(embedding) = self.embeddings.get(&id).cloned() else {
                continue;
            };
            let Some(record) = self.resolve_record(id) else {
                continue;
            };
            let similarity = cosine_similarity(query_vector, &embedding)?;
            matches.push(RetrievedRecord {
                record,
                similarity: Some(similarity),
            });
        }
        sort_and_truncate_matches(&mut matches, limit);
        Ok(matches)
    }

    fn retrieve_ann(
        &mut self,
        agent_id: &str,
        query_vector: &[f32],
        limit: usize,
    ) -> Result<Option<Vec<RetrievedRecord>>, MemoryError> {
        if !self.ann_index_active(agent_id) {
            return Ok(None);
        }
        let Some(ann) = self.ann_indexes.get(agent_id) else {
            return Ok(None);
        };
        let candidate_count = limit
            .saturating_mul(ANN_CANDIDATE_MULTIPLIER)
            .max(ANN_MIN_CANDIDATES)
            .min(ann.index.size());
        let candidate_ids = match ann.index.search(query_vector, candidate_count) {
            Ok(found) => found.keys,
            Err(_) => {
                // ANN is derived state. A library failure must preserve the
                // authoritative record operation by falling back to exact KNN.
                self.ann_indexes.remove(agent_id);
                return Ok(None);
            }
        };
        let mut matches = Vec::with_capacity(candidate_ids.len());
        for id in candidate_ids {
            let Some(embedding) = self.embeddings.get(&id).cloned() else {
                continue;
            };
            let Some(record) = self.resolve_record(id) else {
                continue;
            };
            matches.push(RetrievedRecord {
                record,
                similarity: Some(cosine_similarity(query_vector, &embedding)?),
            });
        }
        sort_and_truncate_matches(&mut matches, limit);
        Ok(Some(matches))
    }

    pub fn cache_put(
        &mut self,
        key: ToolCallCacheKey,
        result: Value,
        ttl: Duration,
    ) -> Result<CacheWrite, MemoryError> {
        self.cache_put_at(key, result, ttl, OffsetDateTime::now_utc())
    }

    /// Stores a result at a supplied instant. This is the deterministic test seam.
    pub fn cache_put_at(
        &mut self,
        key: ToolCallCacheKey,
        result: Value,
        ttl: Duration,
        now: OffsetDateTime,
    ) -> Result<CacheWrite, MemoryError> {
        let key = canonical_cache_key(&key)?;
        if !result.is_object() {
            return Err(MemoryError::InvalidInput("result must be a JSON object"));
        }
        let expires_at = expiry_at(now, ttl)?;
        self.purge_expired(now);

        let replaced = self.cache.contains_key(&key);
        let eviction_key = if !replaced && self.cache.len() >= self.config.max_cache_entries {
            self.cache
                .iter()
                .min_by(|(left_key, left), (right_key, right)| {
                    left.expires_at
                        .cmp(&right.expires_at)
                        .then_with(|| left_key.cmp(right_key))
                })
                .map(|(key, _)| key.clone())
                .expect("a full cache has an entry")
        } else {
            String::new()
        };
        let old_charge = self.cache_bytes.get(&key).copied().unwrap_or(0);
        let evicted_charge = self.cache_bytes.get(&eviction_key).copied().unwrap_or(0);
        let charge = estimate_cache_bytes(&key, &result);
        let bytes_after_write = self
            .accounted_bytes
            .saturating_sub(old_charge)
            .saturating_sub(evicted_charge)
            .saturating_add(charge);
        if bytes_after_write > self.capacity_limits.max_total_bytes {
            return Err(byte_capacity_exceeded(self.capacity_limits.max_total_bytes));
        }
        if !eviction_key.is_empty() {
            self.cache.remove(&eviction_key);
            self.accounted_bytes = self.accounted_bytes.saturating_sub(evicted_charge);
            self.cache_bytes.remove(&eviction_key);
            self.remove_cache_snapshot_charge(&eviction_key);
            if let Some(hot_tier) = &mut self.hot_tier {
                hot_tier.tool_results.invalidate(&eviction_key);
            }
        }

        self.accounted_bytes = self.accounted_bytes.saturating_sub(old_charge) + charge;
        self.cache_bytes.insert(key.clone(), charge);
        self.remove_cache_snapshot_charge(&key);
        let snapshot_entry_bytes = stored_cache_entry_json_len(&key, &result, expires_at);
        self.cache_snapshot_bytes
            .insert(key.clone(), snapshot_entry_bytes);
        self.cache_snapshot_bytes_total = self
            .cache_snapshot_bytes_total
            .saturating_add(snapshot_entry_bytes);
        let entry = CacheEntry { result, expires_at };
        self.cache.insert(key.clone(), entry.clone());
        if let Some(hot_tier) = &mut self.hot_tier {
            hot_tier.tool_results.insert(key, entry);
        }
        Ok(CacheWrite {
            expires_at,
            replaced,
        })
    }

    pub fn cache_get(&mut self, key: &ToolCallCacheKey) -> Result<CacheLookup, MemoryError> {
        self.cache_get_at(key, OffsetDateTime::now_utc())
    }

    /// Looks up a result at a supplied instant. Expired entries are removed.
    pub fn cache_get_at(
        &mut self,
        key: &ToolCallCacheKey,
        now: OffsetDateTime,
    ) -> Result<CacheLookup, MemoryError> {
        let key = canonical_cache_key(key)?;
        if let Some(hot_tier) = &mut self.hot_tier {
            match hot_tier.tool_results.get(&key).cloned() {
                Some(entry) if entry.expires_at > now => {
                    hot_tier.stats.tool_hits += 1;
                    return Ok(CacheLookup::Hit {
                        result: entry.result,
                        expires_at: entry.expires_at,
                    });
                }
                Some(_) => hot_tier.tool_results.invalidate(&key),
                None => {}
            }
            hot_tier.stats.tool_misses += 1;
        }
        match self.cache.get(&key).cloned() {
            Some(entry) if entry.expires_at > now => {
                if let Some(hot_tier) = &mut self.hot_tier {
                    hot_tier.tool_results.insert(key.clone(), entry.clone());
                }
                Ok(CacheLookup::Hit {
                    result: entry.result,
                    expires_at: entry.expires_at,
                })
            }
            Some(_) => {
                self.cache.remove(&key);
                self.remove_cache_charge(&key);
                Ok(CacheLookup::Miss)
            }
            None => Ok(CacheLookup::Miss),
        }
    }

    pub fn cache_delete(&mut self, key: &ToolCallCacheKey) -> Result<bool, MemoryError> {
        let key = canonical_cache_key(key)?;
        if let Some(hot_tier) = &mut self.hot_tier {
            hot_tier.tool_results.invalidate(&key);
        }
        let removed = self.cache.remove(&key).is_some();
        if removed {
            self.remove_cache_charge(&key);
        }
        Ok(removed)
    }

    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    /// Returns the deterministic logical-byte estimate charged against the
    /// store's byte budget. This is not allocator RSS.
    pub fn accounted_memory_bytes(&self) -> usize {
        self.accounted_bytes
    }

    /// Time spent maintaining the derived ANN index during the most recent
    /// record insertion; zero when that insertion did not carry a vector.
    pub fn last_ann_update_duration(&self) -> Duration {
        self.last_ann_update
    }

    pub fn indexed_record_count(&self) -> usize {
        self.embeddings.len()
    }

    /// Reports whether an agent has crossed Goal 10's measured exact-search
    /// fallback threshold and has a live derived ANN accelerator.
    pub fn ann_index_active(&self, agent_id: &str) -> bool {
        self.ann_indexes.get(agent_id).is_some_and(|ann| {
            ann.index.size() >= ANN_MIN_INDEXED_RECORDS
                && ann.index.size() == self.agent_indexed_record_count(agent_id)
        })
    }

    /// Approximate bytes owned by the derived ANN graph/vector allocations.
    pub fn ann_index_memory_usage(&self, agent_id: &str) -> Option<usize> {
        self.ann_indexes
            .get(agent_id)
            .map(|ann| ann.index.memory_usage())
    }

    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    /// Next allocator value, exposed for persistence and shard-generation
    /// fencing. It is not itself a record ID until a write succeeds.
    pub fn next_record_id(&self) -> RecordId {
        self.next_record_id
    }

    /// Removes authoritative cache entries whose absolute expiry has passed.
    /// Persistence calls this before preflighting a mutation so the reference
    /// and authoritative stores observe the same time cut.
    pub fn purge_expired_at(&mut self, now: OffsetDateTime) {
        let expired = self
            .cache
            .iter()
            .filter(|(_, entry)| entry.expires_at <= now)
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in expired {
            self.cache.remove(&key);
            self.remove_cache_charge(&key);
            if let Some(hot_tier) = &mut self.hot_tier {
                hot_tier.tool_results.invalidate(&key);
            }
        }
    }

    fn validate_vector_for_agent(&self, agent_id: &str, vector: &[f32]) -> Result<(), MemoryError> {
        validate_vector(vector, self.config.max_vector_dimensions)?;
        if let Some(expected) = self.agent_dimensions.get(agent_id) {
            if *expected != vector.len() {
                return Err(MemoryError::EmbeddingDimensionMismatch {
                    expected: *expected,
                    actual: vector.len(),
                });
            }
        }
        Ok(())
    }

    fn purge_expired(&mut self, now: OffsetDateTime) {
        self.purge_expired_at(now);
    }

    fn evict_oldest_record(&mut self, agent_id: &str) {
        let oldest_record_id = self
            .agent_records
            .get(agent_id)
            .and_then(|records| records.first().copied());
        if let Some(record_id) = oldest_record_id {
            self.remove_record(record_id);
        }
    }

    fn remove_record(&mut self, record_id: RecordId) -> Option<MemoryRecord> {
        let record = self.records.remove(&record_id)?;
        if let Some(charge) = self.record_bytes.remove(&record_id) {
            self.accounted_bytes = self.accounted_bytes.saturating_sub(charge);
        }
        if let Some(snapshot_bytes) = self.record_snapshot_bytes.remove(&record_id) {
            self.record_snapshot_bytes_total = self
                .record_snapshot_bytes_total
                .saturating_sub(snapshot_bytes);
        }
        let agent_id = record.agent_id.clone();
        let remove_agent_entry = if let Some(record_ids) = self.agent_records.get_mut(&agent_id) {
            // Eviction and explicit deletion share this path. Retain only live
            // IDs so retrieval's limit is applied to records, never tombstones.
            record_ids.retain(|id| *id != record_id);
            record_ids.is_empty()
        } else {
            false
        };
        if remove_agent_entry {
            self.agent_records.remove(&agent_id);
        }
        if self.embeddings.remove(&record_id).is_some() {
            if let Some(count) = self.agent_indexed_counts.get_mut(&agent_id) {
                *count -= 1;
                if *count == 0 {
                    self.agent_indexed_counts.remove(&agent_id);
                }
            }
        }
        let ann_remove_failed = self
            .ann_indexes
            .get(&agent_id)
            .is_some_and(|ann| ann.index.remove(record_id).is_err());
        if ann_remove_failed || self.agent_indexed_record_count(&agent_id) == 0 {
            self.ann_indexes.remove(&agent_id);
        }
        if let Some(hot_tier) = &mut self.hot_tier {
            hot_tier.records.invalidate(&record_id);
        }
        self.refresh_agent_dimension(&agent_id);
        Some(record)
    }

    fn remove_cache_charge(&mut self, key: &str) {
        if let Some(charge) = self.cache_bytes.remove(key) {
            self.accounted_bytes = self.accounted_bytes.saturating_sub(charge);
        }
        self.remove_cache_snapshot_charge(key);
    }

    fn remove_cache_snapshot_charge(&mut self, key: &str) {
        if let Some(snapshot_bytes) = self.cache_snapshot_bytes.remove(key) {
            self.cache_snapshot_bytes_total = self
                .cache_snapshot_bytes_total
                .saturating_sub(snapshot_bytes);
        }
    }

    fn refresh_ann_after_insert(&mut self, agent_id: &str, record_id: RecordId) {
        let started = StdInstant::now();
        self.refresh_ann_after_insert_inner(agent_id, record_id);
        self.last_ann_update = started.elapsed();
    }

    fn refresh_ann_after_insert_inner(&mut self, agent_id: &str, record_id: RecordId) {
        if !self.maintain_ann_indexes {
            return;
        }
        let Some(vector) = self.embeddings.get(&record_id) else {
            return;
        };
        if let Some(ann) = self.ann_indexes.get(agent_id) {
            let grow_failed = if ann.index.size() >= ann.index.capacity() {
                let next_capacity = ann
                    .index
                    .capacity()
                    .saturating_mul(2)
                    .min(self.config.max_records)
                    .max(ann.index.size() + 1);
                ann.index.reserve(next_capacity).is_err()
            } else {
                false
            };
            if grow_failed || ann.index.add(record_id, vector).is_err() {
                self.ann_indexes.remove(agent_id);
            }
            return;
        }
        let options = IndexOptions {
            dimensions: vector.len(),
            metric: MetricKind::Cos,
            quantization: ScalarKind::F32,
            connectivity: ANN_CONNECTIVITY,
            expansion_add: ANN_EXPANSION_ADD,
            expansion_search: ANN_EXPANSION_SEARCH,
            multi: false,
        };
        // A fresh shadow index starts with this vector only. It is hidden from
        // retrieval unless complete. Failures never trigger a synchronous full
        // historical rebuild in a request.
        if let Ok(index) = Index::new(&options) {
            if index.reserve(16.min(self.config.max_records)).is_ok()
                && index.add(record_id, vector).is_ok()
            {
                self.ann_indexes
                    .insert(agent_id.to_owned(), AnnIndex { index });
            }
        }
    }

    fn agent_indexed_record_count(&self, agent_id: &str) -> usize {
        self.agent_indexed_counts
            .get(agent_id)
            .copied()
            .unwrap_or(0)
    }

    fn rebuild_all_ann_indexes(&mut self) {
        let agents = self.agent_records.keys().cloned().collect::<Vec<_>>();
        for agent_id in agents {
            if self.agent_indexed_record_count(&agent_id) > 0 {
                self.rebuild_ann_index(&agent_id);
            }
        }
    }

    fn rebuild_ann_index(&mut self, agent_id: &str) {
        let Some(dimensions) = self.agent_dimensions.get(agent_id).copied() else {
            return;
        };
        let Some(record_ids) = self.agent_records.get(agent_id) else {
            return;
        };
        let options = IndexOptions {
            dimensions,
            metric: MetricKind::Cos,
            quantization: ScalarKind::F32,
            connectivity: ANN_CONNECTIVITY,
            expansion_add: ANN_EXPANSION_ADD,
            expansion_search: ANN_EXPANSION_SEARCH,
            multi: false,
        };
        let Ok(index) = Index::new(&options) else {
            return;
        };
        let indexed_count = self.agent_indexed_record_count(agent_id);
        let initial_capacity = indexed_count
            .saturating_mul(2)
            .min(self.config.max_records)
            .max(indexed_count);
        if index.reserve(initial_capacity).is_err() {
            return;
        }
        for record_id in record_ids {
            let Some(vector) = self.embeddings.get(record_id) else {
                continue;
            };
            if index.add(*record_id, vector).is_err() {
                return;
            }
        }
        self.ann_indexes
            .insert(agent_id.to_owned(), AnnIndex { index });
    }

    fn refresh_agent_dimension(&mut self, agent_id: &str) {
        // Correctness-first reference behavior: recompute after every removal,
        // including a log-only record, so no stale dimension can survive.
        let dimension = self.agent_records.get(agent_id).and_then(|record_ids| {
            record_ids
                .iter()
                .find_map(|record_id| self.embeddings.get(record_id).map(Vec::len))
        });
        match dimension {
            Some(dimension) => {
                self.agent_dimensions.insert(agent_id.to_owned(), dimension);
            }
            None => {
                self.agent_dimensions.remove(agent_id);
            }
        }
    }

    fn cache_record_hot(&mut self, record: MemoryRecord) {
        if let Some(hot_tier) = &mut self.hot_tier {
            hot_tier.records.insert(record.id, record);
        }
    }

    fn resolve_record(&mut self, record_id: RecordId) -> Option<MemoryRecord> {
        if let Some(hot_tier) = &mut self.hot_tier {
            if let Some(record) = hot_tier.records.get(&record_id).cloned() {
                hot_tier.stats.record_hits += 1;
                return Some(record);
            }
            hot_tier.stats.record_misses += 1;
        }
        let record = self.records.get(&record_id).cloned();
        if let (Some(hot_tier), Some(record)) = (&mut self.hot_tier, &record) {
            hot_tier.records.insert(record_id, record.clone());
        }
        record
    }
}

fn sort_and_truncate_matches(matches: &mut Vec<RetrievedRecord>, limit: usize) {
    matches.sort_by(|left, right| {
        right
            .similarity
            .expect("semantic matches always have a similarity")
            .total_cmp(
                &left
                    .similarity
                    .expect("semantic matches always have a similarity"),
            )
            .then_with(|| left.record.id.cmp(&right.record.id))
    });
    matches.truncate(limit);
}

fn validate_config(config: &MemoryStoreConfig) -> Result<(), MemoryError> {
    if config.max_records == 0 {
        return Err(MemoryError::InvalidInput("max_records must be positive"));
    }
    if config.max_cache_entries == 0 {
        return Err(MemoryError::InvalidInput(
            "max_cache_entries must be positive",
        ));
    }
    if config.max_vector_dimensions == 0 {
        return Err(MemoryError::InvalidInput(
            "max_vector_dimensions must be positive",
        ));
    }
    if config.max_retrieve_limit == 0 {
        return Err(MemoryError::InvalidInput(
            "max_retrieve_limit must be positive",
        ));
    }
    if let Some(hot_tier) = &config.hot_tier {
        if hot_tier.max_record_entries == 0 || hot_tier.max_tool_entries == 0 {
            return Err(MemoryError::InvalidInput(
                "hot-tier capacities must be positive",
            ));
        }
        if hot_tier.time_to_live.is_zero() {
            return Err(MemoryError::InvalidInput("hot-tier TTL must be positive"));
        }
    }
    Ok(())
}

fn validate_capacity_limits(limits: MemoryCapacityLimits) -> Result<(), MemoryError> {
    if limits.max_agents == 0 {
        return Err(MemoryError::InvalidInput("max_agents must be positive"));
    }
    if limits.max_total_records == 0 {
        return Err(MemoryError::InvalidInput(
            "max_total_records must be positive",
        ));
    }
    if limits.max_total_bytes == 0 {
        return Err(MemoryError::InvalidInput(
            "max_total_bytes must be positive",
        ));
    }
    Ok(())
}

fn byte_capacity_exceeded(limit: usize) -> MemoryError {
    BYTE_CAPACITY_REJECTIONS.fetch_add(1, Ordering::Relaxed);
    MemoryError::CapacityExceeded {
        resource: "accounted bytes per shard",
        limit,
    }
}

fn stored_record_json_len(record: &MemoryRecord, vector: Option<&[f32]>) -> usize {
    #[derive(Serialize)]
    struct Ref<'a> {
        record: &'a MemoryRecord,
        vector: Option<&'a [f32]>,
    }
    serde_json::to_vec(&Ref { record, vector })
        .expect("validated record serializes")
        .len()
}

fn stored_cache_entry_json_len(key: &str, result: &Value, expires_at: OffsetDateTime) -> usize {
    #[derive(Serialize)]
    struct Ref<'a> {
        canonical_key: &'a str,
        result: &'a Value,
        expires_at: OffsetDateTime,
    }
    serde_json::to_vec(&Ref {
        canonical_key: key,
        result,
        expires_at,
    })
    .expect("validated cache entry serializes")
    .len()
}

fn estimate_record_input_bytes(input: &RecordInput, metadata: &Map<String, Value>) -> usize {
    let metadata_bytes = serde_json::to_vec(metadata)
        .expect("JSON metadata always serializes")
        .len();
    let vector_bytes = input.vector.as_ref().map_or(0, |vector| {
        vector
            .len()
            .saturating_mul(size_of::<f32>())
            .saturating_mul(2)
            .saturating_add(ANN_ESTIMATED_NODE_OVERHEAD_BYTES)
    });
    size_of::<MemoryRecord>()
        .saturating_add(input.agent_id.len())
        .saturating_add(input.content.len())
        .saturating_add(metadata_bytes)
        .saturating_add(vector_bytes)
        .saturating_mul(RECORD_MEMORY_SAFETY_FACTOR)
}

fn estimate_record_bytes(record: &MemoryRecord, vector: Option<&[f32]>) -> usize {
    let metadata_bytes = serde_json::to_vec(&record.metadata)
        .expect("JSON metadata always serializes")
        .len();
    let vector_bytes = vector.map_or(0, |vector| {
        vector
            .len()
            .saturating_mul(size_of::<f32>())
            .saturating_mul(2)
            .saturating_add(ANN_ESTIMATED_NODE_OVERHEAD_BYTES)
    });
    size_of::<MemoryRecord>()
        .saturating_add(record.agent_id.len())
        .saturating_add(record.content.len())
        .saturating_add(metadata_bytes)
        .saturating_add(vector_bytes)
        .saturating_mul(RECORD_MEMORY_SAFETY_FACTOR)
}

fn estimate_cache_bytes(key: &str, result: &Value) -> usize {
    size_of::<CacheEntry>()
        .saturating_add(key.len())
        .saturating_add(
            serde_json::to_vec(result)
                .expect("JSON value always serializes")
                .len(),
        )
}

fn validate_non_empty(value: &str, message: &'static str) -> Result<(), MemoryError> {
    if value.is_empty() {
        return Err(MemoryError::InvalidInput(message));
    }
    Ok(())
}

fn metadata_object(metadata: &Value) -> Result<Map<String, Value>, MemoryError> {
    metadata
        .as_object()
        .cloned()
        .ok_or(MemoryError::InvalidInput("metadata must be a JSON object"))
}

fn validate_vector(vector: &[f32], max_dimensions: usize) -> Result<(), MemoryError> {
    if vector.is_empty() {
        return Err(MemoryError::InvalidInput("vector must be non-empty"));
    }
    if vector.len() > max_dimensions {
        return Err(MemoryError::CapacityExceeded {
            resource: "vector dimensions",
            limit: max_dimensions,
        });
    }
    if vector.iter().any(|component| !component.is_finite()) {
        return Err(MemoryError::NonFiniteVector);
    }
    Ok(())
}

fn validate_limit(limit: usize, max_limit: usize) -> Result<(), MemoryError> {
    if limit == 0 {
        return Err(MemoryError::InvalidInput("limit must be positive"));
    }
    if limit > max_limit {
        return Err(MemoryError::CapacityExceeded {
            resource: "retrieve limit",
            limit: max_limit,
        });
    }
    Ok(())
}

fn canonical_cache_key(key: &ToolCallCacheKey) -> Result<String, MemoryError> {
    validate_non_empty(&key.agent_id, "agent_id must be non-empty")?;
    validate_non_empty(&key.tool_name, "tool_name must be non-empty")?;
    if !key.arguments.is_object() {
        return Err(MemoryError::InvalidInput("arguments must be a JSON object"));
    }

    Ok(canonical_json(&Value::Array(vec![
        Value::String(key.agent_id.clone()),
        Value::String(key.tool_name.clone()),
        key.arguments.clone(),
    ])))
}

fn validate_stored_canonical_cache_key(encoded: &str) -> Result<(), MemoryError> {
    let value: Value = serde_json::from_str(encoded)
        .map_err(|_| MemoryError::InvalidInput("snapshot cache key is not valid JSON"))?;
    let Value::Array(parts) = value else {
        return Err(MemoryError::InvalidInput(
            "snapshot cache key must encode [agent_id, tool_name, arguments]",
        ));
    };
    if parts.len() != 3 {
        return Err(MemoryError::InvalidInput(
            "snapshot cache key must encode [agent_id, tool_name, arguments]",
        ));
    }
    let agent_id = parts[0].as_str().ok_or(MemoryError::InvalidInput(
        "snapshot cache key agent_id must be a string",
    ))?;
    let tool_name = parts[1].as_str().ok_or(MemoryError::InvalidInput(
        "snapshot cache key tool_name must be a string",
    ))?;
    let key = ToolCallCacheKey::new(agent_id, tool_name, parts[2].clone());
    if canonical_cache_key(&key)? != encoded {
        return Err(MemoryError::InvalidInput(
            "snapshot cache key is not canonical",
        ));
    }
    Ok(())
}

fn canonical_json(value: &Value) -> String {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            serde_json::to_string(value).expect("serde_json::Value always serializes")
        }
        Value::Array(values) => {
            let values = values
                .iter()
                .map(canonical_json)
                .collect::<Vec<_>>()
                .join(",");
            format!("[{values}]")
        }
        Value::Object(map) => {
            let mut entries = map.iter().collect::<Vec<_>>();
            entries.sort_unstable_by_key(|(key, _)| *key);
            let entries = entries
                .into_iter()
                .map(|(key, value)| {
                    let key = serde_json::to_string(key)
                        .expect("JSON object keys always serialize as strings");
                    format!("{key}:{}", canonical_json(value))
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{entries}}}")
        }
    }
}

fn expiry_at(now: OffsetDateTime, ttl: Duration) -> Result<OffsetDateTime, MemoryError> {
    if ttl.is_zero() {
        return Err(MemoryError::InvalidInput("ttl must be positive"));
    }
    let ttl = time::Duration::try_from(ttl)
        .map_err(|_| MemoryError::InvalidInput("ttl is outside the supported range"))?;
    now.checked_add(ttl).ok_or(MemoryError::InvalidInput(
        "ttl is outside the supported range",
    ))
}

fn cosine_similarity(left: &[f32], right: &[f32]) -> Result<f32, MemoryError> {
    if left.len() != right.len() {
        return Err(MemoryError::EmbeddingDimensionMismatch {
            expected: left.len(),
            actual: right.len(),
        });
    }
    let (dot, left_norm, right_norm) = left.iter().zip(right).fold(
        (0.0_f64, 0.0_f64, 0.0_f64),
        |(dot, left_norm, right_norm), (left, right)| {
            let left = f64::from(*left);
            let right = f64::from(*right);
            (
                dot + left * right,
                left_norm + left * left,
                right_norm + right * right,
            )
        },
    );
    let denominator = left_norm.sqrt() * right_norm.sqrt();
    if denominator == 0.0 {
        Ok(0.0)
    } else {
        Ok((dot / denominator) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use proptest::prelude::*;
    use serde_json::json;

    static_assertions::assert_not_impl_any!(MemoryStore: Send, Sync);

    fn config() -> MemoryStoreConfig {
        MemoryStoreConfig {
            max_records: 16,
            max_cache_entries: 3,
            max_vector_dimensions: 4,
            max_retrieve_limit: 8,
            hot_tier: None,
        }
    }

    fn hot_config(record_entries: u64, tool_entries: u64) -> MemoryStoreConfig {
        MemoryStoreConfig {
            max_cache_entries: 16,
            hot_tier: Some(HotTierConfig {
                max_record_entries: record_entries,
                max_tool_entries: tool_entries,
                time_to_live: Duration::from_secs(60),
            }),
            ..config()
        }
    }

    fn instant(seconds: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(seconds).unwrap()
    }

    fn input(agent_id: &str, content: &str, vector: Option<Vec<f32>>) -> RecordInput {
        RecordInput {
            agent_id: agent_id.to_owned(),
            content: content.to_owned(),
            vector,
            metadata: json!({"source": "test"}),
        }
    }

    fn key(arguments: Value) -> ToolCallCacheKey {
        ToolCallCacheKey::new("agent-a", "weather", arguments)
    }

    #[test]
    fn mutation_previews_are_read_only_and_snapshot_counters_track_cache_lifecycle() {
        let mut store = MemoryStore::new(MemoryStoreConfig {
            max_cache_entries: 2,
            ..config()
        })
        .unwrap();
        for (k, value, ttl) in [("a", 1, 5), ("b", 2, 10), ("a", 3, 4), ("c", 4, 20)] {
            let key = ToolCallCacheKey::new("agent", k, json!({"x":"escaped\\\"λ"}));
            let result = json!({"value":value});
            let before = store.export_image_at(instant(1));
            let preview = store
                .preview_cache_put_at(&key, &result, Duration::from_secs(ttl), instant(1))
                .unwrap();
            assert_eq!(store.export_image_at(instant(1)), before);
            assert_eq!(
                store
                    .cache_put_at(key, result, Duration::from_secs(ttl), instant(1))
                    .unwrap(),
                preview.result
            );
            assert_eq!(store.image_size(), preview.image_size);
        }
        for tool in ["missing", "c"] {
            let key = ToolCallCacheKey::new("agent", tool, json!({"x":"escaped\\\"λ"}));
            let preview = store.preview_cache_delete(&key).unwrap();
            assert_eq!(store.cache_delete(&key).unwrap(), preview.result);
            assert_eq!(store.image_size(), preview.image_size);
        }
        store.purge_expired_at(instant(30));
        assert_eq!(store.image_size().cache_count, 0);
        assert_eq!(store.image_size().cache_entry_bytes, 0);
        let invalid = ToolCallCacheKey::new("", "tool", json!({}));
        assert!(store.preview_cache_delete(&invalid).is_err());
        assert!(store
            .preview_cache_put_at(&invalid, &json!({}), Duration::from_secs(1), instant(1))
            .is_err());
        let valid = ToolCallCacheKey::new("agent", "tool", json!({}));
        assert!(store
            .preview_cache_put_at(&valid, &json!([]), Duration::from_secs(1), instant(1))
            .is_err());
        assert!(store
            .preview_cache_put_at(&valid, &json!({}), Duration::ZERO, instant(1))
            .is_err());
        assert!(store.preview_record_delete("", 1).is_err());
        assert!(store.preview_record_delete("agent", 0).is_err());
        let added = store
            .record(input("agent", "record", Some(vec![1.0, 0.0])))
            .unwrap();
        for agent in ["other", "agent"] {
            let preview = store.preview_record_delete(agent, added.id).unwrap();
            assert_eq!(
                store.record_delete(agent, added.id).unwrap(),
                preview.result
            );
            assert_eq!(store.image_size(), preview.image_size);
        }
        let capped = MemoryStore::new_with_capacity_limits(
            config(),
            MemoryCapacityLimits {
                max_total_bytes: 1,
                ..MemoryCapacityLimits::default()
            },
        )
        .unwrap();
        assert!(matches!(
            capped.preview_cache_put_at(
                &valid,
                &json!({"large":"payload"}),
                Duration::from_secs(1),
                instant(1)
            ),
            Err(MemoryError::CapacityExceeded { .. })
        ));
    }

    #[test]
    fn shadow_ann_serves_exact_until_complete_and_activation_is_one_insert() {
        let mut store = MemoryStore::new(MemoryStoreConfig {
            max_records: 1_100,
            max_vector_dimensions: 4,
            max_retrieve_limit: 10,
            ..config()
        })
        .unwrap();
        let mut timings = Vec::new();
        for n in 0..ANN_MIN_INDEXED_RECORDS {
            let vector = ann_test_vector(n as u64);
            let began = StdInstant::now();
            let record = store
                .record(input("agent", "shadow", Some(vector.clone())))
                .unwrap();
            timings.push(began.elapsed());
            assert_eq!(store.ann_indexes["agent"].index.size(), n + 1);
            if n + 1 < ANN_MIN_INDEXED_RECORDS {
                assert!(!store.ann_index_active("agent"));
                // Independent exact ranking over authoritative embeddings.
                if n % 100 == 0 || n == 999 {
                    let mut expected = store
                        .embeddings
                        .iter()
                        .map(|(id, value)| (*id, cosine_similarity(&vector, value).unwrap()))
                        .collect::<Vec<_>>();
                    expected.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                    expected.truncate(10);
                    let actual = store.retrieve("agent", Some(&vector), 10).unwrap();
                    assert_eq!(
                        actual.iter().map(|v| v.record.id).collect::<Vec<_>>(),
                        expected.iter().map(|v| v.0).collect::<Vec<_>>()
                    );
                }
            } else {
                assert!(store.ann_index_active("agent"));
                assert_eq!(
                    store.retrieve("agent", Some(&vector), 1).unwrap()[0]
                        .record
                        .id,
                    record.id
                );
            }
        }
        let activation = timings[1_000];
        let mut nearby = timings[900..1_000].to_vec();
        nearby.sort();
        let median = nearby[nearby.len() / 2];
        println!(
            "ann_activation_us={} nearby_median_us={} ratio={:.3}",
            activation.as_micros(),
            median.as_micros(),
            activation.as_secs_f64() / median.as_secs_f64()
        );
        // A generous host-scheduling tolerance complements the structural proof
        // that the graph already contains 1,000 records before activation.
        assert!(activation <= median * 20 + Duration::from_millis(10));
        store.record_delete("agent", 1_000).unwrap();
        assert!(!store.ann_index_active("agent"));
        assert_eq!(store.ann_indexes["agent"].index.size(), 1_000);
    }

    #[test]
    #[ignore = "RSS diagnostic in fresh subprocesses; run explicitly in release mode"]
    fn rss_vs_accounted_bytes_1536_dimensions() {
        use std::process::Command;
        fn rss_bytes() -> usize {
            let output = Command::new("ps")
                .args(["-o", "rss=", "-p", &std::process::id().to_string()])
                .output()
                .expect("ps RSS measurement");
            assert!(output.status.success());
            String::from_utf8(output.stdout)
                .unwrap()
                .trim()
                .parse::<usize>()
                .unwrap()
                * 1024
        }
        if let Ok(size) = std::env::var("SQRING_RSS_DIAGNOSTIC_RECORDS") {
            let size: usize = size.parse().unwrap();
            let mut store = MemoryStore::new_with_capacity_limits(
                MemoryStoreConfig {
                    max_records: size + 1,
                    max_vector_dimensions: 1_536,
                    hot_tier: None,
                    ..config()
                },
                MemoryCapacityLimits {
                    max_total_bytes: 4 * 1024 * 1024 * 1024,
                    ..MemoryCapacityLimits::default()
                },
            )
            .unwrap();
            let before = rss_bytes();
            for n in 0..size {
                let mut record = RecordInput::new("rss-agent", "RSS diagnostic payload");
                record.vector = Some((0..1_536).map(|d| ((n + d) % 97) as f32 / 97.0).collect());
                store.record(record).unwrap();
            }
            let after = rss_bytes();
            let growth = after.saturating_sub(before);
            let accounted = store.accounted_memory_bytes();
            assert!(accounted > 0 && growth > 0);
            println!("rss_accounting records={size} dimensions=1536 rss_before_bytes={before} rss_after_bytes={after} rss_growth_bytes={growth} accounted_bytes={accounted} actual_over_accounted={:.4} accounted_per_record={:.1} rss_per_record={:.1} ann_memory_bytes={:?}",
                growth as f64/accounted as f64, accounted as f64/size as f64,
                growth as f64/size as f64, store.ann_index_memory_usage("rss-agent"));
            return;
        }
        for size in [100, 1_000, 5_000] {
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "tests::rss_vs_accounted_bytes_1536_dimensions",
                    "--exact",
                    "--ignored",
                    "--nocapture",
                ])
                .env("SQRING_RSS_DIAGNOSTIC_RECORDS", size.to_string())
                .output()
                .unwrap();
            print!("{}", String::from_utf8_lossy(&output.stdout));
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[test]
    fn record_and_recent_retrieval_are_agent_scoped_and_chronological() {
        let mut store = MemoryStore::new(config()).unwrap();
        let first = store
            .record_at(input("agent-a", "first", Some(vec![1.0, 0.0])), instant(1))
            .unwrap();
        store
            .record_at(input("agent-b", "other", None), instant(2))
            .unwrap();
        let latest = store
            .record_at(input("agent-a", "latest", None), instant(3))
            .unwrap();

        let records = store.retrieve("agent-a", None, 8).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].record.id, latest.id);
        assert_eq!(records[1].record.id, first.id);
        assert_eq!(records[0].similarity, None);
        assert!(!records[0].record.vector_indexed);
        assert!(records[1].record.vector_indexed);
        assert_eq!(store.indexed_record_count(), 1);
    }

    #[test]
    fn vector_recording_is_atomic_and_agent_dimensions_are_independent() {
        let mut store = MemoryStore::new(config()).unwrap();
        store
            .record_at(input("agent-a", "one", Some(vec![1.0, 0.0])), instant(1))
            .unwrap();
        let error = store.record_at(input("agent-a", "bad", Some(vec![1.0])), instant(2));
        assert_eq!(
            error,
            Err(MemoryError::EmbeddingDimensionMismatch {
                expected: 2,
                actual: 1,
            })
        );
        assert_eq!(store.record_count(), 1);
        assert_eq!(store.indexed_record_count(), 1);

        store
            .record_at(input("agent-b", "other", Some(vec![1.0])), instant(3))
            .unwrap();
        assert_eq!(store.indexed_record_count(), 2);
    }

    #[test]
    fn shard_agent_and_record_caps_reject_growth_and_delete_releases_capacity() {
        let limits = MemoryCapacityLimits {
            max_agents: 2,
            max_total_records: 3,
            max_total_bytes: 1_000_000,
        };
        let mut store = MemoryStore::new_with_capacity_limits(config(), limits).unwrap();
        let first = store.record(RecordInput::new("a", "first")).unwrap();
        store.record(RecordInput::new("b", "second")).unwrap();

        assert_eq!(
            store.record(RecordInput::new("c", "third")),
            Err(MemoryError::CapacityExceeded {
                resource: "agents per shard",
                limit: 2,
            })
        );
        let remaining_a = store.record(RecordInput::new("a", "third")).unwrap();
        assert_eq!(
            store.record(RecordInput::new("b", "fourth")),
            Err(MemoryError::CapacityExceeded {
                resource: "records per shard",
                limit: 3,
            })
        );
        assert!(store.record_delete("b", 2).unwrap());
        store.record(RecordInput::new("b", "replacement")).unwrap();
        assert_eq!(
            store.record(RecordInput::new("c", "fifth")),
            Err(MemoryError::CapacityExceeded {
                resource: "agents per shard",
                limit: 2,
            })
        );
        assert!(store.record_delete("a", first.id).unwrap());
        assert_eq!(
            store.record(RecordInput::new("c", "fifth")),
            Err(MemoryError::CapacityExceeded {
                resource: "agents per shard",
                limit: 2,
            })
        );
        assert!(store.record_delete("a", remaining_a.id).unwrap());
        let new_agent = store.record(RecordInput::new("c", "fifth")).unwrap();
        assert_eq!(new_agent.agent_id, "c");
    }

    #[test]
    fn byte_budget_charges_vector_and_ann_estimate_and_delete_releases_budget() {
        let vector_input = input("agent", "1536-dimensional payload", Some(vec![0.25; 1536]));
        let metadata = metadata_object(&vector_input.metadata).unwrap();
        let expected_charge = estimate_record_input_bytes(&vector_input, &metadata);
        assert!(expected_charge >= 1536 * size_of::<f32>() * 2 + ANN_ESTIMATED_NODE_OVERHEAD_BYTES);
        let mut store = MemoryStore::new_with_capacity_limits(
            MemoryStoreConfig {
                max_records: 4,
                max_cache_entries: 4,
                max_vector_dimensions: 1536,
                max_retrieve_limit: 4,
                hot_tier: None,
            },
            MemoryCapacityLimits {
                max_agents: 2,
                max_total_records: 4,
                max_total_bytes: expected_charge,
            },
        )
        .unwrap();
        let record = store.record(vector_input).unwrap();
        assert_eq!(store.accounted_memory_bytes(), expected_charge);
        assert!(matches!(
            store.record(input("agent", "over budget", None)),
            Err(MemoryError::CapacityExceeded {
                resource: "accounted bytes per shard",
                limit,
            }) if limit == expected_charge
        ));
        assert!(store.record_delete("agent", record.id).unwrap());
        assert_eq!(store.accounted_memory_bytes(), 0);
        store.record(input("agent", "small record", None)).unwrap();
        assert!(store.accounted_memory_bytes() > 0);
    }

    #[test]
    fn per_agent_retention_rollover_keeps_writing_at_shard_record_cap() {
        let mut config = config();
        config.max_records = 2;
        let mut store = MemoryStore::new_with_capacity_limits(
            config,
            MemoryCapacityLimits {
                max_agents: 1,
                max_total_records: 2,
                max_total_bytes: 1_000_000,
            },
        )
        .unwrap();
        let first = store.record(RecordInput::new("agent", "oldest")).unwrap();
        store.record(RecordInput::new("agent", "middle")).unwrap();
        let newest = store.record(RecordInput::new("agent", "newest")).unwrap();

        let records = store.retrieve("agent", None, 2).unwrap();
        assert_eq!(records.len(), 2);
        assert!(!records.iter().any(|record| record.record.id == first.id));
        assert!(records.iter().any(|record| record.record.id == newest.id));
    }

    #[test]
    fn image_restore_fails_closed_when_shard_budget_is_exceeded() {
        let mut source = MemoryStore::new(config()).unwrap();
        source.record(RecordInput::new("a", "one")).unwrap();
        source.record(RecordInput::new("b", "two")).unwrap();
        let image = source.export_image_at(OffsetDateTime::UNIX_EPOCH);
        assert!(matches!(
            MemoryStore::from_image_with_capacity_limits(
                config(),
                image,
                OffsetDateTime::UNIX_EPOCH,
                MemoryCapacityLimits {
                    max_agents: 1,
                    max_total_records: 2,
                    max_total_bytes: 1_000_000,
                },
            ),
            Err(MemoryError::CapacityExceeded {
                resource: "agents per shard",
                limit: 1,
            })
        ));
    }

    #[test]
    fn semantic_retrieval_ranks_vectors_and_handles_zero_vectors() {
        let mut store = MemoryStore::new(config()).unwrap();
        let exact = store
            .record_at(input("agent-a", "exact", Some(vec![1.0, 0.0])), instant(1))
            .unwrap();
        let orthogonal = store
            .record_at(
                input("agent-a", "orthogonal", Some(vec![0.0, 1.0])),
                instant(2),
            )
            .unwrap();
        store
            .record_at(input("agent-a", "plain", None), instant(3))
            .unwrap();

        let matches = store.retrieve("agent-a", Some(&[1.0, 0.0]), 2).unwrap();
        assert_eq!(matches[0].record.id, exact.id);
        assert_eq!(matches[1].record.id, orthogonal.id);
        assert_eq!(matches[0].similarity, Some(1.0));
        assert_eq!(matches[1].similarity, Some(0.0));

        let zero_query = store.retrieve("agent-a", Some(&[0.0, 0.0]), 8).unwrap();
        assert!(zero_query
            .iter()
            .all(|record| record.similarity == Some(0.0)));
        assert_eq!(store.retrieve("agent-c", Some(&[1.0]), 8).unwrap(), vec![]);
    }

    #[test]
    fn record_validation_fails_without_mutation() {
        let invalid_config = MemoryStoreConfig {
            max_records: 0,
            ..config()
        };
        assert!(matches!(
            MemoryStore::new(invalid_config),
            Err(MemoryError::InvalidInput("max_records must be positive"))
        ));

        let mut store = MemoryStore::new(config()).unwrap();
        assert!(matches!(
            store.record_at(input("", "content", None), instant(1)),
            Err(MemoryError::InvalidInput(_))
        ));
        assert!(matches!(
            store.record_at(input("agent", "", None), instant(1)),
            Err(MemoryError::InvalidInput(_))
        ));
        let mut invalid_metadata = input("agent", "content", None);
        invalid_metadata.metadata = json!(["not an object"]);
        assert!(matches!(
            store.record_at(invalid_metadata, instant(1)),
            Err(MemoryError::InvalidInput(_))
        ));
        assert!(matches!(
            store.record_at(input("agent", "empty", Some(vec![])), instant(1)),
            Err(MemoryError::InvalidInput(_))
        ));
        assert_eq!(
            store.record_at(input("agent", "nan", Some(vec![f32::NAN])), instant(1)),
            Err(MemoryError::NonFiniteVector)
        );
        assert!(matches!(
            store.record_at(
                input("agent", "wide", Some(vec![1.0, 2.0, 3.0, 4.0, 5.0])),
                instant(1)
            ),
            Err(MemoryError::CapacityExceeded { .. })
        ));
        assert_eq!(store.record_count(), 0);
    }

    #[test]
    fn per_agent_retention_rolls_old_records_off_without_failing_writes() {
        let mut store = MemoryStore::new(MemoryStoreConfig {
            max_records: 2,
            ..config()
        })
        .unwrap();
        let mut writes = Vec::new();

        for index in 0..8 {
            let content = format!("record-{index}");
            let record = store
                .record_at(
                    input("agent", &content, Some(vec![index as f32, 1.0])),
                    instant(index),
                )
                .unwrap();
            writes.push(record);
            assert!(store.record_count() <= 2);
            assert!(store.indexed_record_count() <= 2);
        }

        let retained = store.retrieve("agent", None, 2).unwrap();
        assert_eq!(retained.len(), 2);
        assert_eq!(retained[0].record.id, writes[7].id);
        assert_eq!(retained[1].record.id, writes[6].id);
        assert_eq!(retained[0].record.content, "record-7");
        assert_eq!(retained[1].record.content, "record-6");
        assert_eq!(store.record_count(), 2);
        assert_eq!(store.indexed_record_count(), 2);
    }

    #[test]
    fn per_agent_retention_never_evicts_or_blocks_another_tenant() {
        let mut store = MemoryStore::new(MemoryStoreConfig {
            max_records: 2,
            ..config()
        })
        .unwrap();
        store
            .record_at(input("agent-b", "b-first", None), instant(1))
            .unwrap();

        for index in 0..5 {
            let content = format!("a-{index}");
            store
                .record_at(input("agent-a", &content, None), instant(index + 2))
                .unwrap();
        }
        assert_eq!(
            store
                .retrieve("agent-b", None, 2)
                .unwrap()
                .into_iter()
                .map(|record| record.record.content)
                .collect::<Vec<_>>(),
            vec!["b-first"]
        );

        store
            .record_at(input("agent-b", "b-second", None), instant(8))
            .unwrap();
        store
            .record_at(input("agent-b", "b-third", None), instant(9))
            .unwrap();

        assert_eq!(
            store
                .retrieve("agent-a", None, 2)
                .unwrap()
                .into_iter()
                .map(|record| record.record.content)
                .collect::<Vec<_>>(),
            vec!["a-4", "a-3"]
        );
        assert_eq!(
            store
                .retrieve("agent-b", None, 2)
                .unwrap()
                .into_iter()
                .map(|record| record.record.content)
                .collect::<Vec<_>>(),
            vec!["b-third", "b-second"]
        );
        assert_eq!(store.record_count(), 4);
    }

    #[test]
    fn record_removals_prune_agent_index_so_retrieve_fills_its_limit() {
        let mut store = MemoryStore::new(MemoryStoreConfig {
            max_records: 5,
            ..config()
        })
        .unwrap();
        let mut original_records = Vec::new();
        for index in 1..=5 {
            let content = format!("record-{index}");
            original_records.push(
                store
                    .record_at(input("agent", &content, None), instant(index))
                    .unwrap(),
            );
        }

        assert!(store
            .record_delete("agent", original_records[4].id)
            .unwrap());
        assert!(store
            .record_delete("agent", original_records[3].id)
            .unwrap());
        assert_eq!(
            store
                .retrieve("agent", None, 3)
                .unwrap()
                .into_iter()
                .map(|record| record.record.content)
                .collect::<Vec<_>>(),
            vec!["record-3", "record-2", "record-1"]
        );

        for index in 6..=8 {
            let content = format!("record-{index}");
            store
                .record_at(input("agent", &content, None), instant(index))
                .unwrap();
        }

        assert_eq!(
            store
                .retrieve("agent", None, 5)
                .unwrap()
                .into_iter()
                .map(|record| record.record.content)
                .collect::<Vec<_>>(),
            vec!["record-8", "record-7", "record-6", "record-3", "record-2"]
        );
    }

    #[test]
    fn record_delete_is_tenant_scoped_and_cleans_up_embeddings() {
        let mut store = MemoryStore::new(config()).unwrap();
        let record = store
            .record_at(input("agent-a", "vector", Some(vec![1.0, 0.0])), instant(1))
            .unwrap();
        assert!(!store.record_delete("agent-b", record.id).unwrap());
        assert_eq!(store.record_count(), 1);
        assert!(store.record_delete("agent-a", record.id).unwrap());
        assert_eq!(store.record_count(), 0);
        assert_eq!(store.indexed_record_count(), 0);
        assert!(!store.record_delete("agent-a", record.id).unwrap());
        assert_eq!(
            store.record_delete("agent-a", 0),
            Err(MemoryError::InvalidInput("record_id must be positive"))
        );

        store
            .record_at(input("agent-a", "new model", Some(vec![1.0])), instant(2))
            .unwrap();
    }

    #[test]
    fn record_id_exhaustion_remains_a_terminal_error() {
        let mut store = MemoryStore::new(config()).unwrap();
        store.next_record_id = RecordId::MAX;
        assert_eq!(
            store.record_at(input("agent", "cannot allocate", None), instant(1)),
            Err(MemoryError::RecordIdExhausted)
        );
        assert_eq!(store.record_count(), 0);
    }

    #[test]
    fn image_round_trip_rebuilds_indexes_and_omits_expired_cache_and_hot_state() {
        let config = hot_config(4, 4);
        let mut store = MemoryStore::new(config.clone()).unwrap();
        let vector_record = store
            .record_at(input("agent", "vector", Some(vec![1.0, 0.0])), instant(1))
            .unwrap();
        store
            .record_at(input("agent", "plain", None), instant(2))
            .unwrap();
        store
            .cache_put_at(
                key(json!({"city": "active"})),
                json!({"temperature": 20}),
                Duration::from_secs(10),
                instant(5),
            )
            .unwrap();
        store
            .cache_put_at(
                key(json!({"city": "expired"})),
                json!({"temperature": 10}),
                Duration::from_secs(1),
                instant(5),
            )
            .unwrap();
        let _ = store.retrieve("agent", None, 2).unwrap();

        let image = store.export_image_at(instant(7));
        assert_eq!(image.records.len(), 2);
        assert_eq!(image.cache.len(), 1);
        let mut restored = MemoryStore::from_image(config, image.clone(), instant(7)).unwrap();

        assert_eq!(restored.export_image_at(instant(7)), image);
        assert_eq!(restored.hot_tier_stats(), Some(HotTierStats::default()));
        assert_eq!(restored.indexed_record_count(), 1);
        assert_eq!(
            restored.retrieve("agent", Some(&[1.0, 0.0]), 2).unwrap()[0]
                .record
                .id,
            vector_record.id
        );
        assert!(restored.record_delete("agent", vector_record.id).unwrap());
        restored
            .record_at(input("agent", "new dimension", Some(vec![1.0])), instant(8))
            .unwrap();
    }

    #[test]
    fn image_import_rejects_corrupt_derived_state_inputs() {
        let store_config = config();
        let mut store = MemoryStore::new(store_config.clone()).unwrap();
        store
            .record_at(input("agent", "one", Some(vec![1.0, 0.0])), instant(1))
            .unwrap();
        let image = store.export_image_at(instant(2));

        let mut wrong_flag = image.clone();
        wrong_flag.records[0].record.vector_indexed = false;
        assert_eq!(
            MemoryStore::from_image(store_config.clone(), wrong_flag, instant(2)).err(),
            Some(MemoryError::InvalidInput(
                "snapshot vector_indexed flag does not match vector"
            ))
        );

        let mut duplicate = image;
        duplicate.records.push(duplicate.records[0].clone());
        assert_eq!(
            MemoryStore::from_image(store_config.clone(), duplicate, instant(2)).err(),
            Some(MemoryError::InvalidInput(
                "snapshot contains duplicate record IDs"
            ))
        );

        let mut cache_store = MemoryStore::new(store_config.clone()).unwrap();
        cache_store
            .cache_put_at(
                key(json!({"n": 1})),
                json!({"ok": true}),
                Duration::from_secs(60),
                instant(1),
            )
            .unwrap();
        let mut noncanonical = cache_store.export_image_at(instant(2));
        noncanonical.cache[0].canonical_key = r#"["agent","weather",{"z":1,"a":2}]"#.to_owned();
        assert_eq!(
            MemoryStore::from_image(store_config, noncanonical, instant(2)).err(),
            Some(MemoryError::InvalidInput(
                "snapshot cache key is not canonical"
            ))
        );
    }

    #[test]
    fn retrieve_validates_limits_and_embedding_dimensions() {
        let mut store = MemoryStore::new(config()).unwrap();
        store
            .record_at(input("agent", "one", Some(vec![1.0, 0.0])), instant(1))
            .unwrap();
        assert!(matches!(
            store.retrieve("", None, 1),
            Err(MemoryError::InvalidInput(_))
        ));
        assert!(matches!(
            store.retrieve("agent", None, 0),
            Err(MemoryError::InvalidInput(_))
        ));
        assert!(matches!(
            store.retrieve("agent", None, 9),
            Err(MemoryError::CapacityExceeded {
                resource: "retrieve limit",
                ..
            })
        ));
        assert_eq!(
            store.retrieve("agent", Some(&[1.0]), 1),
            Err(MemoryError::EmbeddingDimensionMismatch {
                expected: 2,
                actual: 1,
            })
        );
        assert_eq!(
            store.retrieve("unknown", Some(&[f32::INFINITY]), 1),
            Err(MemoryError::NonFiniteVector)
        );
    }

    #[test]
    fn cache_uses_canonical_keys_and_replaces_existing_entries() {
        let mut store = MemoryStore::new(config()).unwrap();
        let first_key = key(serde_json::from_str(r#"{"nested":{"z":1,"a":2}}"#).unwrap());
        let second_key = key(serde_json::from_str(r#"{"nested":{"a":2,"z":1}}"#).unwrap());
        let first_write = store
            .cache_put_at(
                first_key,
                json!({"content": []}),
                Duration::from_secs(10),
                instant(1),
            )
            .unwrap();
        assert!(!first_write.replaced);
        let second_write = store
            .cache_put_at(
                second_key.clone(),
                json!({"content": [{"type": "text", "text": "new"}]}),
                Duration::from_secs(10),
                instant(2),
            )
            .unwrap();
        assert!(second_write.replaced);
        assert_eq!(store.cache_len(), 1);
        assert!(matches!(
            store.cache_get_at(&second_key, instant(3)).unwrap(),
            CacheLookup::Hit { result, .. } if result["content"][0]["text"] == "new"
        ));
    }

    #[test]
    fn cache_expires_evicts_and_deletes_deterministically() {
        let mut store = MemoryStore::new(MemoryStoreConfig {
            max_cache_entries: 2,
            ..config()
        })
        .unwrap();
        let early = key(json!({"id": 1}));
        let late = key(json!({"id": 2}));
        let newest = key(json!({"id": 3}));
        store
            .cache_put_at(early.clone(), json!({}), Duration::from_secs(2), instant(1))
            .unwrap();
        store
            .cache_put_at(late.clone(), json!({}), Duration::from_secs(9), instant(1))
            .unwrap();
        store
            .cache_put_at(
                newest.clone(),
                json!({}),
                Duration::from_secs(5),
                instant(1),
            )
            .unwrap();
        assert_eq!(
            store.cache_get_at(&early, instant(2)).unwrap(),
            CacheLookup::Miss
        );
        assert!(matches!(
            store.cache_get_at(&late, instant(2)).unwrap(),
            CacheLookup::Hit { .. }
        ));
        assert!(store.cache_delete(&newest).unwrap());
        assert!(!store.cache_delete(&newest).unwrap());

        store
            .cache_put_at(
                newest.clone(),
                json!({}),
                Duration::from_secs(1),
                instant(3),
            )
            .unwrap();
        assert_eq!(
            store.cache_get_at(&newest, instant(4)).unwrap(),
            CacheLookup::Miss
        );

        let mut tied_store = MemoryStore::new(MemoryStoreConfig {
            max_cache_entries: 1,
            ..config()
        })
        .unwrap();
        let left = key(json!({"id": "a"}));
        let right = key(json!({"id": "b"}));
        tied_store
            .cache_put_at(left.clone(), json!({}), Duration::from_secs(5), instant(10))
            .unwrap();
        tied_store
            .cache_put_at(
                right.clone(),
                json!({}),
                Duration::from_secs(5),
                instant(10),
            )
            .unwrap();
        assert!(canonical_cache_key(&left).unwrap() < canonical_cache_key(&right).unwrap());
        assert_eq!(
            tied_store.cache_get_at(&left, instant(11)).unwrap(),
            CacheLookup::Miss
        );
        assert!(matches!(
            tied_store.cache_get_at(&right, instant(11)).unwrap(),
            CacheLookup::Hit { .. }
        ));
    }

    #[test]
    fn cache_rejects_invalid_inputs_and_clocked_conveniences_work() {
        let mut store = MemoryStore::new(config()).unwrap();
        let invalid_arguments = ToolCallCacheKey::new("agent", "tool", json!(["array"]));
        assert!(matches!(
            store.cache_put_at(
                invalid_arguments,
                json!({}),
                Duration::from_secs(1),
                instant(1)
            ),
            Err(MemoryError::InvalidInput(_))
        ));
        assert!(matches!(
            store.cache_put_at(
                key(json!({})),
                json!([]),
                Duration::from_secs(1),
                instant(1)
            ),
            Err(MemoryError::InvalidInput(_))
        ));
        assert!(matches!(
            store.cache_put_at(key(json!({})), json!({}), Duration::ZERO, instant(1)),
            Err(MemoryError::InvalidInput(_))
        ));

        let record = store.record(input("agent", "clocked", None)).unwrap();
        assert!(record.created_at <= OffsetDateTime::now_utc());
        store
            .cache_put(key(json!({"now": true})), json!({}), Duration::from_secs(1))
            .unwrap();
        assert!(matches!(
            store.cache_get(&key(json!({"now": true}))).unwrap(),
            CacheLookup::Hit { .. }
        ));
    }

    #[test]
    fn hot_and_uncached_reads_return_identical_data() {
        let mut hot = MemoryStore::new(hot_config(4, 4)).unwrap();
        let mut uncached = MemoryStore::new(config()).unwrap();
        for index in 0..4 {
            let content = format!("record-{index}");
            let input = input("agent", &content, Some(vec![index as f32, 1.0]));
            assert_eq!(
                hot.record_at(input.clone(), instant(index)),
                uncached.record_at(input, instant(index))
            );
        }
        let cache_key = key(json!({"city": "Pune"}));
        let result = json!({"content": [{"type": "text", "text": "sunny"}]});
        assert_eq!(
            hot.cache_put_at(
                cache_key.clone(),
                result.clone(),
                Duration::from_secs(10),
                instant(10)
            ),
            uncached.cache_put_at(
                cache_key.clone(),
                result,
                Duration::from_secs(10),
                instant(10)
            )
        );

        for _ in 0..2 {
            assert_eq!(
                hot.retrieve("agent", None, 4),
                uncached.retrieve("agent", None, 4)
            );
            assert_eq!(
                hot.retrieve("agent", Some(&[1.0, 1.0]), 4),
                uncached.retrieve("agent", Some(&[1.0, 1.0]), 4)
            );
            assert_eq!(
                hot.cache_get_at(&cache_key, instant(11)),
                uncached.cache_get_at(&cache_key, instant(11))
            );
        }
        assert!(hot.hot_tier_stats().unwrap().hits() > 0);

        assert_eq!(
            hot.cache_get_at(&cache_key, instant(20)),
            uncached.cache_get_at(&cache_key, instant(20))
        );
        assert_eq!(
            hot.cache_delete(&cache_key),
            uncached.cache_delete(&cache_key)
        );
        assert_eq!(
            hot.record_delete("agent", 1),
            uncached.record_delete("agent", 1)
        );
        assert_eq!(
            hot.retrieve("agent", None, 3),
            uncached.retrieve("agent", None, 3)
        );
    }

    #[test]
    fn hot_tier_capacity_is_tuned_against_agent_memory_accesses() {
        fn measured_hit_rate(capacity: u64) -> f64 {
            let mut store = MemoryStore::new(hot_config(capacity, capacity)).unwrap();
            for index in 0..12 {
                let content = format!("record-{index}");
                store
                    .record_at(input("agent", &content, None), instant(index))
                    .unwrap();
                let tool_key = ToolCallCacheKey::new("agent", format!("tool-{index}"), json!({}));
                store
                    .cache_put_at(
                        tool_key,
                        json!({"content": []}),
                        Duration::from_secs(60),
                        instant(index),
                    )
                    .unwrap();
            }
            for _ in 0..20 {
                for limit in [1, 2, 4, 2] {
                    store.retrieve("agent", None, limit).unwrap();
                }
                for index in [8, 9, 10, 11, 8, 9, 10, 11] {
                    let tool_key =
                        ToolCallCacheKey::new("agent", format!("tool-{index}"), json!({}));
                    store.cache_get_at(&tool_key, instant(30)).unwrap();
                }
            }
            store.hot_tier_stats().unwrap().hit_rate().unwrap()
        }

        let measurements = [2_u64, 4, 8]
            .into_iter()
            .map(|capacity| (capacity, measured_hit_rate(capacity)))
            .collect::<Vec<_>>();
        let selected = measurements
            .iter()
            .reduce(|best, candidate| {
                if candidate.1 > best.1 {
                    candidate
                } else {
                    best
                }
            })
            .unwrap();
        eprintln!("hot-tier capacity measurements: {measurements:?}; selected: {selected:?}");
        assert_eq!(selected.0, 4);
        assert!(selected.1 > measurements[0].1);
    }

    #[test]
    fn cosine_similarity_rejects_mismatched_lengths() {
        assert_eq!(
            cosine_similarity(&[1.0], &[1.0, 0.0]),
            Err(MemoryError::EmbeddingDimensionMismatch {
                expected: 1,
                actual: 2,
            })
        );
    }

    #[test]
    fn validation_helpers_reject_every_publicly_invalid_boundary() {
        for invalid in [
            MemoryStoreConfig {
                max_records: 0,
                ..config()
            },
            MemoryStoreConfig {
                max_cache_entries: 0,
                ..config()
            },
            MemoryStoreConfig {
                max_vector_dimensions: 0,
                ..config()
            },
            MemoryStoreConfig {
                max_retrieve_limit: 0,
                ..config()
            },
            MemoryStoreConfig {
                hot_tier: Some(HotTierConfig {
                    max_record_entries: 0,
                    max_tool_entries: 1,
                    time_to_live: Duration::from_secs(1),
                }),
                ..config()
            },
            MemoryStoreConfig {
                hot_tier: Some(HotTierConfig {
                    max_record_entries: 1,
                    max_tool_entries: 0,
                    time_to_live: Duration::from_secs(1),
                }),
                ..config()
            },
            MemoryStoreConfig {
                hot_tier: Some(HotTierConfig {
                    max_record_entries: 1,
                    max_tool_entries: 1,
                    time_to_live: Duration::ZERO,
                }),
                ..config()
            },
        ] {
            assert!(MemoryStore::new(invalid).is_err());
        }

        assert_eq!(
            validate_non_empty("", "empty"),
            Err(MemoryError::InvalidInput("empty"))
        );
        assert_eq!(
            metadata_object(&json!(null)),
            Err(MemoryError::InvalidInput("metadata must be a JSON object"))
        );
        assert_eq!(
            validate_vector(&[], 4),
            Err(MemoryError::InvalidInput("vector must be non-empty"))
        );
        assert_eq!(
            validate_vector(&[1.0, 2.0], 1),
            Err(MemoryError::CapacityExceeded {
                resource: "vector dimensions",
                limit: 1,
            })
        );
        assert_eq!(
            validate_vector(&[f32::NEG_INFINITY], 4),
            Err(MemoryError::NonFiniteVector)
        );
        assert_eq!(
            validate_limit(0, 1),
            Err(MemoryError::InvalidInput("limit must be positive"))
        );
        assert_eq!(
            validate_limit(2, 1),
            Err(MemoryError::CapacityExceeded {
                resource: "retrieve limit",
                limit: 1,
            })
        );

        assert!(matches!(
            canonical_cache_key(&ToolCallCacheKey::new("", "tool", json!({}))),
            Err(MemoryError::InvalidInput("agent_id must be non-empty"))
        ));
        assert!(matches!(
            canonical_cache_key(&ToolCallCacheKey::new("agent", "", json!({}))),
            Err(MemoryError::InvalidInput("tool_name must be non-empty"))
        ));
        assert!(matches!(
            canonical_cache_key(&ToolCallCacheKey::new("agent", "tool", json!(null))),
            Err(MemoryError::InvalidInput("arguments must be a JSON object"))
        ));

        for encoded in [
            "not-json",
            "{}",
            "[]",
            "[\"agent\",\"tool\"]",
            "[1,\"tool\",{}]",
            "[\"agent\",1,{}]",
            "[\"agent\",\"tool\",[]]",
        ] {
            assert!(
                validate_stored_canonical_cache_key(encoded).is_err(),
                "{encoded}"
            );
        }
        assert_eq!(
            expiry_at(instant(1), Duration::ZERO),
            Err(MemoryError::InvalidInput("ttl must be positive"))
        );
        assert!(expiry_at(instant(1), Duration::MAX).is_err());

        let value = json!({"z": [true, null, 3], "a": {"y": "value", "b": false}});
        assert_eq!(
            canonical_json(&value),
            r#"{"a":{"b":false,"y":"value"},"z":[true,null,3]}"#
        );
        assert_eq!(cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]), Ok(1.0));
        assert_eq!(cosine_similarity(&[0.0], &[1.0]), Ok(0.0));

        let empty_stats = HotTierStats::default();
        assert_eq!(empty_stats.lookups(), 0);
        assert_eq!(empty_stats.hits(), 0);
        assert_eq!(empty_stats.hit_rate(), None);
    }

    #[test]
    fn image_import_rejects_every_authoritative_invariant_and_skips_expired_cache() {
        let store_config = config();
        let record = MemoryRecord {
            id: 1,
            agent_id: "agent".to_owned(),
            content: "record".to_owned(),
            metadata: Map::new(),
            created_at: instant(1),
            vector_indexed: false,
        };
        let base = MemoryStoreImage {
            format_version: MemoryStoreImage::FORMAT_VERSION,
            next_record_id: 2,
            records: vec![StoredRecord {
                record: record.clone(),
                vector: None,
            }],
            cache: vec![],
        };

        let mut wrong_version = base.clone();
        wrong_version.format_version += 1;
        assert_eq!(
            MemoryStore::from_image(store_config.clone(), wrong_version, instant(2)).err(),
            Some(MemoryError::InvalidInput(
                "unsupported memory image format version"
            ))
        );
        let mut zero_next_id = base.clone();
        zero_next_id.next_record_id = 0;
        assert_eq!(
            MemoryStore::from_image(store_config.clone(), zero_next_id, instant(2)).err(),
            Some(MemoryError::InvalidInput("next_record_id must be positive"))
        );

        let mut empty_agent = base.clone();
        empty_agent.records[0].record.agent_id.clear();
        assert_eq!(
            MemoryStore::from_image(store_config.clone(), empty_agent, instant(2)).err(),
            Some(MemoryError::InvalidInput("agent_id must be non-empty"))
        );
        let mut empty_content = base.clone();
        empty_content.records[0].record.content.clear();
        assert_eq!(
            MemoryStore::from_image(store_config.clone(), empty_content, instant(2)).err(),
            Some(MemoryError::InvalidInput("content must be non-empty"))
        );
        for invalid_id in [0, 2] {
            let mut invalid = base.clone();
            invalid.records[0].record.id = invalid_id;
            assert_eq!(
                MemoryStore::from_image(store_config.clone(), invalid, instant(2)).err(),
                Some(MemoryError::InvalidInput(
                    "snapshot record ID is outside the allocated range"
                ))
            );
        }

        let vector_record = StoredRecord {
            record: MemoryRecord {
                vector_indexed: true,
                ..record.clone()
            },
            vector: Some(vec![1.0, 0.0]),
        };
        let mut dimension_mismatch = MemoryStoreImage {
            next_record_id: 3,
            records: vec![
                vector_record.clone(),
                StoredRecord {
                    record: MemoryRecord {
                        id: 2,
                        vector_indexed: true,
                        ..record.clone()
                    },
                    vector: Some(vec![1.0]),
                },
            ],
            ..base.clone()
        };
        assert_eq!(
            MemoryStore::from_image(store_config.clone(), dimension_mismatch.clone(), instant(2))
                .err(),
            Some(MemoryError::EmbeddingDimensionMismatch {
                expected: 2,
                actual: 1
            })
        );
        dimension_mismatch.records[1].record.id = 1;
        assert_eq!(
            MemoryStore::from_image(store_config.clone(), dimension_mismatch, instant(2)).err(),
            Some(MemoryError::InvalidInput(
                "snapshot contains duplicate record IDs"
            ))
        );

        let canonical_key = canonical_cache_key(&key(json!({"a": 1}))).unwrap();
        let image_with_expired_cache = MemoryStoreImage {
            cache: vec![StoredCacheEntry {
                canonical_key,
                result: json!({"expired": true}),
                expires_at: instant(1),
            }],
            ..base.clone()
        };
        let restored =
            MemoryStore::from_image(store_config.clone(), image_with_expired_cache, instant(2))
                .unwrap();
        assert_eq!(restored.cache_len(), 0);

        for (canonical_key, result, expected) in [
            (
                "not-json".to_owned(),
                json!({}),
                "snapshot cache key is not valid JSON",
            ),
            (
                canonical_cache_key(&key(json!({"a": 1}))).unwrap(),
                json!(null),
                "result must be a JSON object",
            ),
        ] {
            let image = MemoryStoreImage {
                cache: vec![StoredCacheEntry {
                    canonical_key,
                    result,
                    expires_at: instant(9),
                }],
                ..base.clone()
            };
            assert_eq!(
                MemoryStore::from_image(store_config.clone(), image, instant(2)).err(),
                Some(MemoryError::InvalidInput(expected))
            );
        }

        let one_entry_config = MemoryStoreConfig {
            max_cache_entries: 1,
            ..store_config.clone()
        };
        let first_key = canonical_cache_key(&key(json!({"a": 1}))).unwrap();
        let second_key = canonical_cache_key(&key(json!({"a": 2}))).unwrap();
        let overfull = MemoryStoreImage {
            cache: vec![
                StoredCacheEntry {
                    canonical_key: first_key,
                    result: json!({}),
                    expires_at: instant(9),
                },
                StoredCacheEntry {
                    canonical_key: second_key,
                    result: json!({}),
                    expires_at: instant(9),
                },
            ],
            ..base
        };
        assert_eq!(
            MemoryStore::from_image(one_entry_config, overfull, instant(2)).err(),
            Some(MemoryError::CapacityExceeded {
                resource: "tool-call cache entries",
                limit: 1
            })
        );

        let one_record_config = MemoryStoreConfig {
            max_records: 1,
            ..config()
        };
        let per_agent_overfull = MemoryStoreImage {
            next_record_id: 3,
            records: vec![
                StoredRecord {
                    record: record.clone(),
                    vector: None,
                },
                StoredRecord {
                    record: MemoryRecord {
                        id: 2,
                        ..record.clone()
                    },
                    vector: None,
                },
            ],
            ..MemoryStoreImage {
                format_version: MemoryStoreImage::FORMAT_VERSION,
                next_record_id: 3,
                records: vec![],
                cache: vec![],
            }
        };
        assert_eq!(
            MemoryStore::from_image(one_record_config, per_agent_overfull, instant(2)).err(),
            Some(MemoryError::CapacityExceeded {
                resource: "records per agent",
                limit: 1,
            })
        );

        for vector in [vec![], vec![f32::NAN], vec![1.0, 2.0, 3.0, 4.0, 5.0]] {
            let image = MemoryStoreImage {
                next_record_id: 2,
                records: vec![StoredRecord {
                    record: MemoryRecord {
                        vector_indexed: true,
                        ..record.clone()
                    },
                    vector: Some(vector),
                }],
                cache: vec![],
                format_version: MemoryStoreImage::FORMAT_VERSION,
            };
            assert!(MemoryStore::from_image(store_config.clone(), image, instant(2)).is_err());
        }

        let duplicate_key = canonical_cache_key(&key(json!({"same": true}))).unwrap();
        let duplicate_cache = MemoryStoreImage {
            cache: vec![
                StoredCacheEntry {
                    canonical_key: duplicate_key.clone(),
                    result: json!({}),
                    expires_at: instant(9),
                },
                StoredCacheEntry {
                    canonical_key: duplicate_key,
                    result: json!({}),
                    expires_at: instant(9),
                },
            ],
            ..MemoryStoreImage {
                format_version: MemoryStoreImage::FORMAT_VERSION,
                next_record_id: 2,
                records: vec![StoredRecord {
                    record,
                    vector: None,
                }],
                cache: vec![],
            }
        };
        assert_eq!(
            MemoryStore::from_image(store_config, duplicate_cache, instant(2)).err(),
            Some(MemoryError::InvalidInput(
                "snapshot contains duplicate cache keys"
            ))
        );
    }

    #[test]
    fn public_memory_value_types_round_trip_through_the_persistence_contract() {
        let record_input = RecordInput::new("agent", "content");
        let record = MemoryRecord {
            id: 1,
            agent_id: "agent".to_owned(),
            content: "content".to_owned(),
            metadata: Map::new(),
            created_at: instant(1),
            vector_indexed: true,
        };
        let key = ToolCallCacheKey::new("agent", "tool", json!({"nested": [1, true]}));
        let image = MemoryStoreImage {
            format_version: MemoryStoreImage::FORMAT_VERSION,
            next_record_id: 2,
            records: vec![StoredRecord {
                record: record.clone(),
                vector: Some(vec![1.0, 0.0]),
            }],
            cache: vec![StoredCacheEntry {
                canonical_key: canonical_cache_key(&key).unwrap(),
                result: json!({"ok": true}),
                expires_at: instant(2),
            }],
        };
        for value in [
            serde_json::to_value(&record_input).unwrap(),
            serde_json::to_value(&record).unwrap(),
            serde_json::to_value(&key).unwrap(),
            serde_json::to_value(&image).unwrap(),
        ] {
            assert!(value.is_object());
        }
        assert_eq!(
            serde_json::from_value::<RecordInput>(serde_json::to_value(record_input).unwrap())
                .unwrap(),
            RecordInput::new("agent", "content")
        );
        assert_eq!(
            serde_json::from_value::<MemoryStoreImage>(serde_json::to_value(&image).unwrap())
                .unwrap(),
            image
        );
        let stats = HotTierStats {
            record_hits: 1,
            record_misses: 2,
            tool_hits: 3,
            tool_misses: 4,
        };
        assert_eq!(stats.clone(), stats);
        assert!(format!("{stats:?}").contains("record_hits"));
        assert!(format!("{:?}", MemoryError::RecordIdExhausted).contains("RecordIdExhausted"));
    }

    #[test]
    fn public_value_contracts_preserve_fields_and_result_semantics() {
        let store_config = hot_config(3, 4);
        assert_eq!(store_config.clone(), store_config);
        assert!(format!("{store_config:?}").contains("max_record_entries: 3"));

        let input = RecordInput {
            vector: Some(vec![0.25, 0.75]),
            metadata: json!({"source": "test"}),
            ..RecordInput::new("agent", "episode")
        };
        let encoded_input = serde_json::to_value(&input).unwrap();
        assert_eq!(encoded_input["agent_id"], "agent");
        assert_eq!(encoded_input["vector"], json!([0.25, 0.75]));
        assert_eq!(
            serde_json::from_value::<RecordInput>(encoded_input).unwrap(),
            input
        );

        let record = MemoryRecord {
            id: 7,
            agent_id: "agent".to_owned(),
            content: "episode".to_owned(),
            metadata: metadata_object(&json!({"source": "test"})).unwrap(),
            created_at: instant(11),
            vector_indexed: true,
        };
        let encoded_record = serde_json::to_value(&record).unwrap();
        assert_eq!(encoded_record["id"], 7);
        assert_eq!(
            serde_json::from_value::<MemoryRecord>(encoded_record).unwrap(),
            record
        );

        let retrieved = RetrievedRecord {
            record: record.clone(),
            similarity: Some(0.75),
        };
        assert_eq!(retrieved.clone(), retrieved);
        assert!(format!("{retrieved:?}").contains("similarity: Some(0.75)"));

        let cache_key = ToolCallCacheKey::new("agent", "lookup", json!({"id": 7}));
        let encoded_key = serde_json::to_value(&cache_key).unwrap();
        assert_eq!(encoded_key["tool_name"], "lookup");
        assert_eq!(
            serde_json::from_value::<ToolCallCacheKey>(encoded_key).unwrap(),
            cache_key
        );

        let write = CacheWrite {
            expires_at: instant(20),
            replaced: true,
        };
        assert_eq!(write.clone(), write);
        assert!(format!("{write:?}").contains("replaced: true"));
        let hit = CacheLookup::Hit {
            result: json!({"ok": true}),
            expires_at: instant(20),
        };
        assert_eq!(hit.clone(), hit);
        assert_eq!(CacheLookup::Miss, CacheLookup::Miss);
        assert!(format!("{hit:?}").contains("expires_at"));

        let stored_record = StoredRecord {
            record: record.clone(),
            vector: Some(vec![0.25, 0.75]),
        };
        let stored_cache = StoredCacheEntry {
            canonical_key: canonical_cache_key(&cache_key).unwrap(),
            result: json!({"ok": true}),
            expires_at: instant(20),
        };
        let encoded_stored_record = serde_json::to_value(&stored_record).unwrap();
        assert!(encoded_stored_record.is_object());
        assert_eq!(
            serde_json::from_value::<StoredRecord>(encoded_stored_record).unwrap(),
            stored_record
        );
        let encoded_stored_cache = serde_json::to_value(&stored_cache).unwrap();
        assert!(encoded_stored_cache.is_object());
        assert_eq!(
            serde_json::from_value::<StoredCacheEntry>(encoded_stored_cache).unwrap(),
            stored_cache
        );

        let mut store = MemoryStore::new(store_config).unwrap();
        assert_eq!(store.config().max_records, config().max_records);
        assert_eq!(store.next_record_id(), 1);
        assert_eq!(store.ann_index_memory_usage("missing"), None);
        let created = store.record_at(input, instant(11)).unwrap();
        assert_eq!(store.next_record_id(), created.id + 1);
    }

    #[test]
    fn ann_failure_is_derived_state_and_falls_back_to_exact_search() {
        let mut store = MemoryStore::new(config()).unwrap();
        let record = store
            .record_at(input("agent", "indexed", Some(vec![1.0, 0.0])), instant(1))
            .unwrap();
        let options = IndexOptions {
            dimensions: 1,
            metric: MetricKind::Cos,
            quantization: ScalarKind::F32,
            connectivity: ANN_CONNECTIVITY,
            expansion_add: ANN_EXPANSION_ADD,
            expansion_search: ANN_EXPANSION_SEARCH,
            multi: false,
        };
        let bad_index = Index::new(&options).unwrap();
        bad_index.reserve(1).unwrap();
        bad_index.add(record.id, &[1.0]).unwrap();
        store
            .ann_indexes
            .insert("agent".to_owned(), AnnIndex { index: bad_index });

        assert_eq!(store.retrieve_ann("agent", &[1.0, 0.0], 1).unwrap(), None);
        assert!(!store.ann_index_active("agent"));
        let exact = store.retrieve("agent", Some(&[1.0, 0.0]), 1).unwrap();
        assert_eq!(exact[0].record.id, record.id);

        store.rebuild_ann_index("absent");
        store.agent_dimensions.insert("orphan".to_owned(), 2);
        store.rebuild_ann_index("orphan");
        assert!(!store.ann_index_active("orphan"));
    }

    #[test]
    fn authoritative_expiry_wins_over_hot_tier_and_explicit_purge() {
        let mut store = MemoryStore::new(hot_config(2, 2)).unwrap();
        let first = key(json!({"id": 1}));
        let second = key(json!({"id": 2}));
        store
            .cache_put_at(
                first.clone(),
                json!({"one": true}),
                Duration::from_secs(2),
                instant(1),
            )
            .unwrap();
        store
            .cache_put_at(
                second.clone(),
                json!({"two": true}),
                Duration::from_secs(9),
                instant(1),
            )
            .unwrap();
        assert!(matches!(
            store.cache_get_at(&first, instant(2)).unwrap(),
            CacheLookup::Hit { .. }
        ));
        assert_eq!(
            store.cache_get_at(&first, instant(3)).unwrap(),
            CacheLookup::Miss
        );
        store.purge_expired_at(instant(10));
        assert_eq!(store.cache_len(), 0);
        let stats = store.hot_tier_stats().unwrap();
        assert!(stats.tool_hits >= 1);
        assert!(stats.tool_misses >= 1);
        assert!(stats.hit_rate().unwrap() > 0.0);
    }

    fn ann_test_vector(seed: u64) -> Vec<f32> {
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

    #[test]
    fn ann_activates_only_above_exact_fallback_and_tracks_removal() {
        let mut store = MemoryStore::new(MemoryStoreConfig {
            max_records: ANN_MIN_INDEXED_RECORDS,
            max_retrieve_limit: 10,
            ..config()
        })
        .unwrap();
        let mut oldest_id = 0;
        for index in 0..ANN_MIN_INDEXED_RECORDS {
            let record = store
                .record(input(
                    "agent",
                    "indexed",
                    Some(ann_test_vector(index as u64 + 1)),
                ))
                .unwrap();
            if index == 0 {
                oldest_id = record.id;
            }
            if index + 1 < ANN_MIN_INDEXED_RECORDS {
                assert!(!store.ann_index_active("agent"));
            }
        }
        assert!(store.ann_index_active("agent"));
        assert!(store.ann_index_memory_usage("agent").unwrap() > 0);
        let image = store.export_image_at(instant(10));
        let restored = MemoryStore::from_image(store.config().clone(), image, instant(10)).unwrap();
        assert!(restored.ann_index_active("agent"));

        let replacement = store
            .record(input("agent", "replacement", Some(ann_test_vector(50_000))))
            .unwrap();
        assert!(store.ann_index_active("agent"));
        assert!(!store.record_delete("agent", oldest_id).unwrap());
        assert!(store.record_delete("agent", replacement.id).unwrap());
        assert!(!store.ann_index_active("agent"));
        let result = store
            .retrieve("agent", Some(&ann_test_vector(7)), 10)
            .unwrap();
        assert_eq!(result.len(), 10);
        assert!(result
            .iter()
            .all(|entry| entry.record.id != oldest_id && entry.record.id != replacement.id));
    }

    #[test]
    fn validation_image_copy_preserves_rules_without_maintaining_ann() {
        let config = MemoryStoreConfig {
            max_records: ANN_MIN_INDEXED_RECORDS + 2,
            max_retrieve_limit: 10,
            ..config()
        };
        let mut authoritative = MemoryStore::new(config.clone()).unwrap();
        for index in 0..ANN_MIN_INDEXED_RECORDS {
            authoritative
                .record(input(
                    "agent",
                    "indexed",
                    Some(ann_test_vector(index as u64 + 1)),
                ))
                .unwrap();
        }
        assert!(authoritative.ann_index_active("agent"));

        let image = authoritative.export_image_at(instant(10));
        let mut validation =
            MemoryStore::from_image_for_validation(config, image, instant(10)).unwrap();
        assert!(!validation.ann_index_active("agent"));

        let added_vector = ann_test_vector(50_000);
        let added = validation
            .record(input(
                "agent",
                "validation-only",
                Some(added_vector.clone()),
            ))
            .unwrap();
        assert!(!validation.ann_index_active("agent"));
        assert_eq!(
            validation
                .retrieve("agent", Some(&added_vector), 1)
                .unwrap()[0]
                .record
                .id,
            added.id
        );
        assert!(matches!(
            validation.record(input("agent", "wrong dimensions", Some(vec![1.0, 2.0]))),
            Err(MemoryError::EmbeddingDimensionMismatch {
                expected: 4,
                actual: 2
            })
        ));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4))]

        #[test]
        fn ann_results_retain_high_recall_against_exact_ground_truth(query_seed in any::<u64>()) {
            let mut store = MemoryStore::new(MemoryStoreConfig {
                max_records: ANN_MIN_INDEXED_RECORDS,
                max_retrieve_limit: 10,
                ..config()
            }).unwrap();
            let mut vectors = Vec::with_capacity(ANN_MIN_INDEXED_RECORDS);
            for index in 0..ANN_MIN_INDEXED_RECORDS {
                let vector = ann_test_vector(index as u64 + 1);
                let record = store.record(input("agent", "indexed", Some(vector.clone()))).unwrap();
                vectors.push((record.id, vector));
            }
            prop_assert!(store.ann_index_active("agent"));
            let query = ann_test_vector(query_seed);
            let actual = store.retrieve("agent", Some(&query), 10).unwrap();
            let actual_ids = actual.iter().map(|entry| entry.record.id).collect::<std::collections::HashSet<_>>();

            let mut exact = vectors
                .iter()
                .map(|(id, vector)| (*id, cosine_similarity(&query, vector).unwrap()))
                .collect::<Vec<_>>();
            exact.sort_by(|left, right| right.1.total_cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
            exact.truncate(10);
            let overlap = exact.iter().filter(|(id, _)| actual_ids.contains(id)).count();
            prop_assert!(overlap >= 9, "recall@10 was {}", overlap as f64 / 10.0);
        }

        #[test]
        fn recent_retrieval_is_reverse_append_order(contents in prop::collection::vec("[a-z]{1,8}", 1..8)) {
            let mut store = MemoryStore::new(config()).unwrap();
            let mut ids = Vec::new();
            for (index, content) in contents.iter().enumerate() {
                let record = store.record_at(input("agent", content, None), instant(index as i64)).unwrap();
                ids.push(record.id);
            }

            let actual = store
                .retrieve("agent", None, contents.len())
                .unwrap()
                .into_iter()
                .map(|record| record.record.id)
                .collect::<Vec<_>>();
            ids.reverse();
            prop_assert_eq!(actual, ids);
        }

        #[test]
        fn canonical_cache_identity_ignores_nested_member_order(
            first_key in "[a-z]{1,8}",
            second_key in "[a-z]{1,8}",
            first_value in any::<i16>(),
            second_value in any::<i16>(),
        ) {
            prop_assume!(first_key != second_key);
            let mut first_nested = Map::new();
            first_nested.insert(first_key.clone(), json!(first_value));
            first_nested.insert(second_key.clone(), json!(second_value));
            let mut second_nested = Map::new();
            second_nested.insert(second_key, json!(second_value));
            second_nested.insert(first_key, json!(first_value));

            let mut store = MemoryStore::new(config()).unwrap();
            let stored_key = key(Value::Object(Map::from_iter([(
                "nested".to_owned(),
                Value::Object(first_nested),
            )])));
            let equivalent_key = key(Value::Object(Map::from_iter([(
                "nested".to_owned(),
                Value::Object(second_nested),
            )])));
            store.cache_put_at(stored_key, json!({"content": []}), Duration::from_secs(1), instant(1)).unwrap();
            let lookup = store.cache_get_at(&equivalent_key, instant(1)).unwrap();
            let is_hit = matches!(lookup, CacheLookup::Hit { .. });
            prop_assert!(is_hit);
        }
    }
}
