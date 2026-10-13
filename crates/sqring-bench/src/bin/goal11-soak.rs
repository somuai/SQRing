#![cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, unused_imports, unused_variables)
)]

use serde::Serialize;
use serde_json::json;
use sqring_bench::{summarize, LatencySummary};
use sqring_memory::{MemoryStore, MemoryStoreConfig, RecordInput, ToolCallCacheKey};
use std::{
    fs, io,
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    task::JoinSet,
};

const DEFAULT_WARMUP_SECONDS: u64 = 60;
const DEFAULT_DURATION_SECONDS: u64 = 900;
const DEFAULT_WORKERS: usize = 100;
const AGENTS: usize = 32;
const SAMPLE_INTERVAL_SECONDS: u64 = 60;

#[derive(Debug, Serialize)]
struct Artifact {
    schema_version: u32,
    commit: String,
    hardware: Hardware,
    protocol: Protocol,
    samples: Vec<ResourceSample>,
    result: SoakResult,
}

#[derive(Debug, Serialize)]
struct Hardware {
    kernel: String,
    architecture: String,
    logical_cpus: usize,
}

#[derive(Debug, Serialize)]
struct Protocol {
    endpoint: String,
    server_pid: u32,
    warmup_seconds: u64,
    measured_seconds: u64,
    http_workers: usize,
    agents: usize,
    request_pacing_milliseconds_per_worker: u64,
    sample_interval_seconds: u64,
    percentile_definition: &'static str,
    fd_steady_allowance: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    persistent_write_interval_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
struct ResourceSample {
    elapsed_seconds: u64,
    server_rss_kib: u64,
    harness_rss_kib: u64,
    server_cpu_ticks: u64,
    harness_cpu_ticks: u64,
    server_in_flight_requests: Option<u64>,
    server_open_fds: u64,
    harness_open_fds: u64,
    http_completed: u64,
    native_completed: u64,
    errors: u64,
    http_latency: LatencySummary,
    native_latency: LatencySummary,
    http_latency_samples_ns: Vec<u64>,
    native_latency_samples_ns: Vec<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    persistent_write_completed: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    persistent_write_latency_samples_ns: Option<Vec<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_max_shard_queue_depth: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_allocator_in_use_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_allocator_reserved_bytes: Option<u64>,
}

#[derive(Debug, Serialize)]
struct SoakResult {
    safety_passed: bool,
    material_latency_drift_observed: bool,
    exact_http_completed: u64,
    exact_native_completed: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    exact_persistent_write_completed: Option<u64>,
    exact_errors: u64,
    server_rss_slope_kib_per_minute: f64,
    harness_rss_slope_kib_per_minute: f64,
    server_fd_delta: i64,
    harness_fd_delta: i64,
    first_to_last_http_p99_9_ratio: f64,
    first_to_last_http_p99_9_delta_ns: i64,
    criteria: Vec<String>,
}

#[derive(Default)]
struct Counters {
    http_completed: AtomicU64,
    native_completed: AtomicU64,
    persistent_write_completed: AtomicU64,
    errors: AtomicU64,
    http_latencies: Mutex<Vec<u64>>,
    native_latencies: Mutex<Vec<u64>>,
    persistent_write_latencies: Mutex<Vec<u64>>,
}

#[derive(Debug)]
struct HttpResponse {
    status: u16,
    session_id: Option<String>,
    rpc_ok: bool,
}

#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    Err("Goal 11 authoritative soak runs only on Linux".into())
}

#[cfg(target_os = "linux")]
#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args().skip(1);
    let address = arguments
        .next()
        .ok_or("usage: goal11-soak ADDRESS SERVER_PID OUTPUT")?;
    let server_pid: u32 = arguments.next().ok_or("missing server PID")?.parse()?;
    let output = arguments.next().ok_or("missing output path")?;
    if arguments.next().is_some() {
        return Err("unexpected argument".into());
    }
    let warmup_seconds = env_u64("SQRING_SOAK_WARMUP_SECONDS", DEFAULT_WARMUP_SECONDS)?;
    let duration_seconds = env_u64("SQRING_SOAK_DURATION_SECONDS", DEFAULT_DURATION_SECONDS)?;
    let workers = env_usize("SQRING_SOAK_WORKERS", DEFAULT_WORKERS)?;
    if warmup_seconds == 0 || duration_seconds < SAMPLE_INTERVAL_SECONDS || workers == 0 {
        return Err("soak warmup/workers must be positive and duration at least 60 seconds".into());
    }

    let artifact = run_soak(
        address,
        server_pid,
        warmup_seconds,
        duration_seconds,
        workers,
    )
    .await?;
    fs::write(&output, serde_json::to_vec_pretty(&artifact)?)?;
    println!("{}", serde_json::to_string_pretty(&artifact)?);
    if artifact.result.safety_passed {
        Ok(())
    } else {
        Err("Goal 11 soak acceptance criteria failed; artifact was retained".into())
    }
}

