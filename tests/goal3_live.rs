use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, Write},
    process::{Child, Command, Stdio},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::Barrier,
    task::JoinSet,
};

const INITIALIZE_HTTP: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"goal-3-live-test","version":"1.0"}}}"#;
const INITIALIZE_HTTP_2025_06_18: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"goal-11-inspector-test","version":"1.0"}}}"#;
const INITIALIZE_HTTP_2025_11_25: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"goal-11-inspector-test","version":"1.0"}}}"#;
const TOOLS_LIST: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#;
const INITIALIZE_BATCH: &str = r#"[{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"goal-3-live-test","version":"1.0"}}},{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}]"#;

struct RunningServer {
    child: Child,
    addr: String,
    _stderr: std::io::BufReader<std::process::ChildStderr>,
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Debug)]
struct RawResponse {
    status: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

#[derive(Debug)]
struct SweepResult {
    connections: usize,
    successes: usize,
    failures: usize,
    elapsed: Duration,
    p50: Duration,
    p95: Duration,
    p99: Duration,
    failure_details: Vec<SweepFailure>,
}

#[derive(Debug)]
struct SweepFailure {
    phase: &'static str,
    detail: String,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct WireBodySample {
    request_bytes: usize,
    response_bytes: usize,
    messages_on_connection: usize,
}

fn wire_samples() -> &'static Mutex<Vec<WireBodySample>> {
    static SAMPLES: OnceLock<Mutex<Vec<WireBodySample>>> = OnceLock::new();
    SAMPLES.get_or_init(|| Mutex::new(Vec::new()))
}

fn record_wire_sample(request_bytes: usize, response_bytes: usize) {
    if std::env::var_os("SQRING_GOAL9_MCP_SIZE_ARTIFACT").is_some() {
        wire_samples()
            .lock()
            .expect("wire-sample mutex is not poisoned")
            .push(WireBodySample {
                request_bytes,
                response_bytes,
                // Goal 3 deliberately uses one request per live HTTP
                // connection. Keep this observed transport property in the
                // artifact because it is decisive for multishot receive.
                messages_on_connection: 1,
            });
    }
}

fn percentile_usize(sorted: &[usize], percentile: f64) -> usize {
    let index = ((sorted.len() - 1) as f64 * percentile).ceil() as usize;
    sorted[index]
}

fn write_goal9_message_size_artifact() {
    let Some(path) = std::env::var_os("SQRING_GOAL9_MCP_SIZE_ARTIFACT") else {
        return;
    };
    let samples = wire_samples()
        .lock()
        .expect("wire-sample mutex is not poisoned")
        .clone();
    assert!(
        !samples.is_empty(),
        "Goal 9 wire measurement captured no samples"
    );
    let mut requests = samples
        .iter()
        .map(|sample| sample.request_bytes)
        .collect::<Vec<_>>();
    let mut responses = samples
        .iter()
        .map(|sample| sample.response_bytes)
        .collect::<Vec<_>>();
    requests.sort_unstable();
    responses.sort_unstable();
    let summary = serde_json::json!({
        "transport": "goal-3-live-streamable-http",
        "connections": samples.len(),
        "messages_per_connection": {
            "min": 1,
            "max": samples.iter().map(|sample| sample.messages_on_connection).max().unwrap(),
        },
        "request_body_bytes": {
            "count": requests.len(),
            "min": requests[0],
            "p50": percentile_usize(&requests, 0.50),
            "p95": percentile_usize(&requests, 0.95),
            "p99": percentile_usize(&requests, 0.99),
            "max": requests[requests.len() - 1],
            "total": requests.iter().sum::<usize>(),
        },
        "response_body_bytes": {
            "count": responses.len(),
            "min": responses[0],
            "p50": percentile_usize(&responses, 0.50),
            "p95": percentile_usize(&responses, 0.95),
            "p99": percentile_usize(&responses, 0.99),
            "max": responses[responses.len() - 1],
            "total": responses.iter().sum::<usize>(),
        },
        "samples": samples,
    });
    fs::write(
        &path,
        serde_json::to_vec_pretty(&summary).expect("Goal 9 summary serializes"),
    )
    .expect("Goal 9 message-size artifact writes");
    println!(
        "GOAL9_MCP_MESSAGE_SIZES connections={} request_p50={} request_p99={} request_max={} response_p50={} response_p99={} response_max={} messages_per_connection=1",
        samples.len(),
        percentile_usize(&requests, 0.50),
        percentile_usize(&requests, 0.99),
        requests[requests.len() - 1],
        percentile_usize(&responses, 0.50),
        percentile_usize(&responses, 0.99),
        responses[responses.len() - 1],
    );
}

#[test]
fn stdio_and_streamable_http_conform_on_initialize_and_tools_list() {
    let _guard = integration_test_lock();
    let stdio = run_stdio_conformance();
    assert_eq!(
        stdio[0]
            .pointer("/result/protocolVersion")
            .and_then(Value::as_str),
        Some("2024-11-05")
    );

    let server = start_http_server();
    let initialize = block_on(http_post(&server.addr, INITIALIZE_HTTP, None)).unwrap();
    assert_eq!(initialize.status, 200);
    let first_session_id = session_id(&initialize);
    let initialize_json: Value = serde_json::from_slice(&initialize.body).unwrap();
    assert_eq!(
        initialize_json
            .pointer("/result/protocolVersion")
            .and_then(Value::as_str),
        Some("2025-03-26")
    );

    let tools = block_on(http_post(&server.addr, TOOLS_LIST, Some(&first_session_id))).unwrap();
    assert_eq!(tools.status, 200);
    let http_tools: Value = serde_json::from_slice(&tools.body).unwrap();
    let redis_tools = stdio[1]["result"]["tools"].as_array().unwrap();
    let all_tools = http_tools["result"]["tools"].as_array().unwrap();
    assert_eq!(&all_tools[..redis_tools.len()], redis_tools);
    assert_eq!(
        &all_tools[redis_tools.len()..],
        sqring_gateway::memory_tools()
    );

    let batch_initialize = block_on(http_post(&server.addr, INITIALIZE_BATCH, None)).unwrap();
    assert_eq!(batch_initialize.status, 200);
    assert!(serde_json::from_slice::<Value>(&batch_initialize.body)
        .unwrap()
        .is_array());
    let batch_session_id = session_id(&batch_initialize);
    let response_only = block_on(http_post(
        &server.addr,
        r#"{"jsonrpc":"2.0","id":99,"result":{}}"#,
        Some(&batch_session_id),
    ))
    .unwrap();
    assert_eq!(response_only.status, 202);
}

#[test]
fn standalone_http_native_memory_survives_connections_and_sessions() {
    use serde_json::json;
    let _guard = integration_test_lock();
    let server = start_http_server();
    let initialize = block_on(http_post(&server.addr, INITIALIZE_HTTP, None)).unwrap();
    let first = session_id(&initialize);
    let second = session_id(&block_on(http_post(&server.addr, INITIALIZE_HTTP, None)).unwrap());
    let call = |session: &str, name: &str, arguments: Value| {
        let request = json!({"jsonrpc":"2.0", "id":42, "method":"tools/call",
            "params":{"name":name, "arguments":arguments}});
        let response =
            block_on(http_post(&server.addr, &request.to_string(), Some(session))).unwrap();
        assert_eq!(response.status, 200);
        let value: Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(value["id"], 42);
        value["result"].clone()
    };
    let record = call(
        &first,
        "memory_record",
        json!({"agent_id":"routing-verification",
        "content":"standalone HTTP probe", "vector":[1.0,0.0]}),
    );
    println!("HTTP_NATIVE_RECORD {record}");
    assert_eq!(record["structuredContent"]["vector_indexed"], true);
    let id = record["structuredContent"]["id"].as_u64().unwrap();
    let retrieved = call(
        &second,
        "memory_retrieve",
        json!({"agent_id":"routing-verification",
        "query_vector":[1.0,0.0], "limit":1}),
    );
    assert_eq!(retrieved["structuredContent"]["records"][0]["id"], id);
    assert_eq!(
        retrieved["structuredContent"]["records"][0]["similarity"],
        1.0
    );
    let other = call(&second, "memory_retrieve", json!({"agent_id":"other"}));
    assert_eq!(other["structuredContent"]["records"], json!([]));
    for arguments in [
        json!({}),
        json!({"agent_id":"a","content":"b","vector":null}),
        json!({"agent_id":"a","content":"b","vector":["bad"]}),
        json!({"agent_id":"routing-verification","content":"bad","vector":[1.0]}),
    ] {
        assert_eq!(call(&first, "memory_record", arguments)["isError"], true);
    }
    assert_eq!(
        call(&first, "redis_get", json!({}))["content"][0]["text"],
        "Missing key"
    );
    assert_eq!(
        call(&first, "not_a_tool", json!({}))["content"][0]["text"],
        "Unknown tool: not_a_tool"
    );
    let key = json!({"agent_id":"routing-verification","tool_name":"test","arguments":{"a":1}});
    let mut put = key.clone();
    put["result"] = json!({"answer":17});
    put["ttl_ms"] = json!(60_000);
    assert_eq!(
        call(&first, "memory_tool_call_cache_put", put)["structuredContent"]["replaced"],
        false
    );
    assert_eq!(
        call(&second, "memory_tool_call_cache_get", key.clone())["structuredContent"]["result"],
        json!({"answer":17})
    );
    assert_eq!(
        call(&second, "memory_tool_call_cache_delete", key.clone())["structuredContent"]["deleted"],
        true
    );
    assert_eq!(
        call(&first, "memory_tool_call_cache_get", key)["structuredContent"]["hit"],
        false
    );
    assert_eq!(
        call(
            &first,
            "memory_record_delete",
            json!({"agent_id":"routing-verification","record_id":id})
        )["structuredContent"]["deleted"],
        true
    );

    // Notifications execute mutations but contribute no response to a batch.
    let batch = json!([
        {"jsonrpc":"2.0","method":"tools/call","params":{"name":"memory_record","arguments":{"agent_id":"batch","content":"notification"}}},
        {"jsonrpc":"2.0","id":99,"method":"tools/call","params":{"name":"memory_retrieve","arguments":{"agent_id":"batch"}}}
    ]);
    let response = block_on(http_post(&server.addr, &batch.to_string(), Some(&first))).unwrap();
    let replies: Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(replies.as_array().unwrap().len(), 1);
    assert_eq!(replies[0]["id"], 99);
    assert_eq!(
        replies[0]["result"]["structuredContent"]["records"][0]["content"],
        "notification"
    );
}

#[test]
fn http_session_lifecycle_survives_abrupt_sse_disconnect_and_honors_delete() {
    let _guard = integration_test_lock();
    let server = start_http_server();
    let initialize = block_on(http_post(&server.addr, INITIALIZE_HTTP, None)).unwrap();
    let session_id = session_id(&initialize);

    block_on(async {
        let mut stream = TcpStream::connect(&server.addr).await.unwrap();
        let request = format!(
            "GET /mcp HTTP/1.1\r\nHost: {}\r\nAccept: text/event-stream\r\nMcp-Session-Id: {session_id}\r\nConnection: close\r\n\r\n",
            server.addr
        );
        stream.write_all(request.as_bytes()).await.unwrap();
    });
    std::thread::sleep(Duration::from_millis(350));

    let still_live = block_on(http_post(&server.addr, TOOLS_LIST, Some(&session_id))).unwrap();
    assert_eq!(still_live.status, 200);

    let deleted = block_on(http_request(
        &server.addr,
        "DELETE",
        &[("Mcp-Session-Id", &session_id)],
        &[],
    ))
    .unwrap();
    assert_eq!(deleted.status, 204);

    let expired = block_on(http_post(&server.addr, TOOLS_LIST, Some(&session_id))).unwrap();
    assert_eq!(expired.status, 404);
}

#[test]
fn http_transport_closes_after_one_response_even_when_keep_alive_is_requested() {
    let _guard = integration_test_lock();
    let server = start_http_server();
    let response = block_on(async {
        let mut stream = TcpStream::connect(&server.addr).await.unwrap();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: {}\r\nConnection: keep-alive\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{INITIALIZE_HTTP}",
            server.addr,
            INITIALIZE_HTTP.len(),
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        tokio::time::timeout(Duration::from_secs(2), stream.read_to_end(&mut response))
            .await
            .expect("server retained a keep-alive socket instead of closing after one response")
            .unwrap();
        response
    });
    assert_eq!(parse_response(&response).unwrap().status, 200);
}

#[test]
fn http_negotiates_2025_06_18_and_requires_its_version_header_after_initialize() {
    let _guard = integration_test_lock();
    let server = start_http_server();
    let initialize = block_on(http_post(&server.addr, INITIALIZE_HTTP_2025_06_18, None)).unwrap();
    assert_eq!(initialize.status, 200);
    let initialized: Value = serde_json::from_slice(&initialize.body).unwrap();
    assert_eq!(
        initialized
            .pointer("/result/protocolVersion")
            .and_then(Value::as_str),
        Some("2025-06-18")
    );
    let session_id = session_id(&initialize);

    let missing_version = block_on(http_post(&server.addr, TOOLS_LIST, Some(&session_id))).unwrap();
    assert_eq!(missing_version.status, 400);

    let versioned = block_on(http_request(
        &server.addr,
        "POST",
        &[
            ("Accept", "application/json, text/event-stream"),
            ("Content-Type", "application/json"),
            ("Mcp-Session-Id", &session_id),
            ("Mcp-Protocol-Version", "2025-06-18"),
        ],
        TOOLS_LIST.as_bytes(),
    ))
    .unwrap();
    assert_eq!(versioned.status, 200);
    assert!(serde_json::from_slice::<Value>(&versioned.body)
        .unwrap()
        .pointer("/result/tools")
        .is_some_and(Value::is_array));
}

#[test]
fn http_negotiates_2025_11_25_for_current_inspector_cli() {
    let _guard = integration_test_lock();
    let server = start_http_server();
    let initialize = block_on(http_post(&server.addr, INITIALIZE_HTTP_2025_11_25, None)).unwrap();
    assert_eq!(initialize.status, 200);
    let initialized: Value = serde_json::from_slice(&initialize.body).unwrap();
    assert_eq!(
        initialized
            .pointer("/result/protocolVersion")
            .and_then(Value::as_str),
        Some("2025-11-25")
    );
    let session_id = session_id(&initialize);
    let versioned = block_on(http_request(
        &server.addr,
        "POST",
        &[
            ("Accept", "application/json, text/event-stream"),
            ("Content-Type", "application/json"),
            ("Mcp-Session-Id", &session_id),
            ("Mcp-Protocol-Version", "2025-11-25"),
        ],
        TOOLS_LIST.as_bytes(),
    ))
    .unwrap();
    assert_eq!(versioned.status, 200);
}

#[test]
fn stdio_emits_parse_and_invalid_request_errors_then_continues() {
    let _guard = integration_test_lock();
    let responses = run_stdio_lines(
        b"\xff\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"\n{\"jsonrpc\":\"2.0\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\"}}\n",
    );

    assert_eq!(responses.len(), 4);
    assert_eq!(responses[0]["id"], Value::Null);
    assert_eq!(responses[0]["error"]["code"], -32700);
    assert_eq!(responses[0]["error"]["message"], "Malformed JSON");
    assert_eq!(responses[1]["id"], Value::Null);
    assert_eq!(responses[1]["error"]["code"], -32700);
    assert_eq!(responses[1]["error"]["message"], "Malformed JSON");
    assert_eq!(responses[2]["id"], Value::Null);
    assert_eq!(responses[2]["error"]["code"], -32600);
    assert_eq!(responses[2]["error"]["message"], "Invalid JSON-RPC request");
    assert_eq!(responses[3]["id"], 2);
    assert_eq!(
        responses[3]
            .pointer("/result/protocolVersion")
            .and_then(Value::as_str),
        Some("2024-11-05")
    );
}

#[test]
fn http_uses_the_same_parse_and_invalid_request_error_codes() {
    let _guard = integration_test_lock();
    let server = start_http_server();

    let malformed = block_on(http_post(&server.addr, "{", None)).unwrap();
    assert_eq!(malformed.status, 400);
    assert_eq!(json_error_code(&malformed), -32700);
    assert_eq!(json_error_message(&malformed), "Malformed JSON");

    let invalid_request = block_on(http_post(&server.addr, r#"{"jsonrpc":"2.0"}"#, None)).unwrap();
    assert_eq!(invalid_request.status, 400);
    assert_eq!(json_error_code(&invalid_request), -32600);
    assert_eq!(
        json_error_message(&invalid_request),
        "Invalid JSON-RPC request"
    );
}

#[test]
fn http_rejects_bad_origin_headers_bodies_and_json_rpc_without_crashing() {
    let _guard = integration_test_lock();
    let server = start_http_server();

    let invalid_json = block_on(http_post(&server.addr, "{", None)).unwrap();
    assert_eq!(invalid_json.status, 400);
    assert_eq!(json_error_message(&invalid_json), "Malformed JSON");

    let invalid_envelope = block_on(http_post(&server.addr, r#"{"jsonrpc":"2.0"}"#, None)).unwrap();
    assert_eq!(invalid_envelope.status, 400);
    assert_eq!(
        json_error_message(&invalid_envelope),
        "Invalid JSON-RPC request"
    );

    let missing_accept = block_on(http_request(
        &server.addr,
        "POST",
        &[("Content-Type", "application/json")],
        INITIALIZE_HTTP.as_bytes(),
    ))
    .unwrap();
    assert_eq!(missing_accept.status, 406);

    let forbidden_origin = block_on(http_request(
        &server.addr,
        "POST",
        &[
            ("Accept", "application/json, text/event-stream"),
            ("Content-Type", "application/json"),
            ("Origin", "https://attacker.example"),
        ],
        INITIALIZE_HTTP.as_bytes(),
    ))
    .unwrap();
    assert_eq!(forbidden_origin.status, 403);

    let oversized = block_on(http_request_with_declared_length(
        &server.addr,
        "POST",
        &[
            ("Accept", "application/json, text/event-stream"),
            ("Content-Type", "application/json"),
        ],
        1_048_577,
    ))
    .unwrap();
    assert_eq!(oversized.status, 413);

    let still_serving = block_on(http_post(&server.addr, INITIALIZE_HTTP, None)).unwrap();
    assert_eq!(still_serving.status, 200);
}

#[test]
fn idle_sse_connection_is_closed_after_the_bounded_lifetime() {
    let _guard = integration_test_lock();
    let server = start_http_server();
    let initialize = block_on(http_post(&server.addr, INITIALIZE_HTTP, None)).unwrap();
    let session_id = session_id(&initialize);

    let (response, elapsed) = block_on(async {
        let mut stream = TcpStream::connect(&server.addr).await.unwrap();
        let request = format!(
            "GET /mcp HTTP/1.1\r\nHost: {}\r\nAccept: text/event-stream\r\nMcp-Session-Id: {session_id}\r\nConnection: close\r\n\r\n",
            server.addr
        );
        let started = Instant::now();
        stream.write_all(request.as_bytes()).await.unwrap();

        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.unwrap();
        (response, started.elapsed())
    });

    let response = parse_response(&response).unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(
        response.headers.get("content-type").map(String::as_str),
        Some("text/event-stream")
    );
    assert!(response
        .body
        .windows(b": keepalive".len())
        .any(|window| window == b": keepalive"));
    assert!(
        elapsed >= Duration::from_millis(200),
        "server closed an idle SSE stream before its documented bounded lifetime: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "server did not release the idle SSE connection within a bounded interval: {elapsed:?}"
    );
}

#[test]
fn live_server_concurrency_sweep_uses_real_tcp_clients() {
    let _guard = integration_test_lock();
    wire_samples()
        .lock()
        .expect("wire-sample mutex is not poisoned")
        .clear();
    #[cfg(target_os = "linux")]
    if std::env::var_os("SQRING_ASSERT_IO_URING_SWEEP").is_some() {
        assert_eq!(
            monoio::utils::uring_capability(),
            monoio::utils::UringCapability::Available,
            "the guarded Linux sweep must exercise IoUringDriver, not FusionDriver fallback"
        );
    }
    let mut results = Vec::new();
    for connections in [10, 100, 1000, 2000, 4000, 8000] {
        // Use a fresh destination port at each level. The original harness
        // opened two TCP connections per client and accumulated 30,220
        // connections in one destination tuple; that exceeds macOS's default
        // 16,384-port ephemeral range independently of server behavior.
        let server = start_http_server();
        let result = block_on(run_sweep(&server.addr, connections));
        for failure in &result.failure_details {
            eprintln!(
                "Goal 3 live HTTP sweep failure: N={} phase={} detail={}",
                result.connections, failure.phase, failure.detail
            );
        }
        assert_eq!(
            result.failures, 0,
            "sweep at N={connections} failed: {result:?}"
        );
        assert_eq!(result.successes, connections);
        println!(
            "Goal 3 live HTTP sweep: N={} success={} errors={} elapsed_ms={} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3}",
            result.connections,
            result.successes,
            result.failures,
            result.elapsed.as_millis(),
            millis(result.p50),
            millis(result.p95),
            millis(result.p99),
        );
        results.push(result);
    }

    assert!(results
        .windows(2)
        .all(|pair| pair[1].connections > pair[0].connections));
    write_goal9_message_size_artifact();
}

/// The sweep itself intentionally opens thousands of sockets. Serialize live
/// server tests so unrelated local servers cannot make its error count flaky.
fn integration_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn run_stdio_conformance() -> Vec<Value> {
    run_stdio_lines(
        concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{},\"clientInfo\":{\"name\":\"goal-3-live-test\",\"version\":\"1.0\"}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n",
        )
        .as_bytes(),
    )
}

fn run_stdio_lines(request: &[u8]) -> Vec<Value> {
    let binary = binary_path();
    let mut child = Command::new(binary)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start stdio server");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request)
        .expect("write stdio requests");
    let output = child.wait_with_output().expect("wait for stdio server");
    assert!(output.status.success());
    String::from_utf8(output.stdout)
        .expect("stdio response is utf-8")
        .lines()
        .map(|line| serde_json::from_str(line).expect("stdio response is JSON-RPC"))
        .collect()
}

fn start_http_server() -> RunningServer {
    let mut child = Command::new(binary_path())
        .args(["--transport", "http", "--listen", "127.0.0.1:0"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start Streamable HTTP server");
    let mut first_stderr_line = String::new();
    let mut stderr = std::io::BufReader::new(
        child
            .stderr
            .take()
            .expect("capture server startup diagnostics"),
    );
    stderr
        .read_line(&mut first_stderr_line)
        .expect("read server startup diagnostics");
    let addr = first_stderr_line
        .trim()
        .strip_prefix("SQRing Streamable HTTP listening on http://")
        .and_then(|value| value.strip_suffix("/mcp"))
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let status = child.try_wait().ok().flatten();
            panic!(
                "server did not report its kernel-assigned address: line={first_stderr_line:?} status={status:?}"
            )
        });
    wait_for_server(&addr);
    RunningServer {
        child,
        addr,
        _stderr: stderr,
    }
}

fn binary_path() -> String {
    std::env::var("CARGO_BIN_EXE_iouring-mcp-redis")
        .expect("Cargo provides the compiled server binary path")
}

fn wait_for_server(addr: &str) {
    for _ in 0..100 {
        if std::net::TcpStream::connect(addr).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("server did not listen at {addr}");
}

fn session_id(response: &RawResponse) -> String {
    response
        .headers
        .get("mcp-session-id")
        .cloned()
        .expect("initialize response includes Mcp-Session-Id")
}

fn json_error_message(response: &RawResponse) -> String {
    let body: Value = serde_json::from_slice(&response.body).unwrap();
    body.pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap()
        .to_string()
}

fn json_error_code(response: &RawResponse) -> i64 {
    let body: Value = serde_json::from_slice(&response.body).unwrap();
    body.pointer("/error/code").and_then(Value::as_i64).unwrap()
}

async fn run_sweep(addr: &str, connections: usize) -> SweepResult {
    // Establish one valid MCP session outside the measured region, then drive
    // N concurrent tool calls through N real TCP connections. The previous
    // harness initialized a separate session per client, consuming 2*N client
    // ports even though initialization latency was excluded from the result.
    let initialized = http_post(addr, INITIALIZE_HTTP, None)
        .await
        .expect("create the sweep's shared MCP session");
    assert_eq!(initialized.status, 200, "sweep initialization failed");
    let session_id = session_id(&initialized);

    let mut streams = Vec::with_capacity(connections);
    for _ in 0..connections {
        match TcpStream::connect(addr).await {
            Ok(stream) => streams.push(stream),
            Err(error) => {
                return SweepResult {
                    connections,
                    successes: 0,
                    failures: connections,
                    elapsed: Duration::ZERO,
                    p50: Duration::ZERO,
                    p95: Duration::ZERO,
                    p99: Duration::ZERO,
                    failure_details: vec![SweepFailure {
                        phase: "connection setup",
                        detail: format!("{:?}: {error}", error.kind()),
                    }],
                };
            }
        }
    }

    let barrier = std::sync::Arc::new(Barrier::new(connections));
    let started = Instant::now();
    let mut tasks = JoinSet::new();
    for stream in streams {
        let addr = addr.to_string();
        let barrier = barrier.clone();
        let session_id = session_id.clone();
        tasks.spawn(async move {
            barrier.wait().await;
            let request_started = Instant::now();
            let result = http_post_on_stream(stream, &addr, TOOLS_LIST, Some(&session_id)).await;
            let result = match result {
                Ok(response) if response.status == 200 => Ok(()),
                Ok(response) => Err(SweepFailure {
                    phase: "tools/list status",
                    detail: format!("HTTP {}", response.status),
                }),
                Err(error) => Err(SweepFailure {
                    phase: "tools/list transport",
                    detail: format!("{:?}: {error}", error.kind()),
                }),
            };
            (request_started.elapsed(), result)
        });
    }

    let mut latencies = Vec::with_capacity(connections);
    let mut failures = 0;
    let mut failure_details = Vec::new();
    while let Some(result) = tasks.join_next().await {
        let (latency, result) = result.expect("client task did not panic");
        match result {
            Ok(()) => latencies.push(latency),
            Err(failure) => {
                failures += 1;
                // Keep diagnostics bounded even if a large sweep fails broadly.
                if failure_details.len() < 16 {
                    failure_details.push(failure);
                }
            }
        }
    }
    latencies.sort_unstable();
    let successes = latencies.len();

    SweepResult {
        connections,
        successes,
        failures,
        elapsed: started.elapsed(),
        p50: percentile(&latencies, 0.50),
        p95: percentile(&latencies, 0.95),
        p99: percentile(&latencies, 0.99),
        failure_details,
    }
}

async fn http_post(addr: &str, body: &str, session_id: Option<&str>) -> io::Result<RawResponse> {
    let stream = TcpStream::connect(addr).await?;
    http_post_on_stream(stream, addr, body, session_id).await
}

async fn http_post_on_stream(
    stream: TcpStream,
    addr: &str,
    body: &str,
    session_id: Option<&str>,
) -> io::Result<RawResponse> {
    let mut headers = vec![
        ("Accept", "application/json, text/event-stream"),
        ("Content-Type", "application/json"),
    ];
    if let Some(session_id) = session_id {
        headers.push(("Mcp-Session-Id", session_id));
    }
    http_request_on_stream(stream, addr, "POST", &headers, body.as_bytes()).await
}

async fn http_request(
    addr: &str,
    method: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> io::Result<RawResponse> {
    let stream = TcpStream::connect(addr).await?;
    http_request_on_stream(stream, addr, method, headers, body).await
}

async fn http_request_on_stream(
    mut stream: TcpStream,
    addr: &str,
    method: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> io::Result<RawResponse> {
    let mut request = format!(
        "{method} /mcp HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        request.push_str(name);
        request.push_str(": ");
        request.push_str(value);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).await?;
    if let Err(error) = stream.write_all(body).await {
        // The size-gate test deliberately lets the server reject from headers
        // before accepting the body, which can close the peer while the client
        // is still writing. Keep reading its HTTP response in that case.
        if error.kind() != io::ErrorKind::BrokenPipe
            && error.kind() != io::ErrorKind::ConnectionReset
        {
            return Err(error);
        }
    }
    let _ = stream.shutdown().await;

    let mut response = Vec::new();
    stream.read_to_end(&mut response).await?;
    let response = parse_response(&response)?;
    record_wire_sample(body.len(), response.body.len());
    Ok(response)
}

async fn http_request_with_declared_length(
    addr: &str,
    method: &str,
    headers: &[(&str, &str)],
    content_length: usize,
) -> io::Result<RawResponse> {
    let mut stream = TcpStream::connect(addr).await?;
    let mut request = format!(
        "{method} /mcp HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {content_length}\r\n"
    );
    for (name, value) in headers {
        request.push_str(name);
        request.push_str(": ");
        request.push_str(value);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).await?;
    stream.shutdown().await?;

    let mut response = Vec::new();
    stream.read_to_end(&mut response).await?;
    parse_response(&response)
}

fn parse_response(response: &[u8]) -> io::Result<RawResponse> {
    let Some(head_end) = response.windows(4).position(|window| window == b"\r\n\r\n") else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "response lacks HTTP header terminator",
        ));
    };
    let head = std::str::from_utf8(&response[..head_end])
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|status| status.parse::<u16>().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid status line"))?;
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    Ok(RawResponse {
        status,
        headers,
        body: response[head_end + 4..].to_vec(),
    })
}

fn percentile(values: &[Duration], percentile: f64) -> Duration {
    if values.is_empty() {
        return Duration::ZERO;
    }
    let index = ((values.len() - 1) as f64 * percentile).ceil() as usize;
    values[index]
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
