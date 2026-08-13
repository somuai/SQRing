use std::{
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use hdrhistogram::Histogram;
use monoio::{
    buf::FixedBufferRegistry,
    fs::File,
    io::{AsyncReadRent, AsyncWriteRentExt},
    net::TcpStream,
};
use serde_json::json;

#[cfg(feature = "io-uring-runtime")]
type Driver = monoio::IoUringDriver;
#[cfg(all(not(feature = "io-uring-runtime"), feature = "legacy-runtime"))]
type Driver = monoio::LegacyDriver;
#[cfg(all(
    not(feature = "io-uring-runtime"),
    not(feature = "legacy-runtime"),
    feature = "fusion-runtime"
))]
type Driver = monoio::FusionDriver;

const PAYLOAD_SIZE: usize = 1024;
const FILE_ITERATIONS: usize = 10_000;
const FILE_SYNC_ITERATIONS: usize = 200;
const RESP_ITERATIONS: usize = 10_000;
const BATCH: usize = 100;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile_directory()?;
    let mut runtime = monoio::RuntimeBuilder::<Driver>::new().build()?;
    let result = runtime.block_on(run_benchmarks(&directory))?;
    println!("{}", serde_json::to_string_pretty(&result)?);
    std::fs::remove_dir_all(directory)?;
    Ok(())
}

async fn run_benchmarks(directory: &Path) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let before = monoio::buf::fixed_io_stats();
    let registration_started = Instant::now();
    let file_buffers = FixedBufferRegistry::new(1, PAYLOAD_SIZE)?;
    let registration = registration_started.elapsed();
    if !file_buffers.is_kernel_registered() {
        return Err("registered-buffer benchmark requires a forced io_uring runtime".into());
    }

    let no_sync = file_comparison(directory, &file_buffers, FILE_ITERATIONS, false).await?;
    let with_sync = file_comparison(directory, &file_buffers, FILE_SYNC_ITERATIONS, true).await?;
    drop(file_buffers);

    let resp = resp_comparison(RESP_ITERATIONS).await?;
    let after = monoio::buf::fixed_io_stats();
    if after.fixed_writes <= before.fixed_writes || after.fixed_reads <= before.fixed_reads {
        return Err("fixed-op counters did not prove registered I/O submissions".into());
    }

    Ok(json!({
        "hardware": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "kernel": kernel_release(),
        },
        "protocol": {
            "payload_bytes": PAYLOAD_SIZE,
            "batch_size": BATCH,
            "alternating_batches": true,
            "registration_outside_steady_state": true,
        },
        "registration_us": registration.as_micros(),
        "wal_write_without_fdatasync": no_sync,
        "wal_write_with_fdatasync": with_sync,
        "resp_round_trip": resp,
        "fixed_op_delta": {
            "reads": after.fixed_reads - before.fixed_reads,
            "writes": after.fixed_writes - before.fixed_writes,
            "registrations": after.registrations - before.registrations,
        }
    }))
}

async fn file_comparison(
    directory: &Path,
    registry: &FixedBufferRegistry,
    iterations: usize,
    sync_each: bool,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let ordinary_file = File::create(directory.join(if sync_each {
        "ordinary-sync.wal"
    } else {
        "ordinary.wal"
    }))
    .await?;
    let fixed_file = File::create(directory.join(if sync_each {
        "fixed-sync.wal"
    } else {
        "fixed.wal"
    }))
    .await?;
    let ordinary_payload = vec![0x5a; PAYLOAD_SIZE];
    let mut fixed_payload = registry.acquire(0).ok_or("fixed WAL buffer is leased")?;
    fixed_payload.copy_from_slice(&ordinary_payload)?;
    let mut ordinary = ordinary_payload;
    let mut ordinary_hist = Histogram::<u64>::new(3)?;
    let mut fixed_hist = Histogram::<u64>::new(3)?;
    let mut ordinary_total = Duration::ZERO;
    let mut fixed_total = Duration::ZERO;
    let mut ordinary_offset = 0_u64;
    let mut fixed_offset = 0_u64;

    for batch_start in (0..iterations).step_by(BATCH) {
        let batch_len = BATCH.min(iterations - batch_start);
        for _ in 0..batch_len {
            let started = Instant::now();
            let (result, returned) = ordinary_file.write_all_at(ordinary, ordinary_offset).await;
            ordinary = returned;
            result?;
            if sync_each {
                ordinary_file.sync_data().await?;
            }
            let elapsed = started.elapsed();
            ordinary_total += elapsed;
            ordinary_hist.record(elapsed.as_nanos().max(1) as u64)?;
            ordinary_offset += PAYLOAD_SIZE as u64;
        }
        for _ in 0..batch_len {
            let started = Instant::now();
            let (result, returned) = fixed_file.write_all_at(fixed_payload, fixed_offset).await;
            fixed_payload = returned;
            result?;
            if sync_each {
                fixed_file.sync_data().await?;
            }
            let elapsed = started.elapsed();
            fixed_total += elapsed;
            fixed_hist.record(elapsed.as_nanos().max(1) as u64)?;
            fixed_offset += PAYLOAD_SIZE as u64;
        }
    }
    ordinary_file.sync_all().await?;
    fixed_file.sync_all().await?;
    ordinary_file.close().await?;
    fixed_file.close().await?;

    Ok(comparison_json(
        iterations,
        ordinary_total,
        fixed_total,
        &ordinary_hist,
        &fixed_hist,
    ))
}

