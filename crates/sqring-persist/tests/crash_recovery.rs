#![cfg(unix)]

use std::{
    io::{BufRead, BufReader, Read},
    os::unix::process::ExitStatusExt,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use sqring_memory::MemoryStoreImage;

const RUNS: usize = 50;
const SEED: u64 = 0x5351_5269_6e67_0006;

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
            .arg("0")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let mut ready = String::new();
        reader.read_line(&mut ready).unwrap();
        assert!(ready.starts_with("READY "), "run {run}: {ready:?}");

        thread::sleep(Duration::from_millis(delay_ms));
        let signal_result = unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGKILL) };
        assert_eq!(signal_result, 0, "run {run}: SIGKILL failed");
        let status = child.wait().unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL), "run {run}");

        let mut remaining = String::new();
        reader.read_to_string(&mut remaining).unwrap();
        let durable_ids = remaining
            .lines()
            .filter_map(|line| line.strip_prefix("DURABLE id="))
            .filter_map(|line| line.split_whitespace().next())
            .map(|id| id.parse::<u64>().unwrap())
            .collect::<Vec<_>>();
        for (index, id) in durable_ids.iter().copied().enumerate() {
            assert_eq!(id, index as u64 + 1, "run {run}: durable IDs have a gap");
        }

        let recovered = Command::new(binary)
            .arg("recover")
            .arg(&directory)
            .arg("0")
            .output()
            .unwrap();
        assert!(
            recovered.status.success(),
            "run {run}: recovery failed: {}",
            String::from_utf8_lossy(&recovered.stderr)
        );
        let image: MemoryStoreImage = serde_json::from_slice(&recovered.stdout).unwrap();
        let recovered_ids = image
            .records
            .iter()
            .map(|stored| stored.record.id)
            .collect::<Vec<_>>();
        let durable_count = durable_ids.len();
        assert!(
            recovered_ids.len() == durable_count || recovered_ids.len() == durable_count + 1,
            "run {run}: acknowledged={durable_count}, recovered={recovered_ids:?}"
        );
        assert_eq!(
            &recovered_ids[..durable_count],
            durable_ids.as_slice(),
            "run {run}: every acknowledged record must recover"
        );
        assert_eq!(image.next_record_id, recovered_ids.len() as u64 + 1);
        for stored in &image.records {
            assert_eq!(
                stored.record.content,
                format!("record-{}", stored.record.id)
            );
            assert!(stored.vector.is_some());
        }

        passed += 1;
        println!(
            "Goal 6 SIGKILL run {}/{RUNS}: seed={SEED:#x} delay_ms={delay_ms} backend={} acknowledged={} recovered={}",
            run + 1,
            ready.trim(),
            durable_count,
            recovered_ids.len()
        );
    }

    assert_eq!(passed, RUNS);
    println!("Goal 6 SIGKILL result: {passed}/{RUNS} passed without retries");
}
