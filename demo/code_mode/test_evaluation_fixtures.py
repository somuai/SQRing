import hashlib
import json
from pathlib import Path
import subprocess
import sys
import unittest

from evaluation_fixtures import RECIPES, cases, corpus, manifest, oracle, score, task


class EvaluationFixturesTest(unittest.TestCase):
    def test_manifest_is_frozen_and_partitioned(self):
        script = Path(__file__).with_name("evaluation_fixtures.py")
        wire = subprocess.check_output([sys.executable, "-B", str(script), "manifest"])
        self.assertEqual(hashlib.sha256(wire.rstrip(b"\n")).hexdigest(),
                         "49f8b6f4a51291be820c15678a04770454041239dc644117aef8a08ad766d8de")
        full = json.loads(wire)["fixtures"]
        self.assertEqual(len({r["case_id"] for r in full}), 64)
        self.assertEqual(len(manifest("holdout")["fixtures"]), 32)
        tuning = {r["query"] for r in full if r["split"] == "tuning"}
        holdout = {r["query"] for r in full if r["split"] == "holdout"}
        self.assertTrue(tuning.isdisjoint(holdout))

    def test_oracle_matches_separately_traversed_corpus(self):
        for case in cases():
            with self.subTest(case=case):
                upstream = corpus(*case)
                spec = task(*case)
                attempts = []
                found = []
                status = "ok"
                for n, page in enumerate(upstream["pages"], 1):
                    attempts.append(n)
                    if n == upstream["failed_page"]:
                        status = "unavailable"
                        found = []
                        break
                    for row in page:
                        self.assertEqual(len(row["notes"].encode("ascii")), spec["distractor_bytes"])
                        if row["title"] == spec["query"]:
                            found.append({"id": row["id"], "slides": row["slides"]})
                if status == "ok" and spec["mode"] == "unique" and len(found) != 1:
                    status = "ambiguous" if found else "missing"
                    found = []
                self.assertEqual(score(oracle(*case), {"status": status, "records": found}, attempts),
                                 {"answer_exact": True, "trace_exact": True})

    def test_shortcut_wrong_type_or_wrong_order_do_not_pass(self):
        paged = next(r for r in RECIPES if r.name == "pages-16")
        expected = oracle(paged, "holdout", 0)
        exact = expected["answer"]
        self.assertFalse(score(expected, exact, [1, 16])["trace_exact"])
        reversed_answer = {**exact, "records": list(reversed(exact["records"]))}
        self.assertFalse(score(expected, reversed_answer, expected["page_attempts"])["answer_exact"])
        float_row = {**exact["records"][0], "slides": 12.0}
        float_answer = {**exact, "records": [float_row, exact["records"][1]]}
        self.assertFalse(score(expected, float_answer, expected["page_attempts"])["answer_exact"])

    def test_final_page_is_indispensable_and_partial_fault_fails(self):
        paged = next(r for r in RECIPES if r.name == "pages-4")
        upstream = corpus(paged, "holdout", 0)
        self.assertEqual(upstream["pages"][-1][-1]["slides"], 17)
        fault = next(r for r in RECIPES if r.name == "page-failure")
        upstream = corpus(fault, "holdout", 0)
        self.assertEqual(upstream["failed_page"], 4)
        early = upstream["pages"][0][2]
        partial = {"status": "ok", "records": [{"id": early["id"], "slides": early["slides"]}]}
        self.assertFalse(score(oracle(fault, "holdout", 0), partial, [1, 2, 3, 4])["answer_exact"])