async fn run_soak(
    address: String,
    server_pid: u32,
    warmup_seconds: u64,
    duration_seconds: u64,
    workers: usize,
) -> Result<Artifact, Box<dyn std::error::Error>> {
    let stop = Arc::new(AtomicBool::new(false));
    let counters = Arc::new(Counters::default());
    let native = start_native_worker(stop.clone(), counters.clone());
    let persistent_mode = std::env::var_os("SQRING_SOAK_PERSISTENT_WRITES").is_some();
    let mut sessions = Vec::with_capacity(workers);
    for worker in 0..workers {
        let response = post(
            &address,
            INITIALIZE,
            None,
            &format!("agent-{:02}", worker % AGENTS),
        )
        .await?;
        if response.status != 200 {
            return Err(format!("worker initialization returned HTTP {}", response.status).into());
        }
        sessions.push(
            response
                .session_id
                .ok_or("worker initialization omitted Mcp-Session-Id")?,
        );
    }

    let mut tasks = JoinSet::new();
    if persistent_mode {
        let response = post(&address, INITIALIZE, None, "soak-persist").await?;
        if response.status != 200 {
            return Err("persistent writer initialization failed".into());
        }
        let session_id = response
            .session_id
            .ok_or("persistent writer initialization omitted session ID")?;
        let address = address.clone();
        let stop = stop.clone();
        let counters = counters.clone();
        tasks.spawn(async move {
            let vector = vec![0.5_f32; 1_536];
            let mut index = 0_u64;
            while !stop.load(Ordering::Acquire) {
                let body = json!({
                    "jsonrpc": "2.0",
                    "id": index + 1000,
                    "method": "tools/call",
                    "params": {
                        "name": "memory_record",
                        "arguments": {
                            "agent_id": "soak-persist",
                            "content": format!("persistent soak record {index}"),
                            "vector": vector,
                        }
                    }
                })
                .to_string();
                let started = Instant::now();
                match post(&address, &body, Some(&session_id), "soak-persist").await {
                    Ok(response) if response.status == 200 && response.rpc_ok => {
                        counters
                            .persistent_write_completed
                            .fetch_add(1, Ordering::Relaxed);
                        counters
                            .persistent_write_latencies
                            .lock()
                            .expect("persistent latency mutex is not poisoned")
                            .push(nanos(started.elapsed()));
                    }
                    _ => {
                        counters.errors.fetch_add(1, Ordering::Relaxed);
                    }
                }
                index += 1;
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        });
    }
    for (worker, session_id) in sessions.into_iter().enumerate() {
        let address = address.clone();
        let stop = stop.clone();
        let counters = counters.clone();
        tasks.spawn(async move {
            tokio::time::sleep(Duration::from_millis(worker as u64 * 10)).await;
            while !stop.load(Ordering::Acquire) {
                let started = Instant::now();
                let result = post(
                    &address,
                    TOOLS_LIST,
                    Some(&session_id),
                    &format!("agent-{:02}", worker % AGENTS),
                )
                .await;
                match result {
                    Ok(response) if response.status == 200 => {
                        counters.http_completed.fetch_add(1, Ordering::Relaxed);
                        counters
                            .http_latencies
                            .lock()
                            .expect("HTTP latency mutex is not poisoned")
                            .push(nanos(started.elapsed()));
                    }
                    _ => {
                        counters.errors.fetch_add(1, Ordering::Relaxed);
                    }
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
    }

    tokio::time::sleep(Duration::from_secs(warmup_seconds)).await;
    counters.http_completed.store(0, Ordering::Release);
    counters.native_completed.store(0, Ordering::Release);
    counters
        .persistent_write_completed
        .store(0, Ordering::Release);
    counters.errors.store(0, Ordering::Release);
    counters
        .http_latencies
        .lock()
        .expect("HTTP latency mutex is not poisoned")
        .clear();
    counters
        .native_latencies
        .lock()
        .expect("native latency mutex is not poisoned")
        .clear();
    counters
        .persistent_write_latencies
        .lock()
        .expect("persistent latency mutex is not poisoned")
        .clear();

    let measured_started = Instant::now();
    let mut samples = Vec::new();
    while measured_started.elapsed() < Duration::from_secs(duration_seconds) {
        let remaining =
            Duration::from_secs(duration_seconds).saturating_sub(measured_started.elapsed());
        tokio::time::sleep(remaining.min(Duration::from_secs(SAMPLE_INTERVAL_SECONDS))).await;
        let elapsed = measured_started.elapsed().as_secs().min(duration_seconds);
        samples.push(resource_sample(
            &address,
            server_pid,
            elapsed,
            &counters,
            persistent_mode,
        )?);
    }

    stop.store(true, Ordering::Release);
    while let Some(joined) = tasks.join_next().await {
        joined?;
    }
    native.join().map_err(|_| "native soak worker panicked")??;

    let result = evaluate(&samples, &counters, workers, persistent_mode)?;
    Ok(Artifact {
        schema_version: if persistent_mode { 3 } else { 2 },
        commit: command_output("git", &["rev-parse", "HEAD"]),
        hardware: Hardware {
            kernel: command_output("uname", &["-sr"]),
            architecture: std::env::consts::ARCH.to_owned(),
            logical_cpus: std::thread::available_parallelism().map_or(1, usize::from),
        },
        protocol: Protocol {
            endpoint: address,
            server_pid,
            warmup_seconds,
            measured_seconds: duration_seconds,
            http_workers: workers,
            agents: AGENTS,
            request_pacing_milliseconds_per_worker: 1_000,
            sample_interval_seconds: SAMPLE_INTERVAL_SECONDS,
            percentile_definition: "nearest-rank over each one-minute window",
            fd_steady_allowance: workers as i64 + 8,
            persistent_write_interval_ms: persistent_mode.then_some(100),
        },
        samples,
        result,
    })
}

fn start_native_worker(
    stop: Arc<AtomicBool>,
    counters: Arc<Counters>,
) -> thread::JoinHandle<Result<(), String>> {
    thread::spawn(move || {
        let mut store = MemoryStore::new(MemoryStoreConfig {
            max_records: 512,
            max_cache_entries: 4_096,
            max_vector_dimensions: 128,
            max_retrieve_limit: 10,
            hot_tier: None,
        })
        .map_err(|error| error.to_string())?;
        let mut index = 0_usize;
        while !stop.load(Ordering::Acquire) {
            let agent = format!("agent-{:02}", index % AGENTS);
            let started = Instant::now();
            let result = match index % 4 {
                0 => store
                    .record(RecordInput::new(&agent, format!("soak record {index}")))
                    .map(|_| ()),
                1 => store.retrieve(&agent, None, 10).map(|_| ()),
                2 => store
                    .cache_put(
                        ToolCallCacheKey::new(&agent, "soak-tool", json!({"slot": index % 128})),
                        json!({"value": index}),
                        Duration::from_secs(300),
                    )
                    .map(|_| ()),
                _ => store
                    .cache_get(&ToolCallCacheKey::new(
                        &agent,
                        "soak-tool",
                        json!({"slot": index.saturating_sub(2) % 128}),
                    ))
                    .map(|_| ()),
            };
            if result.is_ok() {
                counters.native_completed.fetch_add(1, Ordering::Relaxed);
                counters
                    .native_latencies
                    .lock()
                    .expect("native latency mutex is not poisoned")
                    .push(nanos(started.elapsed()));
            } else {
                counters.errors.fetch_add(1, Ordering::Relaxed);
            }
            index = index.wrapping_add(1);
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    })
}

fn resource_sample(
    address: &str,
    server_pid: u32,
    elapsed_seconds: u64,
    counters: &Counters,
    persistent_mode: bool,
) -> Result<ResourceSample, Box<dyn std::error::Error>> {
    let process_id = std::process::id();
    let http = take_latencies(&counters.http_latencies);
    let native = take_latencies(&counters.native_latencies);
    let persistent = persistent_mode.then(|| take_latencies(&counters.persistent_write_latencies));
    Ok(ResourceSample {
        elapsed_seconds,
        server_rss_kib: rss_kib(server_pid)?,
        harness_rss_kib: rss_kib(process_id)?,
        server_cpu_ticks: cpu_ticks(server_pid)?,
        harness_cpu_ticks: cpu_ticks(process_id)?,
        server_in_flight_requests: in_flight_requests(address),
        server_open_fds: open_fds(server_pid)?,
        harness_open_fds: open_fds(process_id)?,
        http_completed: counters.http_completed.load(Ordering::Acquire),
        native_completed: counters.native_completed.load(Ordering::Acquire),
        errors: counters.errors.load(Ordering::Acquire),
        http_latency: summarize(http.clone(), 60_000_000_000)?,
        native_latency: summarize(native.clone(), 60_000_000_000)?,
        http_latency_samples_ns: http,
        native_latency_samples_ns: native,
        persistent_write_completed: persistent_mode
            .then(|| counters.persistent_write_completed.load(Ordering::Acquire)),
        persistent_write_latency_samples_ns: persistent,
        server_max_shard_queue_depth: persistent_mode
            .then(|| max_shard_queue_depth(address))
            .flatten(),
        server_allocator_in_use_bytes: persistent_mode
            .then(|| scalar_metric(address, "sqring_allocator_in_use_bytes"))
            .flatten(),
        server_allocator_reserved_bytes: persistent_mode
            .then(|| scalar_metric(address, "sqring_allocator_reserved_bytes"))
            .flatten(),
    })
}

fn take_latencies(samples: &Mutex<Vec<u64>>) -> Vec<u64> {
    std::mem::take(&mut *samples.lock().expect("latency mutex is not poisoned"))
}

fn evaluate(
    samples: &[ResourceSample],
    counters: &Counters,
    workers: usize,
    persistent_mode: bool,
) -> Result<SoakResult, Box<dyn std::error::Error>> {
    let first = samples.first().ok_or("soak produced no resource samples")?;
    let last = samples.last().ok_or("soak produced no resource samples")?;
    let exact_errors = counters.errors.load(Ordering::Acquire);
    let server_fd_delta = last.server_open_fds as i64 - first.server_open_fds as i64;
    let harness_fd_delta = last.harness_open_fds as i64 - first.harness_open_fds as i64;
    let server_rss_slope = least_squares_slope(samples, |sample| sample.server_rss_kib);
    let harness_rss_slope = least_squares_slope(samples, |sample| sample.harness_rss_kib);
    let latency_ratio =
        last.http_latency.p99_9_ns as f64 / first.http_latency.p99_9_ns.max(1) as f64;
    let latency_delta = last.http_latency.p99_9_ns as i64 - first.http_latency.p99_9_ns as i64;
    let material_latency_drift =
        latency_drift_is_material(first.http_latency.p99_9_ns, last.http_latency.p99_9_ns);
    let allowance = workers as i64 + 8;
    let criteria = vec![
        format!("errors == 0: {exact_errors}"),
        format!("server fd delta <= {allowance}: {server_fd_delta}"),
        format!("harness fd delta <= 8: {harness_fd_delta}"),
        format!("server RSS slope <= 1024 KiB/min: {server_rss_slope:.3}"),
        format!("harness RSS slope <= 1024 KiB/min: {harness_rss_slope:.3}"),
        format!(
            "latency observation (material when >2x and >1 ms absolute): ratio={latency_ratio:.3} delta_ns={latency_delta} material={material_latency_drift}"
        ),
    ];
    let safety_passed = exact_errors == 0
        && server_fd_delta <= allowance
        && harness_fd_delta <= 8
        && server_rss_slope <= 1_024.0
        && harness_rss_slope <= 1_024.0;
    Ok(SoakResult {
        safety_passed,
        material_latency_drift_observed: material_latency_drift,
        exact_http_completed: counters.http_completed.load(Ordering::Acquire),
        exact_native_completed: counters.native_completed.load(Ordering::Acquire),
        exact_persistent_write_completed: persistent_mode
            .then(|| counters.persistent_write_completed.load(Ordering::Acquire)),
        exact_errors,
        server_rss_slope_kib_per_minute: server_rss_slope,
        harness_rss_slope_kib_per_minute: harness_rss_slope,
        server_fd_delta,
        harness_fd_delta,
        first_to_last_http_p99_9_ratio: latency_ratio,
        first_to_last_http_p99_9_delta_ns: latency_delta,
        criteria,
    })
}

fn latency_drift_is_material(first_ns: u64, last_ns: u64) -> bool {
    let ratio = last_ns as f64 / first_ns.max(1) as f64;
    let absolute_increase = last_ns.saturating_sub(first_ns);
    ratio > 2.0 && absolute_increase > 1_000_000
}

fn least_squares_slope(samples: &[ResourceSample], value: impl Fn(&ResourceSample) -> u64) -> f64 {
    if samples.len() < 2 {
        return 0.0;
    }
    let points = samples
        .iter()
        .map(|sample| (sample.elapsed_seconds as f64 / 60.0, value(sample) as f64))
        .collect::<Vec<_>>();
    let x_mean = points.iter().map(|point| point.0).sum::<f64>() / points.len() as f64;
    let y_mean = points.iter().map(|point| point.1).sum::<f64>() / points.len() as f64;
    let numerator = points
        .iter()
        .map(|point| (point.0 - x_mean) * (point.1 - y_mean))
        .sum::<f64>();
    let denominator = points
        .iter()
        .map(|point| (point.0 - x_mean).powi(2))
        .sum::<f64>();
    if denominator == 0.0 {
        0.0
    } else {
        numerator / denominator
    }
}

async fn post(
    address: &str,
    body: &str,
    session_id: Option<&str>,
    agent_id: &str,
) -> io::Result<HttpResponse> {
    let mut stream = TcpStream::connect(address).await?;
    let mut request = format!(
        "POST /mcp HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nX-SQRing-Agent-Id: {agent_id}\r\nContent-Length: {}\r\n",
        body.len()
    );
    if let Some(session_id) = session_id {
        request.push_str("Mcp-Session-Id: ");
        request.push_str(session_id);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    request.push_str(body);
    stream.write_all(request.as_bytes()).await?;
    stream.shutdown().await?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await?;
    parse_response(&response)
}

fn parse_response(bytes: &[u8]) -> io::Result<HttpResponse> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "response is not UTF-8"))?;
    let (headers, body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "response lacks headers"))?;
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|status| status.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "response lacks status"))?;
    let session_id = headers.lines().skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("mcp-session-id")
            .then(|| value.trim().to_owned())
    });
    let rpc_ok = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .is_some_and(|value| {
            value.get("error").is_none()
                && value.get("result").is_some_and(|result| {
                    result.get("isError").and_then(serde_json::Value::as_bool) != Some(true)
                })
        });
    Ok(HttpResponse {
        status,
        session_id,
        rpc_ok,
    })
}

