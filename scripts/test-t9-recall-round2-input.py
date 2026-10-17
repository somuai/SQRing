#!/usr/bin/env python3
"""Small, licence-free fixture for the round-2 cache/question selector."""

import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("t9-recall-round2-input.py")
SPEC = importlib.util.spec_from_file_location("t9_recall_round2_input", SCRIPT)
SELECTOR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(SELECTOR)


class SelectionTests(unittest.TestCase):
    def test_questions_are_not_indexed_and_are_distinct(self):
        with tempfile.TemporaryDirectory(prefix="t9-round2-test-") as directory:
            root = Path(directory)
            manifest = root / "manifest.json"
            cache = root / "cache.jsonl"
            retrieval = root / "retrieval.jsonl"
            output = root / "selected"
            output.mkdir()
            task = "Find past interactions."
            manifest.write_text(json.dumps({
                "protocol_version": "sqring-goal12-v3",
                "vector_dimensions": 1024,
                "embedding_model": "Qwen3-Embedding-0.6B-test",
                "embedding_task": task,
            }))
            questions = [
                {"dataset": "longmemeval-s-cleaned", "question_id": "b", "question": "second?"},
                {"dataset": "longmemeval-s-cleaned", "question_id": "a", "question": "first?"},
                {"dataset": "locomo", "question_id": "c", "question": "other?"},
            ]
            retrieval.write_text("".join(json.dumps(row) + "\n" for row in questions))
            qhash = [SELECTOR.query_hash(task, row["question"]) for row in questions]
            rows = [
                (qhash[0], 1.0),
                ("a" * 64, 2.0),
                (qhash[2], 3.0),
                ("b" * 64, 4.0),
                (qhash[1], 5.0),
            ]
            cache.write_text("".join(json.dumps({
                "content_sha256": digest, "vector": [value] * 1024,
            }) + "\n" for digest, value in rows))
            original = SELECTOR.INDEX_COUNT, SELECTOR.QUERY_COUNT
            try:
                SELECTOR.INDEX_COUNT = SELECTOR.QUERY_COUNT = 2
                result = SELECTOR.select(cache, manifest, retrieval, output)
            finally:
                SELECTOR.INDEX_COUNT, SELECTOR.QUERY_COUNT = original
            indexed = [json.loads(line)["content_sha256"] for line in (output / "index.jsonl").read_text().splitlines()]
            queried = [json.loads(line)["content_sha256"] for line in (output / "queries.jsonl").read_text().splitlines()]
            self.assertEqual(indexed, ["a" * 64, "b" * 64])
            self.assertEqual(queried, [qhash[1], qhash[0]])
            self.assertFalse(set(indexed) & set(queried))
            self.assertEqual(result["index_count"], 2)
            self.assertEqual(result["query_count"], 2)


if __name__ == "__main__":
    unittest.main()
