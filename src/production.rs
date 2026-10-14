use prometheus::{
    Encoder, HistogramOpts, HistogramVec, IntCounterVec, IntGauge, IntGaugeVec, Opts, Registry,
    TextEncoder,
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    fs,
    future::Future,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const CONFIG_VERSION: u16 = 1;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
type Mallinfo2Fn = unsafe extern "C" fn() -> libc::mallinfo2;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn mallinfo2_fn() -> Option<Mallinfo2Fn> {
    static SYMBOL: std::sync::OnceLock<Option<Mallinfo2Fn>> = std::sync::OnceLock::new();
    *SYMBOL.get_or_init(|| {
        // Resolve at runtime: a direct link would make startup fail on glibc < 2.33.
        let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"mallinfo2".as_ptr()) };
        if symbol.is_null() {
            None
        } else {
            // SAFETY: glibc's mallinfo2 has this C ABI and return type.
            Some(unsafe { std::mem::transmute::<*mut libc::c_void, Mallinfo2Fn>(symbol) })
        }
    })
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DeploymentConfig {
    pub version: u16,
    #[serde(default = "default_listen")]
    pub listen: String,
    #[serde(default = "default_backlog")]
    pub listen_backlog: i32,
    #[serde(default = "default_max_connections")]
    pub max_connections: usize,
    #[serde(default = "default_max_in_flight")]
    pub max_in_flight_requests: usize,
    #[serde(default)]
    pub rate_limit: RateLimitConfig,
    #[serde(default)]
    pub memory: MemoryDeploymentConfig,
    #[serde(default)]
    pub shutdown: ShutdownConfig,
    #[serde(default)]
    pub tracing_filter: Option<String>,
    #[serde(default)]
    pub native_memory_dir: Option<PathBuf>,
    #[serde(default)]
    pub shard_count: Option<usize>,
    #[serde(default = "default_queue_capacity")]
    pub shard_queue_capacity: usize,
    /// Legacy config key kept loadable for compatibility; HTTP admission now
    /// uses the TCP peer address, because this value is not an authenticated
    /// caller identity.
    #[serde(default)]
    pub local_agent_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RateLimitConfig {
    /// Per-agent burst, keyed by authenticated principal plus agent ID when a
    /// trusted principal is available, otherwise by the client agent ID.
    #[serde(default = "default_rate_capacity")]
    pub burst: u64,
    #[serde(default = "default_rate_per_second")]
    pub tokens_per_second: f64,
    #[serde(default = "default_max_agents")]
    pub max_agents: usize,
    #[serde(default = "default_agent_idle_seconds")]
    pub idle_ttl_seconds: u64,
    /// Process-wide ceiling shared by all peer IPs and agent IDs.
    #[serde(default = "default_global_rate_capacity")]
    pub global_burst: u64,
    /// Refill rate for the process-wide ceiling, in requests per second.
    #[serde(default = "default_global_rate_per_second")]
    pub global_tokens_per_second: f64,
    /// High per-peer burst ceiling. This is deliberately independent of the
    /// client-selected agent namespace so rotating agent IDs cannot bypass it.
    #[serde(default = "default_peer_rate_capacity")]
    pub peer_burst: u64,
    /// Refill rate for one TCP peer IP.
    #[serde(default = "default_peer_rate_per_second")]
    pub peer_tokens_per_second: f64,
    /// Maximum peer-IP buckets retained at once. Idle entries also expire.
    #[serde(default = "default_max_peers")]
    pub max_peers: usize,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            burst: default_rate_capacity(),
            tokens_per_second: default_rate_per_second(),
            max_agents: default_max_agents(),
            idle_ttl_seconds: default_agent_idle_seconds(),
            global_burst: default_global_rate_capacity(),
            global_tokens_per_second: default_global_rate_per_second(),
            peer_burst: default_peer_rate_capacity(),
            peer_tokens_per_second: default_peer_rate_per_second(),
            max_peers: default_max_peers(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ShutdownConfig {
    #[serde(default = "default_shutdown_seconds")]
    pub grace_seconds: u64,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MemoryDeploymentConfig {
    #[serde(default = "default_max_agents")]
    pub max_agents: usize,
    #[serde(default = "default_max_total_records")]
    pub max_total_records: usize,
    #[serde(default = "default_max_total_bytes")]
    pub max_total_bytes: usize,
    #[serde(default = "default_max_records")]
    pub max_records_per_agent: usize,
    #[serde(default = "default_max_cache_entries")]
    pub max_cache_entries: usize,
    #[serde(default = "default_max_vector_dimensions")]
    pub max_vector_dimensions: usize,
    #[serde(default = "default_max_retrieve_limit")]
    pub max_retrieve_limit: usize,
    #[serde(default = "default_hot_record_entries")]
    pub hot_record_entries: u64,
    #[serde(default = "default_hot_tool_entries")]
    pub hot_tool_entries: u64,
    #[serde(default = "default_hot_ttl_seconds")]
    pub hot_ttl_seconds: u64,
}

impl Default for MemoryDeploymentConfig {
    fn default() -> Self {
        Self {
            max_agents: default_max_agents(),
            max_total_records: default_max_total_records(),
            max_total_bytes: default_max_total_bytes(),
            max_records_per_agent: default_max_records(),
            max_cache_entries: default_max_cache_entries(),
            max_vector_dimensions: default_max_vector_dimensions(),
            max_retrieve_limit: default_max_retrieve_limit(),
            hot_record_entries: default_hot_record_entries(),
            hot_tool_entries: default_hot_tool_entries(),
            hot_ttl_seconds: default_hot_ttl_seconds(),
        }
    }
}

impl Default for ShutdownConfig {
    fn default() -> Self {
        Self {
            grace_seconds: default_shutdown_seconds(),
        }
    }
}

fn default_listen() -> String {
    "127.0.0.1:3000".into()
}
fn default_backlog() -> i32 {
    512
}
fn default_max_connections() -> usize {
    1024
}
fn default_max_in_flight() -> usize {
    512
}
fn default_rate_capacity() -> u64 {
    100
}
fn default_rate_per_second() -> f64 {
    50.0
}
fn default_max_agents() -> usize {
    10_000
}
fn default_agent_idle_seconds() -> u64 {
    300
}
fn default_global_rate_capacity() -> u64 {
    1_000
}
fn default_global_rate_per_second() -> f64 {
    500.0
}
fn default_peer_rate_capacity() -> u64 {
    10_000
}
fn default_peer_rate_per_second() -> f64 {
    1_000.0
}
fn default_max_peers() -> usize {
    10_000
}
fn default_shutdown_seconds() -> u64 {
    30
}
fn default_queue_capacity() -> usize {
    1024
}
fn default_max_records() -> usize {
    10_000
}
fn default_max_total_records() -> usize {
    sqring_shard::DEFAULT_SERVER_MAX_TOTAL_RECORDS
}
fn default_max_total_bytes() -> usize {
    1024 * 1024 * 1024
}
fn default_max_cache_entries() -> usize {
    10_000
}
fn default_max_vector_dimensions() -> usize {
    4_096
}
fn default_max_retrieve_limit() -> usize {
    1_000
}
fn default_hot_record_entries() -> u64 {
    1_024
}
fn default_hot_tool_entries() -> u64 {
    1_024
}
fn default_hot_ttl_seconds() -> u64 {
    300
}

impl DeploymentConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|error| format!("failed to read config: {error}"))?;
        let config: Self = serde_json::from_slice(&bytes)
            .map_err(|error| format!("invalid deployment config: {error}"))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != CONFIG_VERSION {
            return Err(format!(
                "unsupported deployment config version {}; expected {CONFIG_VERSION}",
                self.version
            ));
        }
        if self.listen_backlog <= 0 {
            return Err("listen_backlog must be positive".into());
        }
        NonZeroUsize::new(self.max_connections)
            .ok_or_else(|| "max_connections must be positive".to_string())?;
        NonZeroUsize::new(self.max_in_flight_requests)
            .ok_or_else(|| "max_in_flight_requests must be positive".to_string())?;
        NonZeroUsize::new(self.shard_queue_capacity)
            .ok_or_else(|| "shard_queue_capacity must be positive".to_string())?;
        NonZeroUsize::new(self.rate_limit.max_agents)
            .ok_or_else(|| "rate_limit.max_agents must be positive".to_string())?;
        if self.rate_limit.burst == 0 {
            return Err("rate_limit.burst must be positive".into());
        }
        if !self.rate_limit.tokens_per_second.is_finite()
            || self.rate_limit.tokens_per_second <= 0.0
        {
            return Err("rate_limit.tokens_per_second must be finite and positive".into());
        }
        if self.rate_limit.idle_ttl_seconds == 0 {
            return Err("rate_limit.idle_ttl_seconds must be positive".into());
        }
        if self.rate_limit.global_burst == 0 {
            return Err("rate_limit.global_burst must be positive".into());
        }
        if !self.rate_limit.global_tokens_per_second.is_finite()
            || self.rate_limit.global_tokens_per_second <= 0.0
        {
            return Err("rate_limit.global_tokens_per_second must be finite and positive".into());
        }
        NonZeroUsize::new(self.rate_limit.max_peers)
            .ok_or_else(|| "rate_limit.max_peers must be positive".to_string())?;
        if self.rate_limit.peer_burst == 0 {
            return Err("rate_limit.peer_burst must be positive".into());
        }
        if !self.rate_limit.peer_tokens_per_second.is_finite()
            || self.rate_limit.peer_tokens_per_second <= 0.0
        {
            return Err("rate_limit.peer_tokens_per_second must be finite and positive".into());
        }
        if self.shutdown.grace_seconds == 0 {
            return Err("shutdown.grace_seconds must be positive".into());
        }
        if self.shard_count == Some(0) {
            return Err("shard_count must be positive when present".into());
        }
        let shard_count = self.shard_count.unwrap_or(1);
        if self.memory.max_agents < shard_count
            || self.memory.max_total_records < shard_count
            || self.memory.max_total_bytes < shard_count
        {
            return Err(
                "memory.max_agents, memory.max_total_records, and memory.max_total_bytes must each provide a positive budget per shard".into(),
            );
        }
        if self
            .local_agent_id
            .as_ref()
            .is_some_and(|agent| agent.is_empty() || agent.len() > 256)
        {
            return Err("local_agent_id must contain 1..=256 bytes".into());
        }
        if [
            self.memory.max_agents,
            self.memory.max_total_records,
            self.memory.max_total_bytes,
            self.memory.max_records_per_agent,
            self.memory.max_cache_entries,
            self.memory.max_vector_dimensions,
            self.memory.max_retrieve_limit,
        ]
        .contains(&0)
            || self.memory.hot_record_entries == 0
            || self.memory.hot_tool_entries == 0
            || self.memory.hot_ttl_seconds == 0
        {
            return Err("all memory capacities and TTLs must be positive".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RateLimitDecision {
    pub allowed: bool,
    pub retry_after: Duration,
}

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    last_seen: Duration,
}

#[derive(Debug)]
pub struct AgentRateLimiter {
    config: RateLimitConfig,
    agent_buckets: Mutex<HashMap<String, Bucket>>,
    peer_buckets: Mutex<HashMap<String, Bucket>>,
    global_bucket: Mutex<Bucket>,
}

impl AgentRateLimiter {
    pub fn new(config: RateLimitConfig) -> Self {
        Self {
            global_bucket: Mutex::new(Bucket {
                tokens: config.global_burst as f64,
                last_seen: Duration::ZERO,
            }),
            config,
            agent_buckets: Mutex::new(HashMap::new()),
            peer_buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Checks the global, peer-IP, and per-agent budgets as one atomic
    /// admission decision. `authenticated_principal` must only be supplied by
    /// a future/outer authentication layer that has validated the credential;
    /// an arbitrary bearer header is never trusted here.
    pub fn check_request_at(
        &self,
        peer_identity: &str,
        agent_id: &str,
        authenticated_principal: Option<&str>,
        now: Duration,
    ) -> RateLimitDecision {
        let mut global = self
            .global_bucket
            .lock()
            .expect("global rate-limit mutex poisoned");
        let mut peers = self
            .peer_buckets
            .lock()
            .expect("peer rate-limit mutex poisoned");
        let mut agents = self
            .agent_buckets
            .lock()
            .expect("agent rate-limit mutex poisoned");
        let idle_ttl = Duration::from_secs(self.config.idle_ttl_seconds);
        peers.retain(|_, bucket| now.saturating_sub(bucket.last_seen) < idle_ttl);
        agents.retain(|_, bucket| now.saturating_sub(bucket.last_seen) < idle_ttl);
        evict_oldest_if_full(&mut peers, peer_identity, self.config.max_peers);

        let agent_key = match authenticated_principal {
            Some(principal) => format!("principal:{principal}\u{1f}agent:{agent_id}"),
            None => format!("agent:{agent_id}"),
        };
        evict_oldest_if_full(&mut agents, &agent_key, self.config.max_agents);
        let peer = peers.entry(peer_identity.to_owned()).or_insert(Bucket {
            tokens: self.config.peer_burst as f64,
            last_seen: now,
        });
        let agent = agents.entry(agent_key).or_insert(Bucket {
            tokens: self.config.burst as f64,
            last_seen: now,
        });
        refill_bucket(
            peer,
            now,
            self.config.peer_tokens_per_second,
            self.config.peer_burst as f64,
        );
        refill_bucket(
            agent,
            now,
            self.config.tokens_per_second,
            self.config.burst as f64,
        );
        refill_bucket(
            &mut global,
            now,
            self.config.global_tokens_per_second,
            self.config.global_burst as f64,
        );
        peer.last_seen = now;
        agent.last_seen = now;
        global.last_seen = now;
        if peer.tokens >= 1.0 && agent.tokens >= 1.0 && global.tokens >= 1.0 {
            peer.tokens -= 1.0;
            agent.tokens -= 1.0;
            global.tokens -= 1.0;
            RateLimitDecision {
                allowed: true,
                retry_after: Duration::ZERO,
            }
        } else {
            let peer_wait = if peer.tokens < 1.0 {
                (1.0 - peer.tokens) / self.config.peer_tokens_per_second
            } else {
                0.0
            };
            let agent_wait = if agent.tokens < 1.0 {
                (1.0 - agent.tokens) / self.config.tokens_per_second
            } else {
                0.0
            };
            let global_wait = if global.tokens < 1.0 {
                (1.0 - global.tokens) / self.config.global_tokens_per_second
            } else {
                0.0
            };
            RateLimitDecision {
                allowed: false,
                retry_after: Duration::from_secs_f64(peer_wait.max(agent_wait).max(global_wait)),
            }
        }
    }

    /// Compatibility helper for deterministic unit tests.
    #[cfg(test)]
    pub fn check_at(&self, identity: &str, now: Duration) -> RateLimitDecision {
        self.check_request_at(identity, identity, None, now)
    }

    #[cfg(test)]
    fn tracked_agents(&self) -> usize {
        self.agent_buckets
            .lock()
            .expect("rate-limit mutex poisoned")
            .len()
    }

    #[cfg(test)]
    fn tracked_peers(&self) -> usize {
        self.peer_buckets
            .lock()
            .expect("peer rate-limit mutex poisoned")
            .len()
    }
}

fn evict_oldest_if_full(buckets: &mut HashMap<String, Bucket>, key: &str, max_entries: usize) {
    if buckets.contains_key(key) || buckets.len() < max_entries {
        return;
    }
    if let Some(oldest) = buckets
        .iter()
        .min_by_key(|(_, bucket)| bucket.last_seen)
        .map(|(key, _)| key.clone())
    {
        buckets.remove(&oldest);
    }
}

fn refill_bucket(bucket: &mut Bucket, now: Duration, rate: f64, capacity: f64) {
    let elapsed = now.saturating_sub(bucket.last_seen).as_secs_f64();
    bucket.tokens = (bucket.tokens + elapsed * rate).min(capacity);
}

#[derive(Clone)]
pub struct AppMetrics {
    registry: Registry,
    pub connections: IntGauge,
    pub in_flight: IntGauge,
    pub connection_events: IntCounterVec,
    pub rate_limit_events: IntCounterVec,
    pub memory_byte_capacity_rejections: IntGauge,
    pub shard_ready: IntGaugeVec,
    pub shard_queue_depth: IntGaugeVec,
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    pub allocator_in_use_bytes: IntGauge,
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    pub allocator_reserved_bytes: IntGauge,
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    allocator_available: bool,
    pub shard_processed: IntGaugeVec,
    pub shard_generation: IntGaugeVec,
    pub shard_restarts: IntGaugeVec,
    pub request_latency: HistogramVec,
    pub upstream_latency: HistogramVec,
    pub runtime_ops: IntGaugeVec,
    pub shutdown_events: IntCounterVec,
}

impl AppMetrics {
    pub fn new() -> Result<Self, prometheus::Error> {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            Self::new_with_allocator_support(mallinfo2_fn().is_some())
        }
        #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
        {
            Self::new_with_allocator_support()
        }
    }

    fn new_with_allocator_support(
        #[cfg(all(target_os = "linux", target_env = "gnu"))] allocator_available: bool,
    ) -> Result<Self, prometheus::Error> {
        let registry = Registry::new();
        let connections = IntGauge::new("sqring_connections", "Live accepted connections")?;
        let in_flight = IntGauge::new("sqring_in_flight_requests", "Requests in dispatch")?;
        let connection_events = IntCounterVec::new(
            Opts::new("sqring_connection_events", "Connection admission outcomes"),
            &["outcome"],
        )?;
        let rate_limit_events = IntCounterVec::new(
            Opts::new("sqring_rate_limit_events", "Per-agent limiter outcomes"),
            &["outcome"],
        )?;
        let memory_byte_capacity_rejections = IntGauge::new(
            "sqring_memory_byte_capacity_rejections_total",
            "Native memory writes rejected by the accounted byte budget",
        )?;
        let shard_ready = IntGaugeVec::new(
            Opts::new("sqring_shard_ready", "Shard readiness"),
            &["shard"],
        )?;
        let shard_queue_depth = IntGaugeVec::new(
            Opts::new(
                "sqring_shard_queue_depth",
                "Commands waiting in a shard queue",
            ),
            &["shard"],
        )?;
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        let allocator_in_use_bytes = IntGauge::new(
            "sqring_allocator_in_use_bytes",
            "glibc mallinfo2 in-use bytes; excludes non-glibc allocations",
        )?;
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        let allocator_reserved_bytes = IntGauge::new(
            "sqring_allocator_reserved_bytes",
            "glibc mallinfo2 arena plus mapped-heap bytes; not process RSS",
        )?;
        let shard_processed = IntGaugeVec::new(
            Opts::new("sqring_shard_processed", "Commands processed by a shard"),
            &["shard"],
        )?;
        let shard_generation = IntGaugeVec::new(
            Opts::new("sqring_shard_generation", "Current shard generation"),
            &["shard"],
        )?;
        let shard_restarts = IntGaugeVec::new(
            Opts::new("sqring_shard_restarts", "Shard restart count"),
            &["shard"],
        )?;
        let latency_buckets = vec![
            0.0001, 0.00025, 0.0005, 0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0,
            2.5, 5.0, 10.0,
        ];
        let request_latency = HistogramVec::new(
            HistogramOpts::new(
                "sqring_request_latency_seconds",
                "End-to-end request latency",
            )
            .buckets(latency_buckets.clone()),
            &["transport", "method"],
        )?;
        let upstream_latency = HistogramVec::new(
            HistogramOpts::new(
                "sqring_upstream_latency_seconds",
                "Gateway upstream latency",
            )
            .buckets(latency_buckets.clone()),
            &["transport"],
        )?;
        // Instantiate the closed transport label set without recording a
        // fabricated observation, so an idle process still exposes the
        // complete metric contract.
        let _ = upstream_latency.with_label_values(&["stdio"]);
        let _ = upstream_latency.with_label_values(&["http"]);
        let persistence = sqring_persist::persistence_metrics();
        let wal_latency = persistence.wal_write_latency.clone();
        let snapshot_duration = persistence.snapshot_duration.clone();
        let runtime_ops = IntGaugeVec::new(
            Opts::new("sqring_runtime_operations", "Runtime operation submissions"),
            &["driver", "outcome"],
        )?;
        let shutdown_events = IntCounterVec::new(
            Opts::new("sqring_shutdown_events", "Graceful shutdown outcomes"),
            &["outcome"],
        )?;

        registry.register(Box::new(connections.clone()))?;
        registry.register(Box::new(in_flight.clone()))?;
        registry.register(Box::new(connection_events.clone()))?;
        registry.register(Box::new(rate_limit_events.clone()))?;
        registry.register(Box::new(memory_byte_capacity_rejections.clone()))?;
        registry.register(Box::new(shard_ready.clone()))?;
        registry.register(Box::new(shard_queue_depth.clone()))?;
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if allocator_available {
            registry.register(Box::new(allocator_in_use_bytes.clone()))?;
            registry.register(Box::new(allocator_reserved_bytes.clone()))?;
        }
        registry.register(Box::new(shard_processed.clone()))?;
        registry.register(Box::new(shard_generation.clone()))?;
        registry.register(Box::new(shard_restarts.clone()))?;
        registry.register(Box::new(request_latency.clone()))?;
        registry.register(Box::new(upstream_latency.clone()))?;
        registry.register(Box::new(wal_latency.clone()))?;
        registry.register(Box::new(snapshot_duration.clone()))?;
        registry.register(Box::new(runtime_ops.clone()))?;
        registry.register(Box::new(shutdown_events.clone()))?;
        Ok(Self {
            registry,
            connections,
            in_flight,
            connection_events,
            rate_limit_events,
            memory_byte_capacity_rejections,
            shard_ready,
            shard_queue_depth,
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            allocator_in_use_bytes,
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            allocator_reserved_bytes,
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            allocator_available,
            shard_processed,
            shard_generation,
            shard_restarts,
            request_latency,
            upstream_latency,
            runtime_ops,
            shutdown_events,
        })
    }

    pub fn encode(&self) -> Result<String, prometheus::Error> {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if self.allocator_available {
            let measure = mallinfo2_fn().expect("registered allocator symbol remains available");
            // SAFETY: glibc returns process allocator counters by value.
            let info = unsafe { measure() };
            self.allocator_in_use_bytes
                .set(info.uordblks.min(i64::MAX as usize) as i64);
            self.allocator_reserved_bytes.set(
                info.arena
                    .saturating_add(info.hblkhd)
                    .min(i64::MAX as usize) as i64,
            );
        }
        self.memory_byte_capacity_rejections
            .set(sqring_memory::byte_capacity_rejections_total().min(i64::MAX as u64) as i64);
        let operations = monoio::utils::runtime_operation_stats();
        self.runtime_ops
            .with_label_values(&["io_uring", "accepted"])
            .set(operations.io_uring.min(i64::MAX as u64) as i64);
        self.runtime_ops
            .with_label_values(&["legacy", "attempted"])
            .set(operations.legacy.min(i64::MAX as u64) as i64);
        let families = self.registry.gather();
        let mut bytes = Vec::new();
        TextEncoder::new().encode(&families, &mut bytes)?;
        Ok(String::from_utf8(bytes).expect("Prometheus text is UTF-8"))
    }
}

#[derive(Clone)]
pub struct AdmissionController {
    inner: Arc<AdmissionInner>,
}

#[derive(Clone)]
pub struct HttpControl {
    pub metrics: AppMetrics,
    pub admission: AdmissionController,
    started: Instant,
    readiness: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl HttpControl {
    pub fn new(
        metrics: AppMetrics,
        admission: AdmissionController,
        readiness: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        Self {
            metrics,
            admission,
            started: Instant::now(),
            readiness,
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn ready(&self) -> bool {
        (self.readiness)()
    }
}

struct AdmissionInner {
    max_connections: usize,
    max_in_flight: usize,
    connections: Mutex<usize>,
    in_flight: Mutex<usize>,
    limiter: AgentRateLimiter,
    metrics: AppMetrics,
}

pub struct ConnectionPermit(Arc<AdmissionInner>);
pub struct RequestPermit(Arc<AdmissionInner>);

impl AdmissionController {
    pub fn new(config: &DeploymentConfig, metrics: AppMetrics) -> Self {
        Self {
            inner: Arc::new(AdmissionInner {
                max_connections: config.max_connections,
                max_in_flight: config.max_in_flight_requests,
                connections: Mutex::new(0),
                in_flight: Mutex::new(0),
                limiter: AgentRateLimiter::new(config.rate_limit.clone()),
                metrics,
            }),
        }
    }

    pub fn try_connection(&self) -> Option<ConnectionPermit> {
        let mut current = self
            .inner
            .connections
            .lock()
            .expect("connection mutex poisoned");
        if *current == self.inner.max_connections {
            self.inner
                .metrics
                .connection_events
                .with_label_values(&["rejected"])
                .inc();
            return None;
        }
        *current += 1;
        self.inner.metrics.connections.set(*current as i64);
        self.inner
            .metrics
            .connection_events
            .with_label_values(&["accepted"])
            .inc();
        Some(ConnectionPermit(self.inner.clone()))
    }

    pub fn try_request(&self) -> Option<RequestPermit> {
        let mut current = self.inner.in_flight.lock().expect("request mutex poisoned");
        if *current == self.inner.max_in_flight {
            return None;
        }
        *current += 1;
        self.inner.metrics.in_flight.set(*current as i64);
        Some(RequestPermit(self.inner.clone()))
    }

    /// Runs one operation while holding the same request permit used by the
    /// production HTTP dispatcher. The guard remains alive across every
    /// `.await` and drops for both ordinary and typed-error results.
    pub async fn run_admitted<T>(&self, operation: impl Future<Output = T>) -> Option<T> {
        let _permit = self.try_request()?;
        Some(operation.await)
    }

    pub fn rate_limit_request_at(
        &self,
        peer_ip: &str,
        agent_id: &str,
        authenticated_principal: Option<&str>,
        now: Duration,
    ) -> RateLimitDecision {
        let decision =
            self.inner
                .limiter
                .check_request_at(peer_ip, agent_id, authenticated_principal, now);
        self.inner
            .metrics
            .rate_limit_events
            .with_label_values(&[if decision.allowed {
                "allowed"
            } else {
                "rejected"
            }])
            .inc();
        decision
    }

    pub fn counts(&self) -> (usize, usize) {
        (
            *self
                .inner
                .connections
                .lock()
                .expect("connection mutex poisoned"),
            *self.inner.in_flight.lock().expect("request mutex poisoned"),
        )
    }
}

impl Drop for ConnectionPermit {
    fn drop(&mut self) {
        let mut current = self
            .0
            .connections
            .lock()
            .expect("connection mutex poisoned");
        *current = current.saturating_sub(1);
        self.0.metrics.connections.set(*current as i64);
    }
}

impl Drop for RequestPermit {
    fn drop(&mut self) {
        let mut current = self.0.in_flight.lock().expect("request mutex poisoned");
        *current = current.saturating_sub(1);
        self.0.metrics.in_flight.set(*current as i64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn limiter(burst: u64, rate: f64, agents: usize) -> AgentRateLimiter {
        AgentRateLimiter::new(RateLimitConfig {
            burst,
            tokens_per_second: rate,
            max_agents: agents,
            idle_ttl_seconds: 10,
            global_burst: burst.saturating_mul(agents as u64),
            global_tokens_per_second: rate * agents as f64,
            peer_burst: burst.saturating_mul(agents as u64),
            peer_tokens_per_second: rate * agents as f64,
            max_peers: agents,
        })
    }

    #[test]
    fn limiter_boundary_refill_and_tenant_isolation() {
        let limiter = limiter(2, 2.0, 8);
        assert!(limiter.check_at("a", Duration::ZERO).allowed);
        assert!(limiter.check_at("a", Duration::ZERO).allowed);
        let denied = limiter.check_at("a", Duration::ZERO);
        assert!(!denied.allowed);
        assert_eq!(denied.retry_after, Duration::from_millis(500));
        assert!(limiter.check_at("b", Duration::ZERO).allowed);
        assert!(limiter.check_at("a", Duration::from_millis(500)).allowed);
    }

    #[test]
    fn limiter_agent_cardinality_is_bounded() {
        let limiter = limiter(1, 1.0, 3);
        for index in 0..20 {
            assert!(
                limiter
                    .check_at(&format!("agent-{index}"), Duration::from_secs(index))
                    .allowed
            );
            assert!(limiter.tracked_agents() <= 3);
            assert!(limiter.tracked_peers() <= 3);
        }
    }

    #[test]
    fn same_peer_agents_have_fair_buckets_and_peer_ceiling_still_bounds_rotation() {
        let limiter = AgentRateLimiter::new(RateLimitConfig {
            burst: 2,
            tokens_per_second: 1.0,
            max_agents: 8,
            idle_ttl_seconds: 10,
            global_burst: 100,
            global_tokens_per_second: 100.0,
            peer_burst: 4,
            peer_tokens_per_second: 1.0,
            max_peers: 4,
        });
        for agent in ["codex", "opencode"] {
            for _ in 0..2 {
                assert!(
                    limiter
                        .check_request_at("127.0.0.1", agent, None, Duration::ZERO)
                        .allowed
                );
            }
        }
        assert!(
            !limiter
                .check_request_at("127.0.0.1", "rotated-id", None, Duration::ZERO)
                .allowed
        );
    }

    #[test]
    fn only_a_validated_principal_is_used_to_scope_an_agent_bucket() {
        let limiter = limiter(1, 1.0, 8);
        assert!(
            limiter
                .check_request_at("127.0.0.1", "codex", Some("principal-a"), Duration::ZERO)
                .allowed
        );
        assert!(
            !limiter
                .check_request_at("127.0.0.1", "codex", Some("principal-a"), Duration::ZERO)
                .allowed
        );
        assert!(
            limiter
                .check_request_at("127.0.0.1", "codex", Some("principal-b"), Duration::ZERO)
                .allowed
        );
    }

    #[test]
    fn global_rate_ceiling_is_shared_across_peer_buckets() {
        let limiter = AgentRateLimiter::new(RateLimitConfig {
            burst: 10,
            tokens_per_second: 10.0,
            max_agents: 16,
            idle_ttl_seconds: 10,
            global_burst: 2,
            global_tokens_per_second: 1.0,
            peer_burst: 10,
            peer_tokens_per_second: 10.0,
            max_peers: 16,
        });
        assert!(limiter.check_at("127.0.0.1", Duration::ZERO).allowed);
        assert!(limiter.check_at("127.0.0.2", Duration::ZERO).allowed);
        let denied = limiter.check_at("127.0.0.3", Duration::ZERO);
        assert!(!denied.allowed);
        assert_eq!(denied.retry_after, Duration::from_secs(1));
    }

    proptest! {
        #[test]
        fn token_count_never_allows_more_than_burst_without_elapsed_time(
            burst in 1u64..32,
            attempts in 1usize..128,
        ) {
            let limiter = limiter(burst, 10.0, 4);
            let allowed = (0..attempts)
                .filter(|_| limiter.check_at("agent", Duration::ZERO).allowed)
                .count();
            prop_assert_eq!(allowed, attempts.min(burst as usize));
        }

        #[test]
        fn arbitrary_monotonic_refill_sequences_are_finite_and_bounded(
            mut millis in prop::collection::vec(0_u64..100_000, 1..256),
        ) {
            millis.sort_unstable();
            let limiter = limiter(7, 3.5, 2);
            for millis in millis {
                let decision = limiter.check_at("agent", Duration::from_millis(millis));
                prop_assert!(decision.allowed || decision.retry_after <= Duration::from_secs(1));
            }
            prop_assert!(limiter.tracked_agents() <= 2);
        }
    }

    #[test]
    fn config_rejects_unknown_and_invalid_values() {
        let unknown = br#"{"version":1,"unknown":true}"#;
        assert!(serde_json::from_slice::<DeploymentConfig>(unknown).is_err());
        for unimplemented in [
            br#"{"version":1,"sqpoll":true}"#.as_slice(),
            br#"{"version":1,"multishot_recv":true}"#.as_slice(),
            br#"{"version":1,"zero_copy_send":true}"#.as_slice(),
        ] {
            assert!(
                serde_json::from_slice::<DeploymentConfig>(unimplemented).is_err(),
                "a negatively measured Goal 9 feature must not become selectable"
            );
        }
        let invalid: DeploymentConfig =
            serde_json::from_slice(br#"{"version":1,"max_connections":0}"#).unwrap();
        assert_eq!(
            invalid.validate().unwrap_err(),
            "max_connections must be positive"
        );
    }

    #[test]
    fn config_values_materially_change_admission_behavior() {
        let low: DeploymentConfig = serde_json::from_slice(
            br#"{"version":1,"max_connections":1,"max_in_flight_requests":1}"#,
        )
        .unwrap();
        let high: DeploymentConfig = serde_json::from_slice(
            br#"{"version":1,"max_connections":3,"max_in_flight_requests":3}"#,
        )
        .unwrap();
        low.validate().unwrap();
        high.validate().unwrap();
        let low = AdmissionController::new(&low, AppMetrics::new().unwrap());
        let high = AdmissionController::new(&high, AppMetrics::new().unwrap());
        let _low_first = low.try_connection().unwrap();
        assert!(low.try_connection().is_none());
        let _high_first = high.try_connection().unwrap();
        let _high_second = high.try_connection().unwrap();
        assert!(high.try_connection().is_some());
    }

    #[test]
    fn config_exposes_native_memory_process_budgets() {
        let defaults: DeploymentConfig = serde_json::from_slice(br#"{"version":1}"#).unwrap();
        defaults.validate().unwrap();
        assert_eq!(defaults.memory.max_total_records, 1_000);
        assert_eq!(
            defaults.memory.max_total_records,
            sqring_shard::DEFAULT_SERVER_MAX_TOTAL_RECORDS
        );
        let config: DeploymentConfig = serde_json::from_slice(
            br#"{"version":1,"shard_count":4,"memory":{"max_agents":12,"max_total_records":100}}"#,
        )
        .unwrap();
        config.validate().unwrap();
        assert_eq!(config.memory.max_agents, 12);
        assert_eq!(config.memory.max_total_records, 100);

        let too_small: DeploymentConfig =
            serde_json::from_slice(br#"{"version":1,"shard_count":4,"memory":{"max_agents":3}}"#)
                .unwrap();
        assert!(too_small.validate().is_err());
    }

    #[test]
    fn metrics_encode_required_families() {
        let metrics = AppMetrics::new().unwrap();
        metrics.connections.set(2);
        metrics.shard_ready.with_label_values(&["0"]).set(1);
        metrics.shard_queue_depth.with_label_values(&["0"]).set(2);
        metrics.shard_generation.with_label_values(&["0"]).set(1);
        metrics.shard_restarts.with_label_values(&["0"]).set(0);
        sqring_persist::persistence_metrics()
            .wal_write_latency
            .with_label_values(&["0"])
            .observe(0.001);
        metrics
            .request_latency
            .with_label_values(&["http", "tools/list"])
            .observe(0.001);
        sqring_persist::persistence_metrics()
            .snapshot_duration
            .with_label_values(&["0"])
            .observe(0.001);
        metrics
            .runtime_ops
            .with_label_values(&["legacy", "completed"])
            .set(1);
        let body = metrics.encode().unwrap();
        for name in [
            "sqring_connections",
            "sqring_shard_ready",
            "sqring_shard_queue_depth",
            "sqring_shard_generation",
            "sqring_shard_restarts",
            "sqring_request_latency_seconds",
            "sqring_wal_write_latency_seconds",
            "sqring_snapshot_duration_seconds",
            "sqring_runtime_operations",
        ] {
            assert!(body.contains(name), "missing metric family {name}");
        }
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if mallinfo2_fn().is_some() {
            for name in [
                "sqring_allocator_in_use_bytes",
                "sqring_allocator_reserved_bytes",
            ] {
                assert!(body.contains(name), "missing metric family {name}");
            }
        }
        #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
        for name in [
            "sqring_allocator_in_use_bytes",
            "sqring_allocator_reserved_bytes",
        ] {
            assert!(
                !body.contains(name),
                "unsupported metric must be absent: {name}"
            );
        }
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn missing_mallinfo2_does_not_emit_zero_valued_gauges() {
        let metrics = AppMetrics::new_with_allocator_support(false).unwrap();
        let body = metrics.encode().unwrap();
        assert!(!body.contains("sqring_allocator_in_use_bytes"));
        assert!(!body.contains("sqring_allocator_reserved_bytes"));
    }
}
