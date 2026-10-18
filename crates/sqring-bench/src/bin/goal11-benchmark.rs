#![cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, unused_imports, unused_variables)
)]

use iouring_mcp_redis::resp::RespClient;
use redis::AsyncCommands;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqring_bench::{summarize, LatencySummary};
use sqring_memory::{
    CacheLookup, HotTierConfig, MemoryCapacityLimits, MemoryStore, MemoryStoreConfig, RecordInput,
    ToolCallCacheKey,
};
use sqring_persist::PersistentMemory;
use std::{
    path::Path,
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use time::OffsetDateTime;

const NORMAL_SAMPLES: usize = 100_000;
const EXPENSIVE_SAMPLES: usize = 10_000;
const NORMAL_WARMUP: usize = 1_000;
const EXPENSIVE_WARMUP: usize = 100;
const BATCH: usize = 1_000;
const AGENTS: usize = 32;
const CONCURRENT_CONNECTIONS: usize = 1_000;
const CONCURRENT_WARMUP: usize = 10;
const CONCURRENT_OPS: usize = 100;
const VECTOR_DIMENSIONS: usize = 128;
const NATIVE_RECORD_RETENTION_PER_AGENT: usize = 3_000;
const NATIVE_MAX_CACHE_ENTRIES: usize = 131_072;
const NATIVE_MAX_TOTAL_RECORDS: usize = 100_000;
const NATIVE_MAX_TOTAL_BYTES: usize = 1024 * 1024 * 1024;
const PERSISTENCE_RECORD_RETENTION_PER_AGENT: usize = 256;
const PERSISTENCE_MAX_CACHE_ENTRIES: usize = 256;
const PERSISTENCE_MAX_TOTAL_RECORDS: usize = 1_024;
const PERSISTENCE_MAX_TOTAL_BYTES: usize = 128 * 1024 * 1024;

#[cfg(target_os = "linux")]
type Driver = monoio::IoUringDriver;
#[cfg(not(target_os = "linux"))]
type Driver = monoio::LegacyDriver;
type BoxError = Box<dyn std::error::Error>;

#[derive(Debug, Serialize)]
struct Artifact {
    schema_version: u32,
    commit: String,
    harness_sha256: String,
    hardware: Hardware,
    protocol: Protocol,
    backend: Backend,
    rows: Vec<Row>,
}

#[derive(Debug, Serialize)]
struct Hardware {
    operating_system: String,
    architecture: String,
    kernel: String,
    cpu_model: String,
    logical_cpus: usize,
    memory_kib: Option<u64>,
    rustc: String,
}

#[derive(Debug, Serialize)]
struct Protocol {
    input_timing: &'static str,
    concurrent_connections: usize,
    concurrent_warmup_per_connection: usize,
    concurrent_operations_per_connection: usize,
    pipeline_depth_per_connection: usize,
    percentile_definition: &'static str,
    normal_samples: usize,
    normal_warmup: usize,
    expensive_samples: usize,
    expensive_warmup: usize,
    resp_key_bytes: usize,
    resp_value_bytes: usize,
    agents: usize,
    semantic_vector_dimensions: usize,
    semantic_records_per_agent: usize,
    persistence_records_per_agent: usize,
    native_fixture_limits: FixtureLimits,
    persistence_fixture_limits: FixtureLimits,
    counterbalanced_resp_batches: bool,
}

#[derive(Debug, Serialize)]
struct FixtureLimits {
    per_agent_record_retention: usize,
    max_cache_entries_per_shard: usize,
    max_agents_per_shard: usize,
    max_total_records_per_shard: usize,
    max_total_bytes_per_shard: usize,
}

fn native_capacity_limits() -> MemoryCapacityLimits {
    MemoryCapacityLimits {
        max_agents: AGENTS,
        max_total_records: NATIVE_MAX_TOTAL_RECORDS,
        max_total_bytes: NATIVE_MAX_TOTAL_BYTES,
    }
}

fn persistence_capacity_limits() -> MemoryCapacityLimits {
    MemoryCapacityLimits {
        max_agents: 2,
        max_total_records: PERSISTENCE_MAX_TOTAL_RECORDS,
        max_total_bytes: PERSISTENCE_MAX_TOTAL_BYTES,
    }
}

fn fixture_limits(
    retention: usize,
    cache_entries: usize,
    limits: MemoryCapacityLimits,
) -> FixtureLimits {
    FixtureLimits {
        per_agent_record_retention: retention,
        max_cache_entries_per_shard: cache_entries,
        max_agents_per_shard: limits.max_agents,
        max_total_records_per_shard: limits.max_total_records,
        max_total_bytes_per_shard: limits.max_total_bytes,
    }
}

#[derive(Debug, Serialize)]
struct Backend {
    name: String,
    address: String,
    version: String,
    image: String,
    image_id: String,
    cpu_limit: String,
    memory_limit: String,
}

#[derive(Debug, Serialize)]
struct Row {
    operation: String,
    implementation: String,
    summary: LatencySummary,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args().skip(1);
    let backend_name = arguments.next().ok_or(
        "usage: goal11-benchmark BACKEND ADDRESS OUTPUT [--include-native|--sequential-only]",
    )?;
    let address = arguments.next().ok_or("missing backend address")?;
    let output = arguments.next().ok_or("missing output path")?;
    let mode = arguments.next();
    let include_native = mode.as_deref() == Some("--include-native");
    let sequential_only = mode.as_deref() == Some("--sequential-only");
    if mode.is_some() && !include_native && !sequential_only {
        return Err("unexpected mode".into());
    }
    if arguments.next().is_some() {
        return Err("unexpected argument".into());
    }

    #[cfg(not(target_os = "linux"))]
    return Err("Goal 11 authoritative benchmarks run only on Linux io_uring".into());

    #[cfg(target_os = "linux")]
    let mut runtime = monoio::RuntimeBuilder::<Driver>::new()
        .enable_timer()
        .build()?;
    #[cfg(target_os = "linux")]
    let artifact = runtime.block_on(run(
        &backend_name,
        &address,
        include_native,
        sequential_only,
    ))?;
    #[cfg(target_os = "linux")]
    let encoded = serde_json::to_vec_pretty(&artifact)?;
    #[cfg(target_os = "linux")]
    std::fs::write(Path::new(&output), &encoded)?;
    #[cfg(target_os = "linux")]
    println!("{}", String::from_utf8(encoded)?);
    #[cfg(target_os = "linux")]
    Ok(())
}

async fn run(
    backend_name: &str,
    address: &str,
    include_native: bool,
    sequential_only: bool,
) -> Result<Artifact, Box<dyn std::error::Error>> {
    if monoio::utils::uring_capability() != monoio::utils::UringCapability::Available {
        return Err("Goal 11 benchmark requires a real forced IoUringDriver".into());
    }
    wait_for_backend(address).await?;
    flush_backend(address).await?;
    let mut rows = resp_rows(address).await?;
    if !sequential_only {
        rows.extend(concurrent_rows(address, backend_name == "dragonfly").await?);
    }
    if include_native {
        rows.extend(native_rows()?);
        rows.extend(persistence_rows().await?);
    }
    Ok(Artifact {
        schema_version: 2,
        commit: command_output("git", &["rev-parse", "HEAD"]),
        harness_sha256: format!(
            "{:x}",
            Sha256::digest(include_bytes!("goal11-benchmark.rs"))
        ),
        hardware: hardware(),
        protocol: Protocol {
            input_timing: "identical key and payload construction inside every SET timer",
            concurrent_connections: CONCURRENT_CONNECTIONS,
            concurrent_warmup_per_connection: CONCURRENT_WARMUP,
            concurrent_operations_per_connection: CONCURRENT_OPS,
            pipeline_depth_per_connection: 1,
            percentile_definition: "nearest-rank over integer nanoseconds",
            normal_samples: NORMAL_SAMPLES,
            normal_warmup: NORMAL_WARMUP,
            expensive_samples: EXPENSIVE_SAMPLES,
            expensive_warmup: EXPENSIVE_WARMUP,
            resp_key_bytes: 32,
            resp_value_bytes: 128,
            agents: AGENTS,
            semantic_vector_dimensions: VECTOR_DIMENSIONS,
            semantic_records_per_agent: 1_024,
            persistence_records_per_agent: PERSISTENCE_RECORD_RETENTION_PER_AGENT,
            native_fixture_limits: fixture_limits(
                NATIVE_RECORD_RETENTION_PER_AGENT,
                NATIVE_MAX_CACHE_ENTRIES,
                native_capacity_limits(),
            ),
            persistence_fixture_limits: fixture_limits(
                PERSISTENCE_RECORD_RETENTION_PER_AGENT,
                PERSISTENCE_MAX_CACHE_ENTRIES,
                persistence_capacity_limits(),
            ),
            counterbalanced_resp_batches: true,
        },
        backend: Backend {
            name: backend_name.to_owned(),
            address: address.to_owned(),
            version: backend_version(address).await?,
            image: env_or_unavailable("SQRING_BENCH_IMAGE"),
            image_id: env_or_unavailable("SQRING_BENCH_IMAGE_ID"),
            cpu_limit: env_or_unavailable("SQRING_BENCH_CPU_LIMIT"),
            memory_limit: env_or_unavailable("SQRING_BENCH_MEMORY_LIMIT"),
        },
        rows,
    })
}

async fn wait_for_backend(address: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut last_error = "backend did not accept a RESP command".to_owned();
    for _ in 0..100 {
        match RespClient::connect(address).await {
            Ok(mut client) => match client.send_command(&["PING"]).await {
                Ok(response) if response == "PONG" => return Ok(()),
                Ok(response) => last_error = format!("PING returned {response:?}"),
                Err(error) => last_error = error.to_string(),
            },
            Err(error) => last_error = error.to_string(),
        }
        monoio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(format!("backend was not RESP-ready after 10 seconds: {last_error}").into())
}

async fn flush_backend(address: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut client = RespClient::connect(address).await?;
    let response = client.send_command(&["FLUSHDB"]).await?;
    if response != "OK" {
        return Err(format!("FLUSHDB returned {response:?}").into());
    }
    Ok(())
}

async fn backend_version(address: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut client = RespClient::connect(address).await?;
    Ok(client.send_command(&["INFO", "server"]).await?)
}

async fn resp_rows(address: &str) -> Result<Vec<Row>, Box<dyn std::error::Error>> {
    let (request_tx, response_rx, worker) = tokio_worker(address.to_owned())?;
    request_tx.send(TokioRequest::Warmup(NORMAL_WARMUP))?;
    response_rx.recv()??;

    let mut monoio_client = RespClient::connect(address).await?;
    for index in 0..NORMAL_WARMUP {
        let key = key(index);
        monoio_client.set(&key, &value()).await?;
    }

    let mut monoio_samples = Vec::with_capacity(NORMAL_SAMPLES);
    let mut tokio_samples = Vec::with_capacity(NORMAL_SAMPLES);
    let mut monoio_elapsed = 0_u64;
    let mut tokio_elapsed = 0_u64;
    for batch_index in 0..NORMAL_SAMPLES.div_ceil(BATCH) {
        let start = batch_index * BATCH;
        let count = (NORMAL_SAMPLES - start).min(BATCH);
        if batch_index % 2 == 0 {
            let measured = monoio_batch(&mut monoio_client, start, count).await?;
            monoio_elapsed += measured.1;
            monoio_samples.extend(measured.0);
            request_tx.send(TokioRequest::Measure { start, count })?;
            let measured = response_rx.recv()??;
            tokio_elapsed += measured.1;
            tokio_samples.extend(measured.0);
        } else {
            request_tx.send(TokioRequest::Measure { start, count })?;
            let measured = response_rx.recv()??;
            tokio_elapsed += measured.1;
            tokio_samples.extend(measured.0);
            let measured = monoio_batch(&mut monoio_client, start, count).await?;
            monoio_elapsed += measured.1;
            monoio_samples.extend(measured.0);
        }
    }
    request_tx.send(TokioRequest::Stop)?;
    worker
        .join()
        .map_err(|_| "Tokio benchmark worker panicked")??;

    Ok(vec![
        Row {
            operation: "RESP2 SET (32-byte key, 128-byte value)".to_owned(),
            implementation: "SQRing RespClient / forced Monoio IoUringDriver".to_owned(),
            summary: summarize(monoio_samples, monoio_elapsed)?,
        },
        Row {
            operation: "RESP2 SET (32-byte key, 128-byte value)".to_owned(),
            implementation: "redis crate / Tokio epoll".to_owned(),
            summary: summarize(tokio_samples, tokio_elapsed)?,
        },
    ])
}

async fn monoio_batch(
    client: &mut RespClient,
    start: usize,
    count: usize,
) -> Result<(Vec<u64>, u64), Box<dyn std::error::Error>> {
    let mut samples = Vec::with_capacity(count);
    let batch_started = Instant::now();
    for index in start..start + count {
        let started = Instant::now();
        let (key, payload) = operation_inputs(index);
        client.set(&key, &payload).await?;
        samples.push(nanos(started.elapsed()));
    }
    Ok((samples, nanos(batch_started.elapsed())))
}

enum TokioRequest {
    Warmup(usize),
    Measure { start: usize, count: usize },
    Concurrent,
    Stop,
}

type MeasuredBatch = Result<(Vec<u64>, u64), String>;
type TokioWorker = (
    mpsc::Sender<TokioRequest>,
    mpsc::Receiver<MeasuredBatch>,
    thread::JoinHandle<Result<(), String>>,
);
type SemanticFixture = (MemoryStore, Vec<Vec<f32>>);

fn tokio_worker(address: String) -> Result<TokioWorker, BoxError> {
    let (request_tx, request_rx) = mpsc::channel();
    let (response_tx, response_rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|error| error.to_string())?;
        let client =
            redis::Client::open(format!("redis://{address}")).map_err(|error| error.to_string())?;
        let mut connection = None;
        while let Ok(request) = request_rx.recv() {
            match request {
                TokioRequest::Warmup(count) => {
                    connection = Some(
                        runtime
                            .block_on(client.get_multiplexed_tokio_connection())
                            .map_err(|error| error.to_string())?,
                    );
                    let connection = connection.as_mut().ok_or("connection unavailable")?;
                    let result = runtime.block_on(async {
                        for index in 0..count {
                            let (key, payload) = operation_inputs(index);
                            let _: () = connection
                                .set(&key, &payload)
                                .await
                                .map_err(|error| error.to_string())?;
                        }
                        Ok((Vec::new(), 1))
                    });
                    response_tx
                        .send(result)
                        .map_err(|error| error.to_string())?;
                }
                TokioRequest::Measure { start, count } => {
                    let connection = connection.as_mut().ok_or("connection unavailable")?;
                    let measured = runtime.block_on(async {
                        let mut samples = Vec::with_capacity(count);
                        let batch_started = Instant::now();
                        for index in start..start + count {
                            let started = Instant::now();
                            let (key, payload) = operation_inputs(index);
                            let _: () = connection
                                .set(&key, &payload)
                                .await
                                .map_err(|error| error.to_string())?;
                            samples.push(nanos(started.elapsed()));
                        }
                        Ok((samples, nanos(batch_started.elapsed())))
                    });
                    response_tx
                        .send(measured)
                        .map_err(|error| error.to_string())?;
                }
                TokioRequest::Concurrent => {
                    drop(connection.take());
                    let measured = runtime.block_on(tokio_concurrent(&client));
                    response_tx
                        .send(measured)
                        .map_err(|error| error.to_string())?;
                    return Ok(());
                }
                TokioRequest::Stop => return Ok(()),
            }
        }
        Ok(())
    });
    Ok((request_tx, response_rx, worker))
}

