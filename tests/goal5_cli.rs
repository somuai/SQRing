use futures_lite::future::block_on;
use serde_json::{json, Value};
use sqring_gateway::{StdioUpstream, Upstream};
use std::{
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_iouring-mcp-redis")
}

fn everything_entrypoint() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mcp-everything/node_modules/@modelcontextprotocol/server-everything/dist/index.js");
    assert!(
        path.is_file(),
        "Goal 5 fixture is missing; run npm ci in tests/fixtures/mcp-everything"
    );
    path.display().to_string()
}

fn response(messages: &[Value]) -> &Value {
    messages
        .iter()
        .rev()
        .find(|message| message.get("result").is_some() || message.get("error").is_some())
        .unwrap()
}

fn initialize() -> Value {
    json!({
        "jsonrpc":"2.0", "id":1, "method":"initialize",
        "params":{"protocolVersion":"2025-06-18","capabilities":{},
        "clientInfo":{"name":"goal5-cli-test","version":"0.1.0"}}
    })
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_everything_http() -> (ChildGuard, String) {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new("node")
        .arg(everything_entrypoint())
        .arg("streamableHttp")
        .env("PORT", port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect_timeout(&address, Duration::from_millis(50)).is_err() {
        assert!(
            Instant::now() < deadline,
            "Everything HTTP fixture did not start"
        );
        thread::sleep(Duration::from_millis(10));
    }
    (ChildGuard(child), format!("http://127.0.0.1:{port}/mcp"))
}

#[test]
fn standalone_default_and_gateway_cli_modes_are_both_live() {
    let standalone: Arc<dyn Upstream> =
        Arc::new(StdioUpstream::spawn(binary(), &[], Duration::from_secs(5)).unwrap());
    let initialized = block_on(standalone.exchange(initialize())).unwrap();
    assert_eq!(
        response(&initialized)
            .pointer("/result/serverInfo/name")
            .and_then(Value::as_str),
        Some("iouring-mcp-redis")
    );
    assert_eq!(
        response(&initialized)
            .pointer("/result/protocolVersion")
            .and_then(Value::as_str),
        Some("2024-11-05")
    );
    let standalone_tools = block_on(standalone.exchange(json!({
        "jsonrpc":"2.0","id":2,"method":"tools/list","params":{}
    })))
    .unwrap();
    let standalone_names = response(&standalone_tools)
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .map(|tool| tool.get("name").and_then(Value::as_str).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        standalone_names,
        [
            "redis_set",
            "redis_get",
            "redis_del",
            "redis_hset",
            "redis_hget",
            "bench_compare"
        ]
    );

    let gateway_args = vec![
        "--gateway-upstream-stdio".into(),
        "node".into(),
        "--gateway-upstream-arg".into(),
        everything_entrypoint(),
        "--gateway-upstream-arg".into(),
        "stdio".into(),
    ];
    let gateway: Arc<dyn Upstream> =
        Arc::new(StdioUpstream::spawn(binary(), &gateway_args, Duration::from_secs(10)).unwrap());
    let initialized = block_on(gateway.exchange(initialize())).unwrap();
    assert_eq!(
        response(&initialized)
            .pointer("/result/serverInfo/name")
            .and_then(Value::as_str),
        Some("mcp-servers/everything")
    );
    block_on(gateway.exchange(json!({
        "jsonrpc":"2.0","method":"notifications/initialized","params":{}
    })))
    .unwrap();
    let tools = block_on(gateway.exchange(json!({
        "jsonrpc":"2.0","id":2,"method":"tools/list","params":{}
    })))
    .unwrap();
    let tools = response(&tools)
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .unwrap();
    assert!(tools
        .iter()
        .any(|tool| tool.get("name") == Some(&json!("echo"))));
    assert!(tools
        .iter()
        .any(|tool| tool.get("name") == Some(&json!("memory_record"))));
}

#[test]
fn gateway_cli_accepts_a_real_streamable_http_upstream() {
    let (_server, endpoint) = start_everything_http();
    let gateway: Arc<dyn Upstream> = Arc::new(
        StdioUpstream::spawn(
            binary(),
            &["--gateway-upstream-http".into(), endpoint],
            Duration::from_secs(10),
        )
        .unwrap(),
    );
    let initialized = block_on(gateway.exchange(initialize())).unwrap();
    assert_eq!(
        response(&initialized)
            .pointer("/result/serverInfo/name")
            .and_then(Value::as_str),
        Some("mcp-servers/everything")
    );
    block_on(gateway.exchange(json!({
        "jsonrpc":"2.0","method":"notifications/initialized","params":{}
    })))
    .unwrap();
    let called = block_on(gateway.exchange(json!({
        "jsonrpc":"2.0","id":2,"method":"tools/call",
        "params":{"name":"echo","arguments":{"message":"cli-http"}}
    })))
    .unwrap();
    assert_eq!(
        response(&called)
            .pointer("/result/content/0/text")
            .and_then(Value::as_str),
        Some("Echo: cli-http")
    );
}

#[test]
fn gateway_cli_recovers_native_memory_from_the_configured_directory() {
    let directory = tempfile::tempdir().unwrap();
    let args = vec![
        "--gateway-upstream-stdio".into(),
        "node".into(),
        "--gateway-upstream-arg".into(),
        everything_entrypoint(),
        "--gateway-upstream-arg".into(),
        "stdio".into(),
        "--native-memory-dir".into(),
        directory.path().display().to_string(),
    ];

    {
        let gateway: Arc<dyn Upstream> =
            Arc::new(StdioUpstream::spawn(binary(), &args, Duration::from_secs(10)).unwrap());
        block_on(gateway.exchange(initialize())).unwrap();
        block_on(gateway.exchange(json!({
            "jsonrpc":"2.0","method":"notifications/initialized","params":{}
        })))
        .unwrap();
        let recorded = block_on(gateway.exchange(json!({
            "jsonrpc":"2.0","id":30,"method":"tools/call",
            "params":{"name":"memory_record","arguments":{
                "agent_id":"persistent-cli-agent","content":"survives restart"
            }}
        })))
        .unwrap();
        assert_eq!(
            response(&recorded)
                .pointer("/result/structuredContent/id")
                .and_then(Value::as_u64),
            Some(1)
        );
    }

    let recovered: Arc<dyn Upstream> =
        Arc::new(StdioUpstream::spawn(binary(), &args, Duration::from_secs(10)).unwrap());
    block_on(recovered.exchange(initialize())).unwrap();
    block_on(recovered.exchange(json!({
        "jsonrpc":"2.0","method":"notifications/initialized","params":{}
    })))
    .unwrap();
    let retrieved = block_on(recovered.exchange(json!({
        "jsonrpc":"2.0","id":31,"method":"tools/call",
        "params":{"name":"memory_retrieve","arguments":{
            "agent_id":"persistent-cli-agent","limit":10
        }}
    })))
    .unwrap();
    assert_eq!(
        response(&retrieved)
            .pointer("/result/structuredContent/records/0/content")
            .and_then(Value::as_str),
        Some("survives restart")
    );
}
