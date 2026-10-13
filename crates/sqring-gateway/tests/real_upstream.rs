use futures_lite::future::block_on;
use serde_json::{json, Value};
use sqring_gateway::{
    memory_tools, CachePolicy, Gateway, HttpUpstream, RequestContext, StdioUpstream, Upstream,
};
use sqring_memory::MemoryStoreConfig;
use sqring_shard::{ShardConfig, ShardedMemory};
use std::{
    collections::HashMap,
    net::{SocketAddr, TcpListener, TcpStream},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const EVERYTHING_VERSION: &str = "2026.7.4";

fn fixture_entrypoint() -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/mcp-everything/node_modules/@modelcontextprotocol/server-everything/dist/index.js");
    assert!(
        path.is_file(),
        "official Everything fixture {EVERYTHING_VERSION} is absent; run npm ci --ignore-scripts in tests/fixtures/mcp-everything"
    );
    path
}

fn memory() -> ShardedMemory {
    ShardedMemory::new(ShardConfig {
        shard_count: NonZeroUsize::new(1).unwrap(),
        queue_capacity: NonZeroUsize::new(64).unwrap(),
        capacity_limits: Default::default(),
        memory: MemoryStoreConfig {
            max_records: 64,
            max_cache_entries: 64,
            max_vector_dimensions: 64,
            max_retrieve_limit: 64,
            hot_tier: None,
        },
    })
    .unwrap()
}

fn stdio_upstream() -> Arc<dyn Upstream> {
    Arc::new(
        StdioUpstream::spawn(
            "node",
            &[fixture_entrypoint().display().to_string(), "stdio".into()],
            Duration::from_secs(5),
        )
        .unwrap(),
    )
}

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}

fn initialize(id: u64) -> Value {
    request(
        id,
        "initialize",
        json!({
            "protocolVersion":"2025-06-18", "capabilities":{},
            "clientInfo":{"name":"sqring-goal5-test","version":"0.1.0"}
        }),
    )
}

fn response(messages: &[Value]) -> &Value {
    messages
        .iter()
        .rev()
        .find(|message| message.get("result").is_some() || message.get("error").is_some())
        .expect("an MCP response is present")
}

fn call(id: u64, name: &str, arguments: Value) -> Value {
    request(id, "tools/call", json!({"name":name,"arguments":arguments}))
}

fn context() -> RequestContext {
    RequestContext {
        cache_agent_id: "integration-agent".into(),
        correlation_id: "integration-correlation".into(),
    }
}

fn initialize_upstream(upstream: &Arc<dyn Upstream>, id: u64) {
    let initialized = block_on(upstream.exchange(initialize(id))).unwrap();
    assert_eq!(
        response(&initialized)
            .pointer("/result/serverInfo/name")
            .and_then(Value::as_str),
        Some("mcp-servers/everything")
    );
    block_on(upstream.exchange(json!({
        "jsonrpc":"2.0","method":"notifications/initialized","params":{}
    })))
    .unwrap();
}

#[test]
fn stdio_adapter_relays_progress_notification_before_tool_response() {
    let upstream = StdioUpstream::spawn(
        "node",
        &[fixture_entrypoint().display().to_string(), "stdio".into()],
        Duration::from_secs(5),
    )
    .unwrap();
    let notifications = upstream
        .subscribe_unsolicited()
        .expect("stdio supports unsolicited relay");
    let initialized = block_on(upstream.exchange(initialize(1))).unwrap();
    assert!(response(&initialized).get("result").is_some());
    block_on(upstream.exchange(json!({
        "jsonrpc":"2.0","method":"notifications/initialized","params":{}
    })))
    .unwrap();
    let list_changed = notifications
        .recv_timeout(Duration::from_secs(5))
        .expect("idle notifications use the dedicated relay");
    assert_eq!(
        list_changed.get("method").and_then(Value::as_str),
        Some("notifications/tools/list_changed")
    );
    let completed = block_on(upstream.exchange(request(
        2,
        "tools/call",
        json!({
            "name":"trigger-long-running-operation",
            "arguments":{"duration":0.02,"steps":1},
            "_meta":{"progressToken":"goal5-progress"}
        }),
    )))
    .unwrap();
    assert!(response(&completed)
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .is_some_and(|text| text.starts_with("Long running operation completed")));
    let progress_index = completed
        .iter()
        .position(|message| message.get("method") == Some(&json!("notifications/progress")))
        .expect("the progress notification is bundled with the request it precedes");
    let response_index = completed
        .iter()
        .position(|message| message.get("id") == Some(&json!(2)))
        .expect("the correlated response is present");
    assert!(progress_index < response_index);
    assert_eq!(
        completed[progress_index].pointer("/params/progressToken"),
        Some(&json!("goal5-progress"))
    );
}

