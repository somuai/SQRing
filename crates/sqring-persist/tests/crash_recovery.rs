#![cfg(unix)]

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read},
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use sqring_memory::{MemoryStore, MemoryStoreConfig, MemoryStoreImage};
use sqring_persist::WalOperation;
use time::OffsetDateTime;

const RUNS: usize = 50;
const SHARDS: u32 = 2;
const SEED: u64 = 0x5351_5269_6e67_0006;
const BASE_TIME: i64 = 2_000_000_000;
const RECOVERY_TIME: i64 = BASE_TIME + 5_000;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);
const WAL_MAGIC: &[u8; 8] = b"SQRWAL01";
const FORMAT_VERSION: u16 = 1;
const HEADER_LEN: usize = 8 + 2 + 4 + 8 + 4;
const TRAILER_LEN: usize = 4;
const MAX_FRAME_PAYLOAD: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct ProcessEvents {
    begins: BTreeMap<u32, BTreeSet<u64>>,
    durable: BTreeMap<u32, Vec<u64>>,
    ready: Option<String>,
}

struct ParsedWal {
    operations: Vec<WalOperation>,
    discarded_tail: bool,
}

#[test]
fn scripted_sigkill_recovery_passes_50_predeclared_randomized_runs_without_retries() {
    let binary = env!("CARGO_BIN_EXE_goal6-crash-writer");
    let root = tempfile::tempdir().unwrap();
    let mut random = SEED;
    let delays = (0..RUNS)
        .map(|_| {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            1 + (random % 12)
        })
        .collect::<Vec<_>>();
    let mut passed = 0;

    for (run, delay_ms) in delays.into_iter().enumerate() {
        let directory = root.path().join(format!("run-{run}"));
        std::fs::create_dir_all(&directory).unwrap();
        let mut child = Command::new(binary)
            .arg("write")
            .arg(&directory)
            .arg(BASE_TIME.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (line_tx, line_rx) = mpsc::channel();
        let stdout_reader = thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if line_tx.send(line).is_err() {
                    break;
                }
            }
        });
        let stderr_reader = thread::spawn(move || {
            let mut stderr = BufReader::new(stderr);
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });

        let mut events = ProcessEvents::default();
        let startup_deadline = Instant::now() + STARTUP_TIMEOUT;
        while events.ready.is_none() {
            let remaining = startup_deadline
                .checked_duration_since(Instant::now())
                .unwrap_or(Duration::ZERO);
            if remaining.is_zero() {
                let _ = child.kill();
                panic!("run {run}: writer did not become ready before watchdog");
            }
            let line = line_rx
                .recv_timeout(remaining)
                .unwrap_or_else(|error| panic!("run {run}: writer startup failed: {error}"))
                .unwrap_or_else(|error| panic!("run {run}: writer stdout failed: {error}"));
            record_event(&mut events, &line);
        }
        assert_eq!(
            events.ready.as_deref(),
            Some(expected_ready_line()),
            "run {run}: forced backend was not the requested backend"
        );

        thread::sleep(Duration::from_millis(delay_ms));
        let signal_result = unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGKILL) };
        assert_eq!(signal_result, 0, "run {run}: SIGKILL failed");
        let status = wait_for_exit(&mut child, EXIT_TIMEOUT)
            .unwrap_or_else(|| panic!("run {run}: killed writer did not exit before watchdog"));
        assert_eq!(status.signal(), Some(libc::SIGKILL), "run {run}");

        stdout_reader.join().expect("stdout reader did not panic");
        for line in line_rx.try_iter() {
            let line =
                line.unwrap_or_else(|error| panic!("run {run}: writer stdout failed: {error}"));
            record_event(&mut events, &line);
        }
        let stderr = stderr_reader.join().expect("stderr reader did not panic");
        assert!(stderr.is_empty(), "run {run}: writer stderr: {stderr}");

        let mut recovered_sequences = Vec::new();
        for shard_id in 0..SHARDS {
            let wal_path = directory.join(format!("shard-{shard_id}.wal"));
            let wal_bytes = std::fs::read(&wal_path)
                .unwrap_or_else(|error| panic!("run {run}: failed to read {wal_path:?}: {error}"));
            let parsed = parse_wal_independently(&wal_bytes, shard_id);
            assert_mixed_workload(&parsed.operations, shard_id, run);

            let durable = events
                .durable
                .get(&shard_id)
                .unwrap_or_else(|| panic!("run {run}: shard {shard_id} emitted no durable events"));
            for (index, sequence) in durable.iter().copied().enumerate() {
                assert_eq!(
                    sequence,
                    index as u64 + 1,
                    "run {run}: shard {shard_id} durable sequence has a gap"
                );
            }
            let durable_sequence = durable.last().copied().unwrap_or(0);
            let recovered_sequence = parsed.operations.len() as u64;
            assert!(
                recovered_sequence == durable_sequence
                    || recovered_sequence == durable_sequence + 1,
                "run {run}: shard {shard_id} acknowledged={durable_sequence}, raw-WAL={recovered_sequence}"
            );
            let begins = events
                .begins
                .get(&shard_id)
                .unwrap_or_else(|| panic!("run {run}: shard {shard_id} emitted no begin events"));
            assert!(
                (1..=recovered_sequence).all(|sequence| begins.contains(&sequence)),
                "run {run}: shard {shard_id} recovered an operation never announced by BEGIN"
            );

            let expected = canonical_image(replay_into_reference(&parsed.operations));
            let recovered =
                canonical_image(recover_with_watchdog(binary, &directory, shard_id, run));
            assert_eq!(
                recovered, expected,
                "run {run}: shard {shard_id} recovered state differs from independently replayed raw WAL"
            );
            let state_digest = crc32c::crc32c(&serde_json::to_vec(&expected).unwrap());
            recovered_sequences.push((
                shard_id,
                durable_sequence,
                recovered_sequence,
                parsed.discarded_tail,
                state_digest,
            ));
        }

        passed += 1;
        println!(
            "Goal 6 SIGKILL run {}/{RUNS}: seed={SEED:#x} delay_ms={delay_ms} backend={} sequences={recovered_sequences:?}",
            run + 1,
            events.ready.as_deref().unwrap()
        );
    }

    assert_eq!(passed, RUNS);
    println!("Goal 6 SIGKILL result: {passed}/{RUNS} passed without retries");
}

