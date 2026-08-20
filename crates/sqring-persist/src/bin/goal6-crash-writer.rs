use std::{
    env,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    sync::{mpsc, Arc, Barrier},
    thread,
    time::Duration,
};

use serde_json::json;
use sqring_memory::{MemoryStoreConfig, RecordId, RecordInput, ToolCallCacheKey};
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

const SHARDS: u32 = 2;
const WARMUP_CYCLES: u64 = 2;
const OPERATIONS_PER_CYCLE: u64 = 8;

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
    std::fs::create_dir_all(&directory)?;

    match mode.as_str() {
        "write" => {
            let base_time = args.next().ok_or("missing base time")?.parse::<i64>()?;
            write_forever(directory, base_time)
        }
        "recover" => {
            let shard_id = args.next().ok_or("missing shard ID")?.parse::<u32>()?;
            let recovery_time = args.next().ok_or("missing recovery time")?.parse::<i64>()?;
            let mut runtime = monoio::RuntimeBuilder::<Driver>::new().build()?;
            runtime.block_on(recover_and_print(directory, shard_id, recovery_time))
        }
        _ => Err(format!("unknown mode {mode}").into()),
    }
}

fn config() -> MemoryStoreConfig {
    MemoryStoreConfig {
        // The warmup deliberately crosses this per-agent boundary.
        max_records: 2,
        max_cache_entries: 8,
        max_vector_dimensions: 8,
        max_retrieve_limit: 16,
        hot_tier: None,
    }
}

fn write_forever(directory: PathBuf, base_time: i64) -> Result<(), Box<dyn std::error::Error>> {
    let initialized = Arc::new(Barrier::new(SHARDS as usize + 1));
    let live = Arc::new(Barrier::new(SHARDS as usize + 1));
    let (ready_tx, ready_rx) = mpsc::sync_channel(SHARDS as usize);
    let (warm_tx, warm_rx) = mpsc::sync_channel(SHARDS as usize);

    for shard_id in 0..SHARDS {
        let directory = directory.clone();
        let initialized = initialized.clone();
        let live = live.clone();
        let ready_tx = ready_tx.clone();
        let warm_tx = warm_tx.clone();
        thread::Builder::new()
            .name(format!("goal6-crash-shard-{shard_id}"))
            .spawn(move || {
                let result = run_shard(
                    directory,
                    shard_id,
                    base_time,
                    initialized,
                    live,
                    ready_tx,
                    warm_tx,
                );
                if let Err(error) = result {
                    eprintln!("shard {shard_id}: {error}");
                    std::process::exit(2);
                }
            })?;
    }
    drop(ready_tx);
    drop(warm_tx);

    let backends = (0..SHARDS)
        .map(|_| ready_rx.recv())
        .collect::<Result<Vec<_>, _>>()?;
    let backend = &backends[0].1;
    if backends.iter().any(|(_, candidate)| candidate != backend) {
        return Err("shards selected different runtime backends".into());
    }
    initialized.wait();
    for _ in 0..SHARDS {
        warm_rx.recv()?;
    }
    println!("READY backend={backend} shards={SHARDS}");
    io::stdout().flush()?;
    live.wait();

    // Worker threads intentionally run until the controller sends SIGKILL.
    loop {
        thread::park();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_shard(
    directory: PathBuf,
    shard_id: u32,
    base_time: i64,
    initialized: Arc<Barrier>,
    live: Arc<Barrier>,
    ready_tx: mpsc::SyncSender<(u32, String)>,
    warm_tx: mpsc::SyncSender<u32>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut runtime = monoio::RuntimeBuilder::<Driver>::new().build()?;
    runtime.block_on(async move {
        let start = OffsetDateTime::from_unix_timestamp(base_time)?;
        let mut memory = PersistentMemory::recover(config(), &directory, shard_id, start).await?;
        let backend = selected_backend(memory.wal_uses_kernel_registered_buffers());
        ready_tx.send((shard_id, backend.to_owned()))?;
        initialized.wait();

        let mut vector_record = None;
        for _ in 0..WARMUP_CYCLES * OPERATIONS_PER_CYCLE {
            apply_next(&mut memory, shard_id, base_time, &mut vector_record).await?;
        }
        warm_tx.send(shard_id)?;
        live.wait();

        loop {
            apply_next(&mut memory, shard_id, base_time, &mut vector_record).await?;
            std::thread::sleep(Duration::from_micros(250));
        }
    })
}

fn selected_backend(registered: bool) -> &'static str {
    if registered {
        return "io_uring-fixed";
    }
    #[cfg(feature = "io-uring-runtime")]
    {
        "io_uring-ordinary"
    }
    #[cfg(all(not(feature = "io-uring-runtime"), feature = "legacy-runtime"))]
    {
        "legacy"
    }
    #[cfg(all(
        not(feature = "io-uring-runtime"),
        not(feature = "legacy-runtime"),
        feature = "fusion-runtime",
        target_os = "linux"
    ))]
    {
        if monoio::utils::detect_uring() {
            "io_uring-ordinary"
        } else {
            "legacy"
        }
    }
    #[cfg(all(
        not(feature = "io-uring-runtime"),
        not(feature = "legacy-runtime"),
        feature = "fusion-runtime",
        not(target_os = "linux")
    ))]
    {
        "legacy"
    }
}

