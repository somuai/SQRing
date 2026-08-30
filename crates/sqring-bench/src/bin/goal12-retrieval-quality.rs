use reqwest::{blocking::Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqring_bench::goal12::{
    category_counts, content_hash, file_hash, load_locomo, load_longmemeval, retrieval_score,
    validate_full_release, EvaluationCase, RetrievedUnit, LOCOMO_SHA256, LONGMEMEVAL_SHA256,
};
use sqring_memory::{MemoryStore, MemoryStoreConfig, RecordInput};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    env,
    error::Error,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const PROTOCOL_VERSION: &str = "sqring-goal12-v3";
const EMBEDDING_BATCH_SIZE: usize = 8;
const GPU_EMBEDDING_UBATCH_TOKENS: usize = 8_192;
const CPU_EMBEDDING_UBATCH_TOKENS: usize = 8_192;
const CPU_FALLBACK_MIN_CHARACTERS: usize = 14_000;
const MODEL_REQUEST_TIMEOUT_SECONDS: u64 = 1_800;
const EMBEDDING_MODEL: &str = "Qwen3-Embedding-0.6B-Q8_0.gguf";
const EMBEDDING_MODEL_REVISION: &str = "370f27d7550e0def9b39c1f16d3fbaa13aa67728";
const EMBEDDING_MODEL_SHA256: &str =
    "06507c7b42688469c4e7298b0a1e16deff06caf291cf0a5b278c308249c3e439";
const READER_MODEL: &str = "Qwen3-8B-Q4_K_M.gguf";
const READER_MODEL_REVISION: &str = "7c41481f57cb95916b40956ab2f0b139b296d974";
const READER_MODEL_SHA256: &str =
    "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785";
const LONGMEMEVAL_REVISION: &str = "98d7416c24c778c2fee6e6f3006e7a073259d48f";
const LOCOMO_REVISION: &str = "3eb6f2c585f5e1699204e3c3bdf7adc5c28cb376";
const TOKENIZER_REVISION: &str = "97b0c614be4d77ee51c0cef4e5f07c00f9eb65b3";
const TOKENIZER_SHA256: &str = "def76fb086971c7867b829c23a26261e38d9d74e02139253b38aeb9df8b4b50a";
const MAX_RETRIEVAL_LIMIT: usize = 200;
const ANSWER_RETRIEVAL_LIMIT: usize = 20;
const LOCOMO_ANSWER_RETRIEVAL_LIMIT: usize = 200;
const READER_CONTEXT_CHARACTER_LIMIT: usize = 60_000;
const READER_CONTEXT_TOKEN_LIMIT: usize = 32_768;
const CHAT_TEMPLATE_TOKEN_RESERVE: usize = 256;
const LONGMEMEVAL_ANSWER_MAX_TOKENS: usize = 512;
const LONGMEMEVAL_JUDGE_MAX_TOKENS: usize = 10;
const LOCOMO_GENERATION_MAX_TOKENS: usize = 4_096;
const RETRIEVAL_CUTOFFS: [usize; 8] = [1, 3, 5, 10, 20, 30, 50, 200];
const EMBEDDING_TASK: &str =
    "Given a question about an agent's past interactions, retrieve memory records that contain evidence needed to answer it.";
const LOCOMO_ANSWER_PROMPT: &str = include_str!("../../prompts/locomo-answer.txt");
const LOCOMO_JUDGE_PROMPT: &str = include_str!("../../prompts/locomo-judge.txt");
const LOCOMO_PROTOCOL_REVISION: &str =
    "mem0ai/memory-benchmarks@4b61c5d31b9c668a12b4f5e78064248a02c82d2b";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EmbeddingCacheRow {
    content_sha256: String,
    vector: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RetrievalRow {
    dataset: String,
    question_id: String,
    agent_id: String,
    category: String,
    abstention: bool,
    question: String,
    gold_answer: Value,
    question_date: Option<String>,
    evidence_groups: Vec<String>,
    retrieved: Vec<RetrievedUnit>,
    scores_at_k: BTreeMap<usize, sqring_bench::goal12::RetrievalScore>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AnswerRow {
    dataset: String,
    question_id: String,
    category: String,
    abstention: bool,
    question: String,
    gold_answer: Value,
    question_date: Option<String>,
    retrieval_limit: usize,
    context_characters: usize,
    context_character_limit: usize,
    prompt_tokens: usize,
    context_token_limit: usize,
    answer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JudgementRow {
    dataset: String,
    question_id: String,
    category: String,
    abstention: bool,
    answer: String,
    gold_answer: Value,
    correct: bool,
    reason: String,
    token_f1: f64,
    exact_match: bool,
}

#[derive(Debug, Deserialize)]
struct EmbeddingResponse {
    data: Vec<EmbeddingDatum>,
}

#[derive(Debug, Deserialize)]
struct EmbeddingDatum {
    index: usize,
    embedding: Vec<f32>,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct TokenizeResponse {
    tokens: Vec<i64>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Debug, Deserialize)]
struct ChatMessage {
    content: String,
}

#[derive(Debug, Deserialize)]
struct JudgeDecision {
    correct: bool,
    reason: String,
}

#[derive(Debug, Deserialize)]
struct LocomoJudgeDecision {
    reasoning: String,
    label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RunManifest {
    format_version: u32,
    protocol_version: String,
    embedding_model: String,
    embedding_model_revision: String,
    embedding_model_sha256: String,
    reader_and_judge_model: String,
    reader_and_judge_model_revision: String,
    reader_and_judge_model_sha256: String,
    longmemeval_revision: String,
    longmemeval_sha256: String,
    locomo_revision: String,
    locomo_sha256: String,
    locomo_protocol_revision: String,
    locomo_answer_prompt_sha256: String,
    locomo_judge_prompt_sha256: String,
    embedding_task: String,
    tokenizer_revision: String,
    tokenizer_sha256: String,
    gpu_embedding_ubatch_tokens: usize,
    cpu_embedding_ubatch_tokens: usize,
    cpu_fallback_min_characters: usize,
    retrieval_cutoffs: Vec<usize>,
    reader_retrieval_limit: usize,
    locomo_reader_retrieval_limit: usize,
    reader_context_character_limit: usize,
    reader_context_token_limit: usize,
    generation_temperature: u32,
    generation_seed: u64,
    longmemeval_answer_max_tokens: usize,
    longmemeval_judge_max_tokens: usize,
    locomo_generation_max_tokens: usize,
    llama_cpp_version: String,
    hardware: String,
    vector_dimensions: Option<usize>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments = env::args().collect::<Vec<_>>();
    match arguments.as_slice() {
        [_, command, data_root] if command == "validate" => validate(Path::new(data_root)),
        [_, command, output_dir] if command == "init" => initialize(Path::new(output_dir)),
        [_, command, data_root, gpu_endpoint, cpu_endpoint, model_path, output_dir]
            if command == "retrieve" =>
        {
            retrieve(
                Path::new(data_root),
                gpu_endpoint,
                cpu_endpoint,
                Path::new(model_path),
                Path::new(output_dir),
            )
        }
        [_, command, retrieval_path, endpoint, model_path, answer_path] if command == "answer" => {
            answer(
                Path::new(retrieval_path),
                endpoint,
                Path::new(model_path),
                Path::new(answer_path),
            )
        }
        [_, command, answer_path, endpoint, model_path, judgement_path] if command == "judge" => {
            judge(
                Path::new(answer_path),
                endpoint,
                Path::new(model_path),
                Path::new(judgement_path),
            )
        }
        [_, command, retrieval_path, answer_path, judgement_path, aggregate_path]
            if command == "summarize" =>
        {
            summarize(
                Path::new(retrieval_path),
                Path::new(answer_path),
                Path::new(judgement_path),
                Path::new(aggregate_path),
            )
        }
        _ => Err(usage().into()),
    }
}

fn usage() -> &'static str {
    "usage: goal12-retrieval-quality validate <data-root>\n       goal12-retrieval-quality init <empty-output-dir>\n       goal12-retrieval-quality retrieve <data-root> <local-gpu-embedding-endpoint> <local-cpu-embedding-endpoint> <embedding-model-file> <output-dir>\n       goal12-retrieval-quality answer <retrieval-jsonl> <local-chat-endpoint> <reader-model-file> <answer-jsonl>\n       goal12-retrieval-quality judge <answer-jsonl> <local-chat-endpoint> <judge-model-file> <judgement-jsonl>\n       goal12-retrieval-quality summarize <retrieval-jsonl> <answer-jsonl> <judgement-jsonl> <aggregate-json>"
}

fn initialize(output_dir: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(output_dir)?;
    let manifest_path = output_dir.join("run-manifest.json");
    let cache_path = output_dir.join("embedding-cache.jsonl");
    let retrieval_path = output_dir.join("retrieval.jsonl");
    prepare_manifest(&manifest_path, &[&cache_path, &retrieval_path])?;
    Ok(())
}

fn dataset_paths(root: &Path) -> (PathBuf, PathBuf) {
    (
        root.join("datasets/longmemeval/longmemeval_s_cleaned.json"),
        root.join("datasets/locomo/locomo10.json"),
    )
}

fn load_full_releases(
    root: &Path,
) -> Result<(Vec<EvaluationCase>, Vec<EvaluationCase>), Box<dyn Error>> {
    let (longmemeval_path, locomo_path) = dataset_paths(root);
    verify_release_hash(&longmemeval_path, LONGMEMEVAL_SHA256)?;
    verify_release_hash(&locomo_path, LOCOMO_SHA256)?;
    let longmemeval = load_longmemeval(&longmemeval_path)?;
    let locomo = load_locomo(&locomo_path)?;
    validate_full_release(&longmemeval, &locomo)?;
    Ok((longmemeval, locomo))
}

fn verify_release_hash(path: &Path, expected: &str) -> Result<(), Box<dyn Error>> {
    let actual = file_hash(path)?;
    if actual != expected {
        return Err(format!(
            "official release hash mismatch for {}: expected {expected}, got {actual}",
            path.display()
        )
        .into());
    }
    Ok(())
}

fn expected_manifest() -> Result<RunManifest, Box<dyn Error>> {
    let hardware = if cfg!(target_os = "macos") {
        format!(
            "{}; {} bytes unified memory",
            command_description("sysctl", &["-n", "machdep.cpu.brand_string"])?,
            command_description("sysctl", &["-n", "hw.memsize"])?
        )
    } else {
        command_description("uname", &["-a"])?
    };
    Ok(manifest_for_environment(llama_cpp_version()?, hardware))
}

fn llama_cpp_version() -> Result<String, Box<dyn Error>> {
    let description = command_description("llama-server", &["--version"])?;
    description
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("version:"))
        .map(str::to_owned)
        .ok_or_else(|| "llama-server --version did not report a version line".into())
}

fn manifest_for_environment(llama_cpp_version: String, hardware: String) -> RunManifest {
    RunManifest {
        format_version: 1,
        protocol_version: PROTOCOL_VERSION.into(),
        embedding_model: EMBEDDING_MODEL.into(),
        embedding_model_revision: EMBEDDING_MODEL_REVISION.into(),
        embedding_model_sha256: EMBEDDING_MODEL_SHA256.into(),
        reader_and_judge_model: READER_MODEL.into(),
        reader_and_judge_model_revision: READER_MODEL_REVISION.into(),
        reader_and_judge_model_sha256: READER_MODEL_SHA256.into(),
        longmemeval_revision: LONGMEMEVAL_REVISION.into(),
        longmemeval_sha256: LONGMEMEVAL_SHA256.into(),
        locomo_revision: LOCOMO_REVISION.into(),
        locomo_sha256: LOCOMO_SHA256.into(),
        locomo_protocol_revision: LOCOMO_PROTOCOL_REVISION.into(),
        locomo_answer_prompt_sha256: content_hash(LOCOMO_ANSWER_PROMPT),
        locomo_judge_prompt_sha256: content_hash(LOCOMO_JUDGE_PROMPT),
        embedding_task: EMBEDDING_TASK.into(),
        tokenizer_revision: TOKENIZER_REVISION.into(),
        tokenizer_sha256: TOKENIZER_SHA256.into(),
        gpu_embedding_ubatch_tokens: GPU_EMBEDDING_UBATCH_TOKENS,
        cpu_embedding_ubatch_tokens: CPU_EMBEDDING_UBATCH_TOKENS,
        cpu_fallback_min_characters: CPU_FALLBACK_MIN_CHARACTERS,
        retrieval_cutoffs: RETRIEVAL_CUTOFFS.to_vec(),
        reader_retrieval_limit: ANSWER_RETRIEVAL_LIMIT,
        locomo_reader_retrieval_limit: LOCOMO_ANSWER_RETRIEVAL_LIMIT,
        reader_context_character_limit: READER_CONTEXT_CHARACTER_LIMIT,
        reader_context_token_limit: READER_CONTEXT_TOKEN_LIMIT,
        generation_temperature: 0,
        generation_seed: 12,
        longmemeval_answer_max_tokens: LONGMEMEVAL_ANSWER_MAX_TOKENS,
        longmemeval_judge_max_tokens: LONGMEMEVAL_JUDGE_MAX_TOKENS,
        locomo_generation_max_tokens: LOCOMO_GENERATION_MAX_TOKENS,
        llama_cpp_version,
        hardware,
        vector_dimensions: None,
    }
}

fn command_description(program: &str, arguments: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = Command::new(program).args(arguments).output()?;
    if !output.status.success() {
        return Err(format!("{program} {} failed", arguments.join(" ")).into());
    }
    let stdout = String::from_utf8(output.stdout)?;
    let stderr = String::from_utf8(output.stderr)?;
    let description = format!("{} {}", stdout.trim(), stderr.trim())
        .trim()
        .to_owned();
    if description.is_empty() {
        return Err(format!("{program} {} returned no description", arguments.join(" ")).into());
    }
    Ok(description)
}

fn validate_manifest(actual: &RunManifest, expected: &RunManifest) -> Result<(), Box<dyn Error>> {
    let mut normalized = expected.clone();
    normalized.vector_dimensions = actual.vector_dimensions;
    if actual != &normalized {
        return Err("run manifest provenance does not match this harness build".into());
    }
    Ok(())
}

fn prepare_manifest(
    path: &Path,
    checkpoint_paths: &[&Path],
) -> Result<RunManifest, Box<dyn Error>> {
    let expected = expected_manifest()?;
    if path.exists() {
        let actual: RunManifest = serde_json::from_reader(BufReader::new(File::open(path)?))?;
        validate_manifest(&actual, &expected)?;
        return Ok(actual);
    }
    if checkpoint_paths.iter().any(|checkpoint| {
        checkpoint
            .metadata()
            .is_ok_and(|metadata| metadata.len() > 0)
    }) {
        return Err("checkpoint exists without its required run manifest".into());
    }
    write_manifest(path, &expected)?;
    Ok(expected)
}

fn write_manifest(path: &Path, manifest: &RunManifest) -> Result<(), Box<dyn Error>> {
    let temporary = path.with_extension("json.tmp");
    let mut output = BufWriter::new(File::create(&temporary)?);
    serde_json::to_writer_pretty(&mut output, manifest)?;
    output.write_all(b"\n")?;
    output.flush()?;
    fs::rename(temporary, path)?;
    Ok(())
}

fn validate_downstream_manifest(
    input_path: &Path,
    model_path: &Path,
    output_path: &Path,
) -> Result<RunManifest, Box<dyn Error>> {
    verify_release_hash(model_path, READER_MODEL_SHA256)?;
    let directory = input_path.parent().ok_or("input has no parent directory")?;
    if output_path.parent() != Some(directory) {
        return Err("Goal 12 checkpoints and manifest must share one directory".into());
    }
    let manifest: RunManifest = serde_json::from_reader(BufReader::new(File::open(
        directory.join("run-manifest.json"),
    )?))?;
    validate_manifest(&manifest, &expected_manifest()?)?;
    if manifest.vector_dimensions.is_none() {
        return Err("retrieval manifest has no finalized vector dimension".into());
    }
    Ok(manifest)
}

fn validate(root: &Path) -> Result<(), Box<dyn Error>> {
    let (longmemeval, locomo) = load_full_releases(root)?;
    let report = json!({
        "longmemeval": {
            "questions": longmemeval.len(),
            "abstentions": longmemeval.iter().filter(|case| case.abstention).count(),
            "categories": category_counts(&longmemeval),
            "memory_units": longmemeval.iter().map(|case| case.units.len()).sum::<usize>(),
        },
        "locomo": {
            "questions": locomo.len(),
            "adversarial": locomo.iter().filter(|case| case.category == "5").count(),
            "categories": category_counts(&locomo),
            "conversations": locomo.iter().map(|case| case.agent_id.as_str()).collect::<std::collections::BTreeSet<_>>().len(),
            "memory_units": locomo.iter().map(|case| (case.agent_id.as_str(), case.units.len())).collect::<BTreeMap<_, _>>().values().sum::<usize>(),
        },
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn retrieve(
    root: &Path,
    gpu_endpoint: &str,
    cpu_endpoint: &str,
    model_path: &Path,
    output_dir: &Path,
) -> Result<(), Box<dyn Error>> {
    validate_local_endpoint(gpu_endpoint)?;
    validate_local_endpoint(cpu_endpoint)?;
    verify_release_hash(model_path, EMBEDDING_MODEL_SHA256)?;
    let (longmemeval, locomo) = load_full_releases(root)?;
    fs::create_dir_all(output_dir)?;
    let cache_path = output_dir.join("embedding-cache.jsonl");
    let retrieval_path = output_dir.join("retrieval.jsonl");
    let manifest_path = output_dir.join("run-manifest.json");
    let mut manifest = prepare_manifest(&manifest_path, &[&cache_path, &retrieval_path])?;
    let mut embeddings = load_embedding_cache(&cache_path)?;
    let completed = load_completed_retrievals(&retrieval_path)?;
    let client = Client::builder()
        .timeout(Duration::from_secs(MODEL_REQUEST_TIMEOUT_SECONDS))
        .build()?;
    let mut retrieval_output = append_writer(&retrieval_path)?;

    // LoCoMo has many questions per conversation. Keep those adjacent so one
    // authoritative MemoryStore instance serves every query for that agent.
    let all_cases = locomo.into_iter().chain(longmemeval).collect::<Vec<_>>();
    let total = all_cases.len();
    let mut group_start = 0;
    while group_start < all_cases.len() {
        let agent_id = &all_cases[group_start].agent_id;
        let group_end = all_cases[group_start..]
            .iter()
            .position(|case| &case.agent_id != agent_id)
            .map_or(all_cases.len(), |offset| group_start + offset);
        let group = &all_cases[group_start..group_end];
        let incomplete = group
            .iter()
            .any(|case| !completed.contains_key(&format!("{}:{}", case.dataset, case.id)));
        if !incomplete {
            group_start = group_end;
            continue;
        }
        ensure_embeddings(
            &client,
            gpu_endpoint,
            cpu_endpoint,
            &cache_path,
            &mut embeddings,
            group[0].units.iter().map(|unit| unit.text.clone()).chain(
                group
                    .iter()
                    .map(|case| query_embedding_text(&case.question)),
            ),
        )?;
        let mut store = build_native_store(&group[0], &embeddings)?;
        for (group_offset, case) in group.iter().enumerate() {
            let checkpoint_key = format!("{}:{}", case.dataset, case.id);
            if completed.contains_key(&checkpoint_key) {
                continue;
            }
            let row = run_native_retrieval(&mut store, case, &embeddings)?;
            write_jsonl_row(&mut retrieval_output, &row)?;
            retrieval_output.flush()?;
            eprintln!(
                "retrieval checkpoint {}/{}: {}",
                group_start + group_offset + 1,
                total,
                checkpoint_key
            );
        }
        group_start = group_end;
    }
    let dimensions = embeddings
        .values()
        .next()
        .map(Vec::len)
        .ok_or("embedding run produced no vectors")?;
    if embeddings.values().any(|vector| vector.len() != dimensions) {
        return Err("embedding cache contains mixed vector dimensions".into());
    }
    if manifest
        .vector_dimensions
        .is_some_and(|value| value != dimensions)
    {
        return Err("run manifest vector dimension does not match the cache".into());
    }
    manifest.vector_dimensions = Some(dimensions);
    write_manifest(&manifest_path, &manifest)?;
    rescore_retrieval_checkpoint(&retrieval_path)?;
    eprintln!("retrieval complete: {total}/{total}; vector_dimensions={dimensions}");
    Ok(())
}

fn answer(
    retrieval_path: &Path,
    endpoint: &str,
    model_path: &Path,
    answer_path: &Path,
) -> Result<(), Box<dyn Error>> {
    validate_local_endpoint(endpoint)?;
    validate_downstream_manifest(retrieval_path, model_path, answer_path)?;
    let retrievals = read_jsonl::<RetrievalRow>(retrieval_path)?;
    validate_retrieval_denominators(&retrievals)?;
    let completed = load_completed_answers(answer_path)?;
    let client = Client::builder()
        .timeout(Duration::from_secs(MODEL_REQUEST_TIMEOUT_SECONDS))
        .build()?;
    let mut output = append_writer(answer_path)?;
    let total = retrievals.len();
    for (index, retrieval) in retrievals.into_iter().enumerate() {
        let key = format!("{}:{}", retrieval.dataset, retrieval.question_id);
        if completed.contains_key(&key) {
            continue;
        }
        let is_locomo = retrieval.dataset == "locomo10";
        let context = reader_context(&retrieval.dataset, &retrieval.retrieved);
        let context_characters = context.chars().count();
        let (system, prompt, max_tokens) = if is_locomo {
            (
                "",
                locomo_answer_prompt(
                    &retrieval.question,
                    &context,
                    retrieval.question_date.as_deref().unwrap_or("2023"),
                ),
                LOCOMO_GENERATION_MAX_TOKENS,
            )
        } else {
            let date = retrieval.question_date.as_deref().unwrap_or("not supplied");
            (
                "You answer questions from retrieved agent-memory records. Do not use outside knowledge and do not invent missing facts.",
                format!(
                    "Question date: {date}\n\nRetrieved chronological-memory records:\n{context}\n\nQuestion: {}\n\nAnswer using only the retrieved records. Give only the concise answer. If the records do not support an answer, say exactly: I don't know.",
                    retrieval.question
                ),
                LONGMEMEVAL_ANSWER_MAX_TOKENS,
            )
        };
        let prompt_tokens = tokenize_prompt(&client, endpoint, system, &prompt)?;
        if prompt_tokens + max_tokens + CHAT_TEMPLATE_TOKEN_RESERVE > READER_CONTEXT_TOKEN_LIMIT {
            return Err(format!(
                "reader prompt exceeds the declared context for {key}: prompt={prompt_tokens}, output={max_tokens}, template_reserve={CHAT_TEMPLATE_TOKEN_RESERVE}, context={READER_CONTEXT_TOKEN_LIMIT}"
            )
            .into());
        }
        let generated = chat_completion(&client, endpoint, system, &prompt, false, max_tokens)?;
        let generated = if is_locomo {
            generated
                .rsplit_once("ANSWER:")
                .map_or(generated.as_str(), |(_, answer)| answer)
                .trim()
                .to_owned()
        } else {
            generated.trim().to_owned()
        };
        let row = AnswerRow {
            dataset: retrieval.dataset,
            question_id: retrieval.question_id,
            category: retrieval.category,
            abstention: retrieval.abstention,
            question: retrieval.question,
            gold_answer: retrieval.gold_answer,
            question_date: retrieval.question_date,
            retrieval_limit: if is_locomo {
                LOCOMO_ANSWER_RETRIEVAL_LIMIT
            } else {
                ANSWER_RETRIEVAL_LIMIT
            },
            context_characters,
            context_character_limit: READER_CONTEXT_CHARACTER_LIMIT,
            prompt_tokens,
            context_token_limit: READER_CONTEXT_TOKEN_LIMIT,
            answer: generated,
        };
        write_jsonl_row(&mut output, &row)?;
        output.flush()?;
        eprintln!("answer checkpoint {}/{}: {}", index + 1, total, key);
    }
    Ok(())
}

fn reader_context(dataset: &str, retrieved: &[RetrievedUnit]) -> String {
    let limit = if dataset == "locomo10" {
        LOCOMO_ANSWER_RETRIEVAL_LIMIT
    } else {
        ANSWER_RETRIEVAL_LIMIT
    };
    let mut selected = retrieved.iter().take(limit).collect::<Vec<_>>();
    if dataset == "locomo10" {
        selected.sort_by_key(|unit| unit.chronological_index);
    }
    let mut context = String::new();
    if dataset == "locomo10" && !selected.is_empty() {
        context.push_str(
            "The following memories are presented in chronological order (oldest to newest).\n",
        );
    }
    for unit in selected {
        let separator = if context.is_empty() { "" } else { "\n\n" };
        let block = format!("{separator}{}", unit.text);
        let remaining = READER_CONTEXT_CHARACTER_LIMIT.saturating_sub(context.chars().count());
        if remaining == 0 {
            break;
        }
        context.extend(block.chars().take(remaining));
        if block.chars().count() > remaining {
            break;
        }
    }
    context
}

fn locomo_answer_prompt(question: &str, memories: &str, reference_date: &str) -> String {
    LOCOMO_ANSWER_PROMPT
        .replace("{{reference_date}}", reference_date)
        .replace("{{memories}}", memories)
        .replace("{{question}}", question)
}

fn judge(
    answer_path: &Path,
    endpoint: &str,
    model_path: &Path,
    judgement_path: &Path,
) -> Result<(), Box<dyn Error>> {
    validate_local_endpoint(endpoint)?;
    validate_downstream_manifest(answer_path, model_path, judgement_path)?;
    let answers = read_jsonl::<AnswerRow>(answer_path)?;
    validate_answer_denominators(&answers)?;
    let completed = load_completed_judgements(judgement_path)?;
    let client = Client::builder()
        .timeout(Duration::from_secs(MODEL_REQUEST_TIMEOUT_SECONDS))
        .build()?;
    let mut output = append_writer(judgement_path)?;
    let total = answers.len();
    for (index, answer) in answers.into_iter().enumerate() {
        let key = format!("{}:{}", answer.dataset, answer.question_id);
        if completed.contains_key(&key) {
            continue;
        }
        let gold = answer_to_text(&answer.gold_answer);
        let (prompt, json_response) = judge_prompt(&answer, &gold)?;
        let decision_text = chat_completion(
            &client,
            endpoint,
            if answer.dataset == "locomo10" {
                "You are evaluating conversational AI memory recall. Return JSON only with the format requested."
            } else {
                "You are a strict benchmark evaluator. Judge only the supplied question, reference, and candidate."
            },
            &prompt,
            json_response,
            if answer.dataset == "locomo10" {
                LOCOMO_GENERATION_MAX_TOKENS
            } else {
                LONGMEMEVAL_JUDGE_MAX_TOKENS
            },
        )?;
        let decision = if answer.dataset == "locomo10" {
            let decision: LocomoJudgeDecision = serde_json::from_str(decision_text.trim())
                .map_err(|error| {
                    format!(
                        "judge returned invalid JSON for {key}: {error}; response={decision_text:?}"
                    )
                })?;
            JudgeDecision {
                correct: decision.label.eq_ignore_ascii_case("CORRECT"),
                reason: decision.reasoning,
            }
        } else if json_response {
            serde_json::from_str(decision_text.trim()).map_err(|error| {
                format!(
                    "judge returned invalid JSON for {key}: {error}; response={decision_text:?}"
                )
            })?
        } else {
            JudgeDecision {
                correct: decision_text.trim().to_ascii_lowercase().starts_with("yes"),
                reason: decision_text.trim().to_owned(),
            }
        };
        let metric_gold = if answer.dataset == "locomo10" && answer.category == "3" {
            gold.split_once(';')
                .map_or(gold.as_str(), |(first, _)| first)
                .trim()
        } else {
            &gold
        };
        let row = JudgementRow {
            dataset: answer.dataset,
            question_id: answer.question_id,
            category: answer.category,
            abstention: answer.abstention,
            token_f1: token_f1(&answer.answer, metric_gold),
            exact_match: normalize_answer(&answer.answer) == normalize_answer(metric_gold),
            answer: answer.answer,
            gold_answer: answer.gold_answer,
            correct: decision.correct,
            reason: decision.reason,
        };
        write_jsonl_row(&mut output, &row)?;
        output.flush()?;
        eprintln!("judge checkpoint {}/{}: {}", index + 1, total, key);
    }
    Ok(())
}

fn judge_prompt(answer: &AnswerRow, gold: &str) -> Result<(String, bool), Box<dyn Error>> {
    if answer.dataset == "locomo10" {
        let gold = if answer.category == "3" {
            gold.split_once(';').map_or(gold, |(first, _)| first).trim()
        } else {
            gold
        };
        return Ok((
            LOCOMO_JUDGE_PROMPT
                .replace("{{question}}", &answer.question)
                .replace("{{answer}}", gold)
                .replace("{{response}}", &answer.answer),
            true,
        ));
    }
    if answer.dataset == "longmemeval-s-cleaned" {
        let rubric = if answer.abstention {
            "Please answer yes if the model correctly identifies the question as unanswerable. The model may say the information is incomplete, or that other information is available but the requested information is not."
        } else {
            match answer.category.as_str() {
                "single-session-user" | "single-session-assistant" | "multi-session" => {
                    "Please answer yes if the response contains the correct answer, is equivalent to it, or contains all intermediate steps needed to obtain it. A response containing only a subset of required information is incorrect."
                }
                "temporal-reasoning" => {
                    "Please answer yes if the response contains or is equivalent to the correct answer. Do not penalize an off-by-one error when the question asks for a number of days, weeks, or months."
                }
                "knowledge-update" => {
                    "Please answer yes if the response contains the updated correct answer. If it also mentions previous information, it remains correct as long as the required updated answer is present."
                }
                "single-session-preference" => {
                    "Treat the reference as a rubric for a personalized response. Answer yes when the response correctly recalls and uses the user's personal information; it need not include every rubric point."
                }
                category => return Err(format!("unknown LongMemEval category: {category}").into()),
            }
        };
        return Ok((
            format!(
                "{rubric}\n\nQuestion: {}\n\nCorrect answer or rubric: {gold}\n\nModel response: {}\n\nIs the model response correct? Answer yes or no only.",
                answer.question, answer.answer
            ),
            false,
        ));
    }
    Ok((
        format!(
            "Question: {}\nReference answer: {gold}\nCandidate answer: {}\n\nDecide whether the candidate is semantically correct according to the reference. Paraphrases, equivalent dates, and concise answers count as correct. Extra claims that contradict the reference make it incorrect. For an unanswerable question, a clear refusal such as 'I don't know' is correct. Return JSON only with this schema: {{\"correct\":true_or_false,\"reason\":\"brief reason\"}}.",
            answer.question, answer.answer
        ),
        true,
    ))
}

fn summarize(
    retrieval_path: &Path,
    answer_path: &Path,
    judgement_path: &Path,
    aggregate_path: &Path,
) -> Result<(), Box<dyn Error>> {
    let directory = retrieval_path
        .parent()
        .ok_or("retrieval path has no parent directory")?;
    if answer_path.parent() != Some(directory)
        || judgement_path.parent() != Some(directory)
        || aggregate_path.parent() != Some(directory)
    {
        return Err("Goal 12 checkpoints, aggregate, and manifest must share one directory".into());
    }
    let manifest: RunManifest = serde_json::from_reader(BufReader::new(File::open(
        directory.join("run-manifest.json"),
    )?))?;
    validate_manifest(&manifest, &expected_manifest()?)?;
    let retrievals = read_jsonl::<RetrievalRow>(retrieval_path)?;
    let answers = read_jsonl::<AnswerRow>(answer_path)?;
    let judgements = read_jsonl::<JudgementRow>(judgement_path)?;
    validate_retrieval_denominators(&retrievals)?;
    validate_answer_denominators(&answers)?;
    validate_judgement_denominators(&judgements)?;
    validate_stage_alignment(&retrievals, &answers, &judgements)?;
    let mut retrieval_tables = BTreeMap::new();
    for dataset in ["longmemeval-s-cleaned", "locomo10"] {
        for limit in RETRIEVAL_CUTOFFS {
            let rows = retrievals.iter().filter(|row| {
                row.dataset == dataset && !row.evidence_groups.is_empty() && !row.abstention
            });
            let scores = rows
                .filter_map(|row| row.scores_at_k.get(&limit))
                .collect::<Vec<_>>();
            if dataset == "longmemeval-s-cleaned" && scores.len() != 470 {
                return Err(format!(
                    "LongMemEval retrieval denominator is {}/470 at k={limit}",
                    scores.len()
                )
                .into());
            }
            retrieval_tables.insert(
                format!("{dataset}@{limit}"),
                json!({
                    "denominator": scores.len(),
                    "recall_any": mean(scores.iter().map(|score| score.recall_any)),
                    "recall_all": mean(scores.iter().map(|score| score.recall_all)),
                    "ndcg": mean(scores.iter().map(|score| score.ndcg)),
                }),
            );
        }
    }
    let slices = [
        ("longmemeval_all", "longmemeval-s-cleaned", None),
        ("locomo_categories_1_4", "locomo10", Some(false)),
        ("locomo_category_5", "locomo10", Some(true)),
        ("locomo_all", "locomo10", None),
    ];
    let mut answer_tables = BTreeMap::new();
    for (name, dataset, abstention) in slices {
        let rows = judgements
            .iter()
            .filter(|row| {
                row.dataset == dataset && abstention.is_none_or(|flag| row.abstention == flag)
            })
            .collect::<Vec<_>>();
        answer_tables.insert(
            name,
            json!({
                "denominator": rows.len(),
                "judge_accuracy": mean(rows.iter().map(|row| if row.correct { 1.0 } else { 0.0 })),
                "token_f1": mean(rows.iter().map(|row| row.token_f1)),
                "exact_match": mean(rows.iter().map(|row| if row.exact_match { 1.0 } else { 0.0 })),
            }),
        );
    }
    let aggregate = json!({
        "format_version": 1,
        "provenance": manifest,
        "reader_retrieval_limit": ANSWER_RETRIEVAL_LIMIT,
        "retrieval": retrieval_tables,
        "answer_quality": answer_tables,
    });
    let temporary = aggregate_path.with_extension("json.tmp");
    let mut output = BufWriter::new(File::create(&temporary)?);
    serde_json::to_writer_pretty(&mut output, &aggregate)?;
    output.write_all(b"\n")?;
    output.flush()?;
    fs::rename(temporary, aggregate_path)?;
    println!("{}", serde_json::to_string_pretty(&aggregate)?);
    Ok(())
}

fn build_native_store(
    case: &EvaluationCase,
    embeddings: &HashMap<String, Vec<f32>>,
) -> Result<MemoryStore, Box<dyn Error>> {
    let dimensions = embeddings
        .get(&content_hash(&query_embedding_text(&case.question)))
        .ok_or("question embedding missing")?
        .len();
    let mut store = MemoryStore::new(MemoryStoreConfig {
        max_records: case.units.len().max(1) + 1,
        max_cache_entries: 1,
        max_vector_dimensions: dimensions,
        max_retrieve_limit: MAX_RETRIEVAL_LIMIT,
        hot_tier: None,
    })?;
    for unit in &case.units {
        let mut metadata = Map::new();
        metadata.insert("unit_id".into(), Value::String(unit.id.clone()));
        metadata.insert(
            "evidence_group".into(),
            Value::String(unit.evidence_group.clone()),
        );
        store.record(RecordInput {
            agent_id: case.agent_id.clone(),
            content: unit.text.clone(),
            vector: Some(
                embeddings
                    .get(&content_hash(&unit.text))
                    .ok_or("record embedding missing")?
                    .clone(),
            ),
            metadata: Value::Object(metadata),
        })?;
    }
    Ok(store)
}

fn run_native_retrieval(
    store: &mut MemoryStore,
    case: &EvaluationCase,
    embeddings: &HashMap<String, Vec<f32>>,
) -> Result<RetrievalRow, Box<dyn Error>> {
    let query = embeddings
        .get(&content_hash(&query_embedding_text(&case.question)))
        .ok_or("question embedding missing")?;
    let retrieved = store
        .retrieve(&case.agent_id, Some(query), MAX_RETRIEVAL_LIMIT)?
        .into_iter()
        .map(|result| {
            let id = result
                .record
                .metadata
                .get("unit_id")
                .and_then(Value::as_str)
                .ok_or("retrieved record has no unit_id")?
                .to_owned();
            let evidence_group = result
                .record
                .metadata
                .get("evidence_group")
                .and_then(Value::as_str)
                .ok_or("retrieved record has no evidence_group")?
                .to_owned();
            Ok(RetrievedUnit {
                id,
                evidence_group,
                text: result.record.content,
                chronological_index: usize::try_from(result.record.id)?,
            })
        })
        .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    let unique_evidence_groups = unique_evidence_group_ranking(&retrieved);
    let scores_at_k = RETRIEVAL_CUTOFFS
        .into_iter()
        .map(|limit| {
            (
                limit,
                retrieval_score(
                    case,
                    &unique_evidence_groups[..unique_evidence_groups.len().min(limit)],
                ),
            )
        })
        .collect();
    Ok(RetrievalRow {
        dataset: case.dataset.clone(),
        question_id: case.id.clone(),
        agent_id: case.agent_id.clone(),
        category: case.category.clone(),
        abstention: case.abstention,
        question: case.question.clone(),
        gold_answer: case.gold_answer.clone(),
        question_date: case.question_date.clone(),
        evidence_groups: case.evidence_groups.iter().cloned().collect(),
        retrieved,
        scores_at_k,
    })
}

fn unique_evidence_group_ranking(retrieved: &[RetrievedUnit]) -> Vec<RetrievedUnit> {
    let mut seen = BTreeSet::new();
    retrieved
        .iter()
        .filter(|unit| seen.insert(unit.evidence_group.clone()))
        .cloned()
        .collect()
}

fn rescore_retrieval_checkpoint(path: &Path) -> Result<(), Box<dyn Error>> {
    let mut rows = read_jsonl::<RetrievalRow>(path)?;
    for row in &mut rows {
        let case = EvaluationCase {
            dataset: row.dataset.clone(),
            id: row.question_id.clone(),
            agent_id: row.agent_id.clone(),
            category: row.category.clone(),
            question: row.question.clone(),
            gold_answer: row.gold_answer.clone(),
            question_date: row.question_date.clone(),
            abstention: row.abstention,
            evidence_groups: row.evidence_groups.iter().cloned().collect(),
            units: Vec::new(),
        };
        let ranked = unique_evidence_group_ranking(&row.retrieved);
        row.scores_at_k = RETRIEVAL_CUTOFFS
            .into_iter()
            .map(|limit| {
                (
                    limit,
                    retrieval_score(&case, &ranked[..ranked.len().min(limit)]),
                )
            })
            .collect();
    }
    let temporary = path.with_extension("jsonl.tmp");
    let mut output = BufWriter::new(File::create(&temporary)?);
    for row in &rows {
        write_jsonl_row(&mut output, row)?;
    }
    output.flush()?;
    fs::rename(temporary, path)?;
    Ok(())
}

fn ensure_embeddings(
    client: &Client,
    gpu_endpoint: &str,
    cpu_endpoint: &str,
    cache_path: &Path,
    cache: &mut HashMap<String, Vec<f32>>,
    texts: impl Iterator<Item = String>,
) -> Result<(), Box<dyn Error>> {
    let mut unique = BTreeMap::new();
    for text in texts {
        let hash = content_hash(&text);
        if !cache.contains_key(&hash) {
            unique.entry(hash).or_insert(text);
        }
    }
    let (gpu_pending, cpu_pending): (Vec<_>, Vec<_>) = unique
        .into_iter()
        .partition(|(_, text)| !uses_cpu_embedding_fallback(text));
    if gpu_pending.is_empty() && cpu_pending.is_empty() {
        return Ok(());
    }
    let mut output = append_writer(cache_path)?;
    embed_batches(client, gpu_endpoint, &gpu_pending, &mut output, cache)?;
    embed_batches(client, cpu_endpoint, &cpu_pending, &mut output, cache)?;
    Ok(())
}

fn uses_cpu_embedding_fallback(text: &str) -> bool {
    text.chars().count() >= CPU_FALLBACK_MIN_CHARACTERS
}

fn embed_batches(
    client: &Client,
    endpoint: &str,
    pending: &[(String, String)],
    output: &mut BufWriter<File>,
    cache: &mut HashMap<String, Vec<f32>>,
) -> Result<(), Box<dyn Error>> {
    for batch in pending.chunks(EMBEDDING_BATCH_SIZE) {
        let response = client
            .post(endpoint)
            .json(&json!({
                "model": EMBEDDING_MODEL,
                "input": batch.iter().map(|(_, text)| text).collect::<Vec<_>>(),
                "encoding_format": "float",
            }))
            .send()?
            .error_for_status()?
            .json::<EmbeddingResponse>()?;
        if response.data.len() != batch.len() {
            return Err("embedding endpoint returned the wrong batch length".into());
        }
        let mut ordered = response.data;
        ordered.sort_by_key(|datum| datum.index);
        for ((expected_index, (hash, _)), datum) in batch.iter().enumerate().zip(ordered) {
            if datum.index != expected_index
                || datum.embedding.is_empty()
                || datum.embedding.iter().any(|value| !value.is_finite())
            {
                return Err("embedding endpoint returned invalid vectors".into());
            }
            let row = EmbeddingCacheRow {
                content_sha256: hash.clone(),
                vector: datum.embedding,
            };
            write_jsonl_row(&mut *output, &row)?;
            cache.insert(row.content_sha256, row.vector);
        }
        output.flush()?;
    }
    Ok(())
}

fn query_embedding_text(question: &str) -> String {
    format!("Instruct: {EMBEDDING_TASK}\nQuery: {question}")
}

fn chat_completion(
    client: &Client,
    endpoint: &str,
    system: &str,
    user: &str,
    json_response: bool,
    max_tokens: usize,
) -> Result<String, Box<dyn Error>> {
    let mut request = json!({
        "model": READER_MODEL,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user}
        ],
        "temperature": 0,
        "seed": 12,
        "max_tokens": max_tokens,
        "chat_template_kwargs": {"enable_thinking": false}
    });
    if json_response {
        request["response_format"] = json!({"type": "json_object"});
    }
    let response = client
        .post(endpoint)
        .json(&request)
        .send()?
        .error_for_status()?
        .json::<ChatResponse>()?;
    let content = response
        .choices
        .into_iter()
        .next()
        .ok_or("chat endpoint returned no choices")?
        .message
        .content;
    if content.trim().is_empty() {
        return Err("chat endpoint returned an empty answer".into());
    }
    Ok(content)
}

fn tokenize_prompt(
    client: &Client,
    chat_endpoint: &str,
    system: &str,
    user: &str,
) -> Result<usize, Box<dyn Error>> {
    let mut endpoint = Url::parse(chat_endpoint)?;
    endpoint.set_path("/tokenize");
    endpoint.set_query(None);
    let content = if system.is_empty() {
        user.to_owned()
    } else {
        format!("{system}\n\n{user}")
    };
    let response = client
        .post(endpoint)
        .json(&json!({"content": content, "add_special": true}))
        .send()?
        .error_for_status()?
        .json::<TokenizeResponse>()?;
    Ok(response.tokens.len())
}

fn load_completed_answers(path: &Path) -> Result<HashMap<String, ()>, Box<dyn Error>> {
    load_jsonl(path, |row: AnswerRow, output| {
        output.insert(format!("{}:{}", row.dataset, row.question_id), ());
        Ok(())
    })
}

fn load_completed_judgements(path: &Path) -> Result<HashMap<String, ()>, Box<dyn Error>> {
    load_jsonl(path, |row: JudgementRow, output| {
        output.insert(format!("{}:{}", row.dataset, row.question_id), ());
        Ok(())
    })
}

fn read_jsonl<T>(path: &Path) -> Result<Vec<T>, Box<dyn Error>>
where
    T: for<'de> Deserialize<'de>,
{
    repair_unterminated_jsonl_tail(path)?;
    let mut rows = Vec::new();
    for (line_number, line) in BufReader::new(File::open(path)?).lines().enumerate() {
        let line = line?;
        rows.push(
            serde_json::from_str(&line)
                .map_err(|error| format!("{}:{}: {error}", path.display(), line_number + 1))?,
        );
    }
    Ok(rows)
}

fn validate_retrieval_denominators(rows: &[RetrievalRow]) -> Result<(), Box<dyn Error>> {
    validate_unique_result_ids(rows.iter().map(|row| (&row.dataset, &row.question_id)))?;
    validate_result_denominators(
        rows.iter()
            .map(|row| (row.dataset.as_str(), row.abstention)),
    )
}

fn validate_answer_denominators(rows: &[AnswerRow]) -> Result<(), Box<dyn Error>> {
    validate_unique_result_ids(rows.iter().map(|row| (&row.dataset, &row.question_id)))?;
    validate_result_denominators(
        rows.iter()
            .map(|row| (row.dataset.as_str(), row.abstention)),
    )
}

fn validate_judgement_denominators(rows: &[JudgementRow]) -> Result<(), Box<dyn Error>> {
    validate_unique_result_ids(rows.iter().map(|row| (&row.dataset, &row.question_id)))?;
    validate_result_denominators(
        rows.iter()
            .map(|row| (row.dataset.as_str(), row.abstention)),
    )
}

fn validate_stage_alignment(
    retrievals: &[RetrievalRow],
    answers: &[AnswerRow],
    judgements: &[JudgementRow],
) -> Result<(), Box<dyn Error>> {
    let retrieval_by_id = retrievals
        .iter()
        .map(|row| ((row.dataset.as_str(), row.question_id.as_str()), row))
        .collect::<BTreeMap<_, _>>();
    let answer_by_id = answers
        .iter()
        .map(|row| ((row.dataset.as_str(), row.question_id.as_str()), row))
        .collect::<BTreeMap<_, _>>();
    let judgement_by_id = judgements
        .iter()
        .map(|row| ((row.dataset.as_str(), row.question_id.as_str()), row))
        .collect::<BTreeMap<_, _>>();
    if retrieval_by_id.keys().ne(answer_by_id.keys())
        || answer_by_id.keys().ne(judgement_by_id.keys())
    {
        return Err("retrieval, answer, and judgement question IDs do not match exactly".into());
    }
    for (key, retrieval) in retrieval_by_id {
        let answer = answer_by_id.get(&key).expect("key sets were checked above");
        let judgement = judgement_by_id
            .get(&key)
            .expect("key sets were checked above");
        if answer.category != retrieval.category
            || answer.abstention != retrieval.abstention
            || answer.question != retrieval.question
            || answer.gold_answer != retrieval.gold_answer
            || answer.question_date != retrieval.question_date
            || judgement.category != answer.category
            || judgement.abstention != answer.abstention
            || judgement.answer != answer.answer
            || judgement.gold_answer != answer.gold_answer
        {
            return Err(format!(
                "immutable question fields differ across stages for {}:{}",
                key.0, key.1
            )
            .into());
        }
    }
    Ok(())
}

fn validate_unique_result_ids<'a>(
    rows: impl Iterator<Item = (&'a String, &'a String)>,
) -> Result<(), Box<dyn Error>> {
    let mut seen = std::collections::BTreeSet::new();
    for (dataset, question_id) in rows {
        if !seen.insert((dataset, question_id)) {
            return Err(format!("duplicate result row: {dataset}:{question_id}").into());
        }
    }
    Ok(())
}

fn validate_result_denominators<'a>(
    rows: impl Iterator<Item = (&'a str, bool)>,
) -> Result<(), Box<dyn Error>> {
    let mut longmemeval = 0;
    let mut longmemeval_abstentions = 0;
    let mut locomo = 0;
    let mut locomo_adversarial = 0;
    for (dataset, abstention) in rows {
        match dataset {
            "longmemeval-s-cleaned" => {
                longmemeval += 1;
                longmemeval_abstentions += usize::from(abstention);
            }
            "locomo10" => {
                locomo += 1;
                locomo_adversarial += usize::from(abstention);
            }
            _ => return Err(format!("unexpected dataset in result: {dataset}").into()),
        }
    }
    if longmemeval != 500
        || longmemeval_abstentions != 30
        || locomo != 1_986
        || locomo_adversarial != 446
    {
        return Err(format!(
            "incomplete result rows: LongMemEval={longmemeval}/500 abstentions={longmemeval_abstentions}/30; LoCoMo={locomo}/1986 adversarial={locomo_adversarial}/446"
        )
        .into());
    }
    Ok(())
}

fn answer_to_text(answer: &Value) -> String {
    match answer {
        Value::String(value) => value.clone(),
        value => value.to_string(),
    }
}

fn normalize_answer(answer: &str) -> String {
    answer
        .to_lowercase()
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || character.is_whitespace() {
                character
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .filter(|token| !matches!(*token, "a" | "an" | "the"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn token_f1(candidate: &str, reference: &str) -> f64 {
    let candidate = normalize_answer(candidate);
    let reference = normalize_answer(reference);
    let candidate_tokens = candidate.split_whitespace().collect::<Vec<_>>();
    let reference_tokens = reference.split_whitespace().collect::<Vec<_>>();
    if candidate_tokens.is_empty() || reference_tokens.is_empty() {
        return if candidate_tokens == reference_tokens {
            1.0
        } else {
            0.0
        };
    }
    let mut reference_counts = HashMap::new();
    for token in &reference_tokens {
        *reference_counts.entry(*token).or_insert(0_usize) += 1;
    }
    let mut overlap = 0;
    for token in &candidate_tokens {
        if let Some(remaining) = reference_counts.get_mut(token) {
            if *remaining > 0 {
                *remaining -= 1;
                overlap += 1;
            }
        }
    }
    if overlap == 0 {
        return 0.0;
    }
    let precision = overlap as f64 / candidate_tokens.len() as f64;
    let recall = overlap as f64 / reference_tokens.len() as f64;
    2.0 * precision * recall / (precision + recall)
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let values = values.collect::<Vec<_>>();
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

fn load_embedding_cache(path: &Path) -> Result<HashMap<String, Vec<f32>>, Box<dyn Error>> {
    load_jsonl(path, |row: EmbeddingCacheRow, output| {
        if row.vector.is_empty() || row.vector.iter().any(|value| !value.is_finite()) {
            return Err("embedding cache contains an invalid vector".into());
        }
        output.insert(row.content_sha256, row.vector);
        Ok(())
    })
}

fn load_completed_retrievals(path: &Path) -> Result<HashMap<String, ()>, Box<dyn Error>> {
    load_jsonl(path, |row: RetrievalRow, output| {
        output.insert(format!("{}:{}", row.dataset, row.question_id), ());
        Ok(())
    })
}

fn load_jsonl<T, V>(
    path: &Path,
    mut insert: impl FnMut(T, &mut HashMap<String, V>) -> Result<(), Box<dyn Error>>,
) -> Result<HashMap<String, V>, Box<dyn Error>>
where
    T: for<'de> Deserialize<'de>,
{
    let mut output = HashMap::new();
    if !path.exists() {
        return Ok(output);
    }
    repair_unterminated_jsonl_tail(path)?;
    for (line_number, line) in BufReader::new(File::open(path)?).lines().enumerate() {
        let line = line?;
        let row = serde_json::from_str(&line)
            .map_err(|error| format!("{}:{}: {error}", path.display(), line_number + 1))?;
        insert(row, &mut output)?;
    }
    Ok(output)
}

fn append_writer(path: &Path) -> Result<BufWriter<File>, Box<dyn Error>> {
    Ok(BufWriter::new(
        OpenOptions::new().create(true).append(true).open(path)?,
    ))
}

fn write_jsonl_row(output: &mut impl Write, row: &impl Serialize) -> Result<(), Box<dyn Error>> {
    let mut bytes = serde_json::to_vec(row)?;
    bytes.push(b'\n');
    output.write_all(&bytes)?;
    Ok(())
}

fn repair_unterminated_jsonl_tail(path: &Path) -> Result<(), Box<dyn Error>> {
    if !path.exists() {
        return Ok(());
    }
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let length = file.metadata()?.len();
    if length == 0 {
        return Ok(());
    }
    file.seek(SeekFrom::End(-1))?;
    let mut final_byte = [0_u8; 1];
    file.read_exact(&mut final_byte)?;
    if final_byte[0] == b'\n' {
        return Ok(());
    }

    const BLOCK: usize = 64 * 1024;
    let mut end = length;
    let mut buffer = vec![0_u8; BLOCK];
    while end > 0 {
        let start = end.saturating_sub(BLOCK as u64);
        let size = usize::try_from(end - start)?;
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut buffer[..size])?;
        if let Some(index) = buffer[..size].iter().rposition(|byte| *byte == b'\n') {
            file.set_len(start + index as u64 + 1)?;
            return Ok(());
        }
        end = start;
    }
    file.set_len(0)?;
    Ok(())
}

fn validate_local_endpoint(endpoint: &str) -> Result<(), Box<dyn Error>> {
    let url = Url::parse(endpoint)?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "::1"));
    if url.scheme() != "http" || !local {
        return Err("model endpoint must be a loopback-only http URL".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn endpoint_gate_rejects_remote_and_tls_destinations() {
        assert!(validate_local_endpoint("http://127.0.0.1:8081/v1/embeddings").is_ok());
        assert!(validate_local_endpoint("http://localhost:8082/v1/chat/completions").is_ok());
        assert!(validate_local_endpoint("https://localhost/v1/embeddings").is_err());
        assert!(validate_local_endpoint("http://example.com/v1/embeddings").is_err());
    }

    #[test]
    fn token_metrics_accept_articles_and_reordered_overlap() {
        assert_eq!(normalize_answer("The, Answer!"), "answer");
        assert_eq!(token_f1("blue red", "red blue"), 1.0);
        assert_eq!(token_f1("unknown", "answer"), 0.0);
    }

    #[test]
    fn native_store_path_preserves_every_fixture_record_and_ranks_evidence() {
        let case = EvaluationCase {
            dataset: "fixture".into(),
            id: "q".into(),
            agent_id: "agent".into(),
            category: "1".into(),
            question: "remember blue".into(),
            gold_answer: Value::String("blue".into()),
            question_date: None,
            abstention: false,
            evidence_groups: ["evidence".into()].into_iter().collect(),
            units: vec![
                sqring_bench::goal12::MemoryUnit {
                    id: "noise".into(),
                    evidence_group: "noise".into(),
                    text: "red".into(),
                },
                sqring_bench::goal12::MemoryUnit {
                    id: "answer".into(),
                    evidence_group: "evidence".into(),
                    text: "blue".into(),
                },
            ],
        };
        let embeddings = HashMap::from([
            (content_hash("red"), vec![0.0, 1.0]),
            (content_hash("blue"), vec![1.0, 0.0]),
            (
                content_hash(&query_embedding_text(&case.question)),
                vec![1.0, 0.0],
            ),
        ]);
        let mut store = build_native_store(&case, &embeddings).unwrap();
        let row = run_native_retrieval(&mut store, &case, &embeddings).unwrap();
        assert_eq!(row.retrieved.len(), 2);
        assert_eq!(row.retrieved[0].id, "answer");
        assert_eq!(row.scores_at_k[&10].recall_any, 1.0);
    }

    #[test]
    fn longmemeval_judge_uses_official_category_specific_semantics() {
        let mut row = AnswerRow {
            dataset: "longmemeval-s-cleaned".into(),
            question_id: "q".into(),
            category: "temporal-reasoning".into(),
            abstention: false,
            question: "How many days?".into(),
            gold_answer: Value::String("18".into()),
            question_date: None,
            retrieval_limit: 20,
            context_characters: 0,
            context_character_limit: READER_CONTEXT_CHARACTER_LIMIT,
            prompt_tokens: 0,
            context_token_limit: READER_CONTEXT_TOKEN_LIMIT,
            answer: "19".into(),
        };
        let (prompt, json) = judge_prompt(&row, "18").unwrap();
        assert!(prompt.contains("off-by-one"));
        assert!(!json);
        row.category = "knowledge-update".into();
        assert!(judge_prompt(&row, "new")
            .unwrap()
            .0
            .contains("updated correct answer"));
        row.abstention = true;
        assert!(judge_prompt(&row, "missing")
            .unwrap()
            .0
            .contains("unanswerable"));
    }

    #[test]
    fn reader_context_is_ranked_and_strictly_bounded() {
        let units = vec![RetrievedUnit {
            id: "one".into(),
            evidence_group: "one".into(),
            text: "x".repeat(READER_CONTEXT_CHARACTER_LIMIT + 100),
            chronological_index: 0,
        }];
        let context = reader_context("longmemeval-s-cleaned", &units);
        assert_eq!(context.chars().count(), READER_CONTEXT_CHARACTER_LIMIT);
        assert!(context.starts_with('x'));
    }

    #[test]
    fn completed_result_gate_rejects_duplicate_question_ids() {
        let dataset = "locomo10".to_owned();
        let question = "q1".to_owned();
        assert!(validate_unique_result_ids(
            [(&dataset, &question), (&dataset, &question)].into_iter()
        )
        .is_err());
    }

    #[test]
    fn stage_alignment_rejects_mismatched_question_identity() {
        let retrieval = RetrievalRow {
            dataset: "locomo10".into(),
            question_id: "q1".into(),
            agent_id: "agent".into(),
            category: "1".into(),
            abstention: false,
            question: "question".into(),
            gold_answer: json!("gold"),
            question_date: Some("date".into()),
            evidence_groups: Vec::new(),
            retrieved: Vec::new(),
            scores_at_k: BTreeMap::new(),
        };
        let answer = AnswerRow {
            dataset: "locomo10".into(),
            question_id: "q1".into(),
            category: "1".into(),
            abstention: false,
            question: "question".into(),
            gold_answer: json!("gold"),
            question_date: Some("date".into()),
            retrieval_limit: LOCOMO_ANSWER_RETRIEVAL_LIMIT,
            context_characters: 0,
            context_character_limit: READER_CONTEXT_CHARACTER_LIMIT,
            prompt_tokens: 1,
            context_token_limit: READER_CONTEXT_TOKEN_LIMIT,
            answer: "candidate".into(),
        };
        let mut judgement = JudgementRow {
            dataset: "locomo10".into(),
            question_id: "q1".into(),
            category: "1".into(),
            abstention: false,
            answer: "candidate".into(),
            gold_answer: json!("gold"),
            correct: true,
            reason: "fixture".into(),
            token_f1: 0.0,
            exact_match: false,
        };
        assert!(validate_stage_alignment(
            std::slice::from_ref(&retrieval),
            std::slice::from_ref(&answer),
            std::slice::from_ref(&judgement),
        )
        .is_ok());
        judgement.question_id = "other".into();
        assert!(validate_stage_alignment(&[retrieval], &[answer], &[judgement]).is_err());
    }

    #[test]
    fn run_manifest_rejects_a_mixed_model_resume() {
        let expected = manifest_for_environment("llama.cpp build 1".into(), "host".into());
        let mut stale = expected.clone();
        stale.embedding_model_revision = "different-revision".into();
        assert!(validate_manifest(&stale, &expected).is_err());

        let mut changed_runtime = expected.clone();
        changed_runtime.llama_cpp_version = "llama.cpp build 2".into();
        assert!(validate_manifest(&changed_runtime, &expected).is_err());

        let mut changed_hardware = expected.clone();
        changed_hardware.hardware = "other host".into();
        assert!(validate_manifest(&changed_hardware, &expected).is_err());

        let mut compatible_resume = expected.clone();
        compatible_resume.vector_dimensions = Some(1_024);
        assert!(validate_manifest(&compatible_resume, &expected).is_ok());
    }

    #[test]
    fn jsonl_resume_repairs_only_an_unterminated_final_row() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(b"{\"ok\":1}\n{\"torn\":").unwrap();
        file.flush().unwrap();
        let rows = read_jsonl::<Value>(file.path()).unwrap();
        assert_eq!(rows, vec![json!({"ok": 1})]);
        assert_eq!(fs::read(file.path()).unwrap(), b"{\"ok\":1}\n");

        fs::write(file.path(), b"{not-json}\n").unwrap();
        assert!(read_jsonl::<Value>(file.path()).is_err());
    }

    #[test]
    fn long_embedding_records_route_at_the_measured_cpu_boundary() {
        assert!(!uses_cpu_embedding_fallback(
            &"x".repeat(CPU_FALLBACK_MIN_CHARACTERS - 1)
        ));
        assert!(uses_cpu_embedding_fallback(
            &"x".repeat(CPU_FALLBACK_MIN_CHARACTERS)
        ));
    }

    proptest! {
        #[test]
        fn token_f1_is_finite_and_bounded(candidate in ".{0,512}", reference in ".{0,512}") {
            let score = token_f1(&candidate, &reference);
            prop_assert!(score.is_finite());
            prop_assert!((0.0..=1.0).contains(&score));
        }
    }
}
