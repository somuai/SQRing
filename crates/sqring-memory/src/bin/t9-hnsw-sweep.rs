//! T9 diagnostic-only HNSW sweep on separate synthetic and Goal 12 v3 inputs.
//! The v3 cache is a geometric workload, not a labelled retrieval evaluation.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::Command,
    time::Instant,
};
use usearch::{Index, IndexOptions, MetricKind, ScalarKind};

const N: usize = 10_000;
const SYNTHETIC_D: usize = 1_536;
const K: usize = 10;
const QUERIES: usize = 20;
const CANDIDATES: usize = 512;
const ROUND2_QUERIES: usize = 300;
const BOOTSTRAP_REPLICATES: usize = 10_000;
const BOOTSTRAP_SEED: u64 = 0x915f_8ab3_26c7_4d01;

#[derive(Serialize)]
struct Row {
    m: usize,
    ef_construction: usize,
    ef_search: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    build_ns: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    query_ns: Option<Vec<u64>>,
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

fn vector_dim(seed: u64, dimensions: usize) -> Vec<f32> {
    let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
    let mut v = Vec::with_capacity(dimensions);
    for _ in 0..dimensions {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let bits = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
        let unit = ((bits >> 40) as f32) / ((1_u32 << 24) as f32);
        v.push(unit * 2.0 - 1.0);
    }
    v
}

fn vector(seed: u64) -> Vec<f32> {
    vector_dim(seed, SYNTHETIC_D)
}

fn current_rss_bytes() -> Result<u64, Box<dyn std::error::Error>> {
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()?;
    if !output.status.success() {
        return Err("ps could not read current-process RSS".into());
    }
    let kib: u64 = String::from_utf8(output.stdout)?.trim().parse()?;
    Ok(kib * 1024)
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

fn bootstrap_ci95(per_query_matches: &[usize]) -> (f64, f64) {
    let mut state = BOOTSTRAP_SEED;
    let mut replicates = Vec::with_capacity(BOOTSTRAP_REPLICATES);
    for _ in 0..BOOTSTRAP_REPLICATES {
        let mut matched = 0;
        for _ in 0..per_query_matches.len() {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let index = (state.wrapping_mul(0x2545_f491_4f6c_dd1d) % per_query_matches.len() as u64)
                as usize;
            matched += per_query_matches[index];
        }
        replicates.push(matched as f64 / (per_query_matches.len() * K) as f64);
    }
    replicates.sort_by(f64::total_cmp);
    (replicates[250], replicates[9_750])
}

fn run_round2(
    args: &[String],
    only_setting: Option<(usize, usize, usize)>,
) -> Result<(), Box<dyn std::error::Error>> {
    let (output, dimensions, vectors, queries, condition, selection) = match args {
        [mode, output] if mode == "--synthetic" => (
            output,
            SYNTHETIC_D,
            (0..N).map(|i| vector(i as u64 + 1)).collect::<Vec<_>>(),
            (0..ROUND2_QUERIES)
                .map(|i| vector(0x5172_1a9d_u64 ^ i as u64))
                .collect::<Vec<_>>(),
            "Goal 10 deterministic synthetic vectors; 300 disjoint synthetic queries",
            None,
        ),
        [mode, output] if mode == "--synthetic-1024" => (
            output,
            1_024,
            (0..N)
                .map(|i| vector_dim(i as u64 + 1, 1_024))
                .collect::<Vec<_>>(),
            (0..ROUND2_QUERIES)
                .map(|i| vector_dim(0x5172_1a9d_u64 ^ i as u64, 1_024))
                .collect::<Vec<_>>(),
            "Goal 10 deterministic synthetic generator at 1024 dimensions; 300 disjoint synthetic queries",
            None,
        ),
        [mode, index, query, selection, output] if mode == "--goal12-selected" => {
            let selection: serde_json::Value = serde_json::from_slice(&fs::read(selection)?)?;
            if selection["schema_version"] != 1
                || selection["index_count"] != N
                || selection["query_count"] != ROUND2_QUERIES
                || selection["vector_dimensions"] != 1_024
            {
                return Err("round-2 selection metadata has wrong counts or dimensions".into());
            }
            let vectors = load_cache_rows(BufReader::new(fs::File::open(index)?), 1_024, N)?;
            let queries = load_cache_rows(
                BufReader::new(fs::File::open(query)?),
                1_024,
                ROUND2_QUERIES,
            )?;
            (
                output,
                1_024,
                vectors,
                queries,
                "Goal 12 v3 cached memory vectors vs distinct LongMemEval question embeddings",
                Some(selection),
            )
        }
        _ => return Err("round-2 usage: --exploratory-local --round2 --synthetic OUTPUT | --goal12-selected INDEX_JSONL QUERY_JSONL SELECTION_JSON OUTPUT".into()),
    };
    let oracle = queries
        .iter()
        .map(|query| {
            let mut hits = vectors
                .iter()
                .enumerate()
                .map(|(i, v)| (i, cosine(query, v)))
                .collect::<Vec<_>>();
            hits.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            hits.into_iter().take(K).map(|(i, _)| i).collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    // Fixed before round-2 measurements: production plus three distinct grid settings.
    let settings = [
        (16, 256, 512),
        (16, 512, 1024),
        (32, 256, 512),
        (32, 512, 1024),
    ];
    let mut rows = Vec::with_capacity(settings.len());
    if let Some(setting) = only_setting {
        if !settings.contains(&setting) {
            return Err("round-3 setting is not in the fixed grid".into());
        }
    }
    for (m, add, search) in settings {
        if only_setting.is_some_and(|setting| setting != (m, add, search)) {
            continue;
        }
        let index = Index::new(&IndexOptions {
            dimensions,
            metric: MetricKind::Cos,
            quantization: ScalarKind::F32,
            connectivity: m,
            expansion_add: add,
            expansion_search: search,
            multi: false,
        })?;
        index.reserve(N)?;
        let rss_before_bytes = if only_setting.is_some() {
            Some(current_rss_bytes()?)
        } else {
            None
        };
        let started = Instant::now();
        for (i, v) in vectors.iter().enumerate() {
            index.add(i as u64, v)?;
        }
        let build_ns = started.elapsed().as_nanos() as u64;
        let rss_after_bytes = if only_setting.is_some() {
            Some(current_rss_bytes()?)
        } else {
            None
        };
        let mut per_query_matches = Vec::with_capacity(ROUND2_QUERIES);
        for (query, exact) in queries.iter().zip(&oracle) {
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
            per_query_matches.push(exact.iter().filter(|i| actual.contains(i)).count());
        }
        let matched = per_query_matches.iter().sum::<usize>();
        let (ci_low, ci_high) = bootstrap_ci95(&per_query_matches);
        rows.push(serde_json::json!({
            "m": m,
            "ef_construction": add,
            "ef_search": search,
            "matched_of_3000": matched,
            "recall_at_10": matched as f64 / (ROUND2_QUERIES * K) as f64,
            "query_bootstrap_ci95": [ci_low, ci_high],
            "index_build_ns": build_ns,
            "index_memory_bytes": index.memory_usage(),
            "rss_before_bytes": rss_before_bytes,
            "rss_after_bytes": rss_after_bytes,
            "rss_delta_bytes": rss_before_bytes.zip(rss_after_bytes).map(|(before, after)| after as i64 - before as i64),
        }));
    }
    let artifact = serde_json::json!({
        "schema_version": if only_setting.is_some() { 4 } else { 3 },
        "condition": condition,
        "records": N,
        "queries": ROUND2_QUERIES,
        "dimensions": dimensions,
        "k": K,
        "candidate_count": CANDIDATES,
        "metric": "cosine",
        "scalar_kind": "f32",
        "platform_os": std::env::consts::OS,
        "evidence_scope": "exploratory macOS recall, index build time and index memory only; no query latency or QPS",
        "index_memory_scope": "USearch API memory estimate includes reserved capacity; not comparative process RSS",
        "rss_scope": if only_setting.is_some() { "fresh process per setting, measured after input and oracle load, before/after build; not peak or exclusive index memory" } else { "not measured" },
        "bootstrap": {"unit":"query", "replicates":BOOTSTRAP_REPLICATES, "seed":BOOTSTRAP_SEED,
            "interval":"empirical 2.5% and 97.5% percentile; descriptive, not a population guarantee"},
        "selection": selection,
        "rows": rows,
    });
    fs::write(output, serde_json::to_vec_pretty(&artifact)?)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    let exploratory_local = args.first().is_some_and(|arg| arg == "--exploratory-local");
    if exploratory_local {
        args.remove(0);
    }
    if args.first().is_some_and(|arg| arg == "--round2") {
        if !exploratory_local || std::env::consts::OS != "macos" {
            return Err("round 2 requires --exploratory-local on macOS".into());
        }
        return run_round2(&args[1..], None);
    }
    if args.first().is_some_and(|arg| arg == "--round3-single") {
        if !exploratory_local || std::env::consts::OS != "macos" || args.len() < 6 {
            return Err(
                "round 3 requires --exploratory-local --round3-single M EFC EFS MODE ... on macOS"
                    .into(),
            );
        }
        let setting = (args[1].parse()?, args[2].parse()?, args[3].parse()?);
        return run_round2(&args[4..], Some(setting));
    }
    if std::env::consts::OS != "linux" && !exploratory_local {
        return Err("dedicated Linux required".into());
    }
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
        let build_started = (!exploratory_local).then(Instant::now);
        for (i, v) in vectors.iter().enumerate() {
            index.add(i as u64, v)?;
        }
        let build_ns = build_started.map(|started| started.elapsed().as_nanos() as u64);
        let mut times = (!exploratory_local).then(|| Vec::with_capacity(QUERIES));
        let mut matched = 0;
        for (query, exact) in queries.iter().zip(&oracle) {
            let started = (!exploratory_local).then(Instant::now);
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
            if let (Some(times), Some(started)) = (&mut times, started) {
                times.push(started.elapsed().as_nanos() as u64);
            }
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
        "platform_os":std::env::consts::OS,
        "evidence_scope":if exploratory_local { "exploratory recall only; no latency or QPS" } else { "qualified Linux T9 diagnostic" },
        "metric":"cosine","scalar_kind":"f32",
        "rows":rows});
    fs::write(output, serde_json::to_vec_pretty(&artifact)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn round2_bootstrap_endpoints_are_exact() {
        assert_eq!(bootstrap_ci95(&vec![10; ROUND2_QUERIES]), (1.0, 1.0));
        assert_eq!(bootstrap_ci95(&vec![0; ROUND2_QUERIES]), (0.0, 0.0));
    }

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
