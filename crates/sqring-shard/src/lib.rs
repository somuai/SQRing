//! Thread-per-core ownership, routing, and supervision for native agent memory.
//!
//! Every [`MemoryStore`] is constructed and retained on one shard thread,
//! with CPU affinity applied when the host permits it. The public handle moves
//! only owned commands and results between threads, preserving the reference
//! store's single-owner contract.

use flume::{Receiver, Sender};
use serde_json::Value;
use sqring_memory::{
    CacheLookup, CacheWrite, MemoryCapacityLimits, MemoryError, MemoryRecord, MemoryStore,
    MemoryStoreConfig, RecordId, RecordInput, RetrievedRecord, ToolCallCacheKey,
};
use sqring_persist::{PersistError, PersistentMemory};
use std::{
    fs,
    io::{self, Write},
    num::NonZeroUsize,
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use thiserror::Error;
use time::OffsetDateTime;
use xxhash_rust::xxh3::xxh3_64_with_seed;

const ROUTING_SEED: u64 = 0x5351_5269_6e67_0004;
const ROUTING_FORMAT_VERSION: u16 = 1;
const TOPOLOGY_MANIFEST: &str = "sqring-topology-v1";
const MAX_RUNTIME_RESTARTS: u64 = 100;
const RUNTIME_REBUILD_RETRY_DELAY: Duration = Duration::from_millis(10);

#[cfg(all(feature = "io-uring-runtime", feature = "legacy-runtime"))]
compile_error!("io-uring-runtime and legacy-runtime are mutually exclusive test modes");
#[cfg(feature = "io-uring-runtime")]
type ShardDriver = monoio::IoUringDriver;
#[cfg(all(not(feature = "io-uring-runtime"), feature = "legacy-runtime"))]
type ShardDriver = monoio::LegacyDriver;
#[cfg(all(
    not(feature = "io-uring-runtime"),
    not(feature = "legacy-runtime"),
    feature = "fusion-runtime"
))]
type ShardDriver = monoio::FusionDriver;
#[cfg(not(any(
    feature = "io-uring-runtime",
    feature = "legacy-runtime",
    feature = "fusion-runtime"
)))]
compile_error!("one shard runtime feature must be enabled");

/// An immutable logical shard identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShardId(pub usize);

/// Configuration for the sharded native-memory layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShardConfig {
    pub shard_count: NonZeroUsize,
    pub queue_capacity: NonZeroUsize,
    pub memory: MemoryStoreConfig,
    /// Process-wide hard cardinality budgets, partitioned across shards.
    pub capacity_limits: MemoryCapacityLimits,
}

/// Conservative server/convenience-constructor process record budget. Explicit
/// library budgets remain configurable; recovery time is workload-dependent.
pub const DEFAULT_SERVER_MAX_TOTAL_RECORDS: usize = 1_000;

impl ShardConfig {
    pub fn for_available_cores(
        queue_capacity: NonZeroUsize,
        memory: MemoryStoreConfig,
    ) -> Result<Self, ShardError> {
        let count = core_affinity::get_core_ids()
            .map(|cores| cores.len())
            .filter(|count| *count != 0)
            .ok_or(ShardError::CoreEnumerationUnavailable)?;
        Ok(Self {
            shard_count: NonZeroUsize::new(count).expect("a checked core count is nonzero"),
            queue_capacity,
            memory,
            capacity_limits: MemoryCapacityLimits {
                max_total_records: DEFAULT_SERVER_MAX_TOTAL_RECORDS,
                ..MemoryCapacityLimits::default()
            },
        })
    }
}

/// Stable rendezvous consistent hashing for agent ownership.
#[derive(Debug, Clone)]
pub struct Router {
    shard_count: NonZeroUsize,
}

impl Router {
    pub fn new(shard_count: NonZeroUsize) -> Self {
        Self { shard_count }
    }

    pub fn shard_count(&self) -> usize {
        self.shard_count.get()
    }

    pub fn shard_for_agent(&self, agent_id: &str) -> ShardId {
        let mut best = ShardId(0);
        let mut best_score = rendezvous_score(agent_id, best);
        for index in 1..self.shard_count.get() {
            let candidate = ShardId(index);
            let score = rendezvous_score(agent_id, candidate);
            if score > best_score {
                best = candidate;
                best_score = score;
            }
        }
        best
    }

    pub fn shard_for_agents<'a>(
        &self,
        agent_ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<ShardId, ShardError> {
        let mut agent_ids = agent_ids.into_iter();
        let first = agent_ids.next().ok_or(ShardError::InvalidRoutingInput(
            "at least one agent_id is required",
        ))?;
        let shard = self.shard_for_agent(first);
        if agent_ids.any(|agent_id| self.shard_for_agent(agent_id) != shard) {
            return Err(ShardError::CrossShardUnsupported);
        }
        Ok(shard)
    }
}

fn rendezvous_score(agent_id: &str, shard: ShardId) -> u64 {
    let shard_seed = ROUTING_SEED
        ^ (shard.0 as u64)
            .wrapping_add(0x9e37_79b9_7f4a_7c15)
            .wrapping_mul(0xbf58_476d_1ce4_e5b9);
    xxh3_64_with_seed(agent_id.as_bytes(), shard_seed)
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ShardError {
    #[error(transparent)]
    Memory(#[from] MemoryError),
    #[error("cross-shard atomic operation is unsupported")]
    CrossShardUnsupported,
    #[error("invalid routing input: {0}")]
    InvalidRoutingInput(&'static str),
    #[error("logical CPU enumeration is unavailable")]
    CoreEnumerationUnavailable,
    #[error("requested {requested} shards, but only {available} logical cores are available")]
    TooManyShards { requested: usize, available: usize },
    #[error("failed to start shard {shard:?}: {message}")]
    Startup { shard: ShardId, message: String },
    #[error("shard {shard:?} is unavailable")]
    ShardUnavailable { shard: ShardId },
    #[error("shard {shard:?} panicked while processing generation {generation}")]
    ShardPanicked { shard: ShardId, generation: u64 },
    #[error(
        "shard {shard:?} restarted: request generation {submitted}, current generation {current}"
    )]
    ShardRestarted {
        shard: ShardId,
        submitted: u64,
        current: u64,
    },
    #[error("timed out waiting for shard {shard:?} to reach generation {generation}")]
    GenerationTimeout { shard: ShardId, generation: u64 },
    #[error("persistence failure on shard {shard:?}: {message}")]
    Persistence { shard: ShardId, message: String },
}

/// Observable shard lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShardSnapshot {
    pub shard: ShardId,
    pub generation: u64,
    pub restarts: u64,
    pub processed: u64,
    pub ready: bool,
    pub affinity_pinned: bool,
}

struct Lifecycle {
    generation: u64,
    ready: bool,
}

struct ShardStatus {
    shard: ShardId,
    generation: AtomicU64,
    restarts: AtomicU64,
    processed: AtomicU64,
    ready: AtomicBool,
    affinity_pinned: AtomicBool,
    shutting_down: AtomicBool,
    record_id_high_water: AtomicU64,
    lifecycle: Mutex<Lifecycle>,
    changed: Condvar,
    #[cfg(any(test, feature = "test-support"))]
    restart_gate: Mutex<Option<RestartGate>>,
}

#[cfg(any(test, feature = "test-support"))]
struct RestartGate {
    entered: std::sync::mpsc::SyncSender<()>,
    release: std::sync::mpsc::Receiver<()>,
}

impl ShardStatus {
    fn new(shard: ShardId) -> Self {
        Self {
            shard,
            generation: AtomicU64::new(1),
            restarts: AtomicU64::new(0),
            processed: AtomicU64::new(0),
            ready: AtomicBool::new(false),
            affinity_pinned: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
            record_id_high_water: AtomicU64::new(0),
            lifecycle: Mutex::new(Lifecycle {
                generation: 1,
                ready: false,
            }),
            changed: Condvar::new(),
            #[cfg(any(test, feature = "test-support"))]
            restart_gate: Mutex::new(None),
        }
    }

    fn mark_restarting(&self) {
        self.ready.store(false, Ordering::SeqCst);
        let mut lifecycle = self
            .lifecycle
            .lock()
            .expect("lifecycle lock is not poisoned");
        lifecycle.ready = false;
        self.changed.notify_all();
    }

    fn publish_ready(&self, generation: u64) {
        let mut lifecycle = self
            .lifecycle
            .lock()
            .expect("lifecycle lock is not poisoned");
        lifecycle.generation = generation;
        lifecycle.ready = true;
        self.generation.store(generation, Ordering::SeqCst);
        self.ready.store(true, Ordering::SeqCst);
        self.changed.notify_all();
    }

    #[cfg(any(test, feature = "test-support"))]
    fn pause_restarting_if_requested(&self) {
        let gate = self
            .restart_gate
            .lock()
            .expect("restart-gate lock is not poisoned")
            .take();
        if let Some(gate) = gate {
            gate.entered
                .send(())
                .expect("restart observer is listening");
            gate.release
                .recv_timeout(Duration::from_secs(5))
                .expect("restart controller releases the shard");
        }
    }

    fn snapshot(&self) -> ShardSnapshot {
        ShardSnapshot {
            shard: self.shard,
            generation: self.generation.load(Ordering::SeqCst),
            restarts: self.restarts.load(Ordering::SeqCst),
            processed: self.processed.load(Ordering::Acquire),
            ready: self.ready.load(Ordering::SeqCst),
            affinity_pinned: self.affinity_pinned.load(Ordering::SeqCst),
        }
    }

    fn wait_for_generation(&self, generation: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut lifecycle = self
            .lifecycle
            .lock()
            .expect("lifecycle lock is not poisoned");
        loop {
            if lifecycle.ready && lifecycle.generation >= generation {
                return true;
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            let (next, result) = self
                .changed
                .wait_timeout(lifecycle, remaining)
                .expect("lifecycle lock is not poisoned");
            lifecycle = next;
            if result.timed_out() && !(lifecycle.ready && lifecycle.generation >= generation) {
                return false;
            }
        }
    }
}

struct ShardEndpoint {
    shard: ShardId,
    sender: Sender<Command>,
    status: Arc<ShardStatus>,
}

struct Inner {
    router: Router,
    endpoints: Vec<ShardEndpoint>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        for endpoint in &self.endpoints {
            endpoint.status.shutting_down.store(true, Ordering::SeqCst);
            let _ = endpoint.sender.send(Command::Shutdown);
        }
        let workers = self
            .workers
            .get_mut()
            .expect("worker join lock is not poisoned");
        for worker in workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// Cloneable asynchronous routing facade for the core-owned stores.
#[derive(Clone)]
pub struct ShardedMemory {
    inner: Arc<Inner>,
}

impl ShardedMemory {
    pub fn new(config: ShardConfig) -> Result<Self, ShardError> {
        Self::new_with_persistence(config, None)
    }

    /// Starts the same thread-per-core executor with one durable WAL/snapshot
    /// namespace per logical shard. Directory creation occurs before any
    /// single-threaded runtime starts; all subsequent file I/O stays on the
    /// owning Monoio runtime.
    pub fn new_persistent(
        config: ShardConfig,
        directory: impl AsRef<Path>,
    ) -> Result<Self, ShardError> {
        let directory = directory.as_ref().to_path_buf();
        create_persistence_directory(&directory).map_err(|error| ShardError::Startup {
            shard: ShardId(0),
            message: format!("failed to create persistence directory: {error}"),
        })?;
        ensure_persistence_topology(&directory, config.shard_count).map_err(|error| {
            ShardError::Startup {
                shard: ShardId(0),
                message: format!("persistence topology mismatch: {error}"),
            }
        })?;
        Self::new_with_persistence(config, Some(directory))
    }