fn operation_inputs(index: usize) -> (String, String) {
    (key(index), value())
}

async fn concurrent_rows(address: &str, tokio_first: bool) -> Result<Vec<Row>, BoxError> {
    let (monoio, tokio) = if tokio_first {
        let tokio = measure_tokio_concurrent(address)?;
        (monoio_concurrent(address).await?, tokio)
    } else {
        let monoio = monoio_concurrent(address).await?;
        (monoio, measure_tokio_concurrent(address)?)
    };
    Ok(vec![
        Row {
            operation: "RESP2 SET high-concurrency/batched (N=1000, pipeline depth=1)".into(),
            implementation: "SQRing RespClient / forced Monoio IoUringDriver".into(),
            summary: summarize(monoio.0, monoio.1)?,
        },
        Row {
            operation: "RESP2 SET high-concurrency/batched (N=1000, pipeline depth=1)".into(),
            implementation: "redis crate / Tokio epoll".into(),
            summary: summarize(tokio.0, tokio.1)?,
        },
    ])
}

fn measure_tokio_concurrent(address: &str) -> Result<(Vec<u64>, u64), BoxError> {
    let (request_tx, response_rx, worker) = tokio_worker(address.to_owned())?;
    request_tx.send(TokioRequest::Concurrent)?;
    let result = response_rx.recv()?;
    worker
        .join()
        .map_err(|_| "Tokio concurrent worker panicked")??;
    Ok(result?)
}

