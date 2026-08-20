#![cfg(unix)]

use std::{
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

fn reserve_address() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

fn write_config(directory: &TempDir, address: SocketAddr) -> std::path::PathBuf {
    let path = directory.path().join("config.json");
    fs::write(
        &path,
        serde_json::to_vec_pretty(&serde_json::json!({
            "version": 1,
            "listen": address.to_string(),
            "listen_backlog": 8,
            "max_connections": 2,
            "max_in_flight_requests": 1,
            "rate_limit": {
                "burst": 2,
                "tokens_per_second": 0.01,
                "max_agents": 4,
                "idle_ttl_seconds": 60
            },
            "shutdown": {"grace_seconds": 5},
            "shard_count": 1,
            "shard_queue_capacity": 8,
            "local_agent_id": "goal8-test"
        }))
        .unwrap(),
    )
    .unwrap();
    path
}

fn spawn_server(config: &std::path::Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_iouring-mcp-redis"))
        .args(["--config", config.to_str().unwrap()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn wait_ready(address: SocketAddr) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("production server did not start at {address}");
}

fn try_request(
    address: SocketAddr,
    path: &str,
    headers: &[(&str, &str)],
) -> std::io::Result<(u16, String)> {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n"
    )?;
    for (name, value) in headers {
        write!(stream, "{name}: {value}\r\n")?;
    }
    write!(stream, "\r\n")?;
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => bytes.extend_from_slice(&chunk[..read]),
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => break,
            Err(error) => return Err(error),
        }
    }
    let response = String::from_utf8(bytes)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "non-UTF-8 HTTP"))?;
    let status = response
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "no HTTP status"))?
        .parse()
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "bad HTTP status"))?;
    Ok((status, response))
}

fn request(address: SocketAddr, path: &str, headers: &[(&str, &str)]) -> (u16, String) {
    try_request(address, path, headers).unwrap()
}

#[test]
fn metrics_health_rate_limits_connection_backpressure_and_sigterm() {
    let directory = TempDir::new().unwrap();
    let address = reserve_address();
    let config = write_config(&directory, address);
    let mut child = spawn_server(&config);
    wait_ready(address);

    let (status, correlated) = request(
        address,
        "/livez",
        &[("x-sqring-correlation-id", "goal8-http-correlation")],
    );
    assert_eq!(status, 200);
    assert!(correlated.contains("x-sqring-correlation-id: goal8-http-correlation"));
    assert_eq!(request(address, "/readyz", &[]).0, 200);
    let (_, metrics) = request(address, "/metrics", &[]);
    for family in [
        "sqring_connections",
        "sqring_in_flight_requests",
        "sqring_shard_ready",
        "sqring_shard_processed",
        "sqring_shard_generation",
        "sqring_shard_restarts",
        "sqring_request_latency_seconds",
        "sqring_upstream_latency_seconds",
        "sqring_wal_write_latency_seconds",
        "sqring_snapshot_duration_seconds",
        "sqring_runtime_operations",
    ] {
        assert!(metrics.contains(family), "missing {family}: {metrics}");
    }

    let headers = [("x-sqring-agent-id", "tenant-a")];
    assert_eq!(request(address, "/mcp", &headers).0, 406);
    assert_eq!(request(address, "/mcp", &headers).0, 406);
    assert_eq!(request(address, "/mcp", &headers).0, 429);
    assert_ne!(
        request(address, "/mcp", &[("x-sqring-agent-id", "tenant-b")]).0,
        429
    );

    let mut slow = TcpStream::connect(address).unwrap();
    write!(
        slow,
        "POST /mcp HTTP/1.1\r\nHost: {address}\r\nContent-Length: 100\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nx-sqring-agent-id: slow-agent\r\n\r\n{{"
    )
    .unwrap();
    slow.flush().unwrap();
    thread::sleep(Duration::from_millis(50));
    assert_eq!(
        request(
            address,
            "/mcp",
            &[("x-sqring-agent-id", "queue-boundary-agent")]
        )
        .0,
        503
    );
    drop(slow);
    thread::sleep(Duration::from_millis(50));

    let held_a = TcpStream::connect(address).unwrap();
    let held_b = TcpStream::connect(address).unwrap();
    thread::sleep(Duration::from_millis(50));
    let burst = (0..64)
        .map(|_| thread::spawn(move || try_request(address, "/livez", &[])))
        .collect::<Vec<_>>();
    let outcomes = burst
        .into_iter()
        .map(|request| request.join().expect("client harness must not panic"))
        .collect::<Vec<_>>();
    let explicit_rejections = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, Ok((503, _))))
        .count();
    assert!(
        explicit_rejections > 0,
        "no explicit rejection: {outcomes:?}"
    );
    assert_eq!(outcomes.len(), 64);
    drop(held_a);
    drop(held_b);
    thread::sleep(Duration::from_millis(50));
    assert_eq!(request(address, "/livez", &[]).0, 200);
    let (_, settled_metrics) = request(address, "/metrics", &[]);
    assert!(
        settled_metrics
            .lines()
            .any(|line| line == "sqring_connections 1"),
        "metrics request should be the sole live connection: {settled_metrics}"
    );

    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "SIGTERM exit was {status}");
            break;
        }
        assert!(Instant::now() < deadline, "SIGTERM drain timed out");
        thread::sleep(Duration::from_millis(20));
    }
}