async fn apply_next(
    memory: &mut PersistentMemory,
    shard_id: u32,
    base_time: i64,
    vector_record: &mut Option<RecordId>,
) -> Result<(), Box<dyn std::error::Error>> {
    let sequence = memory.last_sequence() + 1;
    let cycle = (sequence - 1) / OPERATIONS_PER_CYCLE;
    let step = (sequence - 1) % OPERATIONS_PER_CYCLE;
    let agent_a = format!("shard-{shard_id}-agent-a");
    let agent_b = format!("shard-{shard_id}-agent-b");
    let now = OffsetDateTime::from_unix_timestamp(base_time + sequence as i64)?;
    let kind = match step {
        0 => "record-vector",
        1 | 5 | 7 => "record-plain",
        2 | 3 => "cache-put",
        4 => "cache-delete",
        6 => "record-delete",
        _ => unreachable!(),
    };
    println!("BEGIN shard={shard_id} sequence={sequence} kind={kind}");
    io::stdout().flush()?;

    match step {
        0 => {
            let expected_id = memory.next_record_id();
            let record = memory
                .record_at(
                    RecordInput {
                        agent_id: agent_a.clone(),
                        content: format!("vector-{shard_id}-{cycle}"),
                        vector: Some(vec![shard_id as f32, cycle as f32, 1.0]),
                        metadata: json!({"cycle": cycle, "kind": "vector", "shard": shard_id}),
                    },
                    now,
                )
                .await?;
            assert_eq!(record.id, expected_id);
            *vector_record = Some(record.id);
        }
        1 | 5 | 7 => {
            let agent_id = if step == 5 { &agent_a } else { &agent_b };
            memory
                .record_at(
                    RecordInput {
                        agent_id: agent_id.clone(),
                        content: format!("plain-{shard_id}-{cycle}-{step}"),
                        vector: None,
                        metadata: json!({"cycle": cycle, "kind": "plain", "step": step}),
                    },
                    now,
                )
                .await?;
        }
        2 => {
            memory
                .cache_put_at(
                    cache_key(shard_id, "retained", cycle % 2),
                    json!({"cycle": cycle, "shard": shard_id, "retained": true}),
                    Duration::from_secs(10_000),
                    now,
                )
                .await?;
        }
        3 => {
            memory
                .cache_put_at(
                    cache_key(shard_id, "delete-me", 0),
                    json!({"cycle": cycle, "shard": shard_id, "retained": false}),
                    Duration::from_secs(10_000),
                    now,
                )
                .await?;
        }
        4 => {
            assert!(
                memory
                    .cache_delete(cache_key(shard_id, "delete-me", 0), now)
                    .await?
            );
        }
        6 => {
            let record_id = vector_record.take().ok_or("missing vector record")?;
            // Retention may already have removed a prior cycle's record; both
            // boolean outcomes are durable and are checked by replay.
            memory.record_delete(agent_a, record_id, now).await?;
        }
        _ => unreachable!(),
    }

    println!("DURABLE shard={shard_id} sequence={sequence} kind={kind}");
    io::stdout().flush()?;
    Ok(())
}

fn cache_key(shard_id: u32, name: &str, slot: u64) -> ToolCallCacheKey {
    ToolCallCacheKey::new(
        format!("shard-{shard_id}-cache-agent"),
        name,
        json!({"slot": slot}),
    )
}

async fn recover_and_print(
    directory: PathBuf,
    shard_id: u32,
    recovery_time: i64,
) -> Result<(), Box<dyn std::error::Error>> {
    let now = OffsetDateTime::from_unix_timestamp(recovery_time)?;
    let memory = PersistentMemory::recover(config(), directory, shard_id, now).await?;
    println!(
        "{}",
        serde_json::to_string(&memory.store().export_image_at(now))?
    );
    Ok(())
}
