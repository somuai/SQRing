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
    buf::{FixedBuf, FixedBufferRegistry, FixedIoStats},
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
const WARMUP: usize = 100;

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
    Ok(json!({
        "hardware": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "kernel": kernel_release(),
        },
        "protocol": {
            "payload_bytes": PAYLOAD_SIZE,
            "batch_size": BATCH,
            "warmup_operations_per_variant": WARMUP,
            "counterbalanced_batch_order": true,
            "registration_outside_steady_state": true,
        },
        "registration_us": registration.as_micros(),
        "wal_write_without_fdatasync": no_sync,
        "wal_write_with_fdatasync": with_sync,
        "resp_round_trip": resp,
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

    for _ in 0..WARMUP {
        let (returned, _) =
            file_write_once(&ordinary_file, ordinary, ordinary_offset, sync_each).await?;
        ordinary = returned;
        ordinary_offset += PAYLOAD_SIZE as u64;
        let (returned, _) =
            fixed_file_write_once(&fixed_file, fixed_payload, fixed_offset, sync_each).await?;
        fixed_payload = returned;
        fixed_offset += PAYLOAD_SIZE as u64;
    }
    let before = monoio::buf::fixed_io_stats();

    for batch_start in (0..iterations).step_by(BATCH) {
        let batch_len = BATCH.min(iterations - batch_start);
        let ordinary_first = (batch_start / BATCH).is_multiple_of(2);
        for fixed in [!ordinary_first, ordinary_first] {
            for _ in 0..batch_len {
                if fixed {
                    let (returned, elapsed) =
                        fixed_file_write_once(&fixed_file, fixed_payload, fixed_offset, sync_each)
                            .await?;
                    fixed_payload = returned;
                    fixed_total += elapsed;
                    fixed_hist.record(elapsed.as_nanos().max(1) as u64)?;
                    fixed_offset += PAYLOAD_SIZE as u64;
                } else {
                    let (returned, elapsed) =
                        file_write_once(&ordinary_file, ordinary, ordinary_offset, sync_each)
                            .await?;
                    ordinary = returned;
                    ordinary_total += elapsed;
                    ordinary_hist.record(elapsed.as_nanos().max(1) as u64)?;
                    ordinary_offset += PAYLOAD_SIZE as u64;
                }
            }
        }
    }
    let after = monoio::buf::fixed_io_stats();
    if after.fixed_writes <= before.fixed_writes {
        return Err("WAL row did not submit WRITE_FIXED".into());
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
        before,
        after,
    ))
}

async fn file_write_once(
    file: &File,
    buffer: Vec<u8>,
    offset: u64,
    sync_each: bool,
) -> Result<(Vec<u8>, Duration), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let (result, buffer) = file.write_all_at(buffer, offset).await;
    result?;
    if sync_each {
        file.sync_data().await?;
    }
    Ok((buffer, started.elapsed()))
}

async fn fixed_file_write_once(
    file: &File,
    buffer: FixedBuf,
    offset: u64,
    sync_each: bool,
) -> Result<(FixedBuf, Duration), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let (result, buffer) = file.write_all_at(buffer, offset).await;
    result?;
    if sync_each {
        file.sync_data().await?;
    }
    Ok((buffer, started.elapsed()))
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
                for _ in 0..iterations + WARMUP {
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
    let mut ordinary_read = vec![0_u8; PAYLOAD_SIZE];
    let mut ordinary_hist = Histogram::<u64>::new(3)?;
    let mut fixed_hist = Histogram::<u64>::new(3)?;
    let mut ordinary_total = Duration::ZERO;
    let mut fixed_total = Duration::ZERO;

    for _ in 0..WARMUP {
        let (write, read, _) =
            resp_once_owned(&mut ordinary_stream, ordinary_write, ordinary_read).await?;
        ordinary_write = write;
        ordinary_read = read;
        let (write, read, _) = resp_once_fixed(&mut fixed_stream, fixed_write, fixed_read).await?;
        fixed_write = write;
        fixed_read = read;
    }
    let before = monoio::buf::fixed_io_stats();

    for batch_start in (0..iterations).step_by(BATCH) {
        let batch_len = BATCH.min(iterations - batch_start);
        let ordinary_first = (batch_start / BATCH).is_multiple_of(2);
        for fixed in [!ordinary_first, ordinary_first] {
            for _ in 0..batch_len {
                if fixed {
                    let (write, read, elapsed) =
                        resp_once_fixed(&mut fixed_stream, fixed_write, fixed_read).await?;
                    fixed_write = write;
                    fixed_read = read;
                    fixed_total += elapsed;
                    fixed_hist.record(elapsed.as_nanos().max(1) as u64)?;
                } else {
                    let (write, read, elapsed) =
                        resp_once_owned(&mut ordinary_stream, ordinary_write, ordinary_read)
                            .await?;
                    ordinary_write = write;
                    ordinary_read = read;
                    ordinary_total += elapsed;
                    ordinary_hist.record(elapsed.as_nanos().max(1) as u64)?;
                }
            }
        }
    }
    let after = monoio::buf::fixed_io_stats();
    if after.fixed_reads <= before.fixed_reads {
        return Err("RESP row did not submit READ_FIXED".into());
    }
    if after.fixed_writes != before.fixed_writes {
        return Err("RESP row unexpectedly used unsafe WRITE_FIXED socket sends".into());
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
        before,
        after,
    ))
}

async fn resp_once_owned(
    stream: &mut TcpStream,
    write: Vec<u8>,
    read: Vec<u8>,
) -> Result<(Vec<u8>, Vec<u8>, Duration), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let (result, write) = stream.write_all(write).await;
    result?;
    let (result, read) = stream.read(read).await;
    if result? != 5 {
        return Err("short ordinary RESP benchmark read".into());
    }
    Ok((write, read, started.elapsed()))
}

async fn resp_once_fixed(
    stream: &mut TcpStream,
    write: FixedBuf,
    mut read: FixedBuf,
) -> Result<(FixedBuf, FixedBuf, Duration), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let (result, write) = stream.write_all(write).await;
    result?;
    read.clear();
    let (result, read) = stream.read(read).await;
    if result? != 5 {
        return Err("short fixed RESP benchmark read".into());
    }
    Ok((write, read, started.elapsed()))
}

fn comparison_json(
    iterations: usize,
    ordinary: Duration,
    fixed: Duration,
    ordinary_hist: &Histogram<u64>,
    fixed_hist: &Histogram<u64>,
    before: FixedIoStats,
    after: FixedIoStats,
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
        "fixed_op_delta": {
            "reads": after.fixed_reads - before.fixed_reads,
            "writes": after.fixed_writes - before.fixed_writes,
        },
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