async fn monoio_concurrent(address: &str) -> MeasuredBatch {
    let mut connections = Vec::with_capacity(CONCURRENT_CONNECTIONS);
    for connection_index in 0..CONCURRENT_CONNECTIONS {
        let mut client = RespClient::connect(address)
            .await
            .map_err(|e| e.to_string())?;
        for operation in 0..CONCURRENT_WARMUP {
            let (key, payload) = operation_inputs(connection_index * CONCURRENT_OPS + operation);
            client
                .set(&key, &payload)
                .await
                .map_err(|e| e.to_string())?;
        }
        connections.push(client);
    }
    let mut tasks = Vec::with_capacity(CONCURRENT_CONNECTIONS);
    let phase = Instant::now();
    for (connection_index, mut client) in connections.into_iter().enumerate() {
        tasks.push(monoio::spawn(async move {
            let mut samples = Vec::with_capacity(CONCURRENT_OPS);
            for operation in 0..CONCURRENT_OPS {
                let started = Instant::now();
                let (key, payload) =
                    operation_inputs(connection_index * CONCURRENT_OPS + operation);
                client
                    .set(&key, &payload)
                    .await
                    .map_err(|e| e.to_string())?;
                samples.push(nanos(started.elapsed()));
            }
            Ok::<_, String>(samples)
        }));
    }
    let mut samples = Vec::with_capacity(CONCURRENT_CONNECTIONS * CONCURRENT_OPS);
    for task in tasks {
        samples.extend(task.await?);
    }
    Ok((samples, nanos(phase.elapsed())))
}

