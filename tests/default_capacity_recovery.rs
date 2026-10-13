#![cfg(unix)]

use sqring_memory::{MemoryCapacityLimits, MemoryError, MemoryStoreConfig, RecordInput};
use sqring_persist::{PersistError, PersistentMemory};
use sqring_shard::DEFAULT_SERVER_MAX_TOTAL_RECORDS;
use time::OffsetDateTime;

#[monoio::test(driver = "legacy")]
async fn default_server_dense_record_cap_snapshots_recovers_and_replays() {
    let directory = tempfile::tempdir().unwrap();
    let now = OffsetDateTime::UNIX_EPOCH;
    let cap = DEFAULT_SERVER_MAX_TOTAL_RECORDS;
    let config = MemoryStoreConfig {
        max_records: cap + 1,
        max_cache_entries: 8,
        max_vector_dimensions: 1_536,
        max_retrieve_limit: cap,
        hot_tier: None,
    };
    let limits = MemoryCapacityLimits {
        max_total_records: cap,
        ..MemoryCapacityLimits::default()
    };
    let mut store = PersistentMemory::recover_with_capacity_limits(
        config.clone(),
        limits,
        directory.path(),
        0,
        now,
    )
    .await
    .unwrap();
    for index in 0..cap {
        let mut input = RecordInput::new("demo-agent", format!("fact-{index}"));
        input.vector = Some(vec![0.5; 1_536]);
        store.record_at(input, now).await.unwrap();
    }
    let sequence = store.last_sequence();
    assert!(matches!(
        store
            .record_at(RecordInput::new("another-agent", "over cap"), now)
            .await,
        Err(PersistError::Memory(MemoryError::CapacityExceeded { .. }))
    ));
    assert_eq!(store.last_sequence(), sequence);
    let plan = store.begin_snapshot(now);
    store.publish_snapshot(plan).await.unwrap();
    assert!(store.record_delete("demo-agent", 1, now).await.unwrap());
    let mut replacement = RecordInput::new("demo-agent", "tail replacement");
    replacement.vector = Some(vec![0.25; 1_536]);
    let replacement = store.record_at(replacement, now).await.unwrap();
    let final_sequence = store.last_sequence();
    drop(store);
    let mut recovered =
        PersistentMemory::recover_with_capacity_limits(config, limits, directory.path(), 0, now)
            .await
            .unwrap();
    assert_eq!(recovered.store().record_count(), cap);
    assert_eq!(recovered.last_sequence(), final_sequence);
    let records = recovered.retrieve("demo-agent", None, cap).unwrap();
    assert_eq!(records.len(), cap);
    assert!(!records.iter().any(|entry| entry.record.id == 1));
    assert!(records
        .iter()
        .any(|entry| entry.record.id == replacement.id));
    let query = vec![0.5; 1_536];
    let ranked = recovered.retrieve("demo-agent", Some(&query), 10).unwrap();
    assert_eq!(ranked.len(), 10);
    assert!(ranked.iter().all(|entry| entry.similarity.is_some()));
}
