use futures_lite::future::block_on;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqring_bench::{summarize, LatencySummary};
use sqring_gateway::{AuditEntry, AuditSink, CachePolicy, Gateway, RequestContext, StdioUpstream};
use sqring_memory::{CacheLookup, HotTierConfig, MemoryStoreConfig, RecordInput, ToolCallCacheKey};
use sqring_shard::{ShardConfig, ShardedMemory};
use std::{
    collections::{BTreeMap, HashMap},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

const RUNS: usize = 3;
const WARMUP: usize = 1_000;
const SAMPLES: usize = 10_000;
const VECTOR_DIMENSIONS: usize = 1_536;
const RETRIEVAL_RECORDS: usize = 5_000;
const RETRIEVAL_K: usize = 10;
const BRUTE_FORCE_AGENTS: usize = 64;
const ANN_ACTIVATION_RECORDS: usize = 1_001;
const UPSTREAM_DURATION_SECONDS: f64 = 0.2;
const EVERYTHING_VERSION: &str = "2026.7.4";
const _: () = assert!(SAMPLES >= 10_000);
const _: () = assert!((SAMPLES + WARMUP).div_ceil(BRUTE_FORCE_AGENTS) < ANN_ACTIVATION_RECORDS);

type BoxError = Box<dyn std::error::Error>;

#[derive(Debug, Serialize)]
struct Artifact {
    schema_version: u32,
    execution_scope: Selection,
    status: &'static str,
    completed_rows: usize,
    expected_rows: usize,
    commit: String,
    harness_sha256: String,
    started_at: String,
    host: Host,
    protocol: Protocol,
    rows: Vec<BenchmarkRun>,
    variance: Vec<VarianceAssessment>,
}

#[derive(Debug, Serialize)]
struct Host {
    operating_system: String,
    architecture: String,
    kernel: String,
    cpu_model: String,
    logical_cpus: usize,
    rustc: String,
    runtime_capability: String,
}

#[derive(Debug, Serialize)]
struct Protocol {
    runs: usize,
    warmup_operations_per_run: usize,
    measured_operations_per_run: usize,
    percentile_definition: &'static str,
    vector_dimensions: usize,
    semantic_records: usize,
    semantic_k: usize,
    gateway_upstream: &'static str,
    gateway_miss_duration_seconds: f64,
    variance_threshold_percent: f64,
}

#[derive(Debug, Clone, Serialize)]
struct BenchmarkRun {
    operation: &'static str,
    implementation: &'static str,
    run: usize,
    summary: LatencySummary,
}

#[derive(Debug, Serialize)]
struct VarianceAssessment {
    operation: &'static str,
    runs: usize,
    maximum_relative_spread_percent: f64,
    high_variance: bool,
}

#[derive(Debug)]
struct NullAuditSink;

#[derive(Debug, Default, Serialize)]
struct Selection {
    operation: Option<String>,
    trial: Option<usize>,
    skip_gateway: bool,
}

impl Selection {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, BoxError> {
        let mut selection = Self::default();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--skip-gateway" if !selection.skip_gateway => selection.skip_gateway = true,
                "--operation" if selection.operation.is_none() => {
                    let operation = args.next().ok_or("missing operation")?;
                    if ![
                        "plain",
                        "exact-write",
                        "ann-write",
                        "retrieve",
                        "cache-hit",
                        "gateway-miss",
                    ]
                    .contains(&operation.as_str())
                    {
                        return Err("unknown operation".into());
                    }
                    selection.operation = Some(operation);
                }
                "--trial" if selection.trial.is_none() => {
                    let trial: usize = args.next().ok_or("missing trial")?.parse()?;
                    if !(1..=RUNS).contains(&trial) {
                        return Err("trial must be 1, 2, or 3".into());
                    }
                    selection.trial = Some(trial);
                }
                _ => return Err("unexpected or repeated option".into()),
            }
        }
        if selection.trial.is_some() && selection.operation.is_none() {
            return Err("--trial requires --operation".into());
        }
        if selection.skip_gateway && selection.operation.is_some() {
            return Err("--skip-gateway cannot be combined with --operation".into());
        }
        Ok(selection)
    }

    fn includes(&self, operation: &str) -> bool {
        self.operation
            .as_deref()
            .is_none_or(|selected| selected == operation)
            && !(self.skip_gateway && operation == "gateway-miss")
    }

    fn trials(&self) -> std::ops::RangeInclusive<usize> {
        self.trial.map_or(1..=RUNS, |trial| trial..=trial)
    }

    fn expected_rows(&self) -> usize {
        let operations = if self.operation.is_some() {
            1
        } else if self.skip_gateway {
            5
        } else {
            6
        };
        operations * self.trials().count()
    }
}