async fn tokio_concurrent(client: &redis::Client) -> MeasuredBatch {
    let mut connections = Vec::with_capacity(CONCURRENT_CONNECTIONS);
    for connection_index in 0..CONCURRENT_CONNECTIONS {
        let mut connection = client
            .get_multiplexed_tokio_connection()
            .await
            .map_err(|e| e.to_string())?;
        for operation in 0..CONCURRENT_WARMUP {
            let (key, payload) = operation_inputs(connection_index * CONCURRENT_OPS + operation);
            let _: () = connection
                .set(&key, &payload)
                .await
                .map_err(|e| e.to_string())?;
        }
        connections.push(connection);
    }
    let mut tasks = Vec::with_capacity(CONCURRENT_CONNECTIONS);
    let phase = Instant::now();
    for (connection_index, mut connection) in connections.into_iter().enumerate() {
        tasks.push(tokio::spawn(async move {
            let mut samples = Vec::with_capacity(CONCURRENT_OPS);
            for operation in 0..CONCURRENT_OPS {
                let started = Instant::now();
                let (key, payload) =
                    operation_inputs(connection_index * CONCURRENT_OPS + operation);
                let _: () = connection
                    .set(&key, &payload)
                    .await
                    .map_err(|e| e.to_string())?;
                samples.push(nanos(started.elapsed()));
            }
            Ok::<_, String>(samples)
        }));
    }
    let mut samples = Vec::with_capacity(CONCURRENT_CONNECTIONS * CONCURRENT_OPS);
    for task in tasks {
        samples.extend(task.await.map_err(|e| e.to_string())??);
    }
    Ok((samples, nanos(phase.elapsed())))
}