#[test]
fn stdio_gateway_preserves_real_third_party_tools_and_calls_and_injects_memory() {
    let direct = stdio_upstream();
    let proxied_upstream = stdio_upstream();
    initialize_upstream(&direct, 1);
    let gateway = Gateway::new(proxied_upstream, memory(), HashMap::new());
    let gateway_initialize = block_on(gateway.handle(initialize(1), &context())).unwrap();
    assert_eq!(
        response(&gateway_initialize)
            .pointer("/result/serverInfo/name")
            .and_then(Value::as_str),
        Some("mcp-servers/everything")
    );
    block_on(gateway.handle(
        json!({"jsonrpc":"2.0","method":"notifications/initialized","params":{}}),
        &context(),
    ))
    .unwrap();

    let direct_list = block_on(direct.exchange(request(2, "tools/list", json!({})))).unwrap();
    let gateway_list =
        block_on(gateway.handle(request(2, "tools/list", json!({})), &context())).unwrap();
    let direct_tools = response(&direct_list)
        .pointer("/result/tools")
        .unwrap()
        .as_array()
        .unwrap();
    let all_gateway_tools = response(&gateway_list)
        .pointer("/result/tools")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(&all_gateway_tools[..direct_tools.len()], direct_tools);
    assert_eq!(&all_gateway_tools[direct_tools.len()..], &memory_tools());

    let echo = call(3, "echo", json!({"message":"sqring-transparent"}));
    let direct_echo = block_on(direct.exchange(echo.clone())).unwrap();
    let gateway_echo = block_on(gateway.handle(echo, &context())).unwrap();
    assert_eq!(
        response(&gateway_echo).get("result"),
        response(&direct_echo).get("result")
    );

    for (id, name, arguments) in [
        (7, "get-structured-content", json!({"location":"Chicago"})),
        (8, "get-tiny-image", json!({})),
        (9, "get-sum", json!({"a":"not-a-number","b":2})),
    ] {
        let request = call(id, name, arguments);
        let direct_result = block_on(direct.exchange(request.clone())).unwrap();
        let gateway_result = block_on(gateway.handle(request, &context())).unwrap();
        assert_eq!(
            response(&gateway_result).get("result"),
            response(&direct_result).get("result"),
            "result mismatch for {name}"
        );
        assert_eq!(
            response(&gateway_result).get("error"),
            response(&direct_result).get("error"),
            "error mismatch for {name}"
        );
    }

    let direct_resources =
        block_on(direct.exchange(request(4, "resources/list", json!({})))).unwrap();
    let gateway_resources =
        block_on(gateway.handle(request(4, "resources/list", json!({})), &context())).unwrap();
    assert_eq!(
        response(&gateway_resources).get("result"),
        response(&direct_resources).get("result")
    );

    let recorded = block_on(gateway.handle(
        call(
            5,
            "memory_record",
            json!({
                "agent_id":"memory-agent", "content":"gateway-backed episode"
            }),
        ),
        &context(),
    ))
    .unwrap();
    assert_eq!(
        response(&recorded)
            .pointer("/result/structuredContent/id")
            .and_then(Value::as_u64),
        Some(1)
    );
    let retrieved = block_on(gateway.handle(
        call(
            6,
            "memory_retrieve",
            json!({
                "agent_id":"memory-agent", "limit":10
            }),
        ),
        &context(),
    ))
    .unwrap();
    assert_eq!(
        response(&retrieved)
            .pointer("/result/structuredContent/records/0/content")
            .and_then(Value::as_str),
        Some("gateway-backed episode")
    );
}