impl AuditSink for NullAuditSink {
    fn record(&self, _entry: &AuditEntry) -> Result<(), String> {
        Ok(())
    }
}

fn main() -> Result<(), BoxError> {
    let mut arguments = std::env::args().skip(1);
    let output = PathBuf::from(arguments.next().ok_or(
        "usage: native-memory-benchmark OUTPUT [--operation NAME [--trial 1|2|3] | --skip-gateway]",
    )?);
    let selection = Selection::parse(arguments)?;

    let started_at =
        time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339)?;
    let commit = command_output("git", &["rev-parse", "HEAD"]);
    let harness_sha256 = format!(
        "{:x}",
        Sha256::digest(include_bytes!("native-memory-benchmark.rs"))
    );
    let mut rows = Vec::new();
    write_checkpoint(
        &output,
        &started_at,
        &commit,
        &harness_sha256,
        &rows,
        &selection,
        false,
    )?;
    type Benchmark = fn(usize) -> Result<BenchmarkRun, BoxError>;
    let operations: [(&str, Benchmark); 6] = [
        ("plain", plain_persistent_record),
        ("exact-write", brute_force_persistent_record),
        ("ann-write", ann_persistent_record),
        ("retrieve", ann_retrieve),
        ("cache-hit", hot_cache_hit),
        ("gateway-miss", gateway_cache_miss),
    ];
    for (name, benchmark) in operations {
        if !selection.includes(name) {
            continue;
        }
        for run in selection.trials() {
            eprintln!("starting {name} trial {run}: fixture and warmup precede measurement");
            rows.push(benchmark(run)?);
            write_checkpoint(
                &output,
                &started_at,
                &commit,
                &harness_sha256,
                &rows,
                &selection,
                false,
            )?;
        }
    }
    write_checkpoint(
        &output,
        &started_at,
        &commit,
        &harness_sha256,
        &rows,
        &selection,
        true,
    )?;
    println!("{}", std::fs::read_to_string(&output)?);
    Ok(())
}

fn write_checkpoint(
    output: &Path,
    started_at: &str,
    commit: &str,
    harness_sha256: &str,
    rows: &[BenchmarkRun],
    selection: &Selection,
    complete: bool,
) -> Result<(), BoxError> {
    let expected_rows = selection.expected_rows();
    if complete && rows.len() != expected_rows {
        return Err("selected execution has missing rows".into());
    }
    let variance = assess_variance(rows, complete && selection.trial.is_none())?;
    let artifact = Artifact {
        schema_version: 2,
        execution_scope: Selection {
            operation: selection.operation.clone(),
            trial: selection.trial,
            skip_gateway: selection.skip_gateway,
        },
        status: if complete { "complete" } else { "in_progress" },
        completed_rows: rows.len(),
        expected_rows,
        commit: commit.to_owned(),
        harness_sha256: harness_sha256.to_owned(),
        started_at: started_at.to_owned(),
        host: host(),
        protocol: Protocol {
            runs: RUNS,
            warmup_operations_per_run: WARMUP,
            measured_operations_per_run: SAMPLES,
            percentile_definition: "nearest-rank over integer nanoseconds",
            vector_dimensions: VECTOR_DIMENSIONS,
            semantic_records: RETRIEVAL_RECORDS,
            semantic_k: RETRIEVAL_K,
            gateway_upstream: "@modelcontextprotocol/server-everything 2026.7.4 over stdio",
            gateway_miss_duration_seconds: UPSTREAM_DURATION_SECONDS,
            variance_threshold_percent: 10.0,
        },
        rows: rows.to_vec(),
        variance,
    };
    let encoded = serde_json::to_vec_pretty(&artifact)?;
    let temporary = output.with_extension("json.tmp");
    std::fs::write(&temporary, encoded)?;
    std::fs::rename(temporary, output)?;
    if let Some(row) = rows.last() {
        eprintln!(
            "completed row {}/{}: {} run {}",
            rows.len(),
            expected_rows,
            row.operation,
            row.run
        );
    }
    Ok(())
}