    fn new_with_persistence(
        config: ShardConfig,
        persistence_directory: Option<PathBuf>,
    ) -> Result<Self, ShardError> {
        let cores = core_affinity::get_core_ids().ok_or(ShardError::CoreEnumerationUnavailable)?;
        if config.shard_count.get() > cores.len() {
            return Err(ShardError::TooManyShards {
                requested: config.shard_count.get(),
                available: cores.len(),
            });
        }
        if config.capacity_limits.max_agents < config.shard_count.get()
            || config.capacity_limits.max_total_records < config.shard_count.get()
            || config.capacity_limits.max_total_bytes < config.shard_count.get()
        {
            return Err(ShardError::InvalidRoutingInput(
                "process memory budgets must provide a positive agent, record, and byte quota per shard",
            ));
        }

        let mut endpoints = Vec::with_capacity(config.shard_count.get());
        let mut workers = Vec::with_capacity(config.shard_count.get());

        for (index, core) in cores.into_iter().take(config.shard_count.get()).enumerate() {
            let shard = ShardId(index);
            let status = Arc::new(ShardStatus::new(shard));
            let (sender, receiver) = flume::bounded(config.queue_capacity.get());
            let (startup_tx, startup_rx) = std::sync::mpsc::sync_channel(1);
            let worker_status = status.clone();
            let worker_config = ShardWorkerConfig {
                memory: config.memory.clone(),
                capacity_limits: partition_capacity_limits(
                    config.capacity_limits,
                    index,
                    config.shard_count.get(),
                ),
                persistence_directory: persistence_directory.clone(),
            };
            let worker = thread::Builder::new()
                .name(format!("sqring-shard-{index}"))
                .spawn(move || {
                    shard_thread(
                        shard,
                        core,
                        receiver,
                        worker_status,
                        worker_config,
                        startup_tx,
                    )
                })
                .map_err(|error| ShardError::Startup {
                    shard,
                    message: error.to_string(),
                })?;

            match startup_rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Ok(())) => {
                    endpoints.push(ShardEndpoint {
                        shard,
                        sender,
                        status,
                    });
                    workers.push(worker);
                }
                Ok(Err(message)) => {
                    drop(sender);
                    let _ = worker.join();
                    stop_started_workers(&endpoints, &mut workers);
                    return Err(ShardError::Startup { shard, message });
                }
                Err(error) => {
                    drop(sender);
                    let _ = worker.join();
                    stop_started_workers(&endpoints, &mut workers);
                    return Err(ShardError::Startup {
                        shard,
                        message: error.to_string(),
                    });
                }
            }
        }

        Ok(Self {
            inner: Arc::new(Inner {
                router: Router::new(config.shard_count),
                endpoints,
                workers: Mutex::new(workers),
            }),
        })
    }

    pub fn for_available_cores(
        queue_capacity: NonZeroUsize,
        memory: MemoryStoreConfig,
    ) -> Result<Self, ShardError> {
        Self::new(ShardConfig::for_available_cores(queue_capacity, memory)?)
    }

    pub fn shard_count(&self) -> usize {
        self.inner.router.shard_count()
    }

    pub fn shard_for_agent(&self, agent_id: &str) -> ShardId {
        self.inner.router.shard_for_agent(agent_id)
    }

    pub fn shard_for_agents<'a>(
        &self,
        agent_ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<ShardId, ShardError> {
        self.inner.router.shard_for_agents(agent_ids)
    }

    pub fn snapshot(&self, shard: ShardId) -> Result<ShardSnapshot, ShardError> {
        self.endpoint(shard)
            .map(|endpoint| endpoint.status.snapshot())
    }

    /// Number of commands waiting in this shard's bounded admission queue.
    /// The command currently executing on the owner thread is not included.
    pub fn queue_depth(&self, shard: ShardId) -> Result<usize, ShardError> {
        self.endpoint(shard).map(|endpoint| endpoint.sender.len())
    }

    /// Blocks until a ready shard reaches `generation`.
    /// Do not call this watchdog helper on a single-threaded async executor.
    pub fn wait_for_generation_blocking(
        &self,
        shard: ShardId,
        generation: u64,
        timeout: Duration,
    ) -> Result<ShardSnapshot, ShardError> {
        let endpoint = self.endpoint(shard)?;
        if !endpoint.status.wait_for_generation(generation, timeout) {
            return Err(ShardError::GenerationTimeout { shard, generation });
        }
        Ok(endpoint.status.snapshot())
    }

    pub async fn record(&self, input: RecordInput) -> Result<MemoryRecord, ShardError> {
        self.record_at(input, OffsetDateTime::now_utc()).await
    }

    pub async fn record_at(
        &self,
        input: RecordInput,
        created_at: OffsetDateTime,
    ) -> Result<MemoryRecord, ShardError> {
        let agent_id = input.agent_id.clone();
        self.call(&agent_id, move |generation, reply| Command::Record {
            generation,
            input,
            created_at,
            reply,
        })
        .await
    }

    pub async fn record_delete(
        &self,
        agent_id: &str,
        record_id: RecordId,
    ) -> Result<bool, ShardError> {
        let owned_agent_id = agent_id.to_owned();
        self.call(agent_id, move |generation, reply| Command::RecordDelete {
            generation,
            agent_id: owned_agent_id,
            record_id,
            reply,
        })
        .await
    }

    pub async fn retrieve(
        &self,
        agent_id: &str,
        query_vector: Option<&[f32]>,
        limit: usize,
    ) -> Result<Vec<RetrievedRecord>, ShardError> {
        let owned_agent_id = agent_id.to_owned();
        let query_vector = query_vector.map(<[f32]>::to_vec);
        self.call(agent_id, move |generation, reply| Command::Retrieve {
            generation,
            agent_id: owned_agent_id,
            query_vector,
            limit,
            reply,
        })
        .await
    }

    pub async fn cache_put(
        &self,
        key: ToolCallCacheKey,
        result: Value,
        ttl: Duration,
    ) -> Result<CacheWrite, ShardError> {
        self.cache_put_at(key, result, ttl, OffsetDateTime::now_utc())
            .await
    }

    pub async fn cache_put_at(
        &self,
        key: ToolCallCacheKey,
        result: Value,
        ttl: Duration,
        now: OffsetDateTime,
    ) -> Result<CacheWrite, ShardError> {
        let agent_id = key.agent_id.clone();
        self.call(&agent_id, move |generation, reply| Command::CachePut {
            generation,
            key,
            result,
            ttl,
            now,
            reply,
        })
        .await
    }

    pub async fn cache_get(&self, key: &ToolCallCacheKey) -> Result<CacheLookup, ShardError> {
        self.cache_get_at(key, OffsetDateTime::now_utc()).await
    }

    pub async fn cache_get_at(
        &self,
        key: &ToolCallCacheKey,
        now: OffsetDateTime,
    ) -> Result<CacheLookup, ShardError> {
        let key = key.clone();
        let agent_id = key.agent_id.clone();
        self.call(&agent_id, move |generation, reply| Command::CacheGet {
            generation,
            key,
            now,
            reply,
        })
        .await
    }

    pub async fn cache_delete(&self, key: &ToolCallCacheKey) -> Result<bool, ShardError> {
        let key = key.clone();
        let agent_id = key.agent_id.clone();
        self.call(&agent_id, move |generation, reply| Command::CacheDelete {
            generation,
            key,
            reply,
        })
        .await
    }

    /// Publishes one atomic per-shard snapshot and returns its WAL cutoff.
    pub async fn snapshot_shard(
        &self,
        shard: ShardId,
        now: OffsetDateTime,
    ) -> Result<u64, ShardError> {
        let endpoint = self.endpoint(shard)?;
        if !endpoint.status.ready.load(Ordering::SeqCst) {
            return Err(ShardError::ShardUnavailable { shard });
        }
        let generation = endpoint.status.generation.load(Ordering::SeqCst);
        let (reply_tx, reply_rx) = flume::bounded(1);
        endpoint
            .sender
            .send_async(Command::Snapshot {
                generation,
                now,
                reply: reply_tx,
            })
            .await
            .map_err(|_| ShardError::ShardUnavailable { shard })?;
        reply_rx
            .recv_async()
            .await
            .unwrap_or(Err(ShardError::ShardPanicked { shard, generation }))
    }

    async fn call<T: Send + 'static>(
        &self,
        agent_id: &str,
        make_command: impl FnOnce(u64, Sender<Result<T, ShardError>>) -> Command,
    ) -> Result<T, ShardError> {
        let shard = self.shard_for_agent(agent_id);
        let endpoint = self.endpoint(shard)?;
        if !endpoint.status.ready.load(Ordering::SeqCst) {
            return Err(ShardError::ShardUnavailable { shard });
        }
        let generation = endpoint.status.generation.load(Ordering::SeqCst);
        let (reply_tx, reply_rx) = flume::bounded(1);
        endpoint
            .sender
            .send_async(make_command(generation, reply_tx))
            .await
            .map_err(|_| ShardError::ShardUnavailable { shard })?;
        reply_rx
            .recv_async()
            .await
            .unwrap_or(Err(ShardError::ShardPanicked { shard, generation }))
    }

    fn endpoint(&self, shard: ShardId) -> Result<&ShardEndpoint, ShardError> {
        self.inner
            .endpoints
            .get(shard.0)
            .filter(|endpoint| endpoint.shard == shard)
            .ok_or(ShardError::ShardUnavailable { shard })
    }

    #[cfg(test)]
    fn queued_command_count(&self, shard: ShardId) -> usize {
        self.endpoint(shard)
            .expect("test shard exists")
            .sender
            .len()
    }

    #[cfg(test)]
    async fn record_then_panic(
        &self,
        input: RecordInput,
        created_at: OffsetDateTime,
        entered: std::sync::mpsc::SyncSender<CrashObserved>,
        release: std::sync::mpsc::Receiver<()>,
    ) -> Result<MemoryRecord, ShardError> {
        let agent_id = input.agent_id.clone();
        self.call(&agent_id, move |generation, reply| {
            Command::RecordThenPanic {
                generation,
                input,
                created_at,
                entered,
                release,
                restart_gate: None,
                reply,
            }
        })
        .await
    }

    /// Test-only fault seam that pauses the supervisor after it marks the
    /// victim unavailable and before it constructs the replacement runtime.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub async fn record_then_panic_with_restart_pause(
        &self,
        input: RecordInput,
        created_at: OffsetDateTime,
        entered: std::sync::mpsc::SyncSender<CrashObserved>,
        release: std::sync::mpsc::Receiver<()>,
        restart_entered: std::sync::mpsc::SyncSender<()>,
        restart_release: std::sync::mpsc::Receiver<()>,
    ) -> Result<MemoryRecord, ShardError> {
        let agent_id = input.agent_id.clone();
        self.call(&agent_id, move |generation, reply| {
            Command::RecordThenPanic {
                generation,
                input,
                created_at,
                entered,
                release,
                restart_gate: Some(RestartGate {
                    entered: restart_entered,
                    release: restart_release,
                }),
                reply,
            }
        })
        .await
    }
}

