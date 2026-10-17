//! Pre-registered W3 session-level LongMemEval baselines. Raw rows stay off Git.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqring_bench::goal12::{
    content_hash, file_hash, load_longmemeval, EvaluationCase, LONGMEMEVAL_SHA256,
};
use sqring_memory::{MemoryCapacityLimits, MemoryStore, MemoryStoreConfig, RecordInput};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    error::Error,
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Write},
    path::Path,
    time::Instant,
};

const TASK: &str = "Given a question about an agent's past interactions, retrieve memory records that contain evidence needed to answer it.";
const K_VALUES: [usize; 3] = [5, 10, 20];
const METHODS: [&str; 3] = ["dense", "bm25", "hybrid"];
const MAX_RECORDS: usize = 1_000;
const MAX_AGENTS: usize = 1;
const MAX_BYTES: usize = 1024 * 1024 * 1024;
const BOOTSTRAP_SAMPLES: usize = 10_000;
const BOOTSTRAP_SEED: u64 = 20_261_014;

type EmbeddingVectors = HashMap<String, Vec<f32>>;
type VectorCacheLoad = Result<(EmbeddingVectors, String), Box<dyn Error>>;

#[derive(Deserialize)]
struct CacheRow {
    content_sha256: String,
    vector: Vec<f32>,
}

#[derive(Default)]
struct Session {
    text: String,
    unit_hashes: Vec<String>,
}

#[derive(Clone, Copy, Default, Serialize)]
struct Metrics {
    recall: f64,
    recall_any: f64,
    recall_all: f64,
    ndcg: f64,
}

#[derive(Serialize)]
struct CaseRow {
    question_id: String,
    category: String,
    abstention: bool,
    relevant_sessions: usize,
    candidate_sessions: usize,
    unit_count: usize,
    accounted_bytes: usize,
    rankings: BTreeMap<String, Vec<String>>,
    scores: BTreeMap<String, BTreeMap<usize, Metrics>>,
    bm25_build_ns: u64,
    dense_query_ns: u64,
    bm25_query_ns: u64,
    hybrid_query_ns: u64,
}

fn query_text(question: &str) -> String {
    format!("Instruct: {TASK}\nQuery: {question}")
}

