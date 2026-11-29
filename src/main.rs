mod bench;
mod http;
mod init;
mod mcp;
mod native_memory;
mod production;
mod resp;
mod systemone_router;

use sqring_gateway::{CachePolicy, Gateway, HttpUpstream, RequestContext, StdioUpstream, Upstream};
use sqring_memory::{HotTierConfig, MemoryCapacityLimits, MemoryStoreConfig};
use sqring_shard::{ShardConfig, ShardedMemory};
use std::{
    collections::HashMap,
    io::{self, BufRead},
    num::NonZeroUsize,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use time::OffsetDateTime;
use tracing_subscriber::EnvFilter;

struct MetricsUpstream {
    inner: Arc<dyn Upstream>,
    metrics: production::AppMetrics,
    transport: &'static str,
}

impl Upstream for MetricsUpstream {
    fn exchange(
        &self,
        message: serde_json::Value,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<Vec<serde_json::Value>, sqring_gateway::GatewayError>,
                > + Send
                + '_,
        >,
    > {
        Box::pin(async move {
            let started = Instant::now();
            let result = self.inner.exchange(message).await;
            self.metrics
                .upstream_latency
                .with_label_values(&[self.transport])
                .observe(started.elapsed().as_secs_f64());
            result
        })
    }

    fn subscribe_unsolicited(&self) -> Option<flume::Receiver<serde_json::Value>> {
        self.inner.subscribe_unsolicited()
    }
}

const MAX_DOWNSTREAM_LINE_BYTES: usize = 4 * 1024 * 1024;

enum TransportMode {
    Stdio,
    Http { listen_addr: String },
}

enum GatewayUpstream {
    Stdio { program: String, args: Vec<String> },
    Http { endpoint: String },
}

struct GatewayOptions {
    upstream: GatewayUpstream,
    abort_on_signal: bool,
    cache_agent_id: String,
    cache_policies: HashMap<String, CachePolicy>,
    persistence_directory: Option<PathBuf>,
    shard_count: Option<NonZeroUsize>,
    max_agents: Option<usize>,
    max_total_records: Option<usize>,
    max_total_bytes: Option<usize>,
}

enum RunMode {
    Standalone(TransportMode),
    Gateway(GatewayOptions),
    Configured(production::DeploymentConfig),
    Init(String),
}

#[monoio::main(timer_enabled = true)]
async fn main() {
    let mode = match parse_run_mode(std::env::args().skip(1)) {
        Ok(mode) => mode,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };

    match mode {
        RunMode::Init(snippet) => print!("{snippet}"),
        RunMode::Standalone(TransportMode::Stdio) => run_stdio().await,
        RunMode::Standalone(TransportMode::Http { listen_addr }) => {
            if let Err(error) = http::serve(&listen_addr).await {
                eprintln!("Streamable HTTP server failed: {error}");
            }
        }
        RunMode::Gateway(options) => {
            if let Err(error) = run_gateway_stdio(options).await {
                eprintln!("MCP gateway failed: {error}");
            }
        }
        RunMode::Configured(config) => {
            if let Err(error) = run_configured(config).await {
                eprintln!("SQRing production server failed: {error}");
                std::process::exit(1);
            }
        }
    }
}

async fn run_configured(config: production::DeploymentConfig) -> Result<(), String> {
    let filter = config
        .tracing_filter
        .clone()
        .unwrap_or_else(|| "info".to_owned());
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(EnvFilter::try_new(filter).map_err(|error| error.to_string())?)
        .try_init()
        .map_err(|error| format!("failed to initialize tracing: {error}"))?;

    let metrics = production::AppMetrics::new().map_err(|error| error.to_string())?;
    let admission = production::AdmissionController::new(&config, metrics.clone());
    let queue_capacity = NonZeroUsize::new(config.shard_queue_capacity)
        .ok_or_else(|| "shard_queue_capacity must be positive".to_owned())?;
    let shard_count = config.shard_count.unwrap_or(1);
    let memory_config = MemoryStoreConfig {
        max_records: config.memory.max_records_per_agent,
        max_cache_entries: config.memory.max_cache_entries,
        max_vector_dimensions: config.memory.max_vector_dimensions,
        max_retrieve_limit: config.memory.max_retrieve_limit,
        hot_tier: Some(HotTierConfig {
            max_record_entries: config.memory.hot_record_entries,
            max_tool_entries: config.memory.hot_tool_entries,
            time_to_live: Duration::from_secs(config.memory.hot_ttl_seconds),
        }),
    };
    let shard_config = ShardConfig {
        shard_count: NonZeroUsize::new(shard_count)
            .ok_or_else(|| "shard_count must be positive".to_owned())?,
        queue_capacity,
        memory: memory_config,
        capacity_limits: MemoryCapacityLimits {
            max_agents: config.memory.max_agents,
            max_total_records: config.memory.max_total_records,
            max_total_bytes: config.memory.max_total_bytes,
        },
    };
    let shards = match &config.native_memory_dir {
        Some(directory) => Some(
            ShardedMemory::new_persistent(shard_config, directory)
                .map_err(|error| error.to_string())?,
        ),
        None => Some(ShardedMemory::new(shard_config).map_err(|error| error.to_string())?),
    };
    for index in 0..shards.as_ref().map_or(0, ShardedMemory::shard_count) {
        let label = index.to_string();
        let persistence = sqring_persist::persistence_metrics();
        let _ = persistence.wal_write_latency.with_label_values(&[&label]);
        let _ = persistence.snapshot_duration.with_label_values(&[&label]);
    }
    let accepting = Arc::new(AtomicBool::new(true));
    let health_shards = shards.clone();
    let health_metrics = metrics.clone();
    let health_accepting = accepting.clone();
    let readiness = Arc::new(move || {
        if !health_accepting.load(Ordering::Acquire) {
            return false;
        }
        health_shards.as_ref().is_none_or(|shards| {
            let mut all_ready = true;
            for index in 0..shards.shard_count() {
                let label = index.to_string();
                let shard = sqring_shard::ShardId(index);
                health_metrics
                    .shard_queue_depth
                    .with_label_values(&[&label])
                    .set(
                        shards
                            .queue_depth(shard)
                            .unwrap_or(0)
                            .min(i64::MAX as usize) as i64,
                    );
                let ready = match shards.snapshot(shard) {
                    Ok(snapshot) => {
                        health_metrics
                            .shard_ready
                            .with_label_values(&[&label])
                            .set(i64::from(snapshot.ready));
                        health_metrics
                            .shard_processed
                            .with_label_values(&[&label])
                            .set(snapshot.processed.min(i64::MAX as u64) as i64);
                        health_metrics
                            .shard_generation
                            .with_label_values(&[&label])
                            .set(snapshot.generation.min(i64::MAX as u64) as i64);
                        health_metrics
                            .shard_restarts
                            .with_label_values(&[&label])
                            .set(snapshot.restarts.min(i64::MAX as u64) as i64);
                        snapshot.ready
                    }
                    Err(_) => {
                        health_metrics
                            .shard_ready
                            .with_label_values(&[&label])
                            .set(0);
                        false
                    }
                };
                all_ready &= ready;
            }
            all_ready
        })
    });
    let control = production::HttpControl::new(metrics.clone(), admission.clone(), readiness);

    let terminate = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGTERM, terminate.clone())
        .map_err(|error| error.to_string())?;
    signal_hook::flag::register(signal_hook::consts::SIGINT, terminate.clone())
        .map_err(|error| error.to_string())?;
    let (shutdown_tx, shutdown_rx) = flume::bounded(1);
    let signal_flag = terminate.clone();
    let signal_accepting = accepting.clone();
    monoio::spawn(async move {
        while !signal_flag.load(Ordering::Acquire) {
            monoio::time::sleep(Duration::from_millis(20)).await;
        }
        signal_accepting.store(false, Ordering::Release);
        let _ = shutdown_tx.send_async(()).await;
    });

    http::serve_controlled(
        &config.listen,
        config.listen_backlog,
        control,
        shutdown_rx,
        shards
            .as_ref()
            .expect("startup constructed native shards")
            .clone(),
    )
    .await
    .map_err(|error| error.to_string())?;

    let deadline = Instant::now() + Duration::from_secs(config.shutdown.grace_seconds);
    while admission.counts() != (0, 0) && Instant::now() < deadline {
        monoio::time::sleep(Duration::from_millis(10)).await;
    }
    if admission.counts() != (0, 0) {
        metrics
            .shutdown_events
            .with_label_values(&["deadline_exceeded"])
            .inc();
        return Err("graceful shutdown deadline exceeded while draining requests".into());
    }
    if config.native_memory_dir.is_some() {
        if let Some(shards) = &shards {
            for index in 0..shards.shard_count() {
                let started = Instant::now();
                shards
                    .snapshot_shard(sqring_shard::ShardId(index), OffsetDateTime::now_utc())
                    .await
                    .map_err(|error| error.to_string())?;
                tracing::info!(
                    shard = index,
                    elapsed_seconds = started.elapsed().as_secs_f64(),
                    "published shutdown snapshot"
                );
            }
        }
    }
    metrics
        .shutdown_events
        .with_label_values(&["drained"])
        .inc();
    tracing::info!("graceful shutdown drained requests and flushed native WAL");
    drop(shards);
    Ok(())
}

async fn run_gateway_stdio(options: GatewayOptions) -> Result<(), String> {
    let metrics = production::AppMetrics::new().map_err(|error| error.to_string())?;
    let (raw_upstream, transport): (Arc<dyn Upstream>, &'static str) = match options.upstream {
        GatewayUpstream::Stdio { program, args } => (
            Arc::new(
                StdioUpstream::spawn(&program, &args, Duration::from_secs(30))
                    .map_err(|error| error.to_string())?,
            ),
            "stdio",
        ),
        GatewayUpstream::Http { endpoint } => (
            Arc::new(
                HttpUpstream::new(endpoint, Duration::from_secs(30))
                    .map_err(|error| error.to_string())?,
            ),
            "http",
        ),
    };
    let upstream: Arc<dyn Upstream> = Arc::new(MetricsUpstream {
        inner: raw_upstream,
        metrics,
        transport,
    });
    let unsolicited = upstream.subscribe_unsolicited();
    if let Some(unsolicited) = unsolicited {
        std::thread::spawn(move || {
            while let Ok(message) = unsolicited.recv() {
                println!("{message}");
            }
        });
    }
    let memory_config = MemoryStoreConfig {
        max_records: 10_000,
        max_cache_entries: 10_000,
        max_vector_dimensions: 4_096,
        max_retrieve_limit: 1_000,
        hot_tier: Some(HotTierConfig {
            max_record_entries: 1_024,
            max_tool_entries: 1_024,
            time_to_live: Duration::from_secs(300),
        }),
    };
    let mut shard_config = ShardConfig::for_available_cores(
        NonZeroUsize::new(1_024).expect("the queue capacity is nonzero"),
        memory_config,
    )
    .map_err(|error| error.to_string())?;
    if let Some(count) = options.shard_count {
        shard_config.shard_count = count;
    }
    if let Some(limit) = options.max_agents {
        shard_config.capacity_limits.max_agents = limit;
    }
    if let Some(limit) = options.max_total_records {
        shard_config.capacity_limits.max_total_records = limit;
    }
    if let Some(limit) = options.max_total_bytes {
        shard_config.capacity_limits.max_total_bytes = limit;
    }
    let persistence_enabled = options.persistence_directory.is_some();
    let memory = match options.persistence_directory {
        Some(directory) => ShardedMemory::new_persistent(shard_config, directory),
        None => ShardedMemory::new(shard_config),
    }
    .map_err(|error| error.to_string())?;
    let gateway = Gateway::new(upstream, memory.clone(), options.cache_policies);
    let cache_agent_id = options.cache_agent_id;
    let (input_tx, input_rx) = flume::bounded::<io::Result<Vec<u8>>>(128);
    std::thread::spawn(move || {
        let stdin = io::stdin();
        let mut handle = stdin.lock();
        loop {
            let mut line = Vec::new();
            let result = read_bounded_input_line(&mut handle, &mut line);
            let ended = matches!(result, Ok(0));
            if input_tx.send(result.map(|_| line)).is_err() || ended {
                break;
            }
        }
    });
    let terminate = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGTERM, terminate.clone())
        .map_err(|error| error.to_string())?;
    signal_hook::flag::register(signal_hook::consts::SIGINT, terminate.clone())
        .map_err(|error| error.to_string())?;
    let (signal_tx, signal_rx) = flume::bounded(1);
    let signal_flag = terminate.clone();
    monoio::spawn(async move {
        while !signal_flag.load(Ordering::Acquire) {
            monoio::time::sleep(Duration::from_millis(20)).await;
        }
        let _ = signal_tx.send_async(()).await;
    });

    let mut received_signal = false;
    loop {
        if terminate.load(Ordering::Acquire) {
            received_signal = true;
            break;
        }
        let input = monoio::select! {
            input = input_rx.recv_async() => Some(input),
            _ = signal_rx.recv_async() => {
                received_signal = true;
                None
            },
        };
        let Some(input) = input else { break };
        match input {
            Ok(Ok(line)) if line.is_empty() => break,
            Ok(Ok(line)) => {
                let message: serde_json::Value = match serde_json::from_slice(&line) {
                    Ok(message) => message,
                    Err(_) => {
                        println!("{}", mcp::json_rpc_input_error(mcp::MALFORMED_JSON));
                        continue;
                    }
                };
                let context = RequestContext {
                    cache_agent_id: cache_agent_id.clone(),
                    correlation_id: uuid::Uuid::new_v4().to_string(),
                };
                let result = if options.abort_on_signal {
                    monoio::select! {
                        _ = signal_rx.recv_async() => None,
                        result = gateway.handle(message.clone(), &context) => Some(result),
                    }
                } else {
                    Some(gateway.handle(message.clone(), &context).await)
                };
                let Some(result) = result else {
                    received_signal = true;
                    break;
                };
                match result {
                    Ok(messages) => {
                        for message in messages {
                            println!("{message}");
                        }
                    }
                    Err(error) => {
                        if message.get("id").is_some() {
                            println!(
                                "{}",
                                serde_json::json!({
                                    "jsonrpc":"2.0",
                                    "id":message.get("id").cloned().unwrap_or(serde_json::Value::Null),
                                    "error":{"code":-32603,"message":error.to_string()}
                                })
                            );
                        }
                    }
                }
            }
            Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => {
                println!("{}", mcp::json_rpc_input_error(mcp::MALFORMED_JSON));
            }
            Ok(Err(error)) => return Err(error.to_string()),
            Err(_) => break,
        }
    }
    if received_signal && persistence_enabled {
        for index in 0..memory.shard_count() {
            memory
                .snapshot_shard(sqring_shard::ShardId(index), OffsetDateTime::now_utc())
                .await
                .map_err(|error| error.to_string())?;
        }
    }
    if received_signal && options.abort_on_signal {
        eprintln!("SQRing cooperative gateway shutdown complete");
    } else if received_signal {
        eprintln!("SQRing graceful shutdown drained gateway calls and flushed native WAL");
    }
    Ok(())
}