fn ensure_persistence_topology(directory: &Path, shard_count: NonZeroUsize) -> io::Result<()> {
    let manifest_path = directory.join(TOPOLOGY_MANIFEST);
    let expected = format!(
        "format={ROUTING_FORMAT_VERSION}\nshards={}\nrouting=xxh3-rendezvous\nseed={ROUTING_SEED:#018x}\n",
        shard_count.get()
    );
    match fs::read_to_string(&manifest_path) {
        Ok(actual) if actual == expected => return Ok(()),
        Ok(actual) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "stored manifest {:?} does not match requested {:?}",
                    actual.trim_end(),
                    expected.trim_end()
                ),
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    // Never adopt pre-existing shard files without a routing manifest: their
    // agent ownership cannot be reconstructed safely from numeric filenames.
    let contains_state = fs::read_dir(directory)?.any(|entry| {
        entry
            .ok()
            .and_then(|entry| entry.file_name().into_string().ok())
            .is_some_and(|name| {
                name.starts_with("shard-")
                    && (name.ends_with(".wal") || name.ends_with(".snapshot"))
            })
    });
    if contains_state {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "shard state exists without a topology manifest",
        ));
    }

    let temporary = directory.join(format!("{TOPOLOGY_MANIFEST}.tmp"));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temporary)?;
    file.write_all(expected.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, &manifest_path)?;
    fs::File::open(directory)?.sync_all()?;
    Ok(())
}

fn create_persistence_directory(directory: &Path) -> io::Result<()> {
    let mut missing = Vec::new();
    let mut cursor = directory;
    while !cursor.try_exists()? {
        missing.push(cursor.to_path_buf());
        let parent = cursor.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "persistence directory has no existing ancestor",
            )
        })?;
        cursor = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
    }
    fs::create_dir_all(directory)?;

    // `create_dir_all` may establish several namespace entries. Persist each
    // one from the deepest new component back to the existing ancestor.
    for created in missing {
        let parent = created
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

fn stop_started_workers(endpoints: &[ShardEndpoint], workers: &mut Vec<JoinHandle<()>>) {
    for endpoint in endpoints {
        endpoint.status.shutting_down.store(true, Ordering::SeqCst);
        let _ = endpoint.sender.send(Command::Shutdown);
    }
    for worker in workers.drain(..) {
        let _ = worker.join();
    }
}

enum ShardStore {
    Volatile(Box<MemoryStore>),
    Persistent(Box<PersistentMemory>),
}

struct ShardWorkerConfig {
    memory: MemoryStoreConfig,
    capacity_limits: MemoryCapacityLimits,
    persistence_directory: Option<PathBuf>,
}

impl ShardStore {
    fn is_persistent(&self) -> bool {
        matches!(self, Self::Persistent(_))
    }

    fn next_record_id(&self) -> RecordId {
        match self {
            Self::Volatile(store) => store.next_record_id(),
            Self::Persistent(store) => store.next_record_id(),
        }
    }
}

fn shard_thread(
    shard: ShardId,
    core: core_affinity::CoreId,
    receiver: Receiver<Command>,
    status: Arc<ShardStatus>,
    config: ShardWorkerConfig,
    startup: std::sync::mpsc::SyncSender<Result<(), String>>,
) {
    let ShardWorkerConfig {
        memory: config,
        capacity_limits,
        persistence_directory,
    } = config;
    status
        .affinity_pinned
        .store(core_affinity::set_for_current(core), Ordering::SeqCst);

    let mut generation = 1_u64;
    loop {
        let mut runtime = match monoio::RuntimeBuilder::<ShardDriver>::new().build() {
            Ok(runtime) => runtime,
            Err(error) => {
                status.mark_restarting();
                if generation == 1 {
                    let _ = startup.send(Err(error.to_string()));
                    return;
                }
                if status.shutting_down.load(Ordering::SeqCst) || receiver.is_disconnected() {
                    return;
                }
                if !consume_restart_budget(&status) {
                    return;
                }
                thread::sleep(RUNTIME_REBUILD_RETRY_DELAY);
                continue;
            }
        };
        let store_result = match &persistence_directory {
            Some(directory) => runtime.block_on(async {
                PersistentMemory::recover_with_capacity_limits(
                    config.clone(),
                    capacity_limits,
                    directory,
                    u32::try_from(shard.0).expect("logical CPU count fits in u32"),
                    OffsetDateTime::now_utc(),
                )
                .await
                .map(|store| ShardStore::Persistent(Box::new(store)))
            }),
            None => MemoryStore::new_with_capacity_limits(config.clone(), capacity_limits)
                .map(|store| ShardStore::Volatile(Box::new(store)))
                .map_err(PersistError::Memory),
        };
        let store = match store_result {
            Ok(store) => store,
            Err(error) => {
                status.mark_restarting();
                if generation == 1 {
                    let _ = startup.send(Err(error.to_string()));
                    return;
                }
                if status.shutting_down.load(Ordering::SeqCst) || receiver.is_disconnected() {
                    return;
                }
                if !is_transient_recovery_error(&error) || !consume_restart_budget(&status) {
                    // Corrupt WAL/snapshot data and invalid memory images fail
                    // closed. Only explicitly transient OS conditions retry.
                    return;
                }
                thread::sleep(RUNTIME_REBUILD_RETRY_DELAY);
                continue;
            }
        };
        let record_id_offset = if store.is_persistent() {
            let high_water = store.next_record_id().saturating_sub(1);
            status
                .record_id_high_water
                .store(high_water, Ordering::SeqCst);
            0
        } else {
            status.record_id_high_water.load(Ordering::SeqCst)
        };
        status.publish_ready(generation);
        if generation == 1 {
            let _ = startup.send(Ok(()));
        }

        let outcome = catch_unwind(AssertUnwindSafe(|| {
            runtime.block_on(run_generation(
                receiver.clone(),
                status.clone(),
                store,
                generation,
                record_id_offset,
            ))
        }));
        match outcome {
            Ok(GenerationExit::Shutdown | GenerationExit::Disconnected) => return,
            Err(_) => {
                // The runtime future and its possibly inconsistent store have
                // fully unwound before this outer supervisor starts a new
                // runtime generation on the same shard thread.
                status.mark_restarting();
                #[cfg(any(test, feature = "test-support"))]
                status.pause_restarting_if_requested();
                if !consume_restart_budget(&status) {
                    return;
                }
                generation = generation
                    .checked_add(1)
                    .expect("shard generation exhausted");
            }
        }
    }
}

fn partition_capacity_limits(
    total: MemoryCapacityLimits,
    shard_index: usize,
    shard_count: usize,
) -> MemoryCapacityLimits {
    fn partition(limit: usize, shard_index: usize, shard_count: usize) -> usize {
        let base = limit / shard_count;
        base + if shard_index < limit % shard_count {
            1
        } else {
            0
        }
    }

    MemoryCapacityLimits {
        max_agents: partition(total.max_agents, shard_index, shard_count),
        max_total_records: partition(total.max_total_records, shard_index, shard_count),
        max_total_bytes: partition(total.max_total_bytes, shard_index, shard_count),
    }
}

fn is_transient_recovery_error(error: &PersistError) -> bool {
    matches!(
        error,
        PersistError::Io(error)
            if matches!(
                error.kind(),
                io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            )
    )
}

fn consume_restart_budget(status: &ShardStatus) -> bool {
    status.restarts.fetch_add(1, Ordering::SeqCst) < MAX_RUNTIME_RESTARTS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GenerationExit {
    Shutdown,
    Disconnected,
}

async fn run_generation(
    receiver: Receiver<Command>,
    status: Arc<ShardStatus>,
    mut store: ShardStore,
    generation: u64,
    record_id_offset: RecordId,
) -> GenerationExit {
    loop {
        let command = match receiver.recv_async().await {
            Ok(command) => command,
            Err(_) => return GenerationExit::Disconnected,
        };
        if matches!(command, Command::Shutdown) {
            return GenerationExit::Shutdown;
        }
        if command.generation() != Some(generation) {
            command.reject_restarted(status.shard, generation);
            continue;
        }

        // Deliberately do not catch dispatch panics here. They must unwind the
        // monoio runtime generation and reach the outer shard supervisor.
        dispatch(&mut store, command, record_id_offset, &status).await;
    }
}

enum Command {
    #[cfg(test)]
    DiagnosticSnapshot {
        generation: u64,
        now: OffsetDateTime,
        entered: std::sync::mpsc::SyncSender<()>,
        release: std::sync::mpsc::Receiver<()>,
        reply: Sender<Result<(u64, Duration), ShardError>>,
    },
    #[cfg(test)]
    DiagnosticRecord {
        generation: u64,
        input: RecordInput,
        full_preflight: bool,
        entered: std::sync::mpsc::SyncSender<()>,
        release: std::sync::mpsc::Receiver<()>,
        reply: Sender<Result<(MemoryRecord, Duration), ShardError>>,
    },
    Record {
        generation: u64,
        input: RecordInput,
        created_at: OffsetDateTime,
        reply: Sender<Result<MemoryRecord, ShardError>>,
    },
    RecordDelete {
        generation: u64,
        agent_id: String,
        record_id: RecordId,
        reply: Sender<Result<bool, ShardError>>,
    },
    Retrieve {
        generation: u64,
        agent_id: String,
        query_vector: Option<Vec<f32>>,
        limit: usize,
        reply: Sender<Result<Vec<RetrievedRecord>, ShardError>>,
    },
    CachePut {
        generation: u64,
        key: ToolCallCacheKey,
        result: Value,
        ttl: Duration,
        now: OffsetDateTime,
        reply: Sender<Result<CacheWrite, ShardError>>,
    },
    CacheGet {
        generation: u64,
        key: ToolCallCacheKey,
        now: OffsetDateTime,
        reply: Sender<Result<CacheLookup, ShardError>>,
    },
    CacheDelete {
        generation: u64,
        key: ToolCallCacheKey,
        reply: Sender<Result<bool, ShardError>>,
    },
    Snapshot {
        generation: u64,
        now: OffsetDateTime,
        reply: Sender<Result<u64, ShardError>>,
    },
    #[cfg(any(test, feature = "test-support"))]
    RecordThenPanic {
        generation: u64,
        input: RecordInput,
        created_at: OffsetDateTime,
        entered: std::sync::mpsc::SyncSender<CrashObserved>,
        release: std::sync::mpsc::Receiver<()>,
        restart_gate: Option<RestartGate>,
        reply: Sender<Result<MemoryRecord, ShardError>>,
    },
    Shutdown,
}

impl Command {
    fn generation(&self) -> Option<u64> {
        match self {
            Self::Record { generation, .. }
            | Self::RecordDelete { generation, .. }
            | Self::Retrieve { generation, .. }
            | Self::CachePut { generation, .. }
            | Self::CacheGet { generation, .. }
            | Self::CacheDelete { generation, .. }
            | Self::Snapshot { generation, .. } => Some(*generation),
            #[cfg(any(test, feature = "test-support"))]
            Self::RecordThenPanic { generation, .. } => Some(*generation),
            #[cfg(test)]
            Self::DiagnosticRecord { generation, .. } => Some(*generation),
            #[cfg(test)]
            Self::DiagnosticSnapshot { generation, .. } => Some(*generation),
            Self::Shutdown => None,
        }
    }

    fn reject_restarted(self, shard: ShardId, current: u64) {
        let submitted = self.generation().unwrap_or(current);
        let error = || ShardError::ShardRestarted {
            shard,
            submitted,
            current,
        };
        match self {
            Self::Record { reply, .. } => drop(reply.send(Err(error()))),
            Self::RecordDelete { reply, .. } => drop(reply.send(Err(error()))),
            Self::Retrieve { reply, .. } => drop(reply.send(Err(error()))),
            Self::CachePut { reply, .. } => drop(reply.send(Err(error()))),
            Self::CacheGet { reply, .. } => drop(reply.send(Err(error()))),
            Self::CacheDelete { reply, .. } => drop(reply.send(Err(error()))),
            Self::Snapshot { reply, .. } => drop(reply.send(Err(error()))),
            #[cfg(any(test, feature = "test-support"))]
            Self::RecordThenPanic { reply, .. } => drop(reply.send(Err(error()))),
            #[cfg(test)]
            Self::DiagnosticRecord { reply, .. } => drop(reply.send(Err(error()))),
            #[cfg(test)]
            Self::DiagnosticSnapshot { reply, .. } => drop(reply.send(Err(error()))),
            Self::Shutdown => {}
        }
    }
}

async fn dispatch(
    store: &mut ShardStore,
    command: Command,
    record_id_offset: RecordId,
    status: &ShardStatus,
) {
    match command {
        #[cfg(test)]
        Command::DiagnosticSnapshot {
            now,
            entered,
            release,
            reply,
            ..
        } => {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(5)).unwrap();
            let started = Instant::now();
            let ShardStore::Persistent(store) = store else {
                panic!("diagnostic requires persistence")
            };
            let plan = store.begin_snapshot(now);
            let sequence = plan.sequence();
            let result = persist_or_restart(status.shard, store.publish_snapshot(plan).await)
                .map(|()| (sequence, started.elapsed()));
            reply_completed(status, &reply, result);
        }
        #[cfg(test)]
        Command::DiagnosticRecord {
            input,
            full_preflight,
            entered,
            release,
            reply,
            ..
        } => {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(5)).unwrap();
            let started = Instant::now();
            let now = OffsetDateTime::now_utc();
            let ShardStore::Persistent(store) = store else {
                panic!("diagnostic requires persistence")
            };
            if full_preflight {
                // Test-only emulation of the former whole-image path. The new
                // immutable preview still runs inside record_at, so this is a
                // controlled added-cost comparison, not an old-binary result.
                let mut oracle = MemoryStore::from_image_for_validation(
                    store.store().config().clone(),
                    store.store().export_image_at(now),
                    now,
                )
                .unwrap();
                oracle.record_at(input.clone(), now).unwrap();
                let _serialized = serde_json::to_vec(&serde_json::json!({
                    "sequence":store.last_sequence()+1,"image":oracle.export_image_at(now)
                }))
                .unwrap();
            }
            let result = persistent_record_with_reserved_public_id(store, input, now, status)
                .await
                .map(|record| (record, started.elapsed()));
            reply_completed(status, &reply, result);
        }
        Command::Record {
            input,
            created_at,
            reply,
            ..
        } => {
            let result = match store {
                ShardStore::Volatile(store) => record_with_reserved_public_id(
                    store,
                    input,
                    created_at,
                    record_id_offset,
                    status,
                )
                .map_err(Into::into),
                ShardStore::Persistent(store) => {
                    persistent_record_with_reserved_public_id(store, input, created_at, status)
                        .await
                }
            };
            reply_completed(status, &reply, result);
        }
        Command::RecordDelete {
            agent_id,
            record_id,
            reply,
            ..
        } => {
            let result = match store {
                ShardStore::Volatile(store) => match record_id.checked_sub(record_id_offset) {
                    Some(local_id) if local_id != 0 => {
                        store.record_delete(&agent_id, local_id).map_err(Into::into)
                    }
                    _ => Ok(false),
                },
                ShardStore::Persistent(store) => persist_or_restart(
                    status.shard,
                    store
                        .record_delete(agent_id, record_id, OffsetDateTime::now_utc())
                        .await,
                ),
            };
            reply_completed(status, &reply, result);
        }
        Command::Retrieve {
            agent_id,
            query_vector,
            limit,
            reply,
            ..
        } => {
            let result = match store {
                ShardStore::Volatile(store) => store
                    .retrieve(&agent_id, query_vector.as_deref(), limit)
                    .map_err(Into::into),
                ShardStore::Persistent(store) => persist_or_restart(
                    status.shard,
                    store.retrieve(&agent_id, query_vector.as_deref(), limit),
                ),
            }
            .and_then(|records| {
                records
                    .into_iter()
                    .map(|record| {
                        public_retrieved_record(record, record_id_offset).map_err(Into::into)
                    })
                    .collect()
            });
            reply_completed(status, &reply, result);
        }
        Command::CachePut {
            key,
            result,
            ttl,
            now,
            reply,
            ..
        } => {
            let result = match store {
                ShardStore::Volatile(store) => store
                    .cache_put_at(key, result, ttl, now)
                    .map_err(Into::into),
                ShardStore::Persistent(store) => persist_or_restart(
                    status.shard,
                    store.cache_put_at(key, result, ttl, now).await,
                ),
            };
            reply_completed(status, &reply, result);
        }
        Command::CacheGet {
            key, now, reply, ..
        } => {
            let result = match store {
                ShardStore::Volatile(store) => store.cache_get_at(&key, now).map_err(Into::into),
                ShardStore::Persistent(store) => {
                    persist_or_restart(status.shard, store.cache_get_at(&key, now))
                }
            };
            reply_completed(status, &reply, result);
        }
        Command::CacheDelete { key, reply, .. } => {
            let result = match store {
                ShardStore::Volatile(store) => store.cache_delete(&key).map_err(Into::into),
                ShardStore::Persistent(store) => persist_or_restart(
                    status.shard,
                    store.cache_delete(key, OffsetDateTime::now_utc()).await,
                ),
            };
            reply_completed(status, &reply, result);
        }
        Command::Snapshot { now, reply, .. } => {
            let result = match store {
                ShardStore::Volatile(_) => Err(ShardError::Persistence {
                    shard: status.shard,
                    message: "snapshot requested for a volatile shard".to_owned(),
                }),
                ShardStore::Persistent(store) => {
                    let plan = store.begin_snapshot(now);
                    let sequence = plan.sequence();
                    persist_or_restart(status.shard, store.publish_snapshot(plan).await)
                        .map(|()| sequence)
                }
            };
            reply_completed(status, &reply, result);
        }
        #[cfg(any(test, feature = "test-support"))]
        Command::RecordThenPanic {
            generation,
            input,
            created_at,
            entered,
            release,
            restart_gate,
            reply: _,
        } => {
            let record = match store {
                ShardStore::Volatile(store) => record_with_reserved_public_id(
                    store,
                    input,
                    created_at,
                    record_id_offset,
                    status,
                )
                .map_err(ShardError::from),
                ShardStore::Persistent(store) => {
                    persistent_record_with_reserved_public_id(store, input, created_at, status)
                        .await
                }
            }
            .expect("the chaos mutation is valid");
            entered
                .send(CrashObserved {
                    generation,
                    record_id: record.id,
                })
                .expect("chaos controller is listening");
            release
                .recv_timeout(Duration::from_secs(5))
                .expect("chaos controller releases the victim");
            if let Some(restart_gate) = restart_gate {
                *status
                    .restart_gate
                    .lock()
                    .expect("restart-gate lock is not poisoned") = Some(restart_gate);
            }
            panic!("injected shard panic after mutation and before reply");
        }
        Command::Shutdown => unreachable!("shutdown is handled outside dispatch"),
    }
}

