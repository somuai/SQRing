use std::{
    io::{self, Write},
    time::Instant,
};

use sqring_memory::{MemoryStoreConfig, RecordInput};
use sqring_persist::PersistentMemory;
use time::OffsetDateTime;

const ANN_ACTIVATION_RECORDS: usize = 1_001;
const VECTOR_DIMENSIONS: usize = 1_536;
const TIMED_WRITES: usize = 20;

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
async fn prints_each_persistent_post_activation_ann_write_time() {
    let directory = tempfile::tempdir().expect("temporary persistence directory");
    let config = MemoryStoreConfig {
        max_records: ANN_ACTIVATION_RECORDS + TIMED_WRITES + 1,
        max_cache_entries: 8,
        max_vector_dimensions: VECTOR_DIMENSIONS,
        max_retrieve_limit: 10,
        hot_tier: None,
    };
    let now = OffsetDateTime::from_unix_timestamp(1).unwrap();
    let mut memory = PersistentMemory::recover(config, directory.path(), 91, now)
        .await
        .expect("recover empty persistent memory");

    let fixture_started = Instant::now();
    for sequence in 0..ANN_ACTIVATION_RECORDS {
        memory
            .record_at(input(sequence), now)
            .await
            .expect("fixture record should persist");
    }
    assert!(memory.store().ann_index_active("ann-timing-agent"));
    println!(
        "persistent_fixture records={} dimensions={} elapsed_us={}",
        ANN_ACTIVATION_RECORDS,
        VECTOR_DIMENSIONS,
        fixture_started.elapsed().as_micros()
    );

    for offset in 0..TIMED_WRITES {
        let sequence = ANN_ACTIVATION_RECORDS + offset;
        let started = Instant::now();
        let record = memory
            .record_at(input(sequence), now)
            .await
            .expect("post-activation record should persist");
        println!(
            "persistent_ann_write call={} record_id={} elapsed_us={}",
            offset + 1,
            record.id,
            started.elapsed().as_micros()
        );
        io::stdout().flush().expect("flush diagnostic output");
        assert!(memory.store().ann_index_active("ann-timing-agent"));
    }
}
