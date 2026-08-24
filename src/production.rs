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
    #[serde(default)]
    pub local_agent_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RateLimitConfig {
    #[serde(default = "default_rate_capacity")]
    pub burst: u64,
    #[serde(default = "default_rate_per_second")]
    pub tokens_per_second: f64,
    #[serde(default = "default_max_agents")]
    pub max_agents: usize,
    #[serde(default = "default_agent_idle_seconds")]
    pub idle_ttl_seconds: u64,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            burst: default_rate_capacity(),
            tokens_per_second: default_rate_per_second(),
            max_agents: default_max_agents(),
            idle_ttl_seconds: default_agent_idle_seconds(),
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
fn default_shutdown_seconds() -> u64 {
    30
}
fn default_queue_capacity() -> usize {
    1024
}
fn default_max_records() -> usize {
    10_000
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
        if self.shutdown.grace_seconds == 0 {
            return Err("shutdown.grace_seconds must be positive".into());
        }
        if self.shard_count == Some(0) {
            return Err("shard_count must be positive when present".into());
        }
        if [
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
        if self
            .local_agent_id
            .as_ref()
            .is_some_and(|agent| agent.is_empty() || agent.len() > 256)
        {
            return Err("local_agent_id must contain 1..=256 bytes".into());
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
    buckets: Mutex<HashMap<String, Bucket>>,
}

impl AgentRateLimiter {
    pub fn new(config: RateLimitConfig) -> Self {
        Self {
            config,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn check_at(&self, agent_id: &str, now: Duration) -> RateLimitDecision {
        let mut buckets = self.buckets.lock().expect("rate-limit mutex poisoned");
        let idle_ttl = Duration::from_secs(self.config.idle_ttl_seconds);
        buckets.retain(|_, bucket| now.saturating_sub(bucket.last_seen) < idle_ttl);

        if !buckets.contains_key(agent_id) && buckets.len() == self.config.max_agents {
            if let Some(oldest) = buckets
                .iter()
                .min_by_key(|(_, bucket)| bucket.last_seen)
                .map(|(agent, _)| agent.clone())
            {
                buckets.remove(&oldest);
            }
        }

        let bucket = buckets.entry(agent_id.to_owned()).or_insert(Bucket {
            tokens: self.config.burst as f64,
            last_seen: now,
        });
        let elapsed = now.saturating_sub(bucket.last_seen).as_secs_f64();
        bucket.tokens =
            (bucket.tokens + elapsed * self.config.tokens_per_second).min(self.config.burst as f64);
        bucket.last_seen = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            RateLimitDecision {
                allowed: true,
                retry_after: Duration::ZERO,
            }
        } else {
            RateLimitDecision {
                allowed: false,
                retry_after: Duration::from_secs_f64(
                    (1.0 - bucket.tokens) / self.config.tokens_per_second,
                ),
            }
        }
    }

    #[cfg(test)]
    fn tracked_agents(&self) -> usize {
        self.buckets
            .lock()
            .expect("rate-limit mutex poisoned")
            .len()
    }
}

#[derive(Clone)]
pub struct AppMetrics {
    registry: Registry,
    pub connections: IntGauge,
    pub in_flight: IntGauge,
    pub connection_events: IntCounterVec,
    pub rate_limit_events: IntCounterVec,
    pub shard_ready: IntGaugeVec,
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
        let shard_ready = IntGaugeVec::new(
            Opts::new("sqring_shard_ready", "Shard readiness"),
            &["shard"],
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
        registry.register(Box::new(shard_ready.clone()))?;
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
            shard_ready,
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
    pub default_agent_id: String,
    started: Instant,
    readiness: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl HttpControl {
    pub fn new(
        metrics: AppMetrics,
        admission: AdmissionController,
        default_agent_id: String,
        readiness: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        Self {
            metrics,
            admission,
            default_agent_id,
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

    pub fn rate_limit_at(&self, agent_id: &str, now: Duration) -> RateLimitDecision {
        let decision = self.inner.limiter.check_at(agent_id, now);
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
        }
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
    fn metrics_encode_required_families() {
        let metrics = AppMetrics::new().unwrap();
        metrics.connections.set(2);
        metrics.shard_ready.with_label_values(&["0"]).set(1);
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
            "sqring_shard_generation",
            "sqring_shard_restarts",
            "sqring_request_latency_seconds",
            "sqring_wal_write_latency_seconds",
            "sqring_snapshot_duration_seconds",
            "sqring_runtime_operations",
        ] {
            assert!(body.contains(name), "missing metric family {name}");
        }
    }
}
