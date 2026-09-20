use std::{
    io::{self, Write},
    time::Instant,
};

use serde_json::{Map, Value};
use sqring_memory::{MemoryStore, MemoryStoreConfig, RecordInput};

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
    RecordInput {
        agent_id: "ann-timing-agent".to_owned(),
        content: format!("record-{sequence}"),
        vector: Some(vector(sequence)),
        metadata: Value::Object(Map::new()),
    }
}

#[test]
#[ignore = "local timing diagnostic; run explicitly with --release --ignored"]
fn prints_each_post_activation_ann_write_time() {
    let mut store = MemoryStore::new(MemoryStoreConfig {
        max_records: ANN_ACTIVATION_RECORDS + TIMED_WRITES + 1,
        max_cache_entries: 8,
        max_vector_dimensions: VECTOR_DIMENSIONS,
        max_retrieve_limit: 10,
        hot_tier: None,
    })
    .expect("valid diagnostic configuration");

    let fixture_started = Instant::now();
    for sequence in 0..ANN_ACTIVATION_RECORDS {
        store
            .record(input(sequence))
            .expect("fixture record should be accepted");
    }
    assert!(store.ann_index_active("ann-timing-agent"));
    println!(
        "fixture records={} dimensions={} elapsed_us={}",
        ANN_ACTIVATION_RECORDS,
        VECTOR_DIMENSIONS,
        fixture_started.elapsed().as_micros()
    );

    let mut elapsed_micros = Vec::with_capacity(TIMED_WRITES);
    for offset in 0..TIMED_WRITES {
        let sequence = ANN_ACTIVATION_RECORDS + offset;
        let started = Instant::now();
        let record = store
            .record(input(sequence))
            .expect("post-activation record should be accepted");
        let elapsed = started.elapsed();
        elapsed_micros.push(elapsed.as_micros());
        println!(
            "ann_write call={} record_id={} elapsed_us={}",
            offset + 1,
            record.id,
            elapsed.as_micros()
        );
        io::stdout().flush().expect("flush diagnostic output");
        assert!(store.ann_index_active("ann-timing-agent"));
    }

    assert_eq!(elapsed_micros.len(), TIMED_WRITES);
}