fn reply_completed<T>(status: &ShardStatus, reply: &Sender<T>, result: T) {
    // Publish completion before waking the caller. Any caller that has received
    // its reply can therefore use `snapshot().processed` as authoritative
    // evidence that this command was counted; the previous post-dispatch
    // increment left a scheduling window where a completed call still read 0.
    status.processed.fetch_add(1, Ordering::Release);
    drop(reply.send(result));
}

async fn persistent_record_with_reserved_public_id(
    store: &mut PersistentMemory,
    input: RecordInput,
    created_at: OffsetDateTime,
    status: &ShardStatus,
) -> Result<MemoryRecord, ShardError> {
    let previous = status.record_id_high_water.load(Ordering::SeqCst);
    let reserved = previous
        .checked_add(1)
        .ok_or(MemoryError::RecordIdExhausted)?;
    status
        .record_id_high_water
        .store(reserved, Ordering::SeqCst);

    match store.record_at(input, created_at).await {
        Ok(record) => {
            debug_assert_eq!(record.id, reserved);
            Ok(record)
        }
        Err(error) => match into_nonfatal_persist_error(status.shard, error) {
            Ok(error) => {
                // One worker owns this counter. Typed validation and bounded-
                // input failures precede WAL append, so rollback is exact.
                status
                    .record_id_high_water
                    .store(previous, Ordering::SeqCst);
                Err(error)
            }
            Err(error) => panic!(
                "persistent shard {:?} must restart after record failure: {error}",
                status.shard
            ),
        },
    }
}

fn persist_or_restart<T>(shard: ShardId, result: Result<T, PersistError>) -> Result<T, ShardError> {
    match result {
        Ok(value) => Ok(value),
        Err(error) => match into_nonfatal_persist_error(shard, error) {
            Ok(error) => Err(error),
            Err(error) => {
                panic!("persistent shard {shard:?} must restart after I/O failure: {error}")
            }
        },
    }
}

fn into_nonfatal_persist_error(
    shard: ShardId,
    error: PersistError,
) -> Result<ShardError, PersistError> {
    match error {
        PersistError::Memory(error) => Ok(ShardError::Memory(error)),
        PersistError::WalOperationCapacityExceeded { limit, .. } => {
            Ok(ShardError::Memory(MemoryError::CapacityExceeded {
                resource: "persistent WAL operation bytes",
                limit,
            }))
        }
        PersistError::SnapshotCapacityExceeded { .. } => Ok(ShardError::Persistence {
            shard,
            message: error.to_string(),
        }),
        error => Err(error),
    }
}

fn record_with_reserved_public_id(
    store: &mut MemoryStore,
    input: RecordInput,
    created_at: OffsetDateTime,
    record_id_offset: RecordId,
    status: &ShardStatus,
) -> Result<MemoryRecord, MemoryError> {
    let previous = status.record_id_high_water.load(Ordering::SeqCst);
    let reserved = previous
        .checked_add(1)
        .ok_or(MemoryError::RecordIdExhausted)?;
    status
        .record_id_high_water
        .store(reserved, Ordering::SeqCst);

    match store.record_at(input, created_at) {
        Ok(record) => {
            let record = public_record(record, record_id_offset)?;
            debug_assert_eq!(record.id, reserved);
            Ok(record)
        }
        Err(error) => {
            // A shard has one owning worker, so no successful record can race
            // this rollback. If record_at panics instead, the reservation is
            // deliberately retained to fence any ambiguously applied ID.
            status
                .record_id_high_water
                .store(previous, Ordering::SeqCst);
            Err(error)
        }
    }
}

