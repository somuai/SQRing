use serde::Serialize;
use serde_json::Value;
use sqring_memory::{MemoryStore, MemoryStoreConfig, RecordInput};
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const DIMENSIONS: usize = 1_536;
const K: usize = 10;
const MIN_QUERIES_PER_SECOND: f64 = 100.0;
const MIN_RECALL_AT_10: f64 = 0.95;
const MAX_P99: Duration = Duration::from_millis(10);
const MEASURED_QUERIES: usize = 100;
const WARMUP_QUERIES: usize = 5;
const RECALL_QUERIES: usize = 20;
const INDEX_SIZES: &[usize] = &[1_000, 5_000, 10_000, 25_000, 50_000, 100_000];

#[derive(Serialize)]
struct Artifact {
    schema_version: u32,
    commit: String,
    hardware: Hardware,
    workload: Workload,
    rows: Vec<Row>,
    measured_ceiling: String,
}

#[derive(Serialize)]
struct Hardware {
    operating_system: String,
    architecture: String,
    kernel: String,
    logical_cpus: usize,
}

#[derive(Serialize)]
struct Workload {
    dimensions: usize,
    k: usize,
    measured_queries: usize,
    warmup_queries: usize,
    recall_queries: usize,
    minimum_queries_per_second: f64,
    minimum_recall_at_10: f64,
    maximum_p99_microseconds: u128,
}

#[derive(Serialize)]
struct Row {
    index_size: usize,
    build_milliseconds: u128,
    p50_microseconds: f64,
    p95_microseconds: f64,
    p99_microseconds: f64,
    mean_microseconds: f64,
    queries_per_second: f64,
    index_kind: &'static str,
    recall_at_10: f64,
    ann_memory_bytes: Option<usize>,
    acceptable: bool,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = std::env::args().nth(1);
    let queries = (0..MEASURED_QUERIES.max(WARMUP_QUERIES))
        .map(|index| deterministic_vector(0x5172_1a9d_u64 ^ index as u64))
        .collect::<Vec<_>>();
    let mut rows = Vec::new();

    for &index_size in INDEX_SIZES {
        let mut store = MemoryStore::new(MemoryStoreConfig {
            max_records: index_size,
            max_cache_entries: 1,
            max_vector_dimensions: DIMENSIONS,
            max_retrieve_limit: K,
            hot_tier: None,
        })?;
        let build_started = Instant::now();
        for record_index in 0..index_size {
            let mut input = RecordInput::new("goal10-agent", "benchmark record");
            input.vector = Some(deterministic_vector(record_index as u64 + 1));
            input.metadata = Value::Object(Default::default());
            store.record(input)?;
        }
        let build_time = build_started.elapsed();
        let index_kind = if store.ann_index_active("goal10-agent") {
            "usearch-hnsw"
        } else {
            "exact-brute-force"
        };
        let image = store.export_image_at(time::OffsetDateTime::now_utc());
        let recall_at_10 = measured_recall(&mut store, &image.records, &queries[..RECALL_QUERIES])?;
        let ann_memory_bytes = store.ann_index_memory_usage("goal10-agent");

        for query in queries.iter().take(WARMUP_QUERIES) {
            verify_result(&store_retrieve(&mut store, query)?)?;
        }

        let mut latencies = Vec::with_capacity(MEASURED_QUERIES);
        let measured_started = Instant::now();
        for query in queries.iter().take(MEASURED_QUERIES) {
            let started = Instant::now();
            let result = store_retrieve(&mut store, query)?;
            latencies.push(started.elapsed());
            verify_result(&result)?;
        }
        let elapsed = measured_started.elapsed();
        latencies.sort_unstable();
        let p99 = percentile(&latencies, 0.99);
        let queries_per_second = MEASURED_QUERIES as f64 / elapsed.as_secs_f64();
        let acceptable = p99 <= MAX_P99
            && queries_per_second >= MIN_QUERIES_PER_SECOND
            && recall_at_10 >= MIN_RECALL_AT_10;
        let mean = latencies.iter().map(Duration::as_nanos).sum::<u128>() as f64
            / MEASURED_QUERIES as f64
            / 1_000.0;
        rows.push(Row {
            index_size,
            build_milliseconds: build_time.as_millis(),
            p50_microseconds: micros(percentile(&latencies, 0.50)),
            p95_microseconds: micros(percentile(&latencies, 0.95)),
            p99_microseconds: micros(p99),
            mean_microseconds: mean,
            queries_per_second,
            index_kind,
            recall_at_10,
            ann_memory_bytes,
            acceptable,
        });
        eprintln!(
            "GOAL10_KNN size={index_size} index={index_kind} recall_at_10={recall_at_10:.4} p99_us={:.3} qps={queries_per_second:.3} acceptable={acceptable}",
            micros(p99)
        );
        if !acceptable {
            break;
        }
    }

