use std::{
    env,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

use serde_json::json;
use sqring_memory::{MemoryStoreConfig, RecordInput};
use sqring_persist::PersistentMemory;
use time::OffsetDateTime;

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
    let mut args = env::args().skip(1);
    let mode = args.next().ok_or("missing mode")?;
    let directory = PathBuf::from(args.next().ok_or("missing persistence directory")?);
    let shard_id = args.next().ok_or("missing shard ID")?.parse::<u32>()?;
    std::fs::create_dir_all(&directory)?;

    let mut runtime = monoio::RuntimeBuilder::<Driver>::new().build()?;
    runtime.block_on(async move {
        match mode.as_str() {
            "write" => write_forever(directory, shard_id).await,
            "recover" => recover_and_print(directory, shard_id).await,
            _ => Err(format!("unknown mode {mode}").into()),
        }
    })
}

fn config() -> MemoryStoreConfig {
    MemoryStoreConfig {
        max_records: 100_000,
        max_cache_entries: 128,
        max_vector_dimensions: 8,
        max_retrieve_limit: 100_000,
        hot_tier: None,
    }
}

async fn write_forever(
    directory: PathBuf,
    shard_id: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut memory =
        PersistentMemory::recover(config(), directory, shard_id, OffsetDateTime::now_utc()).await?;
    println!(
        "READY backend={} shard={shard_id}",
        if memory.wal_uses_kernel_registered_buffers() {
            "io_uring-fixed"
        } else {
            "legacy"
        }
    );
    io::stdout().flush()?;

    loop {
        let expected_id = memory.next_record_id();
        let agent_id = if expected_id % 2 == 0 {
            "agent-even"
        } else {
            "agent-odd"
        };
        let content = format!("record-{expected_id}");
        println!("BEGIN id={expected_id} agent={agent_id}");
        io::stdout().flush()?;
        let record = memory
            .record_at(
                RecordInput {
                    agent_id: agent_id.to_owned(),
                    content,
                    vector: Some(vec![expected_id as f32, 1.0]),
                    metadata: json!({"sequence": expected_id}),
                },
                OffsetDateTime::now_utc(),
            )
            .await?;
        println!("DURABLE id={} agent={agent_id}", record.id);
        io::stdout().flush()?;
        std::thread::sleep(Duration::from_micros(250));
    }
}

async fn recover_and_print(
    directory: PathBuf,
    shard_id: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    let memory =
        PersistentMemory::recover(config(), directory, shard_id, OffsetDateTime::now_utc()).await?;
    println!(
        "{}",
        serde_json::to_string(&memory.store().export_image_at(OffsetDateTime::now_utc()))?
    );
    Ok(())
}
