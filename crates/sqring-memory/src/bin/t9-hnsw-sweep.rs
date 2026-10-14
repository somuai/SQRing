//! T9 diagnostic-only HNSW sweep on separate synthetic and Goal 12 v3 inputs.
//! The v3 cache is a geometric workload, not a labelled retrieval evaluation.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{BufRead, BufReader},
    path::Path,
    time::Instant,
};
use usearch::{Index, IndexOptions, MetricKind, ScalarKind};

const N: usize = 10_000;
const SYNTHETIC_D: usize = 1_536;
const K: usize = 10;
const QUERIES: usize = 20;
const CANDIDATES: usize = 512;

#[derive(Serialize)]
struct Row {
    m: usize,
    ef_construction: usize,
    ef_search: usize,
    build_ns: u64,
    query_ns: Vec<u64>,
    matched_of_200: usize,
    recall_at_10: f64,
    reaches_0_95: bool,
    index_memory_bytes: usize,
}

#[derive(Deserialize)]
struct CacheRow {
    content_sha256: String,
    vector: Vec<f32>,
}

#[derive(Deserialize)]
struct Goal12Manifest {
    protocol_version: String,
    embedding_model: String,
    vector_dimensions: usize,
}

fn vector(seed: u64) -> Vec<f32> {
    let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
    let mut v = Vec::with_capacity(SYNTHETIC_D);
    for _ in 0..SYNTHETIC_D {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let bits = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
        let unit = ((bits >> 40) as f32) / ((1_u32 << 24) as f32);
        v.push(unit * 2.0 - 1.0);
    }
    v
}