async fn resp_comparison(
    iterations: usize,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let server = thread::spawn(move || -> std::io::Result<()> {
        let mut workers = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept()?;
            workers.push(thread::spawn(move || -> std::io::Result<()> {
                let mut request = vec![0_u8; PAYLOAD_SIZE];
                for _ in 0..iterations {
                    stream.read_exact(&mut request)?;
                    stream.write_all(b"+OK\r\n")?;
                }
                Ok(())
            }));
        }
        for worker in workers {
            worker.join().expect("RESP mock worker did not panic")?;
        }
        Ok(())
    });

    let mut ordinary_stream = TcpStream::connect(address).await?;
    let mut fixed_stream = TcpStream::connect(address).await?;
    let registry = FixedBufferRegistry::new(2, PAYLOAD_SIZE)?;
    if !registry.is_kernel_registered() {
        return Err("RESP benchmark fixed table was not registered".into());
    }
    let mut fixed_write = registry.acquire(0).unwrap();
    fixed_write.copy_from_slice(&vec![0x44; PAYLOAD_SIZE])?;
    let mut fixed_read = registry.acquire(1).unwrap();
    let mut ordinary_write = vec![0x44; PAYLOAD_SIZE];
    let mut ordinary_read = vec![0_u8; 5];
    let mut ordinary_hist = Histogram::<u64>::new(3)?;
    let mut fixed_hist = Histogram::<u64>::new(3)?;
    let mut ordinary_total = Duration::ZERO;
    let mut fixed_total = Duration::ZERO;

    for batch_start in (0..iterations).step_by(BATCH) {
        let batch_len = BATCH.min(iterations - batch_start);
        for _ in 0..batch_len {
            let started = Instant::now();
            let (result, returned) = ordinary_stream.write_all(ordinary_write).await;
            ordinary_write = returned;
            result?;
            let (result, returned) = ordinary_stream.read(ordinary_read).await;
            ordinary_read = returned;
            if result? != 5 {
                return Err("short ordinary RESP benchmark read".into());
            }
            let elapsed = started.elapsed();
            ordinary_total += elapsed;
            ordinary_hist.record(elapsed.as_nanos().max(1) as u64)?;
        }
        for _ in 0..batch_len {
            let started = Instant::now();
            let (result, returned) = fixed_stream.write_all(fixed_write).await;
            fixed_write = returned;
            result?;
            fixed_read.clear();
            let (result, returned) = fixed_stream.read(fixed_read).await;
            fixed_read = returned;
            if result? != 5 {
                return Err("short fixed RESP benchmark read".into());
            }
            let elapsed = started.elapsed();
            fixed_total += elapsed;
            fixed_hist.record(elapsed.as_nanos().max(1) as u64)?;
        }
    }
    drop(registry);
    drop(ordinary_stream);
    drop(fixed_stream);
    server.join().expect("RESP mock server did not panic")?;

    Ok(comparison_json(
        iterations,
        ordinary_total,
        fixed_total,
        &ordinary_hist,
        &fixed_hist,
    ))
}

fn comparison_json(
    iterations: usize,
    ordinary: Duration,
    fixed: Duration,
    ordinary_hist: &Histogram<u64>,
    fixed_hist: &Histogram<u64>,
) -> serde_json::Value {
    let ordinary_ns = ordinary.as_nanos() as f64 / iterations as f64;
    let fixed_ns = fixed.as_nanos() as f64 / iterations as f64;
    json!({
        "iterations": iterations,
        "ordinary_mean_ns": ordinary_ns,
        "fixed_mean_ns": fixed_ns,
        "ordinary_p50_ns": ordinary_hist.value_at_quantile(0.5),
        "fixed_p50_ns": fixed_hist.value_at_quantile(0.5),
        "ordinary_ops_per_second": iterations as f64 / ordinary.as_secs_f64(),
        "fixed_ops_per_second": iterations as f64 / fixed.as_secs_f64(),
        "mean_latency_change_percent": (fixed_ns / ordinary_ns - 1.0) * 100.0,
        "throughput_change_percent": (ordinary.as_secs_f64() / fixed.as_secs_f64() - 1.0) * 100.0,
    })
}

fn tempfile_directory() -> std::io::Result<std::path::PathBuf> {
    let path = std::env::temp_dir().join(format!("sqring-goal6-bench-{}", std::process::id()));
    match std::fs::remove_dir_all(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    std::fs::create_dir(&path)?;
    Ok(path)
}

fn kernel_release() -> String {
    std::process::Command::new("uname")
        .arg("-r")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map_or_else(|| "unknown".to_owned(), |release| release.trim().to_owned())
}