    let last_acceptable = rows
        .iter()
        .rev()
        .find(|row| row.acceptable)
        .map(|row| row.index_size);
    let first_unacceptable = rows
        .iter()
        .find(|row| !row.acceptable)
        .map(|row| row.index_size);
    let measured_ceiling = match (last_acceptable, first_unacceptable) {
        (Some(pass), Some(fail)) => format!("greater than or equal to {pass} and less than {fail}"),
        (None, Some(fail)) => format!("less than {fail}"),
        (Some(pass), None) => format!("greater than or equal to {pass}"),
        (None, None) => "not measured".to_owned(),
    };
    let artifact = Artifact {
        schema_version: 1,
        commit: command_output("git", &["rev-parse", "HEAD"]),
        hardware: Hardware {
            operating_system: std::env::consts::OS.to_owned(),
            architecture: std::env::consts::ARCH.to_owned(),
            kernel: command_output("uname", &["-sr"]),
            logical_cpus: std::thread::available_parallelism().map_or(1, usize::from),
        },
        workload: Workload {
            dimensions: DIMENSIONS,
            k: K,
            measured_queries: MEASURED_QUERIES,
            warmup_queries: WARMUP_QUERIES,
            recall_queries: RECALL_QUERIES,
            minimum_queries_per_second: MIN_QUERIES_PER_SECOND,
            minimum_recall_at_10: MIN_RECALL_AT_10,
            maximum_p99_microseconds: MAX_P99.as_micros(),
        },
        rows,
        measured_ceiling,
    };
    let json = serde_json::to_string_pretty(&artifact)?;
    if let Some(output) = output {
        fs::write(Path::new(&output), &json)?;
    }
    println!("{json}");
    Ok(())
}

fn measured_recall(
    store: &mut MemoryStore,
    records: &[sqring_memory::StoredRecord],
    queries: &[Vec<f32>],
) -> Result<f64, Box<dyn std::error::Error>> {
    let mut overlap = 0_usize;
    for query in queries {
        let mut exact = records
            .iter()
            .filter_map(|stored| {
                stored
                    .vector
                    .as_ref()
                    .map(|vector| (stored.record.id, exact_cosine_similarity(query, vector)))
            })
            .collect::<Vec<_>>();
        exact.sort_by(|left, right| {
            right
                .1
                .total_cmp(&left.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        exact.truncate(K);
        let actual = store_retrieve(store, query)?;
        let actual_ids = actual
            .iter()
            .map(|entry| entry.record.id)
            .collect::<std::collections::HashSet<_>>();
        overlap += exact
            .iter()
            .filter(|(record_id, _)| actual_ids.contains(record_id))
            .count();
    }
    Ok(overlap as f64 / (queries.len() * K) as f64)
}

fn exact_cosine_similarity(left: &[f32], right: &[f32]) -> f32 {
    let (dot, left_norm, right_norm) = left.iter().zip(right).fold(
        (0.0_f64, 0.0_f64, 0.0_f64),
        |(dot, left_norm, right_norm), (left, right)| {
            let left = f64::from(*left);
            let right = f64::from(*right);
            (
                dot + left * right,
                left_norm + left * left,
                right_norm + right * right,
            )
        },
    );
    let denominator = left_norm.sqrt() * right_norm.sqrt();
    if denominator == 0.0 {
        0.0
    } else {
        (dot / denominator) as f32
    }
}

fn store_retrieve(
    store: &mut MemoryStore,
    query: &[f32],
) -> Result<Vec<sqring_memory::RetrievedRecord>, sqring_memory::MemoryError> {
    store.retrieve("goal10-agent", Some(query), K)
}

fn verify_result(result: &[sqring_memory::RetrievedRecord]) -> Result<(), &'static str> {
    if result.len() != K {
        return Err("exact KNN returned the wrong result count");
    }
    if result
        .windows(2)
        .any(|pair| pair[0].similarity < pair[1].similarity)
    {
        return Err("exact KNN results are not sorted by descending similarity");
    }
    Ok(())
}

fn deterministic_vector(seed: u64) -> Vec<f32> {
    let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
    let mut vector = Vec::with_capacity(DIMENSIONS);
    for _ in 0..DIMENSIONS {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let bits = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
        let unit = ((bits >> 40) as f32) / ((1_u32 << 24) as f32);
        vector.push(unit * 2.0 - 1.0);
    }
    vector
}

fn percentile(sorted: &[Duration], quantile: f64) -> Duration {
    assert!(!sorted.is_empty());
    assert!((0.0..=1.0).contains(&quantile));
    let rank = (sorted.len() as f64 * quantile).ceil().max(1.0) as usize;
    sorted[rank - 1]
}

fn micros(duration: Duration) -> f64 {
    duration.as_nanos() as f64 / 1_000.0
}

fn command_output(program: &str, arguments: &[&str]) -> String {
    Command::new(program)
        .args(arguments)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "unavailable".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_percentiles_are_self_consistent() {
        let values = (1..=1_000).map(Duration::from_micros).collect::<Vec<_>>();
        assert_eq!(percentile(&values, 0.50), Duration::from_micros(500));
        assert_eq!(percentile(&values, 0.95), Duration::from_micros(950));
        assert_eq!(percentile(&values, 0.99), Duration::from_micros(990));
    }

    #[test]
    fn deterministic_vectors_are_stable_and_finite() {
        assert_eq!(deterministic_vector(7), deterministic_vector(7));
        assert_ne!(deterministic_vector(7), deterministic_vector(8));
        assert!(deterministic_vector(7)
            .iter()
            .all(|value| value.is_finite()));
    }
}