fn rss_kib(pid: u32) -> Result<u64, Box<dyn std::error::Error>> {
    let status = fs::read_to_string(format!("/proc/{pid}/status"))?;
    status
        .lines()
        .find_map(|line| {
            line.strip_prefix("VmRSS:")?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .ok_or_else(|| "process status omitted VmRSS".into())
}

fn cpu_ticks(pid: u32) -> Result<u64, Box<dyn std::error::Error>> {
    let status = fs::read_to_string(format!("/proc/{pid}/stat"))?;
    parse_cpu_ticks(&status)
}

fn in_flight_requests(address: &str) -> Option<u64> {
    let url = format!("http://{address}/metrics");
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--max-time",
            "2",
            &url,
        ])
        .output()
        .ok()?;
    output.status.success().then_some(())?;
    let body = String::from_utf8(output.stdout).ok()?;
    body.lines().find_map(|line| {
        line.strip_prefix("sqring_in_flight_requests ")?
            .parse::<u64>()
            .ok()
    })
}

fn max_shard_queue_depth(address: &str) -> Option<u64> {
    let url = format!("http://{address}/metrics");
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--max-time",
            "2",
            &url,
        ])
        .output()
        .ok()?;
    output.status.success().then_some(())?;
    let body = String::from_utf8(output.stdout).ok()?;
    body.lines()
        .filter(|line| line.starts_with("sqring_shard_queue_depth{"))
        .filter_map(|line| line.split_whitespace().last()?.parse::<u64>().ok())
        .max()
}

