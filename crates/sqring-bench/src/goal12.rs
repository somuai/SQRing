//! Full-release dataset parsing and deterministic scoring for Goal 12.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs::File,
    io::{BufReader, Read},
    path::Path,
};

pub const LONGMEMEVAL_EXPECTED_QUESTIONS: usize = 500;
pub const LONGMEMEVAL_EXPECTED_ABSTENTIONS: usize = 30;
pub const LOCOMO_EXPECTED_QUESTIONS: usize = 1_986;
pub const LOCOMO_EXPECTED_COMPARABLE_QUESTIONS: usize = 1_540;
pub const LOCOMO_EXPECTED_ADVERSARIAL_QUESTIONS: usize = 446;
pub const LONGMEMEVAL_SHA256: &str =
    "d6f21ea9d60a0d56f34a05b609c79c88a451d2ae03597821ea3d5a9678c3a442";
pub const LOCOMO_SHA256: &str = "79fa87e90f04081343b8c8debecb80a9a6842b76a7aa537dc9fdf651ea698ff4";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryUnit {
    pub id: String,
    pub evidence_group: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationCase {
    pub dataset: String,
    pub id: String,
    pub agent_id: String,
    pub category: String,
    pub question: String,
    pub gold_answer: Value,
    pub question_date: Option<String>,
    pub abstention: bool,
    pub evidence_groups: BTreeSet<String>,
    pub units: Vec<MemoryUnit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetrievedUnit {
    pub id: String,
    pub evidence_group: String,
    pub text: String,
    #[serde(default)]
    pub chronological_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RetrievalScore {
    pub recall_any: f64,
    pub recall_all: f64,
    pub ndcg: f64,
}

pub fn load_longmemeval(path: &Path) -> Result<Vec<EvaluationCase>, Box<dyn Error>> {
    let root: Value = serde_json::from_reader(BufReader::new(File::open(path)?))?;
    let rows = root.as_array().ok_or("LongMemEval root must be an array")?;
    let mut cases = Vec::with_capacity(rows.len());
    for row in rows {
        let id = required_string(row, "question_id")?;
        let category = required_string(row, "question_type")?;
        let question = required_string(row, "question")?;
        let session_ids = required_array(row, "haystack_session_ids")?;
        let dates = required_array(row, "haystack_dates")?;
        let sessions = required_array(row, "haystack_sessions")?;
        if session_ids.len() != sessions.len() || dates.len() != sessions.len() {
            return Err(format!("LongMemEval {id} has misaligned history arrays").into());
        }
        let evidence_groups = required_array(row, "answer_session_ids")?
            .iter()
            .map(value_string)
            .collect::<Result<BTreeSet<_>, _>>()?;
        let mut units = Vec::new();
        for (session_index, session) in sessions.iter().enumerate() {
            let session_id = value_string(&session_ids[session_index])?;
            let date = value_string(&dates[session_index])?;
            let turns = session
                .as_array()
                .ok_or_else(|| format!("LongMemEval {id} session is not an array"))?;
            for (pair_index, pair) in turns.chunks(2).enumerate() {
                let mut text = format!("Session date: {date}\n");
                for turn in pair {
                    let role = turn
                        .get("role")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let content = turn
                        .get("content")
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("LongMemEval {id} turn has no text content"))?;
                    text.push_str(role);
                    text.push_str(": ");
                    text.push_str(content);
                    text.push('\n');
                }
                units.push(MemoryUnit {
                    id: format!("{session_id}:{pair_index}"),
                    evidence_group: session_id.clone(),
                    text,
                });
            }
        }
        cases.push(EvaluationCase {
            dataset: "longmemeval-s-cleaned".into(),
            agent_id: format!("longmemeval:{id}"),
            abstention: id.ends_with("_abs"),
            id,
            category,
            question,
            gold_answer: row.get("answer").cloned().unwrap_or(Value::Null),
            question_date: row
                .get("question_date")
                .filter(|value| !value.is_null())
                .map(value_string)
                .transpose()?,
            evidence_groups,
            units,
        });
    }
    Ok(cases)
}

pub fn load_locomo(path: &Path) -> Result<Vec<EvaluationCase>, Box<dyn Error>> {
    let root: Value = serde_json::from_reader(BufReader::new(File::open(path)?))?;
    let conversations = root.as_array().ok_or("LoCoMo root must be an array")?;
    let mut cases = Vec::new();
    for conversation in conversations {
        let sample_id = required_string(conversation, "sample_id")?;
        let history = conversation
            .get("conversation")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("LoCoMo {sample_id} has no conversation object"))?;
        let mut session_numbers = history
            .keys()
            .filter_map(|key| {
                key.strip_prefix("session_")
                    .and_then(|suffix| suffix.parse::<usize>().ok())
            })
            .collect::<Vec<_>>();
        session_numbers.sort_unstable();
        session_numbers.dedup();
        let mut units = Vec::new();
        let mut latest_session_date = None;
        for session_number in session_numbers {
            let key = format!("session_{session_number}");
            let date = history
                .get(&format!("session_{session_number}_date_time"))
                .and_then(Value::as_str)
                .unwrap_or("unknown date");
            latest_session_date = Some(date.to_owned());
            let turns = history
                .get(&key)
                .and_then(Value::as_array)
                .ok_or_else(|| format!("LoCoMo {sample_id} {key} is not an array"))?;
            for turn in turns {
                let dialog_id = required_string(turn, "dia_id")?;
                let speaker = required_string(turn, "speaker")?;
                let mut text = required_string(turn, "text")?;
                let query = turn.get("query").and_then(Value::as_str).unwrap_or("");
                let caption = turn
                    .get("blip_caption")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let photo_tag = match (query.is_empty(), caption.is_empty()) {
                    (false, false) => {
                        format!("[Sharing image - query: {query}. The image shows: {caption}]")
                    }
                    (false, true) => format!("[Sharing image - query for: {query}]"),
                    (true, false) => format!("[Sharing image that shows: {caption}]"),
                    (true, true) => String::new(),
                };
                if !photo_tag.is_empty() {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push_str(&photo_tag);
                }
                units.push(MemoryUnit {
                    id: dialog_id.clone(),
                    evidence_group: dialog_id,
                    text: format!("Session date: {date}\n{speaker}: {text}"),
                });
            }
        }
        let qa = conversation
            .get("qa")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("LoCoMo {sample_id} has no qa array"))?;
        for (question_index, question) in qa.iter().enumerate() {
            let category =
                value_string(question.get("category").ok_or("LoCoMo category missing")?)?;
            let evidence_groups = question
                .get("evidence")
                .and_then(Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .map(value_string)
                        .collect::<Result<BTreeSet<_>, _>>()
                })
                .transpose()?
                .unwrap_or_default();
            cases.push(EvaluationCase {
                dataset: "locomo10".into(),
                id: format!("{sample_id}:{question_index}"),
                agent_id: format!("locomo:{sample_id}"),
                category: category.clone(),
                question: required_string(question, "question")?,
                gold_answer: question.get("answer").cloned().unwrap_or(Value::Null),
                question_date: latest_session_date.clone(),
                abstention: category == "5",
                evidence_groups,
                units: units.clone(),
            });
        }
    }
    Ok(cases)
}