fn public_record(
    mut record: MemoryRecord,
    record_id_offset: RecordId,
) -> Result<MemoryRecord, MemoryError> {
    record.id = record_id_offset
        .checked_add(record.id)
        .ok_or(MemoryError::RecordIdExhausted)?;
    Ok(record)
}

fn public_retrieved_record(
    mut record: RetrievedRecord,
    record_id_offset: RecordId,
) -> Result<RetrievedRecord, MemoryError> {
    record.record = public_record(record.record, record_id_offset)?;
    Ok(record)
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrashObserved {
    pub generation: u64,
    pub record_id: RecordId,
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_lite::future::block_on;
    use proptest::prelude::*;
    use serde_json::json;
    use sqring_memory::HotTierConfig;
    use std::sync::atomic::AtomicUsize;
    use time::Duration as TimeDuration;

    const CHAOS_RUNS: usize = 100;

    fn complete_with_timeout<T, F>(label: String, operation: F) -> T
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let (completed_tx, completed_rx) = std::sync::mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let result = operation();
            let _ = completed_tx.send(result);
        });
        let result = completed_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|error| panic!("{label}: operation did not complete: {error}"));
        worker
            .join()
            .unwrap_or_else(|_| panic!("{label}: operation thread panicked"));
        result
    }

    fn memory_config() -> MemoryStoreConfig {
        MemoryStoreConfig {
            max_records: 512,
            max_cache_entries: 512,
            max_vector_dimensions: 16,
            max_retrieve_limit: 512,
            hot_tier: None,
        }
    }

    fn shard_config(shard_count: usize) -> ShardConfig {
        ShardConfig {
            shard_count: NonZeroUsize::new(shard_count).unwrap(),
            queue_capacity: NonZeroUsize::new(64).unwrap(),
            memory: memory_config(),
            capacity_limits: MemoryCapacityLimits::default(),
        }
    }

    #[test]
    fn explicit_topologies_partition_the_same_process_caps_deterministically() {
        let total = MemoryCapacityLimits {
            max_agents: 11,
            max_total_records: 1_000,
            max_total_bytes: 1_001,
        };
        assert_eq!(partition_capacity_limits(total, 0, 1), total);

        let expected = [(3, 250, 251), (3, 250, 250), (3, 250, 250), (2, 250, 250)];
        for (index, (agents, records, bytes)) in expected.into_iter().enumerate() {
            let quota = partition_capacity_limits(total, index, 4);
            assert_eq!(quota.max_agents, agents, "shard {index}");
            assert_eq!(quota.max_total_records, records, "shard {index}");
            assert_eq!(quota.max_total_bytes, bytes, "shard {index}");
        }
    }

    #[test]
    #[ignore = "same-shard queue-delay diagnostic; run explicitly in release mode"]
    fn same_shard_read_delay_during_persistent_write() {
        for size in [1_000, 5_000] {
            let directory = tempfile::tempdir().unwrap();
            let cfg = ShardConfig {
                memory: MemoryStoreConfig {
                    max_records: size + 30,
                    max_vector_dimensions: 1_536,
                    max_retrieve_limit: 10,
                    hot_tier: None,
                    ..memory_config()
                },
                ..shard_config(1)
            };
            let memory = ShardedMemory::new_persistent(cfg, directory.path()).unwrap();
            for n in 0..size {
                let mut input = RecordInput::new("writer", format!("fixture-{n}"));
                input.vector = Some((0..1_536).map(|d| ((n + d) % 97) as f32 / 97.0).collect());
                block_on(memory.record(input)).unwrap();
            }
            block_on(memory.record(RecordInput::new("reader", "known value"))).unwrap();
            let endpoint = &memory.inner.endpoints[0];
            for trial in 0..5 {
                for full_preflight in [true, false] {
                    let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
                    let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
                    let (write_tx, write_rx) = flume::bounded(1);
                    let (read_tx, read_rx) = flume::bounded(1);
                    let generation = endpoint.status.generation.load(Ordering::SeqCst);
                    let mut input = RecordInput::new("writer", "measured");
                    input.vector = Some(vec![0.5; 1_536]);
                    endpoint
                        .sender
                        .send(Command::DiagnosticRecord {
                            generation,
                            input,
                            full_preflight,
                            entered: entered_tx,
                            release: release_rx,
                            reply: write_tx,
                        })
                        .unwrap();
                    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    // The write handler is entered and gated. Queue a real read
                    // behind it before releasing either measured path.
                    let began = Instant::now();
                    endpoint
                        .sender
                        .send(Command::Retrieve {
                            generation,
                            agent_id: "reader".into(),
                            query_vector: None,
                            limit: 1,
                            reply: read_tx,
                        })
                        .unwrap();
                    release_tx.send(()).unwrap();
                    let read = read_rx
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap()
                        .unwrap();
                    let read_delay = began.elapsed();
                    assert_eq!(read[0].record.content, "known value");
                    let (_, write_delay) = write_rx.recv().unwrap().unwrap();
                    println!("same_shard_delay baseline_records={size} trial={} path={} write_us={:.3} queued_read_us={:.3}",
                        trial+1, if full_preflight {"full_preflight_emulation"} else {"incremental"},
                        write_delay.as_secs_f64()*1e6, read_delay.as_secs_f64()*1e6);
                }
            }
        }
    }

    #[test]
    #[ignore = "checkpoint queue diagnostic; run explicitly in release mode"]
    fn checkpoint_queues_only_its_own_shard() {
        let fixture_records = std::env::var("SQRING_CHECKPOINT_QUEUE_SIZE")
            .map(|value| value.parse::<usize>().expect("positive queue fixture size"))
            .unwrap_or(1_000);
        let directory = match std::env::var("SQRING_DIAGNOSTIC_TMPDIR") {
            Ok(path) => tempfile::Builder::new()
                .prefix("sqring-shard-checkpoint-")
                .tempdir_in(path)
                .unwrap(),
            Err(_) => tempfile::tempdir().unwrap(),
        };
        let cfg = ShardConfig {
            memory: MemoryStoreConfig {
                max_records: fixture_records + 100,
                max_vector_dimensions: 1_536,
                max_retrieve_limit: 10,
                hot_tier: None,
                ..memory_config()
            },
            ..shard_config(2)
        };
        let memory = ShardedMemory::new_persistent(cfg, directory.path()).unwrap();
        let agent_for = |shard| {
            (0..100)
                .map(|n| format!("checkpoint-agent-{n}"))
                .find(|agent| memory.shard_for_agent(agent) == ShardId(shard))
                .unwrap()
        };
        let target_agent = agent_for(0);
        let other_agent = agent_for(1);
        for n in 0..fixture_records {
            let mut input = RecordInput::new(&target_agent, format!("fixture-{n}"));
            input.vector = Some((0..1_536).map(|d| ((n + d) % 97) as f32 / 97.0).collect());
            block_on(memory.record(input)).unwrap();
        }
        block_on(memory.record(RecordInput::new(&other_agent, "other known value"))).unwrap();
        let target = &memory.inner.endpoints[0];
        let other = &memory.inner.endpoints[1];
        for trial in 0..10 {
            let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
            let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
            let (snapshot_tx, snapshot_rx) = flume::bounded(1);
            let (target_read_tx, target_read_rx) = flume::bounded(1);
            let (target_write_tx, target_write_rx) = flume::bounded(1);
            let (other_read_tx, other_read_rx) = flume::bounded(1);
            let (other_write_tx, other_write_rx) = flume::bounded(1);
            let target_generation = target.status.generation.load(Ordering::SeqCst);
            let other_generation = other.status.generation.load(Ordering::SeqCst);
            target
                .sender
                .send(Command::DiagnosticSnapshot {
                    generation: target_generation,
                    now: OffsetDateTime::now_utc(),
                    entered: entered_tx,
                    release: release_rx,
                    reply: snapshot_tx,
                })
                .unwrap();
            entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            target
                .sender
                .send(Command::Retrieve {
                    generation: target_generation,
                    agent_id: target_agent.clone(),
                    query_vector: None,
                    limit: 1,
                    reply: target_read_tx,
                })
                .unwrap();
            target
                .sender
                .send(Command::Record {
                    generation: target_generation,
                    input: RecordInput::new(&target_agent, format!("target-tail-{trial}")),
                    created_at: OffsetDateTime::now_utc(),
                    reply: target_write_tx,
                })
                .unwrap();
            assert_eq!(memory.queue_depth(ShardId(0)).unwrap(), 2);
            assert_eq!(memory.queue_depth(ShardId(1)).unwrap(), 0);
            let began = Instant::now();
            release_tx.send(()).unwrap();
            other
                .sender
                .send(Command::Retrieve {
                    generation: other_generation,
                    agent_id: other_agent.clone(),
                    query_vector: None,
                    limit: 1,
                    reply: other_read_tx,
                })
                .unwrap();
            other
                .sender
                .send(Command::Record {
                    generation: other_generation,
                    input: RecordInput::new(&other_agent, format!("other-tail-{trial}")),
                    created_at: OffsetDateTime::now_utc(),
                    reply: other_write_tx,
                })
                .unwrap();
            let other_read = other_read_rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .unwrap();
            let other_read_us = began.elapsed().as_micros();
            assert!(!other_read.is_empty());
            other_write_rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .unwrap();
            let other_write_us = began.elapsed().as_micros();
            let (_, publication) = snapshot_rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .unwrap();
            let target_read = target_read_rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .unwrap();
            let target_read_us = began.elapsed().as_micros();
            assert!(!target_read.is_empty());
            target_write_rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .unwrap();
            assert_eq!(memory.queue_depth(ShardId(0)).unwrap(), 0);
            let target_write_us = began.elapsed().as_micros();
            println!("checkpoint_queue baseline_records={} trial={} publication_us={} same_read_us={} same_write_us={} other_read_us={} other_write_us={}",
                fixture_records, trial + 1, publication.as_micros(), target_read_us, target_write_us,
                other_read_us, other_write_us);
        }
    }

    #[test]
    fn process_capacity_budget_partitions_exactly_without_borrowing() {
        let total = MemoryCapacityLimits {
            max_agents: 10,
            max_total_records: 101,
            max_total_bytes: 1003,
        };
        let quotas = (0..4)
            .map(|index| partition_capacity_limits(total, index, 4))
            .collect::<Vec<_>>();

        assert_eq!(
            quotas.iter().map(|quota| quota.max_agents).sum::<usize>(),
            10
        );
        assert_eq!(
            quotas
                .iter()
                .map(|quota| quota.max_total_records)
                .sum::<usize>(),
            101
        );
        assert_eq!(quotas[0].max_total_records, 26);
        assert_eq!(quotas[1].max_total_records, 25);
        assert_eq!(quotas[2].max_total_records, 25);
        assert_eq!(quotas[3].max_total_records, 25);
        assert_eq!(
            quotas
                .iter()
                .map(|quota| quota.max_total_bytes)
                .sum::<usize>(),
            1003
        );
        assert_eq!(quotas[0].max_total_bytes, 251);
        assert_eq!(quotas[1].max_total_bytes, 251);
        assert_eq!(quotas[2].max_total_bytes, 251);
        assert_eq!(quotas[3].max_total_bytes, 250);
    }

    #[test]
    fn routed_memory_writes_enforce_the_shard_budget_and_delete_releases_it() {
        let mut config = memory_config();
        config.max_records = 8;
        let memory = ShardedMemory::new(ShardConfig {
            shard_count: NonZeroUsize::new(1).unwrap(),
            queue_capacity: NonZeroUsize::new(8).unwrap(),
            memory: config,
            capacity_limits: MemoryCapacityLimits {
                max_agents: 1,
                max_total_records: 2,
                max_total_bytes: 1_000_000,
            },
        })
        .unwrap();
        let first = block_on(memory.record(RecordInput::new("tenant-a", "kept"))).unwrap();
        assert!(matches!(
            block_on(memory.record(RecordInput::new("tenant-b", "denied"))),
            Err(ShardError::Memory(MemoryError::CapacityExceeded {
                resource: "agents per shard",
                limit: 1,
            }))
        ));
        assert_eq!(
            block_on(memory.retrieve("tenant-a", None, 1)).unwrap()[0]
                .record
                .id,
            first.id
        );
        assert!(block_on(memory.record_delete("tenant-a", first.id)).unwrap());
        assert!(block_on(memory.record(RecordInput::new("tenant-b", "accepted"))).is_ok());
    }

    #[test]
    fn concurrent_shards_cannot_exceed_partitioned_process_budget() {
        let router = Router::new(NonZeroUsize::new(2).unwrap());
        let find_agent = |shard: usize, start: usize| {
            (start..)
                .map(|index| format!("tenant-{index}"))
                .find(|agent| router.shard_for_agent(agent).0 == shard)
                .unwrap()
        };
        let shard_zero_a = find_agent(0, 0);
        let shard_zero_b = find_agent(0, 10_000);
        let shard_zero_c = find_agent(0, 20_000);
        let shard_one = find_agent(1, 30_000);

        let mut config = shard_config(2);
        config.capacity_limits = MemoryCapacityLimits {
            max_agents: 4,
            max_total_records: 4,
            max_total_bytes: 1_000_000,
        };
        let memory = ShardedMemory::new(config).unwrap();
        let first_memory = memory.clone();
        let first_agent = shard_zero_a.clone();
        let first = thread::spawn(move || {
            block_on(first_memory.record(RecordInput::new(first_agent, "first")))
        });
        let second_memory = memory.clone();
        let second_agent = shard_one.clone();
        let second = thread::spawn(move || {
            block_on(second_memory.record(RecordInput::new(second_agent, "second")))
        });
        assert!(first.join().unwrap().is_ok());
        assert!(second.join().unwrap().is_ok());
        assert!(block_on(memory.record(RecordInput::new(shard_zero_b.clone(), "third",))).is_ok());

        // Shard 0's two-agent/two-record slice is full, although shard 1's
        // second agent slot and second record slot are still unused.
        assert!(matches!(
            block_on(memory.record(RecordInput::new(shard_zero_c, "rejected"))),
            Err(ShardError::Memory(MemoryError::CapacityExceeded {
                resource: "agents per shard",
                limit: 2,
            }))
        ));
        assert!(block_on(memory.record(RecordInput::new(shard_one.clone(), "fourth",))).is_ok());
        assert_eq!(
            block_on(memory.retrieve(&shard_one, None, 2))
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            block_on(memory.retrieve(&shard_zero_a, None, 1)).unwrap()[0]
                .record
                .agent_id,
            shard_zero_a
        );
        assert_eq!(
            block_on(memory.retrieve(&shard_one, None, 1)).unwrap()[0]
                .record
                .agent_id,
            shard_one
        );
    }

    fn diff_memory_config() -> MemoryStoreConfig {
        MemoryStoreConfig {
            max_records: 4,
            max_cache_entries: 4,
            max_vector_dimensions: 4,
            max_retrieve_limit: 4,
            hot_tier: None,
        }
    }

    #[test]
    fn routing_has_stable_golden_vectors() {
        let router = Router::new(NonZeroUsize::new(8).unwrap());
        let agents = [
            "agent-alpha",
            "agent-beta",
            "tenant/東京",
            "00000000-0000-0000-0000-000000000000",
            "hot-agent",
        ];
        let actual = agents.map(|agent| router.shard_for_agent(agent).0);
        assert_eq!(actual, [0, 6, 1, 0, 4]);
    }

    #[test]
    fn receiving_a_reply_implies_processed_counter_is_published() {
        let sharded = ShardedMemory::new(shard_config(1)).unwrap();
        let shard = ShardId(0);
        let key = ToolCallCacheKey::new("counter-agent", "tool", json!({"key": 1}));
        let before = sharded.snapshot(shard).unwrap().processed;
        for expected_delta in 1..=100 {
            let lookup = block_on(sharded.cache_get(&key)).unwrap();
            assert_eq!(lookup, CacheLookup::Miss);
            assert_eq!(
                sharded.snapshot(shard).unwrap().processed,
                before + expected_delta,
                "a delivered reply must not race its completion counter"
            );
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn routing_is_deterministic_and_in_range(
            agent in ".{0,128}",
            count in 1_usize..32,
        ) {
            let router = Router::new(NonZeroUsize::new(count).unwrap());
            let first = router.shard_for_agent(&agent);
            let second = router.shard_for_agent(&agent);
            prop_assert_eq!(first, second);
            prop_assert!(first.0 < count);
        }

        #[test]
        fn adding_one_shard_only_keeps_or_moves_to_the_new_shard(
            agent in ".{0,128}",
            old_count in 1_usize..31,
        ) {
            let old = Router::new(NonZeroUsize::new(old_count).unwrap())
                .shard_for_agent(&agent);
            let new = Router::new(NonZeroUsize::new(old_count + 1).unwrap())
                .shard_for_agent(&agent);
            prop_assert!(new == old || new == ShardId(old_count));
        }
    }

    #[test]
    fn uniform_and_skewed_load_distribution_are_measured() {
        const SHARDS: usize = 8;
        const UNIFORM_KEYS: usize = 100_000;
        const HOT_REQUESTS: usize = 80_000;
        const TAIL_REQUESTS: usize = 20_000;

        let router = Router::new(NonZeroUsize::new(SHARDS).unwrap());
        let mut uniform = [0_usize; SHARDS];
        for index in 0..UNIFORM_KEYS {
            uniform[router.shard_for_agent(&format!("uniform-agent-{index}")).0] += 1;
        }
        let expected = UNIFORM_KEYS / SHARDS;
        let tolerance = expected * 5 / 100;
        assert!(uniform
            .iter()
            .all(|count| count.abs_diff(expected) <= tolerance));

        let hot_shard = router.shard_for_agent("hot-agent");
        let mut skewed = [0_usize; SHARDS];
        skewed[hot_shard.0] += HOT_REQUESTS;
        for index in 0..TAIL_REQUESTS {
            skewed[router.shard_for_agent(&format!("tail-agent-{index}")).0] += 1;
        }
        assert!(skewed[hot_shard.0] >= HOT_REQUESTS);
        eprintln!(
            "Goal 4 distribution: uniform={uniform:?}; skewed={skewed:?}; hot_shard={}",
            hot_shard.0
        );
    }

    #[test]
    fn cross_shard_routing_is_rejected_explicitly() {
        let router = Router::new(NonZeroUsize::new(4).unwrap());
        let left = agent_for_shard(&router, ShardId(0));
        let right = agent_for_shard(&router, ShardId(1));
        let colocated = (10_000_u64..)
            .map(|candidate| format!("colocated-{candidate}"))
            .find(|agent| *agent != left && router.shard_for_agent(agent) == ShardId(0))
            .unwrap();
        assert_eq!(
            router.shard_for_agents([left.as_str(), right.as_str()]),
            Err(ShardError::CrossShardUnsupported)
        );
        assert_eq!(
            router.shard_for_agents([left.as_str(), colocated.as_str()]),
            Ok(ShardId(0))
        );
        assert_eq!(
            router.shard_for_agents(std::iter::empty()),
            Err(ShardError::InvalidRoutingInput(
                "at least one agent_id is required"
            ))
        );
    }

    #[derive(Debug, Clone)]
    enum DiffOperation {
        Record { tag: u8, vector_dimensions: u8 },
        Delete { id: u8 },
        Retrieve { query_dimensions: u8, limit: u8 },
        CachePut { key: u8, ttl: u8 },
        CacheGet { key: u8 },
        CacheDelete { key: u8 },
    }

    fn diff_operation() -> impl Strategy<Value = DiffOperation> {
        prop_oneof![
            (any::<u8>(), 0_u8..4).prop_map(|(tag, vector_dimensions)| DiffOperation::Record {
                tag,
                vector_dimensions,
            }),
            any::<u8>().prop_map(|id| DiffOperation::Delete { id }),
            (0_u8..5, 0_u8..8).prop_map(|(query_dimensions, limit)| {
                DiffOperation::Retrieve {
                    query_dimensions,
                    limit,
                }
            }),
            (any::<u8>(), 1_u8..30).prop_map(|(key, ttl)| DiffOperation::CachePut { key, ttl }),
            any::<u8>().prop_map(|key| DiffOperation::CacheGet { key }),
            any::<u8>().prop_map(|key| DiffOperation::CacheDelete { key }),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn single_shard_sequences_match_the_goal_1_reference(
            operations in prop::collection::vec(diff_operation(), 1..64),
        ) {
            let config = diff_memory_config();
            let mut reference = MemoryStore::new(config.clone()).unwrap();
            let sharded = ShardedMemory::new(ShardConfig {
                shard_count: NonZeroUsize::new(1).unwrap(),
                queue_capacity: NonZeroUsize::new(16).unwrap(),
                memory: config,
                capacity_limits: MemoryCapacityLimits::default(),
            }).unwrap();
            let base = OffsetDateTime::UNIX_EPOCH + TimeDuration::days(20_000);

            for (step, operation) in operations.into_iter().enumerate() {
                let now = base + TimeDuration::seconds(step as i64);
                match operation {
                    DiffOperation::Record { tag, vector_dimensions } => {
                        let mut input = RecordInput::new("diff-agent", format!("record-{tag}"));
                        input.metadata = json!({"tag": tag});
                        input.vector = (vector_dimensions != 0)
                            .then(|| vec![f32::from(tag); usize::from(vector_dimensions)]);
                        let expected = reference.record_at(input.clone(), now);
                        let actual = block_on(sharded.record_at(input, now));
                        prop_assert_eq!(actual.map_err(shard_memory_error), expected);
                    }
                    DiffOperation::Delete { id } => {
                        let id = u64::from(id % 96) + 1;
                        let expected = reference.record_delete("diff-agent", id);
                        let actual = block_on(sharded.record_delete("diff-agent", id));
                        prop_assert_eq!(actual.map_err(shard_memory_error), expected);
                    }
                    DiffOperation::Retrieve { query_dimensions, limit } => {
                        let vector = (query_dimensions != 0)
                            .then(|| vec![1.0_f32; usize::from(query_dimensions)]);
                        let expected = reference.retrieve(
                            "diff-agent",
                            vector.as_deref(),
                            usize::from(limit),
                        );
                        let actual = block_on(sharded.retrieve(
                            "diff-agent",
                            vector.as_deref(),
                            usize::from(limit),
                        ));
                        prop_assert_eq!(actual.map_err(shard_memory_error), expected);
                    }
                    DiffOperation::CachePut { key, ttl } => {
                        let cache_key = diff_cache_key(key);
                        let result = json!({"value": key});
                        let ttl = Duration::from_secs(u64::from(ttl));
                        let expected = reference.cache_put_at(
                            cache_key.clone(),
                            result.clone(),
                            ttl,
                            now,
                        );
                        let actual = block_on(sharded.cache_put_at(
                            cache_key,
                            result,
                            ttl,
                            now,
                        ));
                        prop_assert_eq!(actual.map_err(shard_memory_error), expected);
                    }
                    DiffOperation::CacheGet { key } => {
                        let cache_key = diff_cache_key(key);
                        let expected = reference.cache_get_at(&cache_key, now);
                        let actual = block_on(sharded.cache_get_at(&cache_key, now));
                        prop_assert_eq!(actual.map_err(shard_memory_error), expected);
                    }
                    DiffOperation::CacheDelete { key } => {
                        let cache_key = diff_cache_key(key);
                        let expected = reference.cache_delete(&cache_key);
                        let actual = block_on(sharded.cache_delete(&cache_key));
                        prop_assert_eq!(actual.map_err(shard_memory_error), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn shard_panic_isolated_and_cleanly_restarted_for_100_runs() {
        let available = core_affinity::get_core_ids()
            .map(|cores| cores.len())
            .unwrap_or(0);
        assert!(
            available >= 2,
            "Goal 4 chaos evidence requires at least two logical cores"
        );
        let shard_count = available.min(4);
        let sharded = ShardedMemory::new(shard_config(shard_count)).unwrap();
        let router = Router::new(NonZeroUsize::new(shard_count).unwrap());
        let victim = ShardId(0);
        let victim_agent = agent_for_shard(&router, victim);
        let healthy_agents = (1..shard_count)
            .map(|index| agent_for_shard(&router, ShardId(index)))
            .collect::<Vec<_>>();
        let base = OffsetDateTime::UNIX_EPOCH + TimeDuration::days(21_000);

        for agent in &healthy_agents {
            block_on(sharded.record_at(RecordInput::new(agent, "sentinel"), base)).unwrap();
            block_on(sharded.cache_put_at(
                ToolCallCacheKey::new(agent, "healthy-tool", json!({"stable": true})),
                json!({"owner": agent}),
                Duration::from_secs(3_600),
                base,
            ))
            .unwrap();
        }

        let mut passed = 0_usize;
        for run in 0..CHAOS_RUNS {
            let victim_cache_key =
                ToolCallCacheKey::new(&victim_agent, "victim-tool", json!({"run": run}));
            block_on(sharded.cache_put_at(
                victim_cache_key.clone(),
                json!({"stale": true}),
                Duration::from_secs(3_600),
                base,
            ))
            .unwrap();
            let victim_before = sharded.snapshot(victim).unwrap();
            let healthy_before = (1..shard_count)
                .map(|index| sharded.snapshot(ShardId(index)).unwrap())
                .collect::<Vec<_>>();
            let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
            let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
            let fault_pool = sharded.clone();
            let input = RecordInput::new(&victim_agent, format!("ambiguous-{run}"));
            let (fault_done_tx, fault_done_rx) = std::sync::mpsc::sync_channel(1);
            let fault = thread::spawn(move || {
                let result =
                    block_on(fault_pool.record_then_panic(input, base, entered_tx, release_rx));
                let _ = fault_done_tx.send(result);
            });

            let observed = entered_rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap_or_else(|error| panic!("chaos run {run}: victim did not enter: {error}"));
            assert_eq!(observed.generation, victim_before.generation, "run {run}");
            assert!(observed.record_id > 0, "run {run}");

            // Queue another victim write behind the paused command. It must
            // be fenced after restart, never applied to the clean store.
            let queued_pool = sharded.clone();
            let queued_agent = victim_agent.clone();
            let (queued_done_tx, queued_done_rx) = std::sync::mpsc::sync_channel(1);
            let queued = thread::spawn(move || {
                let result = block_on(queued_pool.record_at(
                    RecordInput::new(queued_agent, format!("queued-{run}")),
                    base,
                ));
                let _ = queued_done_tx.send(result);
            });
            let queued_deadline = Instant::now() + Duration::from_secs(5);
            while sharded.queued_command_count(victim) == 0 {
                assert!(
                    Instant::now() < queued_deadline,
                    "chaos run {run}: second victim request was not queued"
                );
                thread::yield_now();
            }

            // The victim runtime is deliberately blocked at the panic point.
            // Every other core must continue to mutate and serve reads.
            for agent in &healthy_agents {
                let write_pool = sharded.clone();
                let write_agent = agent.clone();
                complete_with_timeout(format!("chaos run {run}: healthy write"), move || {
                    block_on(write_pool.record_at(
                        RecordInput::new(write_agent, format!("healthy-{run}")),
                        base + TimeDuration::seconds(run as i64 + 1),
                    ))
                })
                .unwrap_or_else(|error| panic!("chaos run {run}: healthy write failed: {error}"));
                let read_pool = sharded.clone();
                let read_agent = agent.clone();
                let records =
                    complete_with_timeout(format!("chaos run {run}: healthy read"), move || {
                        block_on(read_pool.retrieve(&read_agent, None, 512))
                    })
                    .unwrap_or_else(|error| {
                        panic!("chaos run {run}: healthy read failed: {error}")
                    });
                assert!(records
                    .iter()
                    .any(|record| record.record.content == "sentinel"));
                assert!(records
                    .iter()
                    .any(|record| record.record.content == format!("healthy-{run}")));
            }

            release_tx.send(()).expect("victim release channel is open");
            assert_eq!(
                fault_done_rx
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap_or_else(|error| {
                        panic!("chaos run {run}: fault caller did not complete: {error}")
                    }),
                Err(ShardError::ShardPanicked {
                    shard: victim,
                    generation: victim_before.generation,
                }),
                "run {run}"
            );
            fault
                .join()
                .unwrap_or_else(|_| panic!("chaos run {run}: fault caller thread panicked"));

            let victim_after = sharded
                .wait_for_generation_blocking(
                    victim,
                    victim_before.generation + 1,
                    Duration::from_secs(5),
                )
                .unwrap_or_else(|error| panic!("chaos run {run}: restart wait failed: {error}"));
            assert_eq!(
                victim_after.generation,
                victim_before.generation + 1,
                "run {run}"
            );
            assert_eq!(
                victim_after.restarts,
                victim_before.restarts + 1,
                "run {run}"
            );
            assert_eq!(
                queued_done_rx
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap_or_else(|error| {
                        panic!("chaos run {run}: queued caller did not complete: {error}")
                    }),
                Err(ShardError::ShardRestarted {
                    shard: victim,
                    submitted: victim_before.generation,
                    current: victim_before.generation + 1,
                }),
                "run {run}"
            );
            queued
                .join()
                .unwrap_or_else(|_| panic!("chaos run {run}: queued caller thread panicked"));
            for before in &healthy_before {
                let after = sharded.snapshot(before.shard).unwrap();
                assert_eq!(after.generation, before.generation, "run {run}");
                assert_eq!(after.restarts, before.restarts, "run {run}");
            }

            for agent in &healthy_agents {
                let records = block_on(sharded.retrieve(agent, None, 512)).unwrap();
                assert!(
                    records
                        .iter()
                        .any(|record| record.record.content == "sentinel"),
                    "run {run}: healthy record disappeared after victim restart"
                );
                assert!(matches!(
                    block_on(sharded.cache_get_at(
                        &ToolCallCacheKey::new(agent, "healthy-tool", json!({"stable": true}),),
                        base + TimeDuration::seconds(run as i64 + 1),
                    )),
                    Ok(CacheLookup::Hit { .. })
                ));
            }

            assert!(
                block_on(sharded.retrieve(&victim_agent, None, 512))
                    .unwrap()
                    .is_empty(),
                "run {run}: victim retained state after restart"
            );
            assert_eq!(
                block_on(sharded.cache_get_at(&victim_cache_key, base)),
                Ok(CacheLookup::Miss),
                "run {run}: victim cache retained state after restart"
            );
            let mut probe = RecordInput::new(&victim_agent, format!("probe-{run}"));
            probe.vector = Some(vec![1.0; 2 + run % 3]);
            let probe = block_on(sharded.record_at(probe, base)).unwrap_or_else(|error| {
                panic!("chaos run {run}: fresh vector dimension was rejected: {error}")
            });
            assert!(
                probe.id > observed.record_id,
                "run {run}: public record ID was reused after restart"
            );
            assert_eq!(
                block_on(sharded.record_delete(&victim_agent, observed.record_id)),
                Ok(false),
                "run {run}: stale delete reached the new generation"
            );
            assert_eq!(
                block_on(sharded.retrieve(&victim_agent, None, 512))
                    .unwrap()
                    .first()
                    .map(|record| record.record.id),
                Some(probe.id),
                "run {run}: stale delete removed the new record"
            );
            passed += 1;
        }

        eprintln!("Goal 4 chaos result: {passed}/{CHAOS_RUNS} runs passed without retries");
        assert_eq!(passed, CHAOS_RUNS);
    }

    fn shard_memory_error(error: ShardError) -> MemoryError {
        match error {
            ShardError::Memory(error) => error,
            other => panic!("unexpected sharding error in single-shard diff: {other}"),
        }
    }

    fn diff_cache_key(key: u8) -> ToolCallCacheKey {
        ToolCallCacheKey::new("diff-agent", "tool", json!({"key": key % 16}))
    }

    fn agent_for_shard(router: &Router, target: ShardId) -> String {
        (0_u64..)
            .map(|candidate| format!("agent-{target:?}-{candidate}"))
            .find(|agent| router.shard_for_agent(agent) == target)
            .expect("the finite router assigns a candidate to every shard")
    }

    #[test]
    fn hot_tier_configuration_can_be_owned_by_each_shard() {
        let mut config = memory_config();
        config.hot_tier = Some(HotTierConfig {
            max_record_entries: 4,
            max_tool_entries: 4,
            time_to_live: Duration::from_secs(30),
        });
        let pool = ShardedMemory::new(ShardConfig {
            shard_count: NonZeroUsize::new(1).unwrap(),
            queue_capacity: NonZeroUsize::new(4).unwrap(),
            memory: config,
            capacity_limits: MemoryCapacityLimits::default(),
        })
        .unwrap();
        assert_eq!(pool.shard_count(), 1);
    }

    #[test]
    fn persistence_topology_manifest_rejects_routing_changes_and_orphaned_state() {
        let directory = tempfile::tempdir().unwrap();
        let nested = directory.path().join("new-parent").join("new-child");
        create_persistence_directory(&nested).unwrap();
        assert!(nested.is_dir());

        ensure_persistence_topology(directory.path(), NonZeroUsize::new(2).unwrap()).unwrap();
        ensure_persistence_topology(directory.path(), NonZeroUsize::new(2).unwrap()).unwrap();
        let mismatch = ensure_persistence_topology(directory.path(), NonZeroUsize::new(3).unwrap())
            .unwrap_err();
        assert_eq!(mismatch.kind(), io::ErrorKind::InvalidData);
        assert!(mismatch.to_string().contains("stored manifest"));

        let orphaned = tempfile::tempdir().unwrap();
        fs::write(orphaned.path().join("shard-0.wal"), b"orphan").unwrap();
        let missing = ensure_persistence_topology(orphaned.path(), NonZeroUsize::new(1).unwrap())
            .unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::InvalidData);
        assert!(missing.to_string().contains("without a topology manifest"));
    }

    #[test]
    fn recovery_retry_policy_is_bounded_and_rejects_structural_failures() {
        assert!(is_transient_recovery_error(&PersistError::Io(
            io::Error::new(
                io::ErrorKind::Interrupted,
                "injected transient recovery failure"
            )
        )));
        assert!(!is_transient_recovery_error(
            &PersistError::CorruptSnapshot("injected corruption".to_owned())
        ));
        assert!(!is_transient_recovery_error(&PersistError::Memory(
            MemoryError::InvalidInput("injected invalid image")
        )));

        let status = ShardStatus::new(ShardId(0));
        for _ in 0..MAX_RUNTIME_RESTARTS {
            assert!(consume_restart_budget(&status));
        }
        assert!(!consume_restart_budget(&status));
    }

    #[test]
    fn persistence_capacity_errors_are_typed_and_do_not_require_restart() {
        let wal_error = into_nonfatal_persist_error(
            ShardId(2),
            PersistError::WalOperationCapacityExceeded {
                actual: 9,
                limit: 8,
            },
        )
        .unwrap();
        assert_eq!(
            wal_error,
            ShardError::Memory(MemoryError::CapacityExceeded {
                resource: "persistent WAL operation bytes",
                limit: 8,
            })
        );

        let snapshot_error = into_nonfatal_persist_error(
            ShardId(2),
            PersistError::SnapshotCapacityExceeded {
                actual: 513,
                limit: 512,
            },
        )
        .unwrap();
        assert!(matches!(
            snapshot_error,
            ShardError::Persistence { shard: ShardId(2), message }
                if message.contains("513 bytes") && message.contains("512 bytes")
        ));
    }

    #[test]
    fn oversized_persistent_write_does_not_restart_or_consume_a_record_id() {
        let directory = tempfile::tempdir().unwrap();
        let sharded = ShardedMemory::new_persistent(shard_config(1), directory.path()).unwrap();
        let before = sharded.snapshot(ShardId(0)).unwrap();
        let error = block_on(sharded.record(RecordInput::new(
            "bounded-agent",
            "x".repeat(sqring_persist::MAX_FRAME_PAYLOAD + 1),
        )))
        .unwrap_err();
        assert!(matches!(
            error,
            ShardError::Memory(MemoryError::CapacityExceeded {
                resource: "persistent WAL operation bytes",
                limit: sqring_persist::MAX_FRAME_PAYLOAD,
            })
        ));
        let after = sharded.snapshot(ShardId(0)).unwrap();
        assert_eq!(after.generation, before.generation);
        assert_eq!(after.restarts, before.restarts);

        let first = block_on(sharded.record(RecordInput::new("bounded-agent", "small"))).unwrap();
        assert_eq!(first.id, 1);
    }

    #[test]
    fn persistent_snapshot_is_consistent_with_concurrent_shard_writes() {
        const WRITES: usize = 100;
        let directory = tempfile::tempdir().unwrap();
        let sharded = ShardedMemory::new_persistent(
            ShardConfig {
                shard_count: NonZeroUsize::new(1).unwrap(),
                queue_capacity: NonZeroUsize::new(128).unwrap(),
                capacity_limits: MemoryCapacityLimits::default(),
                memory: MemoryStoreConfig {
                    max_records: 128,
                    max_cache_entries: 16,
                    max_vector_dimensions: 4,
                    max_retrieve_limit: 128,
                    hot_tier: None,
                },
            },
            directory.path(),
        )
        .unwrap();
        let completed = Arc::new(AtomicUsize::new(0));
        let writer_memory = sharded.clone();
        let writer_completed = completed.clone();
        let writer = thread::spawn(move || {
            for index in 0..WRITES {
                block_on(writer_memory.record_at(
                    RecordInput {
                        agent_id: "snapshot-agent".to_owned(),
                        content: format!("record-{index}"),
                        vector: Some(vec![index as f32, 1.0]),
                        metadata: serde_json::json!({"index": index}),
                    },
                    OffsetDateTime::from_unix_timestamp(index as i64 + 1).unwrap(),
                ))
                .unwrap();
                writer_completed.store(index + 1, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(1));
            }
        });

        while completed.load(Ordering::SeqCst) < 5 {
            thread::yield_now();
        }
        let cutoff = block_on(sharded.snapshot_shard(
            ShardId(0),
            OffsetDateTime::from_unix_timestamp(10_000).unwrap(),
        ))
        .unwrap();
        let completed_at_snapshot = completed.load(Ordering::SeqCst);
        assert!(completed_at_snapshot >= 5);
        assert!(completed_at_snapshot < WRITES);
        assert!(cutoff >= completed_at_snapshot as u64);
        writer.join().unwrap();
        drop(sharded);

        let recovered = ShardedMemory::new_persistent(
            ShardConfig {
                shard_count: NonZeroUsize::new(1).unwrap(),
                queue_capacity: NonZeroUsize::new(128).unwrap(),
                capacity_limits: MemoryCapacityLimits::default(),
                memory: MemoryStoreConfig {
                    max_records: 128,
                    max_cache_entries: 16,
                    max_vector_dimensions: 4,
                    max_retrieve_limit: 128,
                    hot_tier: None,
                },
            },
            directory.path(),
        )
        .unwrap();
        let records = block_on(recovered.retrieve("snapshot-agent", None, WRITES)).unwrap();
        assert_eq!(records.len(), WRITES);
        assert_eq!(records[0].record.content, "record-99");
        assert_eq!(records[WRITES - 1].record.content, "record-0");
    }

    #[test]
    fn persistent_shard_restart_recovers_victim_without_touching_other_shards() {
        let available = core_affinity::get_core_ids()
            .map(|cores| cores.len())
            .unwrap_or(0);
        assert!(
            available >= 2,
            "persistent shard-isolation evidence requires two logical cores"
        );
        let directory = tempfile::tempdir().unwrap();
        let config = shard_config(2);
        let router = Router::new(config.shard_count);
        let victim_agent = agent_for_shard(&router, ShardId(0));
        let survivor_agent = agent_for_shard(&router, ShardId(1));
        let sharded = ShardedMemory::new_persistent(config.clone(), directory.path()).unwrap();

        block_on(sharded.record_at(
            RecordInput::new(&victim_agent, "victim-prefix"),
            OffsetDateTime::UNIX_EPOCH,
        ))
        .unwrap();
        block_on(sharded.record_at(
            RecordInput::new(&survivor_agent, "survivor-prefix"),
            OffsetDateTime::UNIX_EPOCH,
        ))
        .unwrap();
        let victim_before = sharded.snapshot(ShardId(0)).unwrap();
        let survivor_before = sharded.snapshot(ShardId(1)).unwrap();

        let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
        let fault_pool = sharded.clone();
        let fault_agent = victim_agent.clone();
        let fault = thread::spawn(move || {
            block_on(fault_pool.record_then_panic(
                RecordInput::new(fault_agent, "victim-ambiguous-but-durable"),
                OffsetDateTime::UNIX_EPOCH + TimeDuration::seconds(1),
                entered_tx,
                release_rx,
            ))
        });
        let observed = entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(observed.generation, victim_before.generation);

        // The victim is stopped after its durable mutation while the other
        // owning runtime continues accepting and persisting work.
        block_on(sharded.record_at(
            RecordInput::new(&survivor_agent, "survivor-during-victim-fault"),
            OffsetDateTime::UNIX_EPOCH + TimeDuration::seconds(1),
        ))
        .unwrap();
        release_tx.send(()).unwrap();
        assert!(matches!(
            fault.join().unwrap(),
            Err(ShardError::ShardPanicked {
                shard: ShardId(0),
                generation: 1
            })
        ));
        let victim_after = sharded
            .wait_for_generation_blocking(
                ShardId(0),
                victim_before.generation + 1,
                Duration::from_secs(5),
            )
            .unwrap();
        let survivor_after = sharded.snapshot(ShardId(1)).unwrap();
        assert_eq!(victim_after.restarts, victim_before.restarts + 1);
        assert_eq!(survivor_after.generation, survivor_before.generation);
        assert_eq!(survivor_after.restarts, survivor_before.restarts);

        let victim_records = block_on(sharded.retrieve(&victim_agent, None, 8)).unwrap();
        assert_eq!(victim_records.len(), 2);
        assert_eq!(
            victim_records[0].record.content,
            "victim-ambiguous-but-durable"
        );
        let survivor_records = block_on(sharded.retrieve(&survivor_agent, None, 8)).unwrap();
        assert_eq!(survivor_records.len(), 2);
        assert_eq!(
            survivor_records[0].record.content,
            "survivor-during-victim-fault"
        );

        drop(sharded);
        let recovered = ShardedMemory::new_persistent(config, directory.path()).unwrap();
        assert_eq!(
            block_on(recovered.retrieve(&victim_agent, None, 8))
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            block_on(recovered.retrieve(&survivor_agent, None, 8))
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn public_record_id_exhaustion_fails_before_mutating_the_shard() {
        let sharded = ShardedMemory::new(ShardConfig {
            shard_count: NonZeroUsize::new(1).unwrap(),
            queue_capacity: NonZeroUsize::new(4).unwrap(),
            memory: memory_config(),
            capacity_limits: MemoryCapacityLimits::default(),
        })
        .unwrap();
        sharded.inner.endpoints[0]
            .status
            .record_id_high_water
            .store(RecordId::MAX, Ordering::SeqCst);

        assert_eq!(
            block_on(sharded.record_at(
                RecordInput::new("exhausted-agent", "must-not-be-inserted"),
                OffsetDateTime::UNIX_EPOCH,
            )),
            Err(ShardError::Memory(MemoryError::RecordIdExhausted))
        );
        assert!(block_on(sharded.retrieve("exhausted-agent", None, 1))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn validation_error_releases_the_public_record_id_reservation() {
        let sharded = ShardedMemory::new(ShardConfig {
            shard_count: NonZeroUsize::new(1).unwrap(),
            queue_capacity: NonZeroUsize::new(4).unwrap(),
            memory: memory_config(),
            capacity_limits: MemoryCapacityLimits::default(),
        })
        .unwrap();
        let high_water = &sharded.inner.endpoints[0].status.record_id_high_water;
        assert_eq!(high_water.load(Ordering::SeqCst), 0);

        assert_eq!(
            block_on(sharded.record_at(
                RecordInput::new("reservation-agent", ""),
                OffsetDateTime::UNIX_EPOCH,
            )),
            Err(ShardError::Memory(MemoryError::InvalidInput(
                "content must be non-empty"
            )))
        );
        assert_eq!(
            high_water.load(Ordering::SeqCst),
            0,
            "a validation error must not leak a public ID reservation"
        );

        let record = block_on(sharded.record_at(
            RecordInput::new("reservation-agent", "first valid record"),
            OffsetDateTime::UNIX_EPOCH,
        ))
        .unwrap();
        assert_eq!(record.id, 1, "the rolled-back reservation leaves no gap");
        assert_eq!(high_water.load(Ordering::SeqCst), 1);
    }
}