fn scalar_metric(address: &str, name: &str) -> Option<u64> {
    let url = format!("http://{address}/metrics");
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--max-time",
            "2",
            &url,
        ])
        .output()
        .ok()?;
    output.status.success().then_some(())?;
    let body = String::from_utf8(output.stdout).ok()?;
    body.lines().find_map(|line| {
        line.strip_prefix(name)?
            .strip_prefix(' ')?
            .parse::<u64>()
            .ok()
    })
}

fn parse_cpu_ticks(status: &str) -> Result<u64, Box<dyn std::error::Error>> {
    // `comm` is parenthesized and may itself contain spaces. After the last
    // closing parenthesis, field 3 is index 0; utime/stime are fields 14/15.
    let (_, remaining) = status.rsplit_once(") ").ok_or("malformed process stat")?;
    let fields = remaining.split_whitespace().collect::<Vec<_>>();
    let user = fields
        .get(11)
        .ok_or("process stat omitted utime")?
        .parse::<u64>()?;
    let system = fields
        .get(12)
        .ok_or("process stat omitted stime")?
        .parse::<u64>()?;
    Ok(user.saturating_add(system))
}

fn open_fds(pid: u32) -> Result<u64, Box<dyn std::error::Error>> {
    Ok(fs::read_dir(format!("/proc/{pid}/fd"))?.count() as u64)
}