pub fn validate_full_release(
    longmemeval: &[EvaluationCase],
    locomo: &[EvaluationCase],
) -> Result<(), String> {
    let lme_abstentions = longmemeval.iter().filter(|case| case.abstention).count();
    let locomo_adversarial = locomo.iter().filter(|case| case.category == "5").count();
    let locomo_comparable = locomo.len().saturating_sub(locomo_adversarial);
    let expected_longmemeval_categories = BTreeMap::from([
        ("knowledge-update".to_owned(), 78),
        ("multi-session".to_owned(), 133),
        ("single-session-assistant".to_owned(), 56),
        ("single-session-preference".to_owned(), 30),
        ("single-session-user".to_owned(), 70),
        ("temporal-reasoning".to_owned(), 133),
    ]);
    let expected_locomo_categories = BTreeMap::from([
        ("1".to_owned(), 282),
        ("2".to_owned(), 321),
        ("3".to_owned(), 96),
        ("4".to_owned(), 841),
        ("5".to_owned(), 446),
    ]);
    if longmemeval.len() != LONGMEMEVAL_EXPECTED_QUESTIONS
        || lme_abstentions != LONGMEMEVAL_EXPECTED_ABSTENTIONS
        || locomo.len() != LOCOMO_EXPECTED_QUESTIONS
        || locomo_comparable != LOCOMO_EXPECTED_COMPARABLE_QUESTIONS
        || locomo_adversarial != LOCOMO_EXPECTED_ADVERSARIAL_QUESTIONS
        || category_counts(longmemeval) != expected_longmemeval_categories
        || category_counts(locomo) != expected_locomo_categories
    {
        return Err(format!(
            "incomplete official releases: LongMemEval={}/{} abstentions={}/{}, LoCoMo={}/{} comparable={}/{} adversarial={}/{}",
            longmemeval.len(), LONGMEMEVAL_EXPECTED_QUESTIONS,
            lme_abstentions, LONGMEMEVAL_EXPECTED_ABSTENTIONS,
            locomo.len(), LOCOMO_EXPECTED_QUESTIONS,
            locomo_comparable, LOCOMO_EXPECTED_COMPARABLE_QUESTIONS,
            locomo_adversarial, LOCOMO_EXPECTED_ADVERSARIAL_QUESTIONS,
        ));
    }
    Ok(())
}