fn assess_variance(
    rows: &[BenchmarkRun],
    require_complete: bool,
) -> Result<Vec<VarianceAssessment>, BoxError> {
    let mut grouped = BTreeMap::<&'static str, Vec<&LatencySummary>>::new();
    for row in rows {
        grouped.entry(row.operation).or_default().push(&row.summary);
    }
    grouped
        .into_iter()
        .map(|(operation, summaries)| {
            if require_complete && summaries.len() != RUNS {
                return Err(
                    format!("{operation} has {} runs instead of {RUNS}", summaries.len()).into(),
                );
            }
            if summaries.len() != RUNS {
                return Ok(None);
            }
            let metrics = [
                summaries
                    .iter()
                    .map(|summary| summary.p50_ns as f64)
                    .collect(),
                summaries
                    .iter()
                    .map(|summary| summary.p99_ns as f64)
                    .collect(),
                summaries
                    .iter()
                    .map(|summary| summary.p99_9_ns as f64)
                    .collect(),
                summaries
                    .iter()
                    .map(|summary| summary.operations_per_second)
                    .collect(),
            ];
            let maximum_relative_spread_percent = metrics
                .iter()
                .map(|values: &Vec<f64>| relative_spread_percent(values))
                .fold(0.0_f64, f64::max);
            Ok(Some(VarianceAssessment {
                operation,
                runs: summaries.len(),
                maximum_relative_spread_percent,
                high_variance: maximum_relative_spread_percent > 10.0,
            }))
        })
        .filter_map(|result| match result {
            Ok(Some(assessment)) => Some(Ok(assessment)),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        })
        .collect()
}

fn relative_spread_percent(values: &[f64]) -> f64 {
    let minimum = values.iter().copied().fold(f64::INFINITY, f64::min);
    let maximum = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if minimum == 0.0 {
        if maximum == 0.0 {
            0.0
        } else {
            f64::INFINITY
        }
    } else {
        (maximum - minimum) / minimum * 100.0
    }
}

fn plain_persistent_record(run: usize) -> Result<BenchmarkRun, BoxError> {
    let directory = tempfile::tempdir()?;
    let memory = persistent_memory(directory.path(), SAMPLES + WARMUP + 1)?;
    measure(
        "memory_record plain through shard + WAL/fdatasync",
        "sqring-shard + sqring-persist",
        run,
        |index| {
            block_on(memory.record(RecordInput::new(
                format!("plain-agent-{index:05}"),
                "native benchmark episodic payload",
            )))?;
            Ok(())
        },
    )
}

fn brute_force_persistent_record(run: usize) -> Result<BenchmarkRun, BoxError> {
    let directory = tempfile::tempdir()?;
    let memory = persistent_memory(directory.path(), ANN_ACTIVATION_RECORDS)?;
    measure(
        "memory_record vector through shard + WAL/fdatasync (brute-force regime)",
        "sqring-shard + sqring-persist + exact index",
        run,
        |index| {
            let mut input = RecordInput::new(
                format!("brute-agent-{:02}", index % BRUTE_FORCE_AGENTS),
                "native benchmark vector payload",
            );
            input.vector = Some(deterministic_vector(index as u64 + 1));
            block_on(memory.record(input))?;
            Ok(())
        },
    )
}