fn native_rows() -> Result<Vec<Row>, Box<dyn std::error::Error>> {
    let config = MemoryStoreConfig {
        max_records: NATIVE_RECORD_RETENTION_PER_AGENT,
        max_cache_entries: NATIVE_MAX_CACHE_ENTRIES,
        max_vector_dimensions: VECTOR_DIMENSIONS,
        max_retrieve_limit: 10,
        hot_tier: Some(HotTierConfig {
            max_record_entries: 1_024,
            max_tool_entries: 1_024,
            time_to_live: Duration::from_secs(300),
        }),
    };
    let mut rows = Vec::new();

    let mut record_store =
        MemoryStore::new_with_capacity_limits(config.clone(), native_capacity_limits())?;
    rows.push(measure_sync(
        "native episodic append without vector",
        "sqring-memory",
        NORMAL_WARMUP,
        NORMAL_SAMPLES,
        |index| {
            record_store
                .record(RecordInput::new(agent(index), "goal11 episodic payload"))
                .map(|_| ())
                .map_err(|error| error.to_string())
        },
    )?);

    let mut recent_store = populated_recent_store(config.clone())?;
    rows.push(measure_sync(
        "native recent retrieve limit=10",
        "sqring-memory",
        NORMAL_WARMUP,
        NORMAL_SAMPLES,
        |index| {
            recent_store
                .retrieve(&agent(index), None, 10)
                .and_then(|result| {
                    (result.len() == 10).then_some(()).ok_or(
                        sqring_memory::MemoryError::InvalidInput(
                            "benchmark recent retrieve returned fewer than limit",
                        ),
                    )
                })
                .map_err(|error| error.to_string())
        },
    )?);

    let (mut semantic_store, queries) = populated_semantic_store(config.clone())?;
    rows.push(measure_sync(
        "native semantic retrieve limit=10 over 1,024 records/agent",
        "sqring-memory USearch HNSW plus exact rerank",
        EXPENSIVE_WARMUP,
        EXPENSIVE_SAMPLES,
        |index| {
            let result = semantic_store
                .retrieve(&agent(index), Some(&queries[index % AGENTS]), 10)
                .map_err(|error| error.to_string())?;
            if result.len() != 10 {
                return Err("semantic retrieve returned fewer than limit".to_owned());
            }
            Ok(())
        },
    )?);

    let mut cache_store = MemoryStore::new_with_capacity_limits(config, native_capacity_limits())?;
    rows.push(measure_sync(
        "native tool cache put",
        "sqring-memory hot tier",
        NORMAL_WARMUP,
        NORMAL_SAMPLES,
        |index| {
            cache_store
                .cache_put(
                    cache_key(index),
                    json!({"value": index}),
                    Duration::from_secs(300),
                )
                .map(|_| ())
                .map_err(|error| error.to_string())
        },
    )?);
    for index in 0..NORMAL_SAMPLES {
        cache_store.cache_put(
            cache_key(index),
            json!({"value": index}),
            Duration::from_secs(300),
        )?;
    }
    rows.push(measure_sync(
        "native tool cache hit",
        "sqring-memory hot tier",
        NORMAL_WARMUP,
        NORMAL_SAMPLES,
        |index| {
            let hot_index = NORMAL_SAMPLES - 512 + index % 512;
            match cache_store.cache_get(&cache_key(hot_index)) {
                Ok(CacheLookup::Hit { .. }) => Ok(()),
                Ok(CacheLookup::Miss) => Err("expected cache hit".to_owned()),
                Err(error) => Err(error.to_string()),
            }
        },
    )?);
    rows.push(measure_sync(
        "native tool cache delete",
        "sqring-memory",
        NORMAL_WARMUP,
        NORMAL_SAMPLES,
        |index| {
            let key = cache_key(index);
            cache_store
                .cache_put(
                    key.clone(),
                    json!({"value": index}),
                    Duration::from_secs(300),
                )
                .map_err(|error| error.to_string())?;
            cache_store
                .cache_delete(&key)
                .map(|_| ())
                .map_err(|error| error.to_string())
        },
    )?);
    Ok(rows)
}