fn parse_run_mode(args: impl IntoIterator<Item = String>) -> Result<RunMode, String> {
    let args = args.into_iter().collect::<Vec<_>>();
    if args.first().is_some_and(|argument| argument == "init") {
        return init::render(
            &args[1..],
            &std::env::current_exe().map_err(|e| e.to_string())?,
        )
        .map(RunMode::Init);
    }
    if args.first().is_some_and(|argument| argument == "--config") {
        if args.len() != 2 {
            return Err("--config requires exactly one JSON path".into());
        }
        return production::DeploymentConfig::load(std::path::Path::new(&args[1]))
            .map(RunMode::Configured);
    }
    if args.iter().any(|argument| {
        matches!(
            argument.as_str(),
            "--gateway-upstream-stdio" | "--gateway-upstream-http"
        )
    }) {
        parse_gateway_options(args).map(RunMode::Gateway)
    } else {
        parse_transport_mode(args).map(RunMode::Standalone)
    }
}

fn parse_gateway_options(args: Vec<String>) -> Result<GatewayOptions, String> {
    let mut args = args.into_iter();
    let mut upstream = None;
    let mut upstream_args = Vec::new();
    let mut abort_on_signal = false;
    let mut cache_agent_id = "sqring-gateway".to_string();
    let mut cache_policies = HashMap::new();
    let mut persistence_directory = None;
    let mut shard_count = None;
    let mut max_agents = None;
    let mut max_total_records = None;
    let mut max_total_bytes = None;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--gateway-abort-on-signal" if !abort_on_signal => abort_on_signal = true,
            "--gateway-upstream-stdio" => {
                let program = args
                    .next()
                    .ok_or_else(|| "--gateway-upstream-stdio requires PROGRAM".to_string())?;
                if upstream
                    .replace(GatewayUpstream::Stdio {
                        program,
                        args: Vec::new(),
                    })
                    .is_some()
                {
                    return Err("exactly one gateway upstream is allowed".into());
                }
            }
            "--gateway-upstream-arg" => upstream_args.push(
                args.next()
                    .ok_or_else(|| "--gateway-upstream-arg requires VALUE".to_string())?,
            ),
            "--gateway-upstream-http" => {
                let endpoint = args
                    .next()
                    .ok_or_else(|| "--gateway-upstream-http requires URL".to_string())?;
                if upstream
                    .replace(GatewayUpstream::Http { endpoint })
                    .is_some()
                {
                    return Err("exactly one gateway upstream is allowed".into());
                }
            }
            "--gateway-agent-id" => {
                cache_agent_id = args
                    .next()
                    .ok_or_else(|| "--gateway-agent-id requires ID".to_string())?;
            }
            "--gateway-shards" => {
                let value = args.next().ok_or("--gateway-shards requires COUNT")?;
                shard_count = Some(
                    NonZeroUsize::new(
                        value
                            .parse::<usize>()
                            .map_err(|_| "--gateway-shards requires a positive integer")?,
                    )
                    .ok_or("--gateway-shards requires a positive integer")?,
                );
            }
            "--gateway-max-agents" | "--gateway-max-records" | "--gateway-max-bytes" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{argument} requires COUNT"))?;
                let limit = value
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("{argument} requires a positive integer"))?;
                match argument.as_str() {
                    "--gateway-max-agents" => max_agents = Some(limit),
                    "--gateway-max-records" => max_total_records = Some(limit),
                    _ => max_total_bytes = Some(limit),
                }
            }
            "--gateway-cache-tool" => {
                let policy = args
                    .next()
                    .ok_or_else(|| "--gateway-cache-tool requires NAME=TTL_MS".to_string())?;
                let (name, ttl) = policy
                    .split_once('=')
                    .ok_or_else(|| "cache policy must be NAME=TTL_MS".to_string())?;
                let ttl_ms = ttl
                    .parse::<u64>()
                    .map_err(|_| "cache TTL must be a positive integer".to_string())?;
                if name.is_empty() || ttl_ms == 0 {
                    return Err("cache policy requires a non-empty name and positive TTL".into());
                }
                cache_policies.insert(
                    name.to_owned(),
                    CachePolicy {
                        ttl: Duration::from_millis(ttl_ms),
                    },
                );
            }
            "--native-memory-dir" => {
                let directory = args
                    .next()
                    .ok_or_else(|| "--native-memory-dir requires PATH".to_string())?;
                if directory.is_empty() {
                    return Err("--native-memory-dir requires a non-empty path".into());
                }
                if persistence_directory
                    .replace(PathBuf::from(directory))
                    .is_some()
                {
                    return Err("--native-memory-dir may be specified only once".into());
                }
            }
            "--transport" | "--listen" => {
                return Err("gateway mode currently serves downstream MCP over stdio".into())
            }
            _ => return Err(format!("unknown gateway argument: {argument}")),
        }
    }

    let mut upstream = upstream.ok_or_else(|| "a gateway upstream is required".to_string())?;
    if abort_on_signal
        && (!matches!(&upstream, GatewayUpstream::Stdio { .. })
            || persistence_directory.is_some()
            || !cache_policies.is_empty())
    {
        return Err(
            "--gateway-abort-on-signal requires an ephemeral uncached stdio upstream".into(),
        );
    }
    match &mut upstream {
        GatewayUpstream::Stdio { args, .. } => *args = upstream_args,
        GatewayUpstream::Http { .. } if !upstream_args.is_empty() => {
            return Err("--gateway-upstream-arg applies only to stdio upstreams".into())
        }
        GatewayUpstream::Http { .. } => {}
    }
    Ok(GatewayOptions {
        upstream,
        abort_on_signal,
        cache_agent_id,
        cache_policies,
        persistence_directory,
        shard_count,
        max_agents,
        max_total_records,
        max_total_bytes,
    })
}

