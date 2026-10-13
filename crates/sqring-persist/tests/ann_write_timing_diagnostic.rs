use std::{
    io::{self, Write},
    time::Instant,
};

use sqring_memory::{MemoryStoreConfig, RecordInput};
use sqring_persist::PersistentMemory;
use time::OffsetDateTime;

const VECTOR_DIMENSIONS: usize = 1_536;
const TIMED_WRITES_PER_SIZE: usize = 5;
const POPULATION_SIZES: [usize; 3] = [100, 1_000, 5_000];

fn vector(seed: usize) -> Vec<f32> {
    (0..VECTOR_DIMENSIONS)
        .map(|dimension| {
            let value = seed
                .wrapping_mul(1_664_525)
                .wrapping_add(dimension.wrapping_mul(1_013_904_223));
            ((value % 20_001) as f32 - 10_000.0) / 10_000.0
        })
        .collect()
}

fn input(sequence: usize) -> RecordInput {
    let mut input = RecordInput::new("ann-timing-agent", format!("record-{sequence}"));
    input.vector = Some(vector(sequence));
    input
}

#[cfg_attr(feature = "fusion-runtime", monoio::test_all)]
#[cfg_attr(feature = "io-uring-runtime", monoio::test(driver = "uring"))]
#[cfg_attr(feature = "legacy-runtime", monoio::test(driver = "legacy"))]
#[ignore = "local timing diagnostic; run explicitly with --release --ignored"]
async fn reports_persistent_write_scaling_and_stage_breakdown() {
    let directory = tempfile::tempdir().expect("temporary persistence directory");
    let config = MemoryStoreConfig {
        max_records: 5_100,
        max_cache_entries: 8,
        max_vector_dimensions: VECTOR_DIMENSIONS,
        max_retrieve_limit: 10,
        hot_tier: None,
    };
    let now = OffsetDateTime::from_unix_timestamp(1).unwrap();
    let mut memory = PersistentMemory::recover(config, directory.path(), 91, now)
        .await
        .expect("recover empty persistent memory");
    let mut sequence = 0;
    for target_size in POPULATION_SIZES {
        let fixture_target = target_size - TIMED_WRITES_PER_SIZE;
        let fixture_started = Instant::now();
        while sequence < fixture_target {
            memory
                .record_at(input(sequence), now)
                .await
                .expect("fixture record should persist");
            sequence += 1;
        }
        println!(
            "persistent_fixture target_records={target_size} existing_records={fixture_target} elapsed_ms={:.3}",
            fixture_started.elapsed().as_secs_f64() * 1_000.0
        );
        let mut totals = Vec::with_capacity(TIMED_WRITES_PER_SIZE);
        let mut preflight = Vec::with_capacity(TIMED_WRITES_PER_SIZE);
        let mut wal = Vec::with_capacity(TIMED_WRITES_PER_SIZE);
        let mut ann = Vec::with_capacity(TIMED_WRITES_PER_SIZE);
        for _ in 0..TIMED_WRITES_PER_SIZE {
            let started = Instant::now();
            let record = memory
                .record_at(input(sequence), now)
                .await
                .expect("measured record should persist");
            sequence += 1;
            let total_us = started.elapsed().as_secs_f64() * 1_000_000.0;
            let stages = memory.last_commit_timings();
            let preflight_us = stages.preflight.as_secs_f64() * 1_000_000.0;
            let wal_us = stages.wal_sync.as_secs_f64() * 1_000_000.0;
            let ann_us = stages.ann_update.as_secs_f64() * 1_000_000.0;
            totals.push(total_us);
            preflight.push(preflight_us);
            wal.push(wal_us);
            ann.push(ann_us);
            println!(
                "persistent_scale target_records={target_size} actual_records={} record_id={} total_us={total_us:.3} preflight_us={preflight_us:.3} wal_write_sync_us={wal_us:.3} authoritative_apply_us={:.3} ann_update_us={ann_us:.3} ann_active={}",
                memory.store().record_count(), record.id,
                stages.authoritative_apply.as_secs_f64() * 1_000_000.0,
                memory.store().ann_index_active("ann-timing-agent")
            );
            io::stdout().flush().expect("flush diagnostic output");
        }
        let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
        println!(
            "persistent_scale_summary target_records={target_size} total_mean_us={:.3} preflight_mean_us={:.3} wal_write_sync_mean_us={:.3} ann_update_mean_us={:.3}",
            mean(&totals), mean(&preflight), mean(&wal), mean(&ann)
        );
    }
}