async fn persistence_rows() -> Result<Vec<Row>, Box<dyn std::error::Error>> {
    let wal_directory = tempfile::tempdir()?;
    let config = MemoryStoreConfig {
        max_records: PERSISTENCE_RECORD_RETENTION_PER_AGENT,
        max_cache_entries: PERSISTENCE_MAX_CACHE_ENTRIES,
        max_vector_dimensions: VECTOR_DIMENSIONS,
        max_retrieve_limit: 10,
        hot_tier: None,
    };
    let mut persistent = PersistentMemory::recover_with_capacity_limits(
        config.clone(),
        persistence_capacity_limits(),
        wal_directory.path(),
        0,
        OffsetDateTime::now_utc(),
    )
    .await?;
    for index in 0..EXPENSIVE_WARMUP {
        persistent
            .record_at(
                RecordInput::new("wal-agent", format!("goal11 WAL warmup {index}")),
                OffsetDateTime::now_utc(),
            )
            .await?;
    }
    let mut wal_samples = Vec::with_capacity(EXPENSIVE_SAMPLES);
    let wal_started = Instant::now();
    for index in 0..EXPENSIVE_SAMPLES {
        let started = Instant::now();
        persistent
            .record_at(
                RecordInput::new("wal-agent", format!("goal11 durable WAL payload {index}")),
                OffsetDateTime::now_utc(),
            )
            .await?;
        wal_samples.push(nanos(started.elapsed()));
    }
    let wal_elapsed = nanos(wal_started.elapsed());

    let snapshot_directory = tempfile::tempdir()?;
    let mut persistent = PersistentMemory::recover_with_capacity_limits(
        config,
        persistence_capacity_limits(),
        snapshot_directory.path(),
        1,
        OffsetDateTime::now_utc(),
    )
    .await?;
    for _ in 0..EXPENSIVE_WARMUP {
        persistent
            .record_at(
                RecordInput::new("snapshot-warmup", "snapshot warmup"),
                OffsetDateTime::now_utc(),
            )
            .await?;
        let plan = persistent.begin_snapshot(OffsetDateTime::now_utc());
        persistent.publish_snapshot(plan).await?;
    }
    let mut snapshot_samples = Vec::with_capacity(EXPENSIVE_SAMPLES);
    let mut snapshot_elapsed = 0_u64;
    for index in 0..EXPENSIVE_SAMPLES {
        persistent
            .record_at(
                RecordInput::new("snapshot-agent", format!("snapshot payload {index}")),
                OffsetDateTime::now_utc(),
            )
            .await?;
        let plan = persistent.begin_snapshot(OffsetDateTime::now_utc());
        let started = Instant::now();
        persistent.publish_snapshot(plan).await?;
        let elapsed = nanos(started.elapsed());
        snapshot_elapsed += elapsed;
        snapshot_samples.push(elapsed);
    }

    Ok(vec![
        Row {
            operation: "native durable WAL record append including fdatasync".to_owned(),
            implementation: "sqring-persist / forced Monoio IoUringDriver".to_owned(),
            summary: summarize(wal_samples, wal_elapsed)?,
        },
        Row {
            operation: "native atomic snapshot publication".to_owned(),
            implementation: "sqring-persist / forced Monoio IoUringDriver".to_owned(),
            summary: summarize(snapshot_samples, snapshot_elapsed)?,
        },
    ])
}