fn expected_ready_line() -> &'static str {
    #[cfg(feature = "io-uring-runtime")]
    {
        #[cfg(feature = "registered-buffers")]
        {
            "READY backend=io_uring-fixed shards=2"
        }
        #[cfg(not(feature = "registered-buffers"))]
        {
            "READY backend=io_uring-ordinary shards=2"
        }
    }
    #[cfg(all(not(feature = "io-uring-runtime"), feature = "legacy-runtime"))]
    {
        "READY backend=legacy shards=2"
    }
    #[cfg(all(
        not(feature = "io-uring-runtime"),
        not(feature = "legacy-runtime"),
        feature = "fusion-runtime",
        not(target_os = "linux")
    ))]
    {
        "READY backend=legacy shards=2"
    }
    #[cfg(all(
        not(feature = "io-uring-runtime"),
        not(feature = "legacy-runtime"),
        feature = "fusion-runtime",
        target_os = "linux"
    ))]
    {
        if monoio::utils::detect_uring() {
            #[cfg(feature = "registered-buffers")]
            {
                "READY backend=io_uring-fixed shards=2"
            }
            #[cfg(not(feature = "registered-buffers"))]
            {
                "READY backend=io_uring-ordinary shards=2"
            }
        } else {
            "READY backend=legacy shards=2"
        }
    }
}

fn wait_for_exit(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            Ok(None) => return None,
            Err(error) => panic!("failed to wait for child: {error}"),
        }
    }
}

fn record_event(events: &mut ProcessEvents, line: &str) {
    if line.starts_with("READY ") {
        assert!(
            events.ready.replace(line.to_owned()).is_none(),
            "duplicate READY"
        );
        return;
    }
    let Some((event, fields)) = line.split_once(' ') else {
        panic!("malformed writer event: {line:?}");
    };
    let fields = fields
        .split_whitespace()
        .filter_map(|field| field.split_once('='))
        .collect::<BTreeMap<_, _>>();
    let shard = fields
        .get("shard")
        .unwrap_or_else(|| panic!("event lacks shard: {line}"))
        .parse::<u32>()
        .unwrap();
    let sequence = fields
        .get("sequence")
        .unwrap_or_else(|| panic!("event lacks sequence: {line}"))
        .parse::<u64>()
        .unwrap();
    match event {
        "BEGIN" => {
            assert!(events.begins.entry(shard).or_default().insert(sequence));
        }
        "DURABLE" => events.durable.entry(shard).or_default().push(sequence),
        _ => panic!("unknown writer event: {line}"),
    }
}