fn ann_persistent_record(run: usize) -> Result<BenchmarkRun, BoxError> {
    let directory = tempfile::tempdir()?;
    let memory = persistent_memory(directory.path(), RETRIEVAL_RECORDS)?;
    populate_vectors(&memory, "ann-write-agent", RETRIEVAL_RECORDS)?;
    measure(
        "memory_record vector through shard + WAL/fdatasync (HNSW active)",
        "sqring-shard + sqring-persist + USearch HNSW",
        run,
        |index| {
            let mut input = RecordInput::new("ann-write-agent", "native ANN write payload");
            input.vector = Some(deterministic_vector(0x1000_0000 + index as u64));
            block_on(memory.record(input))?;
            Ok(())
        },
    )
}

fn ann_retrieve(run: usize) -> Result<BenchmarkRun, BoxError> {
    let memory = volatile_memory(RETRIEVAL_RECORDS, false)?;
    populate_vectors(&memory, "ann-query-agent", RETRIEVAL_RECORDS)?;
    let query = deterministic_vector(0x7fff_ffff);
    measure(
        "memory_retrieve semantic k=10, 1536d, 5000 records",
        "sqring-shard + USearch HNSW + exact rerank",
        run,
        |_| {
            let records = block_on(memory.retrieve("ann-query-agent", Some(&query), RETRIEVAL_K))?;
            if records.len() != RETRIEVAL_K {
                return Err("semantic retrieval returned fewer than k records".into());
            }
            Ok(())
        },
    )
}

fn hot_cache_hit(run: usize) -> Result<BenchmarkRun, BoxError> {
    let memory = volatile_memory(64, true)?;
    let key = ToolCallCacheKey::new("cache-agent", "benchmark-tool", json!({"input":1}));
    block_on(memory.cache_put(
        key.clone(),
        json!({"content":[{"type":"text","text":"cached"}]}),
        Duration::from_secs(300),
    ))?;
    measure(
        "memory_tool_call_cache_get hot-tier HIT",
        "sqring-shard + mini-moka hot tier",
        run,
        |_| match block_on(memory.cache_get(&key))? {
            CacheLookup::Hit { .. } => Ok(()),
            CacheLookup::Miss => Err("expected a hot-tier cache hit".into()),
        },
    )
}

fn gateway_cache_miss(run: usize) -> Result<BenchmarkRun, BoxError> {
    let entrypoint = everything_entrypoint();
    if !entrypoint.is_file() {
        return Err(format!(
            "Everything {EVERYTHING_VERSION} is absent at {}; run npm ci --ignore-scripts in tests/fixtures/mcp-everything",
            entrypoint.display()
        )
        .into());
    }
    let upstream = Arc::new(StdioUpstream::spawn(
        "node",
        &[entrypoint.display().to_string(), "stdio".into()],
        Duration::from_secs(5),
    )?);
    let mut policies = HashMap::new();
    policies.insert(
        "trigger-long-running-operation".to_owned(),
        CachePolicy {
            ttl: Duration::from_secs(300),
        },
    );
    let gateway = Gateway::new_with_security(
        upstream,
        volatile_memory(64, true)?,
        policies,
        Default::default(),
        Arc::new(NullAuditSink),
    )?;
    let setup = RequestContext {
        cache_agent_id: format!("gateway-setup-{run}"),
        correlation_id: format!("gateway-setup-{run}"),
    };
    block_on(gateway.handle(initialize_request(1), &setup))?;
    block_on(gateway.handle(
        json!({"jsonrpc":"2.0","method":"notifications/initialized","params":{}}),
        &setup,
    ))?;

    measure(
        "memory_tool_call_cache_get MISS + Everything upstream + cache write",
        "sqring-gateway + @modelcontextprotocol/server-everything",
        run,
        |index| {
            let id = u64::try_from(index + 2)?;
            let context = RequestContext {
                cache_agent_id: format!("gateway-miss-{run}-{index}"),
                correlation_id: format!("gateway-benchmark-{run}-{index}"),
            };
            let messages = block_on(gateway.handle(gateway_call(id), &context))?;
            let result = messages
                .iter()
                .find(|message| message.get("id") == Some(&json!(id)))
                .and_then(|message| message.get("result"))
                .ok_or("gateway response did not contain the expected result")?;
            if result.get("isError").and_then(Value::as_bool) == Some(true) {
                return Err("Everything upstream returned a tool error".into());
            }
            Ok(())
        },
    )
}