fn env_u64(name: &str, default: u64) -> Result<u64, Box<dyn std::error::Error>> {
    match std::env::var(name) {
        Ok(value) => Ok(value.parse()?),
        Err(std::env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(error.into()),
    }
}

fn env_usize(name: &str, default: usize) -> Result<usize, Box<dyn std::error::Error>> {
    match std::env::var(name) {
        Ok(value) => Ok(value.parse()?),
        Err(std::env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(error.into()),
    }
}

fn nanos(duration: Duration) -> u64 {
    duration.as_nanos().min(u128::from(u64::MAX)) as u64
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

const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"goal11-soak","version":"1.0"}}}"#;
const TOOLS_LIST: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_soak_requires_a_successful_json_rpc_tool_result() {
        let ok = parse_response(b"HTTP/1.1 200 OK\r\nMcp-Session-Id: session\r\n\r\n{\"jsonrpc\":\"2.0\",\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"ok\"}]}}")
            .unwrap();
        assert_eq!(ok.session_id.as_deref(), Some("session"));
        assert!(ok.rpc_ok);
        let error = parse_response(b"HTTP/1.1 200 OK\r\n\r\n{\"jsonrpc\":\"2.0\",\"result\":{\"isError\":true,\"content\":[]}}")
            .unwrap();
        assert!(!error.rpc_ok);
        let malformed = parse_response(b"HTTP/1.1 200 OK\r\n\r\nnot-json").unwrap();
        assert!(!malformed.rpc_ok);
    }

    #[test]
    fn least_squares_reports_exact_linear_growth() {
        let summary = summarize(vec![1], 1).unwrap();
        let samples = (1..=4)
            .map(|minute| ResourceSample {
                elapsed_seconds: minute * 60,
                server_rss_kib: minute * 100,
                harness_rss_kib: 1,
                server_cpu_ticks: 1,
                harness_cpu_ticks: 1,
                server_in_flight_requests: Some(0),
                server_open_fds: 1,
                harness_open_fds: 1,
                http_completed: 1,
                native_completed: 1,
                errors: 0,
                http_latency: summary.clone(),
                native_latency: summary.clone(),
                http_latency_samples_ns: vec![1],
                native_latency_samples_ns: vec![1],
                persistent_write_completed: None,
                persistent_write_latency_samples_ns: None,
                server_max_shard_queue_depth: None,
                server_allocator_in_use_bytes: None,
                server_allocator_reserved_bytes: None,
            })
            .collect::<Vec<_>>();
        assert!(
            (least_squares_slope(&samples, |sample| sample.server_rss_kib) - 100.0).abs()
                < f64::EPSILON
        );
    }

    #[test]
    fn latency_drift_requires_relative_and_absolute_significance() {
        assert!(!latency_drift_is_material(500_000, 1_200_000));
        assert!(!latency_drift_is_material(10_000_000, 19_000_000));
        assert!(latency_drift_is_material(1_000_000, 2_100_001));
    }

    #[test]
    fn cpu_ticks_parser_handles_spaces_in_process_name() {
        let stat = "42 (sqring worker) S 0 0 0 0 0 0 0 0 0 0 17 23 0 0";
        assert_eq!(parse_cpu_ticks(stat).unwrap(), 40);
    }
}