fn parse_wal_independently(bytes: &[u8], expected_shard: u32) -> ParsedWal {
    let mut offset = 0;
    let mut expected_sequence = 1_u64;
    let mut operations = Vec::new();
    while offset < bytes.len() {
        let remaining = &bytes[offset..];
        if remaining.len() < HEADER_LEN {
            return ParsedWal {
                operations,
                discarded_tail: true,
            };
        }
        assert_eq!(&remaining[..8], WAL_MAGIC, "invalid WAL magic at {offset}");
        assert_eq!(read_u16(remaining, 8), FORMAT_VERSION, "WAL version");
        assert_eq!(read_u32(remaining, 10), expected_shard, "WAL shard");
        assert_eq!(
            read_u64(remaining, 14),
            expected_sequence,
            "WAL sequence at {offset}"
        );
        let payload_len = read_u32(remaining, 22) as usize;
        assert!(payload_len <= MAX_FRAME_PAYLOAD, "oversized WAL payload");
        let frame_len = HEADER_LEN + payload_len + TRAILER_LEN;
        if remaining.len() < frame_len {
            return ParsedWal {
                operations,
                discarded_tail: true,
            };
        }
        let expected_crc = read_u32(remaining, HEADER_LEN + payload_len);
        let actual_crc = crc32c::crc32c(&remaining[8..HEADER_LEN + payload_len]);
        if expected_crc != actual_crc {
            assert_eq!(
                remaining.len(),
                frame_len,
                "interior WAL checksum mismatch at {offset}"
            );
            return ParsedWal {
                operations,
                discarded_tail: true,
            };
        }
        operations.push(
            serde_json::from_slice(&remaining[HEADER_LEN..HEADER_LEN + payload_len])
                .unwrap_or_else(|error| panic!("invalid WAL payload at {offset}: {error}")),
        );
        offset += frame_len;
        expected_sequence += 1;
    }
    ParsedWal {
        operations,
        discarded_tail: false,
    }
}

fn assert_mixed_workload(operations: &[WalOperation], shard_id: u32, run: usize) {
    let mut vector = false;
    let mut plain = false;
    let mut record_delete = false;
    let mut cache_put = false;
    let mut cache_delete = false;
    for operation in operations {
        match operation {
            WalOperation::Record { input, .. } if input.vector.is_some() => vector = true,
            WalOperation::Record { .. } => plain = true,
            WalOperation::RecordDelete { .. } => record_delete = true,
            WalOperation::CachePut { .. } => cache_put = true,
            WalOperation::CacheDelete { .. } => cache_delete = true,
        }
    }
    assert!(
        vector && plain && record_delete && cache_put && cache_delete,
        "run {run}: shard {shard_id} did not durably exercise every mixed mutation"
    );
}

fn replay_into_reference(operations: &[WalOperation]) -> MemoryStoreImage {
    let mut store = MemoryStore::new(config()).unwrap();
    for operation in operations {
        match operation {
            WalOperation::Record {
                expected_id,
                input,
                created_at,
            } => {
                let record = store.record_at(input.clone(), *created_at).unwrap();
                assert_eq!(record.id, *expected_id);
            }
            WalOperation::RecordDelete {
                agent_id,
                record_id,
            } => {
                store.record_delete(agent_id, *record_id).unwrap();
            }
            WalOperation::CachePut {
                key,
                result,
                ttl_nanos,
                now,
            } => {
                store
                    .cache_put_at(
                        key.clone(),
                        result.clone(),
                        Duration::from_nanos(*ttl_nanos),
                        *now,
                    )
                    .unwrap();
            }
            WalOperation::CacheDelete { key } => {
                store.cache_delete(key).unwrap();
            }
        }
    }
    store.export_image_at(OffsetDateTime::from_unix_timestamp(RECOVERY_TIME).unwrap())
}

fn recover_with_watchdog(
    binary: &str,
    directory: &Path,
    shard_id: u32,
    run: usize,
) -> MemoryStoreImage {
    let mut child = Command::new(binary)
        .arg("recover")
        .arg(directory)
        .arg(shard_id.to_string())
        .arg(RECOVERY_TIME.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                panic!("run {run}: shard {shard_id} recovery exceeded watchdog");
            }
            Err(error) => panic!("run {run}: shard {shard_id} recovery wait failed: {error}"),
        }
    };
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status, status);
    assert!(
        status.success(),
        "run {run}: shard {shard_id} recovery failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "run {run}: shard {shard_id} recovery emitted invalid image: {error}: {}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

fn canonical_image(mut image: MemoryStoreImage) -> MemoryStoreImage {
    image
        .records
        .sort_by_key(|stored| (stored.record.id, stored.record.agent_id.clone()));
    image
        .cache
        .sort_by(|left, right| left.canonical_key.cmp(&right.canonical_key));
    image
}

fn config() -> MemoryStoreConfig {
    MemoryStoreConfig {
        max_records: 2,
        max_cache_entries: 8,
        max_vector_dimensions: 8,
        max_retrieve_limit: 16,
        hot_tier: None,
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