fn measure(
    operation: &'static str,
    implementation: &'static str,
    run: usize,
    mut invoke: impl FnMut(usize) -> Result<(), BoxError>,
) -> Result<BenchmarkRun, BoxError> {
    for index in 0..WARMUP {
        invoke(index).map_err(|error| format!("{operation} warmup failed: {error}"))?;
    }
    eprintln!("{operation} trial {run}: warmup complete, measuring {SAMPLES} operations");
    let mut samples = Vec::with_capacity(SAMPLES);
    let phase = Instant::now();
    for index in 0..SAMPLES {
        let started = Instant::now();
        invoke(index + WARMUP).map_err(|error| format!("{operation} failed: {error}"))?;
        samples.push(nanos(started.elapsed()));
    }
    Ok(BenchmarkRun {
        operation,
        implementation,
        run,
        summary: summarize(samples, nanos(phase.elapsed()))?,
    })
}

fn persistent_memory(directory: &Path, max_records: usize) -> Result<ShardedMemory, BoxError> {
    Ok(ShardedMemory::new_persistent(
        shard_config(max_records, true),
        directory,
    )?)
}

fn volatile_memory(max_records: usize, hot_tier: bool) -> Result<ShardedMemory, BoxError> {
    Ok(ShardedMemory::new(shard_config(max_records, hot_tier))?)
}

fn shard_config(max_records: usize, hot_tier: bool) -> ShardConfig {
    ShardConfig {
        shard_count: NonZeroUsize::new(1).unwrap(),
        queue_capacity: NonZeroUsize::new(256).unwrap(),
        capacity_limits: Default::default(),
        memory: MemoryStoreConfig {
            max_records,
            max_cache_entries: SAMPLES + WARMUP + 64,
            max_vector_dimensions: VECTOR_DIMENSIONS,
            max_retrieve_limit: RETRIEVAL_K,
            hot_tier: hot_tier.then_some(HotTierConfig {
                max_record_entries: 1_024,
                max_tool_entries: u64::try_from(SAMPLES + WARMUP + 64).unwrap(),
                time_to_live: Duration::from_secs(300),
            }),
        },
    }
}

fn populate_vectors(memory: &ShardedMemory, agent: &str, count: usize) -> Result<(), BoxError> {
    for index in 0..count {
        let mut input = RecordInput::new(agent, format!("semantic record {index}"));
        input.vector = Some(deterministic_vector(index as u64 + 1));
        block_on(memory.record(input))?;
        if (index + 1) % 1_000 == 0 {
            eprintln!("fixture {agent}: {}/{} vectors populated", index + 1, count);
        }
    }
    Ok(())
}

fn deterministic_vector(seed: u64) -> Vec<f32> {
    let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
    (0..VECTOR_DIMENSIONS)
        .map(|_| {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let bits = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
            ((bits >> 40) as f32) / ((1_u32 << 24) as f32) * 2.0 - 1.0
        })
        .collect()
}

fn initialize_request(id: u64) -> Value {
    json!({
        "jsonrpc":"2.0", "id":id, "method":"initialize",
        "params":{
            "protocolVersion":"2025-06-18", "capabilities":{},
            "clientInfo":{"name":"sqring-native-benchmark","version":"0.1.0"}
        }
    })
}

fn gateway_call(id: u64) -> Value {
    json!({
        "jsonrpc":"2.0", "id":id, "method":"tools/call",
        "params":{
            "name":"trigger-long-running-operation",
            "arguments":{"duration":UPSTREAM_DURATION_SECONDS,"steps":1}
        }
    })
}

fn everything_entrypoint() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../tests/fixtures/mcp-everything/node_modules/@modelcontextprotocol/server-everything/dist/index.js",
    )
}

fn nanos(duration: Duration) -> u64 {
    duration.as_nanos().min(u128::from(u64::MAX)) as u64
}