fn sha256_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn command_text(program: &str, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = std::process::Command::new(program).args(args).output()?;
    if !output.status.success() {
        return Err(format!("{program} failed while recording platform/source provenance").into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn require_committed_evaluator() -> Result<(), Box<dyn Error>> {
    let path = file!();
    let tracked = std::process::Command::new("git")
        .args(["ls-files", "--error-unmatch", "--", path])
        .output()?;
    if !tracked.status.success() {
        return Err(format!("W3 evaluator is not committed: {path}").into());
    }
    let status = std::process::Command::new("git")
        .args(["status", "--porcelain", "--", path])
        .output()?;
    if !status.status.success() || !status.stdout.is_empty() {
        return Err(format!("W3 evaluator differs from HEAD: {path}").into());
    }
    Ok(())
}

fn load_needed_vectors(path: &Path, needed: &HashSet<String>) -> VectorCacheLoad {
    let mut vectors = HashMap::with_capacity(needed.len());
    let mut hash = Sha256::new();
    let mut reader = BufReader::new(File::open(path)?);
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line)? != 0 {
        hash.update(&line);
        let prefix = b"{\"content_sha256\":\"";
        if !line.starts_with(prefix) || line.len() < prefix.len() + 64 {
            return Err("embedding-cache row has unexpected framing".into());
        }
        let key = std::str::from_utf8(&line[prefix.len()..prefix.len() + 64])?;
        if needed.contains(key) && !vectors.contains_key(key) {
            let row: CacheRow = serde_json::from_slice(&line)?;
            if row.content_sha256 != key
                || row.vector.len() != 1_024
                || row.vector.iter().any(|v| !v.is_finite())
            {
                return Err("cached embedding failed identity/dimension validation".into());
            }
            vectors.insert(row.content_sha256, row.vector);
        }
        line.clear();
    }
    if vectors.len() != needed.len() {
        return Err(format!(
            "embedding cache missing {} required hashes",
            needed.len() - vectors.len()
        )
        .into());
    }
    Ok((vectors, format!("{:x}", hash.finalize())))
}

fn cosine(a: &[f32], b: &[f32]) -> f64 {
    let (mut dot, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (&x, &y) in a.iter().zip(b) {
        let (x, y) = (f64::from(x), f64::from(y));
        dot += x * y;
        aa += x * x;
        bb += y * y;
    }
    if aa == 0.0 || bb == 0.0 {
        0.0
    } else {
        dot / (aa.sqrt() * bb.sqrt())
    }
}

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

fn ranked(scores: HashMap<String, f64>) -> Vec<String> {
    let mut scores = scores.into_iter().collect::<Vec<_>>();
    scores.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scores.into_iter().map(|(id, _)| id).collect()
}

type Bm25Document = (String, usize, HashMap<String, usize>);

fn bm25_prepare(sessions: &BTreeMap<String, Session>) -> (Vec<Bm25Document>, f64) {
    let documents = sessions
        .iter()
        .map(|(id, session)| {
            let words = tokens(&session.text);
            let mut term_counts = HashMap::<String, usize>::new();
            for word in &words {
                *term_counts.entry(word.clone()).or_default() += 1;
            }
            (id.clone(), words.len(), term_counts)
        })
        .collect::<Vec<_>>();
    let avg_len =
        documents.iter().map(|(_, len, _)| *len).sum::<usize>() as f64 / documents.len() as f64;
    (documents, avg_len)
}

fn bm25_rank(documents: &[Bm25Document], avg_len: f64, question: &str) -> Vec<String> {
    let n = documents.len() as f64;
    let query = tokens(question).into_iter().collect::<HashSet<_>>();
    let mut df = HashMap::<String, usize>::new();
    for word in &query {
        df.insert(
            word.clone(),
            documents
                .iter()
                .filter(|(_, _, tf)| tf.contains_key(word))
                .count(),
        );
    }
    ranked(
        documents
            .iter()
            .map(|(id, len, tf)| {
                let score = query
                    .iter()
                    .map(|word| {
                        let freq = *tf.get(word).unwrap_or(&0) as f64;
                        if freq == 0.0 {
                            return 0.0;
                        }
                        let doc_freq = *df.get(word).unwrap_or(&0) as f64;
                        let idf = (1.0 + (n - doc_freq + 0.5) / (doc_freq + 0.5)).ln();
                        let norm = 1.2 * (1.0 - 0.75 + 0.75 * *len as f64 / avg_len);
                        idf * freq * 2.2 / (freq + norm)
                    })
                    .sum::<f64>();
                (id.clone(), score)
            })
            .collect(),
    )
}

fn hybrid_rank(dense: &[String], bm25: &[String]) -> Vec<String> {
    let mut scores = dense
        .iter()
        .map(|id| (id.clone(), 0.0))
        .collect::<HashMap<String, f64>>();
    for ranking in [dense, bm25] {
        for (index, id) in ranking.iter().take(100).enumerate() {
            *scores.entry(id.clone()).or_default() += 1.0 / (60 + index + 1) as f64;
        }
    }
    ranked(scores)
}

fn score(ranking: &[String], relevant: &BTreeSet<String>, k: usize) -> Metrics {
    let found = ranking
        .iter()
        .take(k)
        .filter(|id| relevant.contains(*id))
        .count();
    let dcg = ranking
        .iter()
        .take(k)
        .enumerate()
        .filter(|(_, id)| relevant.contains(*id))
        .map(|(i, _)| 1.0 / ((i + 2) as f64).log2())
        .sum::<f64>();
    let ideal = (0..relevant.len().min(k))
        .map(|i| 1.0 / ((i + 2) as f64).log2())
        .sum::<f64>();
    Metrics {
        recall: found as f64 / relevant.len() as f64,
        recall_any: f64::from(found > 0),
        recall_all: f64::from(found == relevant.len()),
        ndcg: dcg / ideal,
    }
}

fn evaluate_case(
    case: &EvaluationCase,
    vectors: &EmbeddingVectors,
) -> Result<CaseRow, Box<dyn Error>> {
    let mut store = MemoryStore::new_with_capacity_limits(
        MemoryStoreConfig {
            max_records: MAX_RECORDS,
            max_cache_entries: 1,
            max_vector_dimensions: 1_024,
            max_retrieve_limit: 20,
            hot_tier: None,
        },
        MemoryCapacityLimits {
            max_agents: MAX_AGENTS,
            max_total_records: MAX_RECORDS,
            max_total_bytes: MAX_BYTES,
        },
    )?;
    let mut sessions = BTreeMap::<String, Session>::new();
    for unit in &case.units {
        let key = content_hash(&unit.text);
        let vector = vectors.get(&key).ok_or("missing memory-unit vector")?;
        let mut input = RecordInput::new(&case.agent_id, &unit.text);
        input.vector = Some(vector.clone());
        store.record(input)?;
        let session = sessions.entry(unit.evidence_group.clone()).or_default();
        session.text.push_str(&unit.text);
        session.unit_hashes.push(key);
    }
    if store.record_count() != case.units.len() || case.units.len() > MAX_RECORDS {
        return Err("W3 invalid: retention eviction or count mismatch".into());
    }
    if !case
        .evidence_groups
        .is_subset(&sessions.keys().cloned().collect())
    {
        return Err("relevant session absent from raw haystack".into());
    }
    let mut row = CaseRow {
        question_id: case.id.clone(),
        category: case.category.clone(),
        abstention: case.abstention,
        relevant_sessions: case.evidence_groups.len(),
        candidate_sessions: sessions.len(),
        unit_count: case.units.len(),
        accounted_bytes: store.accounted_memory_bytes(),
        rankings: BTreeMap::new(),
        scores: BTreeMap::new(),
        bm25_build_ns: 0,
        dense_query_ns: 0,
        bm25_query_ns: 0,
        hybrid_query_ns: 0,
    };
    if case.abstention {
        return Ok(row);
    }
    let query = vectors
        .get(&content_hash(&query_text(&case.question)))
        .ok_or("missing question vector")?;
    let dense_start = Instant::now();
    let dense = ranked(
        sessions
            .iter()
            .map(|(id, session)| {
                let score = session
                    .unit_hashes
                    .iter()
                    .map(|key| cosine(query, &vectors[key]))
                    .fold(f64::NEG_INFINITY, f64::max);
                (id.clone(), score)
            })
            .collect(),
    );
    row.dense_query_ns = dense_start.elapsed().as_nanos() as u64;
    let bm25_build_start = Instant::now();
    let (bm25_documents, avg_len) = bm25_prepare(&sessions);
    row.bm25_build_ns = bm25_build_start.elapsed().as_nanos() as u64;
    let bm25_start = Instant::now();
    let bm25 = bm25_rank(&bm25_documents, avg_len, &case.question);
    row.bm25_query_ns = bm25_start.elapsed().as_nanos() as u64;
    let hybrid_start = Instant::now();
    let hybrid = hybrid_rank(&dense, &bm25);
    row.hybrid_query_ns = hybrid_start.elapsed().as_nanos() as u64;
    for (method, ranking) in [("dense", dense), ("bm25", bm25), ("hybrid", hybrid)] {
        if ranking.len() != sessions.len()
            || ranking.iter().collect::<HashSet<_>>().len() != sessions.len()
        {
            return Err("W3 invalid: non-unique or incomplete session ranking".into());
        }
        let scores = K_VALUES
            .into_iter()
            .map(|k| (k, score(&ranking, &case.evidence_groups, k)))
            .collect();
        row.scores.insert(method.into(), scores);
        row.rankings.insert(method.into(), ranking);
    }
    Ok(row)
}

fn mean(values: impl Iterator<Item = f64>, count: usize) -> f64 {
    values.sum::<f64>() / count as f64
}

fn ci(values: &[f64]) -> [f64; 2] {
    let mut state = BOOTSTRAP_SEED;
    let mut samples = Vec::with_capacity(BOOTSTRAP_SAMPLES);
    for _ in 0..BOOTSTRAP_SAMPLES {
        let mut total = 0.0;
        for _ in 0..values.len() {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let i = (state.wrapping_mul(0x2545_f491_4f6c_dd1d) % values.len() as u64) as usize;
            total += values[i];
        }
        samples.push(total / values.len() as f64);
    }
    samples.sort_by(f64::total_cmp);
    [samples[250], samples[9_750]]
}

fn distribution(values: &[usize]) -> Value {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let percentile = |numerator: usize, denominator: usize| {
        let index = (sorted.len() - 1) * numerator / denominator;
        sorted[index]
    };
    json!({
        "count": sorted.len(),
        "min": sorted.first().copied().unwrap_or(0),
        "p50": percentile(1, 2),
        "p90": percentile(9, 10),
        "max": sorted.last().copied().unwrap_or(0),
        "total": sorted.iter().sum::<usize>(),
    })
}

fn summarize(rows: &[CaseRow]) -> Value {
    let answerable = rows
        .iter()
        .filter(|row| !row.abstention)
        .collect::<Vec<_>>();
    let n = answerable.len();
    let mut methods = serde_json::Map::new();
    let mut paired = serde_json::Map::new();
    for method in METHODS {
        let mut by_k = serde_json::Map::new();
        for k in K_VALUES {
            let per = answerable
                .iter()
                .map(|row| row.scores[method][&k])
                .collect::<Vec<_>>();
            let recalls = per.iter().map(|s| s.recall).collect::<Vec<_>>();
            let recall_any = per.iter().map(|s| s.recall_any).collect::<Vec<_>>();
            let recall_all = per.iter().map(|s| s.recall_all).collect::<Vec<_>>();
            let ndcgs = per.iter().map(|s| s.ndcg).collect::<Vec<_>>();
            by_k.insert(
                k.to_string(),
                json!({
                    "recall": mean(recalls.iter().copied(), n), "recall_ci95": ci(&recalls),
                    "recall_any": mean(recall_any.iter().copied(), n), "recall_any_ci95": ci(&recall_any),
                    "recall_all": mean(recall_all.iter().copied(), n), "recall_all_ci95": ci(&recall_all),
                    "ndcg": mean(ndcgs.iter().copied(), n), "ndcg_ci95": ci(&ndcgs),
                }),
            );
        }
        methods.insert(method.into(), Value::Object(by_k));
    }
    for (method, baseline) in [("hybrid", "dense"), ("hybrid", "bm25"), ("dense", "bm25")] {
        let mut by_k = serde_json::Map::new();
        for k in K_VALUES {
            let recall_delta = answerable
                .iter()
                .map(|row| row.scores[method][&k].recall - row.scores[baseline][&k].recall)
                .collect::<Vec<_>>();
            let recall_any_delta = answerable
                .iter()
                .map(|row| row.scores[method][&k].recall_any - row.scores[baseline][&k].recall_any)
                .collect::<Vec<_>>();
            let recall_all_delta = answerable
                .iter()
                .map(|row| row.scores[method][&k].recall_all - row.scores[baseline][&k].recall_all)
                .collect::<Vec<_>>();
            let ndcg_delta = answerable
                .iter()
                .map(|row| row.scores[method][&k].ndcg - row.scores[baseline][&k].ndcg)
                .collect::<Vec<_>>();
            by_k.insert(
                k.to_string(),
                json!({
                    "recall_delta": mean(recall_delta.iter().copied(), n),
                    "recall_delta_ci95": ci(&recall_delta),
                    "recall_any_delta": mean(recall_any_delta.iter().copied(), n),
                    "recall_any_delta_ci95": ci(&recall_any_delta),
                    "recall_all_delta": mean(recall_all_delta.iter().copied(), n),
                    "recall_all_delta_ci95": ci(&recall_all_delta),
                    "ndcg_delta": mean(ndcg_delta.iter().copied(), n),
                    "ndcg_delta_ci95": ci(&ndcg_delta),
                }),
            );
        }
        paired.insert(format!("{method}_minus_{baseline}"), Value::Object(by_k));
    }
    let best_recall = methods["dense"]["20"]["recall"]
        .as_f64()
        .unwrap()
        .max(methods["bm25"]["20"]["recall"].as_f64().unwrap());
    let best_ndcg = methods["dense"]["20"]["ndcg"]
        .as_f64()
        .unwrap()
        .max(methods["bm25"]["20"]["ndcg"].as_f64().unwrap());
    let hybrid_recall = methods["hybrid"]["20"]["recall"].as_f64().unwrap();
    let hybrid_ndcg = methods["hybrid"]["20"]["ndcg"].as_f64().unwrap();
    let answerable_candidates = answerable
        .iter()
        .map(|row| row.candidate_sessions)
        .collect::<Vec<_>>();
    let abstention_candidates = rows
        .iter()
        .filter(|row| row.abstention)
        .map(|row| row.candidate_sessions)
        .collect::<Vec<_>>();
    json!({
        "answerable_denominator": n,
        "abstention_denominator": rows.len() - n,
        "candidate_sessions_per_question": {
            "answerable": distribution(&answerable_candidates),
            "unanswerable": distribution(&abstention_candidates),
        },
        "methods": methods,
        "paired": paired,
        "registered_primary_gate_k20": {
            "hybrid_recall_not_worse_by_more_than_0_01": hybrid_recall >= best_recall - 0.01,
            "hybrid_ndcg_not_worse_by_more_than_0_01": hybrid_ndcg >= best_ndcg - 0.01,
            "stronger_baseline_recall": best_recall,
            "stronger_baseline_ndcg": best_ndcg,
        },
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    require_committed_evaluator()?;
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [dataset, cache, manifest, raw_dir, compact] = args.as_slice() else {
        return Err(
            "usage: w3-longmemeval-retrieval DATASET CACHE MANIFEST EMPTY_SSD_RAW_DIR COMPACT_JSON"
                .into(),
        );
    };
    let raw_dir = Path::new(raw_dir);
    if raw_dir.exists() && raw_dir.read_dir()?.next().is_some() {
        return Err("W3 raw directory must be empty; no previous output may be overwritten".into());
    }
    fs::create_dir_all(raw_dir)?;
    let dataset_hash = file_hash(Path::new(dataset))?;
    if dataset_hash != LONGMEMEVAL_SHA256 {
        return Err("official LongMemEval dataset SHA-256 mismatch".into());
    }
    let manifest_bytes = fs::read(manifest)?;
    let manifest_json: Value = serde_json::from_slice(&manifest_bytes)?;
    if manifest_json["protocol_version"] != "sqring-goal12-v3"
        || manifest_json["vector_dimensions"] != 1_024
        || manifest_json["embedding_task"] != TASK
    {
        return Err("Goal 12 v3 provenance mismatch".into());
    }
    let cases = load_longmemeval(Path::new(dataset))?;
    if cases.len() != 500
        || cases
            .iter()
            .filter(|c| !c.abstention && !c.evidence_groups.is_empty())
            .count()
            != 470
        || cases.iter().filter(|c| c.abstention).count() != 30
    {
        return Err("W3 pre-registered 500/470/30 denominators mismatch".into());
    }
    let needed = cases
        .iter()
        .flat_map(|case| {
            case.units
                .iter()
                .map(|unit| content_hash(&unit.text))
                .chain(std::iter::once(content_hash(&query_text(&case.question))))
                .collect::<Vec<_>>()
        })
        .collect::<HashSet<_>>();
    let (vectors, cache_hash) = load_needed_vectors(Path::new(cache), &needed)?;
    let raw_path = raw_dir.join("per-question.jsonl");
    let mut raw = BufWriter::new(File::create(&raw_path)?);
    let mut rows = Vec::with_capacity(cases.len());
    for (index, case) in cases.iter().enumerate() {
        let row = evaluate_case(case, &vectors)?;
        serde_json::to_writer(&mut raw, &row)?;
        raw.write_all(b"\n")?;
        rows.push(row);
        if (index + 1) % 50 == 0 {
            eprintln!("W3 evaluated {}/500", index + 1);
        }
    }
    raw.flush()?;
    let raw_hash = file_hash(&raw_path)?;
    let git_head = command_text("git", &["rev-parse", "HEAD"])?;
    let harness_hash = file_hash(Path::new(file!()))?;
    let protocol_hash = file_hash(Path::new("docs/preregistration.md"))?;
    let summary = json!({
        "schema_version": 1,
        "protocol": "W3 docs/preregistration.md committed 2026-10-14",
        "source_git_head": git_head,
        "harness_source_sha256": harness_hash,
        "preregistration_sha256": protocol_hash,
        "source_uncommitted": false,
        "scope": "local macOS exact dense, BM25 and RRF session-level retrieval; no LLM answer/judge comparison",
        "platform": {"os": std::env::consts::OS, "arch": std::env::consts::ARCH,
                     "kernel": command_text("uname", &["-r"])?,
                     "cpu": command_text("sysctl", &["-n", "machdep.cpu.brand_string"])?,
                     "driver": "offline exact baseline / macOS legacy for cap-validation store"},
        "provenance": {
            "dataset_sha256": dataset_hash,
            "embedding_cache_sha256": cache_hash,
            "run_manifest_sha256": sha256_bytes(&manifest_bytes),
            "per_question_raw_sha256": raw_hash,
        },
        "caps": {"shards":1,"process_agents":MAX_AGENTS,"process_records":MAX_RECORDS,
                 "process_accounted_bytes":MAX_BYTES,"per_shard_agents":MAX_AGENTS,
                 "per_shard_records":MAX_RECORDS,"per_shard_accounted_bytes":MAX_BYTES,
                 "per_agent_retention":MAX_RECORDS,"rejections":0,"evictions":0},
        "methods": summarize(&rows),
        "bootstrap": {"unit":"paired question","samples":BOOTSTRAP_SAMPLES,"seed":BOOTSTRAP_SEED},
        "raw_data_location": "external SSD; not committed due dataset license",
    });
    fs::write(compact, serde_json::to_vec_pretty(&summary)?)?;
    println!("{}", serde_json::to_string_pretty(&summary)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_scoring_deduplicates_and_bounds_ndcg() {
        let ranking = vec!["s1".into(), "s2".into(), "s3".into()];
        let relevant = BTreeSet::from(["s1".into(), "s3".into()]);
        let result = score(&ranking, &relevant, 3);
        assert_eq!(result.recall, 1.0);
        assert!(result.ndcg <= 1.0);
        assert!(result.ndcg > 0.0);
    }

    #[test]
    fn fusion_uses_unique_session_ids() {
        let dense = vec!["a".into(), "b".into()];
        let bm25 = vec!["b".into(), "a".into()];
        let ranking = hybrid_rank(&dense, &bm25);
        assert_eq!(ranking, dense);
    }
}
