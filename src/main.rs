mod bench;
mod http;
mod mcp;
mod resp;

use sqring_gateway::{CachePolicy, Gateway, HttpUpstream, RequestContext, StdioUpstream, Upstream};
use sqring_memory::{HotTierConfig, MemoryStoreConfig};
use sqring_shard::{ShardConfig, ShardedMemory};
use std::{
    collections::HashMap,
    io::{self, BufRead},
    num::NonZeroUsize,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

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
    cache_agent_id: String,
    cache_policies: HashMap<String, CachePolicy>,
    persistence_directory: Option<PathBuf>,
}

enum RunMode {
    Standalone(TransportMode),
    Gateway(GatewayOptions),
}

#[monoio::main(timer_enabled = true)]
async fn main() {
    let mode = match parse_run_mode(std::env::args().skip(1)) {
        Ok(mode) => mode,
        Err(error) => {
            eprintln!("{error}");
            return;
        }
    };

    match mode {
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
    }
}

async fn run_gateway_stdio(options: GatewayOptions) -> Result<(), String> {
    let upstream: Arc<dyn Upstream> = match options.upstream {
        GatewayUpstream::Stdio { program, args } => Arc::new(
            StdioUpstream::spawn(&program, &args, Duration::from_secs(30))
                .map_err(|error| error.to_string())?,
        ),
        GatewayUpstream::Http { endpoint } => Arc::new(
            HttpUpstream::new(endpoint, Duration::from_secs(30))
                .map_err(|error| error.to_string())?,
        ),
    };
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
    let shard_config = ShardConfig::for_available_cores(
        NonZeroUsize::new(1_024).expect("the queue capacity is nonzero"),
        memory_config,
    )
    .map_err(|error| error.to_string())?;
    let memory = match options.persistence_directory {
        Some(directory) => ShardedMemory::new_persistent(shard_config, directory),
        None => ShardedMemory::new(shard_config),
    }
    .map_err(|error| error.to_string())?;
    let gateway = Gateway::new(upstream, memory, options.cache_policies);
    let context = RequestContext {
        cache_agent_id: options.cache_agent_id,
    };

    let stdin = io::stdin();
    let mut handle = stdin.lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        match read_bounded_input_line(&mut handle, &mut line) {
            Ok(0) => break,
            Ok(_) => {
                let message: serde_json::Value = match serde_json::from_slice(&line) {
                    Ok(message) => message,
                    Err(_) => {
                        println!("{}", mcp::json_rpc_input_error(mcp::MALFORMED_JSON));
                        continue;
                    }
                };
                match gateway.handle(message.clone(), &context).await {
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
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                println!("{}", mcp::json_rpc_input_error(mcp::MALFORMED_JSON));
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(())
}

fn parse_run_mode(args: impl IntoIterator<Item = String>) -> Result<RunMode, String> {
    let args = args.into_iter().collect::<Vec<_>>();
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
    let mut cache_agent_id = "sqring-gateway".to_string();
    let mut cache_policies = HashMap::new();
    let mut persistence_directory = None;

    while let Some(argument) = args.next() {
        match argument.as_str() {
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
    match &mut upstream {
        GatewayUpstream::Stdio { args, .. } => *args = upstream_args,
        GatewayUpstream::Http { .. } if !upstream_args.is_empty() => {
            return Err("--gateway-upstream-arg applies only to stdio upstreams".into())
        }
        GatewayUpstream::Http { .. } => {}
    }
    Ok(GatewayOptions {
        upstream,
        cache_agent_id,
        cache_policies,
        persistence_directory,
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
        ])
        .unwrap();
        assert!(matches!(
            mode,
            RunMode::Gateway(options)
                if matches!(options.upstream, GatewayUpstream::Stdio { ref program, ref args }
                    if program == "node" && args == &["server.js"])
                    && options.cache_policies.len() == 1
                    && options.persistence_directory.as_deref()
                        == Some(std::path::Path::new("/tmp/sqring-native"))
        ));
    }
}
