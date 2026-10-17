#!/usr/bin/env python3
"""Select disjoint Goal 12 memory vectors and LongMemEval question vectors.

Writes dataset-derived JSONL only to an operator-chosen temporary directory.
Never add its output to Git.
"""

import argparse
import hashlib
import json
import re
from pathlib import Path

INDEX_COUNT = 10_000
QUERY_COUNT = 300
LONGMEMEVAL = "longmemeval-s-cleaned"
HASH_PREFIX = re.compile(rb'^\{"content_sha256":"([0-9a-f]{64})"')


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def query_hash(task, question):
    return sha256(f"Instruct: {task}\nQuery: {question}".encode("utf-8"))


def select(cache_path, manifest_path, retrieval_path, output_dir):
    if any(output_dir.iterdir()):
        raise ValueError("temporary selection directory must be empty")
    manifest_bytes = manifest_path.read_bytes()
    manifest = json.loads(manifest_bytes)
    if (manifest.get("protocol_version") != "sqring-goal12-v3"
            or manifest.get("vector_dimensions") != 1024
            or not manifest.get("embedding_model", "").startswith("Qwen3-Embedding-0.6B")):
        raise ValueError("Goal 12 v3 manifest model/dimension mismatch")
    task = manifest["embedding_task"]

    all_question_hashes = set()
    longmem_questions = {}
    retrieval_digest = hashlib.sha256()
    with retrieval_path.open("rb") as source:
        for line in source:
            retrieval_digest.update(line)
            row = json.loads(line)
            question = row.get("question")
            if not isinstance(question, str) or not question:
                raise ValueError("retrieval checkpoint has a missing question")
            digest = query_hash(task, question)
            all_question_hashes.add(digest)
            if row.get("dataset") == LONGMEMEVAL:
                question_id = row.get("question_id")
                if not isinstance(question_id, str) or not question_id:
                    raise ValueError("LongMemEval row has a missing question ID")
                previous = longmem_questions.setdefault(question_id, digest)
                if previous != digest:
                    raise ValueError("duplicate question ID has different text")
    if len(longmem_questions) < QUERY_COUNT:
        raise ValueError(f"only {len(longmem_questions)} distinct LongMemEval questions")

    candidate_hashes = set(longmem_questions.values())
    query_lines = {}
    seen_index = set()
    index_count = 0
    cache_digest = hashlib.sha256()
    index_path = output_dir / "index.jsonl"
    with cache_path.open("rb") as source, index_path.open("wb") as index_out:
        for line in source:
            cache_digest.update(line)
            match = HASH_PREFIX.match(line)
            digest = match.group(1).decode("ascii") if match else json.loads(line)["content_sha256"]
            if digest in candidate_hashes and digest not in query_lines:
                query_lines[digest] = line
            if (index_count < INDEX_COUNT and digest not in all_question_hashes
                    and digest not in seen_index):
                index_out.write(line)
                seen_index.add(digest)
                index_count += 1

    chosen = []
    seen_query_hashes = set()
    for question_id, digest in sorted(longmem_questions.items()):
        if digest in query_lines and digest not in seen_query_hashes:
            chosen.append((question_id, digest))
            seen_query_hashes.add(digest)
            if len(chosen) == QUERY_COUNT:
                break
    if index_count != INDEX_COUNT or len(chosen) != QUERY_COUNT:
        raise ValueError(f"selection incomplete: indexed={index_count}, questions={len(chosen)}")
    if seen_index.intersection(seen_query_hashes):
        raise ValueError("question vector overlaps indexed vectors")
    query_path = output_dir / "queries.jsonl"
    with query_path.open("wb") as output:
        for _, digest in chosen:
            output.write(query_lines[digest])
    selection = {
        "schema_version": 1,
        "condition": "LongMemEval questions vs disjoint Goal 12 v3 cached memory vectors",
        "index_count": index_count,
        "query_count": len(chosen),
        "distinct_longmemeval_question_ids_available": len(longmem_questions),
        "selection": "first 10000 distinct non-question cache hashes in file order; first 300 distinct cached LongMemEval question hashes by question ID",
        "question_embedding_format": "Instruct: <manifest.embedding_task>\\nQuery: <checkpoint.question>",
        "vector_dimensions": manifest["vector_dimensions"],
        "embedding_model": manifest["embedding_model"],
        "source_sha256": {
            "embedding_cache": cache_digest.hexdigest(),
            "run_manifest": sha256(manifest_bytes),
            "retrieval_checkpoint": retrieval_digest.hexdigest(),
        },
        "selected_file_sha256": {
            "index": sha256(index_path.read_bytes()),
            "queries": sha256(query_path.read_bytes()),
        },
        "data_handling": "index.jsonl and queries.jsonl contain dataset-derived vectors; keep outside Git",
    }
    (output_dir / "selection.json").write_text(json.dumps(selection, indent=2) + "\n")
    return selection


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("retrieval", type=Path)
    parser.add_argument("output_dir", type=Path)
    args = parser.parse_args()
    args.output_dir.mkdir(parents=True, exist_ok=True)
    result = select(args.cache, args.manifest, args.retrieval, args.output_dir)
    print(json.dumps({k: result[k] for k in ("index_count", "query_count", "vector_dimensions", "source_sha256")}, indent=2))