fn measure_sync(
    operation: &str,
    implementation: &str,
    warmup: usize,
    samples: usize,
    mut invoke: impl FnMut(usize) -> Result<(), String>,
) -> Result<Row, Box<dyn std::error::Error>> {
    for index in 0..warmup {
        invoke(index).map_err(|error| format!("{operation} warmup failed: {error}"))?;
    }
    let mut latencies = Vec::with_capacity(samples);
    let measured_started = Instant::now();
    for index in 0..samples {
        let started = Instant::now();
        invoke(index).map_err(|error| format!("{operation} failed: {error}"))?;
        latencies.push(nanos(started.elapsed()));
    }
    Ok(Row {
        operation: operation.to_owned(),
        implementation: implementation.to_owned(),
        summary: summarize(latencies, nanos(measured_started.elapsed()))?,
    })
}

fn populated_recent_store(
    config: MemoryStoreConfig,
) -> Result<MemoryStore, Box<dyn std::error::Error>> {
    let mut store = MemoryStore::new_with_capacity_limits(config, native_capacity_limits())?;
    for agent_index in 0..AGENTS {
        for record_index in 0..100 {
            store.record(RecordInput::new(
                format!("agent-{agent_index:02}"),
                format!("recent record {record_index}"),
            ))?;
        }
    }
    Ok(store)
}