pub fn retrieval_score(case: &EvaluationCase, retrieved: &[RetrievedUnit]) -> RetrievalScore {
    if case.evidence_groups.is_empty() {
        return RetrievalScore {
            recall_any: 0.0,
            recall_all: 0.0,
            ndcg: 0.0,
        };
    }
    let retrieved_groups = retrieved
        .iter()
        .map(|unit| unit.evidence_group.as_str())
        .collect::<BTreeSet<_>>();
    let found = case
        .evidence_groups
        .iter()
        .filter(|group| retrieved_groups.contains(group.as_str()))
        .count();
    let mut credited_groups = BTreeSet::new();
    let dcg = retrieved
        .iter()
        .enumerate()
        .filter(|(_, unit)| {
            case.evidence_groups.contains(&unit.evidence_group)
                && credited_groups.insert(unit.evidence_group.as_str())
        })
        .map(|(index, _)| 1.0 / ((index + 2) as f64).log2())
        .sum::<f64>();
    let ideal = (0..case.evidence_groups.len().min(retrieved.len()))
        .map(|index| 1.0 / ((index + 2) as f64).log2())
        .sum::<f64>();
    RetrievalScore {
        recall_any: if found > 0 { 1.0 } else { 0.0 },
        recall_all: if found == case.evidence_groups.len() {
            1.0
        } else {
            0.0
        },
        ndcg: if ideal == 0.0 { 0.0 } else { dcg / ideal },
    }
}