async fn run_stdio() {
    let stdin = io::stdin();
    let mut handle = stdin.lock();
    let mut line = Vec::new();

    loop {
        line.clear();
        match read_bounded_input_line(&mut handle, &mut line) {
            Ok(0) => break,
            Ok(_) => {
                let response = match std::str::from_utf8(&line) {
                    Ok(line_str) if line_str.trim().is_empty() => None,
                    Ok(line_str) => mcp::handle_request(line_str.trim()).await,
                    Err(_) => Some(mcp::json_rpc_input_error(mcp::MALFORMED_JSON)),
                };
                if let Some(response) = response {
                    println!("{}", serde_json::to_string(&response).unwrap());
                }
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                println!("{}", mcp::json_rpc_input_error(mcp::MALFORMED_JSON));
            }
            Err(_) => break,
        }
    }
}

fn read_bounded_input_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<usize> {
    let mut consumed = 0_usize;
    let mut oversized = false;
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            break;
        }
        let take = buffer
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(buffer.len(), |position| position + 1);
        consumed = consumed.saturating_add(take);
        if !oversized {
            let remaining = (MAX_DOWNSTREAM_LINE_BYTES + 1).saturating_sub(line.len());
            line.extend_from_slice(&buffer[..take.min(remaining)]);
            oversized = line.len() > MAX_DOWNSTREAM_LINE_BYTES;
        }
        let ended = buffer[..take].last() == Some(&b'\n');
        reader.consume(take);
        if ended {
            break;
        }
    }
    if oversized {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "downstream JSON-RPC line exceeds 4 MiB",
        ))
    } else {
        Ok(consumed)
    }
}

