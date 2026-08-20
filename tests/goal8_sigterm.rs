#![cfg(unix)]

use futures_lite::future::block_on;
use sqring_memory::{HotTierConfig, MemoryStoreConfig};
use sqring_shard::{ShardConfig, ShardedMemory};
use std::{
    io::{BufRead, BufReader, Write},
    num::NonZeroUsize,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
use tempfile::TempDir;

const RUNS: usize = 50;

fn shard_config() -> ShardConfig {
    ShardConfig::for_available_cores(
        NonZeroUsize::new(1_024).unwrap(),
        MemoryStoreConfig {
            max_records: 10_000,
            max_cache_entries: 10_000,
            max_vector_dimensions: 4_096,
            max_retrieve_limit: 1_000,
            hot_tier: Some(HotTierConfig {
                max_record_entries: 1_024,
                max_tool_entries: 1_024,
                time_to_live: Duration::from_secs(300),
            }),
        },
    )
    .unwrap()
}

#[test]
fn sigterm_drains_acknowledged_native_writes_and_flushes_wal_fifty_times() {
    let fixture = format!(
        "{}/tests/fixtures/goal8_upstream.py",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut passed = 0;
    for run in 0..RUNS {
        let directory = TempDir::new().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_iouring-mcp-redis"))
            .args([
                "--gateway-upstream-stdio",
                "python3",
                "--gateway-upstream-arg",
                &fixture,
                "--native-memory-dir",
                directory.path().to_str().unwrap(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (line_tx, line_rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            let result = reader.read_line(&mut line).map(|_| line);
            let _ = line_tx.send(result);
        });
        let agent = format!("goal8-agent-{run}");
        writeln!(
            child.stdin.as_mut().unwrap(),
            "{}",
            serde_json::json!({
                "jsonrpc":"2.0", "id":run + 1, "method":"tools/call",
                "params":{"name":"memory_record","arguments":{
                    "agent_id":agent, "content":format!("durable-{run}"),
                    "vector":[1.0, 0.0]
                }}
            })
        )
        .unwrap();
        child.stdin.as_mut().unwrap().flush().unwrap();
        let response = line_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("gateway response watchdog elapsed")
            .unwrap();
        let response: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(
            response.get("id").and_then(serde_json::Value::as_u64),
            Some((run + 1) as u64)
        );
        assert!(response.get("result").is_some(), "run {run}: {response}");

        thread::sleep(Duration::from_millis((run % 7) as u64));
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        let (status_tx, status_rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let _ = status_tx.send(child.wait());
        });
        let status = status_rx
            .recv_timeout(Duration::from_secs(15))
            .expect("SIGTERM drain watchdog elapsed")
            .unwrap();
        assert!(status.success(), "run {run}: child exited {status}");

        let recovered = ShardedMemory::new_persistent(shard_config(), directory.path()).unwrap();
        let records = block_on(recovered.retrieve(&agent, None, 10)).unwrap();
        assert_eq!(records.len(), 1, "run {run}: recovered {records:?}");
        assert_eq!(records[0].record.content, format!("durable-{run}"));
        assert!(records[0].record.vector_indexed);
        drop(recovered);
        passed += 1;
    }
    assert_eq!(passed, RUNS);
    eprintln!("GOAL8_SIGTERM_DRAIN {passed}/{RUNS} passed without retries");
}