#[test]
fn opt_in_cache_measures_real_latency_drop_and_unmarked_tool_is_never_cached() {
    let upstream = stdio_upstream();
    let memory = memory();
    let shard = memory.shard_for_agent("integration-agent");
    let mut policies = HashMap::new();
    policies.insert(
        "trigger-long-running-operation".into(),
        CachePolicy {
            ttl: Duration::from_secs(60),
        },
    );
    let gateway = Gateway::new(upstream, memory.clone(), policies);
    let initialized = block_on(gateway.handle(initialize(1), &context())).unwrap();
    assert!(response(&initialized).get("result").is_some());
    block_on(gateway.handle(
        json!({
            "jsonrpc":"2.0","method":"notifications/initialized","params":{}
        }),
        &context(),
    ))
    .unwrap();

    let slow_call = call(
        2,
        "trigger-long-running-operation",
        json!({"duration":0.2,"steps":1}),
    );
    let before_miss = memory.snapshot(shard).unwrap().processed;
    let miss_started = Instant::now();
    let miss = block_on(gateway.handle(slow_call.clone(), &context())).unwrap();
    let miss_elapsed = miss_started.elapsed();
    let after_miss = memory.snapshot(shard).unwrap().processed;
    let hit_started = Instant::now();
    let hit = block_on(gateway.handle(slow_call, &context())).unwrap();
    let hit_elapsed = hit_started.elapsed();
    let after_hit = memory.snapshot(shard).unwrap().processed;
    assert_eq!(after_miss - before_miss, 2, "miss performs lookup + put");
    assert_eq!(after_hit - after_miss, 1, "hit performs lookup only");
    assert_eq!(response(&hit).get("result"), response(&miss).get("result"));
    assert!(
        hit_elapsed * 2 < miss_elapsed,
        "cache miss={miss_elapsed:?}, hit={hit_elapsed:?}"
    );
    eprintln!(
        "Goal 5 cache measurement: miss={miss_elapsed:?}, hit={hit_elapsed:?}, drop={:?}",
        miss_elapsed.saturating_sub(hit_elapsed)
    );

    let before = memory.snapshot(shard).unwrap().processed;
    let toggle = call(3, "toggle-simulated-logging", json!({}));
    let first = block_on(gateway.handle(toggle.clone(), &context())).unwrap();
    let second = block_on(gateway.handle(toggle, &context())).unwrap();
    let first_text = response(&first)
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .unwrap();
    let second_text = response(&second)
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .unwrap();
    assert!(first_text.starts_with("Started simulated"));
    assert!(second_text.starts_with("Stopped simulated"));
    assert_eq!(memory.snapshot(shard).unwrap().processed, before);
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn start_http_server() -> (ChildGuard, String) {
    let port = free_port();
    let child = Command::new("node")
        .arg(fixture_entrypoint())
        .arg("streamableHttp")
        .env("PORT", port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect_timeout(&addr, Duration::from_millis(50)).is_err() {
        assert!(
            Instant::now() < deadline,
            "Everything HTTP server did not become ready"
        );
        thread::sleep(Duration::from_millis(10));
    }
    (ChildGuard(child), format!("http://127.0.0.1:{port}/mcp"))
}

#[test]
fn http_gateway_preserves_real_streamable_http_passthrough() {
    let (_server, endpoint) = start_http_server();
    let direct: Arc<dyn Upstream> =
        Arc::new(HttpUpstream::new(&endpoint, Duration::from_secs(5)).unwrap());
    let proxied_http = Arc::new(HttpUpstream::new(&endpoint, Duration::from_secs(5)).unwrap());
    let notifications = proxied_http
        .subscribe_unsolicited()
        .expect("HTTP connector supports a GET SSE relay");
    let proxied: Arc<dyn Upstream> = proxied_http;
    initialize_upstream(&direct, 1);
    let gateway = Gateway::new(proxied, memory(), HashMap::new());
    let initialized = block_on(gateway.handle(initialize(1), &context())).unwrap();
    assert!(response(&initialized).get("result").is_some());
    block_on(gateway.handle(
        json!({
            "jsonrpc":"2.0","method":"notifications/initialized","params":{}
        }),
        &context(),
    ))
    .unwrap();
    let list_changed = notifications
        .recv_timeout(Duration::from_secs(5))
        .expect("HTTP GET SSE receives server-initiated notifications");
    assert_eq!(
        list_changed.get("method").and_then(Value::as_str),
        Some("notifications/tools/list_changed")
    );

    let direct_list = block_on(direct.exchange(request(2, "tools/list", json!({})))).unwrap();
    let gateway_list =
        block_on(gateway.handle(request(2, "tools/list", json!({})), &context())).unwrap();
    let direct_tools = response(&direct_list)
        .pointer("/result/tools")
        .unwrap()
        .as_array()
        .unwrap();
    let gateway_tools = response(&gateway_list)
        .pointer("/result/tools")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(&gateway_tools[..direct_tools.len()], direct_tools);
    assert_eq!(&gateway_tools[direct_tools.len()..], &memory_tools());

    let echo = call(3, "echo", json!({"message":"http-transparent"}));
    let direct_echo = block_on(direct.exchange(echo.clone())).unwrap();
    let gateway_echo = block_on(gateway.handle(echo, &context())).unwrap();
    assert_eq!(
        response(&gateway_echo).get("result"),
        response(&direct_echo).get("result")
    );
}