fn parse_transport_mode(args: impl IntoIterator<Item = String>) -> Result<TransportMode, String> {
    let mut transport = "stdio".to_string();
    let mut listen_addr = "127.0.0.1:3000".to_string();
    let mut args = args.into_iter();

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--transport" => {
                transport = args
                    .next()
                    .ok_or_else(|| "--transport requires stdio or http".to_string())?;
            }
            "--listen" => {
                listen_addr = args
                    .next()
                    .ok_or_else(|| "--listen requires HOST:PORT".to_string())?;
            }
            "--help" | "-h" => {
                return Err(
                    "usage: iouring-mcp-redis [--transport stdio|http] [--listen HOST:PORT]"
                        .to_string(),
                );
            }
            _ => return Err(format!("unknown argument: {argument}")),
        }
    }

    match transport.as_str() {
        "stdio" => Ok(TransportMode::Stdio),
        "http" => Ok(TransportMode::Http { listen_addr }),
        _ => Err(format!("unsupported transport: {transport}")),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        parse_run_mode, parse_transport_mode, read_bounded_input_line, GatewayUpstream, RunMode,
        TransportMode, MAX_DOWNSTREAM_LINE_BYTES,
    };

    #[test]
    fn stdio_remains_the_default_transport() {
        assert!(matches!(
            parse_transport_mode(Vec::<String>::new()),
            Ok(TransportMode::Stdio)
        ));
    }

    #[test]
    fn http_transport_requires_explicit_selection() {
        let mode = parse_transport_mode(vec![
            "--transport".to_string(),
            "http".to_string(),
            "--listen".to_string(),
            "127.0.0.1:3210".to_string(),
        ])
        .unwrap();
        assert!(matches!(
            mode,
            TransportMode::Http { listen_addr } if listen_addr == "127.0.0.1:3210"
        ));
    }

    #[test]
    fn downstream_line_limit_discards_the_complete_oversized_frame() {
        let mut input = vec![b'x'; MAX_DOWNSTREAM_LINE_BYTES + 10];
        input.extend_from_slice(b"\n{}\n");
        let mut reader = std::io::BufReader::new(std::io::Cursor::new(input));
        let mut line = Vec::new();
        assert!(read_bounded_input_line(&mut reader, &mut line).is_err());
        line.clear();
        assert_eq!(read_bounded_input_line(&mut reader, &mut line).unwrap(), 3);
        assert_eq!(line, b"{}\n");
    }

    #[test]
    fn gateway_mode_accepts_stdio_and_strict_cache_policies() {
        let mode = parse_run_mode(vec![
            "--gateway-upstream-stdio".into(),
            "node".into(),
            "--gateway-upstream-arg".into(),
            "server.js".into(),
            "--gateway-cache-tool".into(),
            "echo=5000".into(),
            "--native-memory-dir".into(),
            "/tmp/sqring-native".into(),
            "--gateway-shards".into(),
            "4".into(),
            "--gateway-max-agents".into(),
            "11".into(),
            "--gateway-max-records".into(),
            "1000".into(),
            "--gateway-max-bytes".into(),
            "1001".into(),
        ])
        .unwrap();
        assert!(matches!(
            mode,
            RunMode::Gateway(options)
                if matches!(options.upstream, GatewayUpstream::Stdio { ref program, ref args }
                    if program == "node" && args == &["server.js"])
                    && options.cache_policies.len() == 1
                    && !options.abort_on_signal
                    && options.persistence_directory.as_deref()
                        == Some(std::path::Path::new("/tmp/sqring-native"))
                    && options.shard_count == std::num::NonZeroUsize::new(4)
                    && options.max_agents == Some(11)
                    && options.max_total_records == Some(1000)
                    && options.max_total_bytes == Some(1001)
        ));
    }

    #[test]
    fn cooperative_abort_requires_ephemeral_uncached_stdio() {
        let run = |args: &[&str]| parse_run_mode(args.iter().copied().map(str::to_owned));
        assert!(matches!(
            run(&["--gateway-upstream-stdio", "fixture", "--gateway-abort-on-signal"]),
            Ok(RunMode::Gateway(options)) if options.abort_on_signal
        ));
        for extra in [
            ["--native-memory-dir", "/tmp/sqring-native"],
            ["--gateway-cache-tool", "echo=5000"],
        ] {
            let mut args = vec![
                "--gateway-upstream-stdio",
                "fixture",
                "--gateway-abort-on-signal",
            ];
            args.extend(extra);
            assert!(run(&args).is_err());
        }
        assert!(run(&[
            "--gateway-upstream-http",
            "http://127.0.0.1:1",
            "--gateway-abort-on-signal"
        ])
        .is_err());
    }

    #[test]
    fn gateway_rejects_zero_or_invalid_topology_limits() {
        for (option, value) in [
            ("--gateway-shards", "0"),
            ("--gateway-shards", "abc"),
            ("--gateway-max-agents", "0"),
            ("--gateway-max-records", "abc"),
            ("--gateway-max-bytes", "0"),
        ] {
            let parsed = parse_run_mode(vec![
                "--gateway-upstream-stdio".into(),
                "node".into(),
                option.into(),
                value.into(),
            ]);
            assert!(parsed.is_err(), "{option}={value} must fail");
        }
    }
}