fn load_cache_rows<R: BufRead>(
    reader: R,
    dimensions: usize,
    needed: usize,
) -> Result<Vec<Vec<f32>>, Box<dyn std::error::Error>> {
    let mut seen = HashSet::with_capacity(needed);
    let mut selected = Vec::with_capacity(needed);
    for line in reader.lines() {
        let line = line?;
        let row: CacheRow = serde_json::from_str(&line)?;
        if row.content_sha256.len() != 64
            || !row
                .content_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            || row.vector.len() != dimensions
            || row.vector.iter().any(|value| !value.is_finite())
        {
            return Err("invalid Goal 12 v3 embedding cache row".into());
        }
        if seen.insert(row.content_sha256) {
            selected.push(row.vector);
            if selected.len() == needed {
                return Ok(selected);
            }
        }
    }
    Err(format!("Goal 12 v3 cache has fewer than {needed} distinct vectors").into())
}
fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (dot, an, bn) = a
        .iter()
        .zip(b)
        .fold((0.0f64, 0.0f64, 0.0f64), |(dot, an, bn), (a, b)| {
            let a = f64::from(*a);
            let b = f64::from(*b);
            (dot + a * b, an + a * a, bn + b * b)
        });
    if an == 0.0 || bn == 0.0 {
        0.0
    } else {
        (dot / (an.sqrt() * bn.sqrt())) as f32
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::consts::OS != "linux" {
        return Err("dedicated Linux required".into());
    }
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let (output, dimensions, vectors, queries, condition) = match args.as_slice() {
        [mode, output] if mode == "--synthetic" => (
            output,
            SYNTHETIC_D,
            (0..N).map(|i| vector(i as u64 + 1)).collect::<Vec<_>>(),
            (0..QUERIES)
                .map(|i| vector(0x5172_1a9d_u64 ^ i as u64))
                .collect::<Vec<_>>(),
            "Goal 10 deterministic synthetic vectors; exact cosine oracle",
        ),
        [mode, cache, manifest, output] if mode == "--goal12-v3" => {
            let meta: Goal12Manifest = serde_json::from_slice(&fs::read(manifest)?)?;
            if meta.protocol_version != "sqring-goal12-v3"
                || !meta.embedding_model.starts_with("Qwen3-Embedding-0.6B")
                || meta.vector_dimensions != 1_024
            {
                return Err("cache manifest is not the expected Goal 12 v3 model/dimension".into());
            }
            let rows = load_cache_rows(
                BufReader::new(fs::File::open(Path::new(cache))?),
                meta.vector_dimensions,
                N + QUERIES,
            )?;
            let queries = rows[N..].to_vec();
            let vectors = rows[..N].to_vec();
            (output, meta.vector_dimensions, vectors, queries,
             "Goal 12 v3 cache: first 10,020 distinct rows in file order; first 10,000 indexed, next 20 disjoint queries; exact cosine oracle")
        }
        _ => {
            return Err(
                "usage: t9-hnsw-sweep --synthetic OUTPUT | --goal12-v3 CACHE MANIFEST OUTPUT"
                    .into(),
            )
        }
    };
    let oracle: Vec<Vec<usize>> = queries
        .iter()
        .map(|query| {
            let mut hits = vectors
                .iter()
                .enumerate()
                .map(|(i, v)| (i, cosine(query, v)))
                .collect::<Vec<_>>();
            hits.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            hits.into_iter().take(K).map(|(i, _)| i).collect()
        })
        .collect();
    // Predeclared variants; no adaptive parameter search or production change.
    let variants = [(16, 256, 512), (16, 512, 1024), (32, 512, 1024)];
    let mut rows = Vec::new();
    for (m, add, search) in variants {
        let options = IndexOptions {
            dimensions,
            metric: MetricKind::Cos,
            quantization: ScalarKind::F32,
            connectivity: m,
            expansion_add: add,
            expansion_search: search,
            multi: false,
        };
        let index = Index::new(&options)?;
        index.reserve(N)?;
        let build_started = Instant::now();
        for (i, v) in vectors.iter().enumerate() {
            index.add(i as u64, v)?;
        }
        let build_ns = build_started.elapsed().as_nanos() as u64;
        let mut times = Vec::with_capacity(QUERIES);
        let mut matched = 0;
        for (query, exact) in queries.iter().zip(&oracle) {
            let started = Instant::now();
            let found = index.search(query, CANDIDATES)?;
            let mut candidates = found
                .keys
                .into_iter()
                .map(|id| {
                    let i = id as usize;
                    (i, cosine(query, &vectors[i]))
                })
                .collect::<Vec<_>>();
            candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let actual = candidates
                .iter()
                .take(K)
                .map(|(i, _)| *i)
                .collect::<Vec<_>>();
            times.push(started.elapsed().as_nanos() as u64);
            matched += exact.iter().filter(|i| actual.contains(i)).count();
        }
        rows.push(Row {
            m,
            ef_construction: add,
            ef_search: search,
            build_ns,
            query_ns: times,
            matched_of_200: matched,
            recall_at_10: matched as f64 / (QUERIES * K) as f64,
            reaches_0_95: matched >= 190,
            index_memory_bytes: index.memory_usage(),
        });
    }
    let artifact = serde_json::json!({"schema_version":2,"records":N,"dimensions":dimensions,
        "queries":QUERIES,"k":K,"candidate_count":CANDIDATES,
        "condition":condition,"parameter_scope":"bench-only fixed variants; production defaults unchanged",
        "rows":rows});
    fs::write(output, serde_json::to_vec_pretty(&artifact)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn v3_selection_is_first_distinct_and_preserves_order() {
        let h = |ch: char| ch.to_string().repeat(64);
        let lines = format!(
            "{{\"content_sha256\":\"{}\",\"vector\":[1.0,0.0]}}\n{{\"content_sha256\":\"{}\",\"vector\":[9.0,9.0]}}\n{{\"content_sha256\":\"{}\",\"vector\":[0.0,1.0]}}\n",
            h('a'), h('a'), h('b')
        );
        let rows = load_cache_rows(Cursor::new(lines), 2, 2).unwrap();
        assert_eq!(rows, vec![vec![1.0, 0.0], vec![0.0, 1.0]]);
    }

    #[test]
    fn v3_selection_rejects_dimension_mismatch() {
        let line = format!(
            "{{\"content_sha256\":\"{}\",\"vector\":[1.0]}}\n",
            "a".repeat(64)
        );
        assert!(load_cache_rows(Cursor::new(line), 2, 1).is_err());
    }
}