fn populated_semantic_store(config: MemoryStoreConfig) -> Result<SemanticFixture, BoxError> {
    let mut store = MemoryStore::new_with_capacity_limits(config, native_capacity_limits())?;
    let mut queries = Vec::with_capacity(AGENTS);
    for agent_index in 0..AGENTS {
        for record_index in 0..1_024 {
            let mut input = RecordInput::new(
                format!("agent-{agent_index:02}"),
                "semantic benchmark record",
            );
            input.vector = Some(deterministic_vector(
                (agent_index * 1_024 + record_index + 1) as u64,
            ));
            store.record(input)?;
        }
        if !store.ann_index_active(&format!("agent-{agent_index:02}")) {
            return Err("semantic benchmark failed to activate ANN".into());
        }
        queries.push(deterministic_vector(0x7f00_0000 + agent_index as u64));
    }
    Ok((store, queries))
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

fn agent(index: usize) -> String {
    format!("agent-{:02}", index % AGENTS)
}

fn cache_key(index: usize) -> ToolCallCacheKey {
    ToolCallCacheKey::new(agent(index), "goal11-tool", json!({"index": index}))
}

fn key(index: usize) -> String {
    format!("{index:032x}")
}

fn value() -> String {
    "v".repeat(128)
}

fn nanos(duration: Duration) -> u64 {
    duration.as_nanos().min(u128::from(u64::MAX)) as u64
}

fn hardware() -> Hardware {
    Hardware {
        operating_system: std::env::consts::OS.to_owned(),
        architecture: std::env::consts::ARCH.to_owned(),
        kernel: command_output("uname", &["-sr"]),
        cpu_model: cpu_model(),
        logical_cpus: std::thread::available_parallelism().map_or(1, usize::from),
        memory_kib: std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|contents| {
                contents.lines().find_map(|line| {
                    line.strip_prefix("MemTotal:")?
                        .split_whitespace()
                        .next()?
                        .parse()
                        .ok()
                })
            }),
        rustc: command_output("rustc", &["--version"]),
    }
}

fn cpu_model() -> String {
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
}

fn env_or_unavailable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| "unavailable".to_owned())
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
mod timing_tests {
    use super::*;

    #[test]
    fn native_fixture_rolls_over_before_reaching_shard_record_capacity() {
        assert_eq!(AGENTS * NATIVE_RECORD_RETENTION_PER_AGENT, 96_000);
        const {
            assert!(AGENTS * NATIVE_RECORD_RETENTION_PER_AGENT < NATIVE_MAX_TOTAL_RECORDS);
            assert!(NORMAL_WARMUP + NORMAL_SAMPLES > NATIVE_MAX_TOTAL_RECORDS);
        }

        let mut store = MemoryStore::new_with_capacity_limits(
            MemoryStoreConfig {
                max_records: 2,
                max_cache_entries: 1,
                max_vector_dimensions: 1,
                max_retrieve_limit: 2,
                hot_tier: None,
            },
            MemoryCapacityLimits {
                max_agents: 4,
                max_total_records: 9,
                max_total_bytes: 1024 * 1024,
            },
        )
        .unwrap();
        for index in 0..100 {
            store
                .record(RecordInput::new(format!("agent-{}", index % 4), "payload"))
                .unwrap();
        }
        assert_eq!(store.record_count(), 8);
    }

    #[test]
    fn fixed_conditions_cover_equal_inputs_and_sample_counts() {
        assert_eq!(CONCURRENT_CONNECTIONS * CONCURRENT_OPS, NORMAL_SAMPLES);
        let mut keys = std::collections::HashSet::new();
        for index in 0..NORMAL_SAMPLES {
            let (key, payload) = operation_inputs(index);
            assert_eq!(key.len(), 32);
            assert_eq!(payload, "v".repeat(128));
            assert!(keys.insert(key));
        }
    }

    #[test]
    fn both_sequential_paths_share_inputs_after_starting_the_timer() {
        // Source invariant complements behavioral input tests: asymmetric
        // preparation must not quietly reappear in either benchmark timer.
        let source = include_str!("goal11-benchmark.rs");
        let monoio = source
            .split("async fn monoio_batch(")
            .nth(1)
            .unwrap()
            .split("enum TokioRequest")
            .next()
            .unwrap();
        let tokio = source
            .split("TokioRequest::Measure { start, count } =>")
            .nth(1)
            .unwrap()
            .split("TokioRequest::Concurrent =>")
            .next()
            .unwrap();
        for body in [monoio, tokio] {
            let timer = body.find("let started = Instant::now();").unwrap();
            let inputs = body
                .find("let (key, payload) = operation_inputs(index);")
                .unwrap();
            let call = body.find(".set(&key, &payload)").unwrap();
            assert!(timer < inputs && inputs < call);
        }
    }
}