pub fn content_hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn file_hash(path: &Path) -> Result<String, Box<dyn Error>> {
    let mut file = BufReader::new(File::open(path)?);
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub fn category_counts(cases: &[EvaluationCase]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for case in cases {
        *counts.entry(case.category.clone()).or_default() += 1;
    }
    counts
}

fn required_array<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>, Box<dyn Error>> {
    value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing array {key}").into())
}

fn required_string(value: &Value, key: &str) -> Result<String, Box<dyn Error>> {
    let field = value.get(key).ok_or_else(|| format!("missing {key}"))?;
    value_string(field)
}

fn value_string(value: &Value) -> Result<String, Box<dyn Error>> {
    match value {
        Value::String(value) => Ok(value.clone()),
        Value::Number(value) => Ok(value.to_string()),
        _ => Err("expected string or number".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn retrieval_scoring_uses_evidence_groups_not_duplicate_units() {
        let case = EvaluationCase {
            dataset: "fixture".into(),
            id: "q".into(),
            agent_id: "a".into(),
            category: "1".into(),
            question: "q".into(),
            gold_answer: Value::Null,
            question_date: None,
            abstention: false,
            evidence_groups: BTreeSet::from(["s1".into(), "s2".into()]),
            units: Vec::new(),
        };
        let retrieved = vec![
            RetrievedUnit {
                id: "1".into(),
                evidence_group: "s1".into(),
                text: "a".into(),
                chronological_index: 0,
            },
            RetrievedUnit {
                id: "2".into(),
                evidence_group: "s1".into(),
                text: "b".into(),
                chronological_index: 1,
            },
        ];
        let score = retrieval_score(&case, &retrieved);
        assert_eq!(score.recall_any, 1.0);
        assert_eq!(score.recall_all, 0.0);
        let expected = 1.0 / (1.0 + 1.0 / 3_f64.log2());
        assert!((score.ndcg - expected).abs() < 1e-12);
        assert!(score.ndcg <= 1.0);
    }

    #[test]
    fn duplicate_relevant_chunks_never_raise_ndcg_above_one() {
        let case = EvaluationCase {
            dataset: "fixture".into(),
            id: "q".into(),
            agent_id: "a".into(),
            category: "1".into(),
            question: "q".into(),
            gold_answer: Value::Null,
            question_date: None,
            abstention: false,
            evidence_groups: BTreeSet::from(["s1".into()]),
            units: Vec::new(),
        };
        let retrieved = (0..3)
            .map(|index| RetrievedUnit {
                id: index.to_string(),
                evidence_group: "s1".into(),
                text: "duplicate chunk".into(),
                chronological_index: index,
            })
            .collect::<Vec<_>>();
        assert_eq!(retrieval_score(&case, &retrieved).ndcg, 1.0);
    }

    #[test]
    fn longmemeval_parser_keeps_session_pairs_chronological() {
        let mut file = NamedTempFile::new().unwrap();
        serde_json::to_writer(
            &mut file,
            &serde_json::json!([{
                "question_id": "q1",
                "question_type": "single-session-user",
                "question": "What happened?",
                "answer": "second",
                "question_date": null,
                "haystack_session_ids": ["s1"],
                "haystack_dates": ["2026-01-01"],
                "haystack_sessions": [[
                    {"role": "user", "content": "first"},
                    {"role": "assistant", "content": "reply"},
                    {"role": "user", "content": "second"}
                ]],
                "answer_session_ids": ["s1"]
            }]),
        )
        .unwrap();
        file.flush().unwrap();
        let cases = load_longmemeval(file.path()).unwrap();
        assert_eq!(cases[0].question_date, None);
        assert_eq!(cases[0].units.len(), 2);
        assert!(cases[0].units[0].text.contains("first"));
        assert!(cases[0].units[0].text.contains("reply"));
        assert!(cases[0].units[1].text.contains("second"));
        assert_eq!(cases[0].units[0].evidence_group, "s1");
    }

    #[test]
    fn locomo_parser_orders_numbered_sessions_not_lexical_keys() {
        let mut file = NamedTempFile::new().unwrap();
        serde_json::to_writer(
            &mut file,
            &serde_json::json!([{
                "sample_id": "sample",
                "conversation": {
                    "speaker_a": "A",
                    "speaker_b": "B",
                    "session_10": [{
                        "speaker": "A",
                        "dia_id": "D10:1",
                        "text": "later",
                        "query": "the trail",
                        "blip_caption": "a mountain path"
                    }],
                    "session_10_date_time": "later-date",
                    "session_2": [{"speaker": "B", "dia_id": "D2:1", "text": "earlier"}],
                    "session_2_date_time": "earlier-date"
                },
                "qa": [{"question": "When?", "answer": "earlier", "evidence": ["D2:1"], "category": 2}]
            }]),
        )
        .unwrap();
        file.flush().unwrap();
        let cases = load_locomo(file.path()).unwrap();
        assert_eq!(cases[0].units[0].id, "D2:1");
        assert_eq!(cases[0].units[1].id, "D10:1");
        assert!(cases[0].units[1]
            .text
            .contains("[Sharing image - query: the trail. The image shows: a mountain path]"));
        assert_eq!(cases[0].question_date.as_deref(), Some("later-date"));
        assert_eq!(cases[0].category, "2");
    }

    #[test]
    fn file_hash_matches_the_standard_sha256_fixture() {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(b"abc").unwrap();
        file.flush().unwrap();
        assert_eq!(
            file_hash(file.path()).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    proptest! {
        #[test]
        fn hashes_are_stable_and_hex(text in ".{0,4096}") {
            let first = content_hash(&text);
            let second = content_hash(&text);
            prop_assert_eq!(&first, &second);
            prop_assert_eq!(first.len(), 64);
            prop_assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        }

        #[test]
        fn retrieval_scores_stay_bounded(
            evidence in prop::collection::btree_set("[a-z]{1,4}", 1..20),
            retrieved in prop::collection::vec("[a-z]{1,4}", 0..50),
        ) {
            let case = EvaluationCase {
                dataset: "fixture".into(),
                id: "q".into(),
                agent_id: "a".into(),
                category: "1".into(),
                question: "q".into(),
                gold_answer: Value::Null,
                question_date: None,
                abstention: false,
                evidence_groups: evidence,
                units: Vec::new(),
            };
            let retrieved = retrieved.into_iter().enumerate().map(|(index, group)| RetrievedUnit {
                id: index.to_string(),
                evidence_group: group,
                text: String::new(),
                chronological_index: index,
            }).collect::<Vec<_>>();
            let score = retrieval_score(&case, &retrieved);
            prop_assert!((0.0..=1.0).contains(&score.recall_any));
            prop_assert!((0.0..=1.0).contains(&score.recall_all));
            prop_assert!((0.0..=1.0).contains(&score.ndcg));
        }
    }
}