fn host() -> Host {
    Host {
        operating_system: std::env::consts::OS.to_owned(),
        architecture: std::env::consts::ARCH.to_owned(),
        kernel: command_output("uname", &["-sr"]),
        cpu_model: if cfg!(target_os = "macos") {
            command_output("sysctl", &["-n", "machdep.cpu.brand_string"])
        } else {
            std::fs::read_to_string("/proc/cpuinfo")
                .ok()
                .and_then(|contents| {
                    contents.lines().find_map(|line| {
                        line.strip_prefix("model name")
                            .and_then(|line| line.split_once(':'))
                            .map(|(_, value)| value.trim().to_owned())
                    })
                })
                .unwrap_or_else(|| "unavailable".to_owned())
        },
        logical_cpus: std::thread::available_parallelism().map_or(1, usize::from),
        rustc: command_output("rustc", &["--version"]),
        runtime_capability: runtime_capability(),
    }
}

fn runtime_capability() -> String {
    #[cfg(target_os = "linux")]
    {
        format!("{:?}", monoio::utils::uring_capability())
    }
    #[cfg(not(target_os = "linux"))]
    {
        "LegacyDriver (non-Linux fallback)".to_owned()
    }
}

fn command_output(program: &str, arguments: &[&str]) -> String {
    Command::new(program)
        .args(arguments)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "unavailable".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_protocol_has_enough_samples_and_keeps_exact_rows_below_ann_threshold() {
        let observed = std::hint::black_box((
            RUNS,
            WARMUP,
            SAMPLES,
            VECTOR_DIMENSIONS,
            RETRIEVAL_RECORDS,
            RETRIEVAL_K,
        ));
        assert_eq!(observed, (3, 1_000, 10_000, 1_536, 5_000, 10));
        let records_per_agent =
            std::hint::black_box((SAMPLES + WARMUP).div_ceil(BRUTE_FORCE_AGENTS));
        assert!(records_per_agent < ANN_ACTIVATION_RECORDS);
    }

    #[test]
    fn gateway_calls_are_identical_while_cache_tenants_can_be_unique() {
        assert_eq!(
            gateway_call(4).pointer("/params/arguments/duration"),
            Some(&json!(0.2))
        );
        assert_eq!(
            gateway_call(4).pointer("/params/arguments/steps"),
            Some(&json!(1))
        );
    }

    #[test]
    fn deterministic_vectors_have_the_declared_dimension_and_are_finite() {
        let vector = deterministic_vector(7);
        assert_eq!(vector.len(), VECTOR_DIMENSIONS);
        assert!(vector.iter().all(|value| value.is_finite()));
        assert_ne!(vector, deterministic_vector(8));
    }

    #[test]
    fn variance_threshold_is_strictly_greater_than_ten_percent() {
        assert!((relative_spread_percent(&[100.0, 110.0, 105.0]) - 10.0).abs() < f64::EPSILON);
        assert!(relative_spread_percent(&[100.0, 111.0, 105.0]) > 10.0);
        assert!(relative_spread_percent(&[0.3, 0.34, 0.32]) > 10.0);
    }

    #[test]
    fn selection_preserves_trial_identity_and_rejects_ambiguous_execution() {
        let parse = |args: &[&str]| Selection::parse(args.iter().map(|arg| (*arg).to_owned()));
        let single = parse(&["--operation", "ann-write", "--trial", "2"]).unwrap();
        assert!(single.includes("ann-write"));
        assert!(!single.includes("plain"));
        assert_eq!(single.trials().collect::<Vec<_>>(), vec![2]);
        assert_eq!(single.expected_rows(), 1);
        let group = parse(&["--operation", "retrieve"]).unwrap();
        assert_eq!(group.trials().collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(group.expected_rows(), 3);
        assert_eq!(parse(&[]).unwrap().expected_rows(), 18);
        assert_eq!(parse(&["--skip-gateway"]).unwrap().expected_rows(), 15);
        for invalid in [
            vec!["--trial", "1"],
            vec!["--operation", "missing"],
            vec!["--operation", "ann-write", "--trial", "4"],
            vec!["--operation", "retrieve", "--skip-gateway"],
        ] {
            assert!(parse(&invalid).is_err(), "{invalid:?}");
        }
    }
}
