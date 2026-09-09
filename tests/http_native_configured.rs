#![cfg(unix)]

use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    process::{Child, Command, Stdio},
    time::Duration,
};

struct Server(Child, String);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(config: &std::path::Path) -> Server {
    let mut child = Command::new(env!("CARGO_BIN_EXE_iouring-mcp-redis"))
        .args(["--config", config.to_str().unwrap()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let address = line
        .trim()
        .strip_prefix("SQRing production HTTP listening on http://")
        .and_then(|s| s.strip_suffix("/mcp"))
        .expect("startup address")
        .to_owned();
    Server(child, address)
}

fn post(server: &Server, session: Option<&str>, message: Value) -> (String, Value) {
    let mut stream = TcpStream::connect(&server.1).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let body = message.to_string();
    write!(stream, "POST /mcp HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\n", server.1, body.len()).unwrap();
    if let Some(session) = session {
        write!(stream, "Mcp-Session-Id: {session}\r\n").unwrap();
    }
    write!(stream, "\r\n{body}").unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(headers.starts_with("HTTP/1.1 200"), "{response}");
    let session = headers
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.eq_ignore_ascii_case("mcp-session-id"))
        .map(|(_, value)| value.trim().to_owned())
        .unwrap_or_default();
    (session, serde_json::from_str(body).unwrap())
}

fn initialize(server: &Server) -> String {
    post(server, None, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"native-http-test","version":"1"}
    }})).0
}

#[test]
fn configured_http_uses_startup_retention_and_persistent_shards() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.json");
    std::fs::write(
        &config,
        json!({"version":1,"listen":"127.0.0.1:0",
        "native_memory_dir":directory.path().join("memory"),"shard_count":1,
        "memory":{"max_records_per_agent":1}})
        .to_string(),
    )
    .unwrap();
    let mut server = start(&config);
    let session = initialize(&server);
    for content in ["old", "retained"] {
        let (_, value) = post(
            &server,
            Some(&session),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"memory_record","arguments":{"agent_id":"same-startup-shards","content":content}}}),
        );
        assert!(
            value["result"]["structuredContent"]["id"].is_u64(),
            "{value}"
        );
    }
    let retrieve = json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
        "params":{"name":"memory_retrieve","arguments":{"agent_id":"same-startup-shards"}}});
    let (_, before) = post(&server, Some(&session), retrieve.clone());
    let records = &before["result"]["structuredContent"]["records"];
    assert_eq!(records.as_array().unwrap().len(), 1);
    assert_eq!(records[0]["content"], "retained");
    // This is the first publication for this fresh test directory. Do not mask
    // the separate, pre-existing repeated-snapshot issue with a retry.
    unsafe {
        libc::kill(server.0.id() as i32, libc::SIGTERM);
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = server.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(std::time::Instant::now() < deadline, "shutdown watchdog");
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(server);
    let server = start(&config);
    let session = initialize(&server);
    let (_, after) = post(&server, Some(&session), retrieve);
    assert_eq!(
        before, after,
        "HTTP state must be recovered from startup shards"
    );
}
