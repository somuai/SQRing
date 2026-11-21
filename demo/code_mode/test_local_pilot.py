import unittest

from evaluation_fixtures import FROZEN_SHA256, oracle, task
from local_pilot import ROUTES, assignments, verify_receipt
from paged_replay import declarative_projection


class LocalPilotTest(unittest.TestCase):
    def test_receipt_rejects_omission_and_unearned_success(self):
        plan = list(assignments(42))
        schedule = [{"block": task(*case)["case_id"], "arm": arm} for case, arm in plan]
        records = []
        for row, (case, arm) in zip(schedule, plan):
            expected = oracle(*case)
            records.append(dict(row, type="attempt", route=ROUTES[arm], status="answered",
                                answer=expected["answer"], page_attempts=expected["page_attempts"],
                                elapsed_ns=1, input_tokens=None, output_tokens=None,
                                model_turns=None, cost_microusd=None, trace_exact=True,
                                answer_exact=True, audit_ok=None if arm == "A" else True))
        header = {"type": "manifest", "study": "fixture-runtime-tuning-only",
                  "workload_sha256": FROZEN_SHA256, "seed": 42, "schedule": schedule}
        tail = {"type": "summary", "dispositions": {"answered": 128}}
        self.assertEqual(verify_receipt([header, *records, tail])["planned"], 128)
        with self.assertRaises(ValueError):
            verify_receipt([header, *records[:-1], tail])
        records[0]["page_attempts"] = []
        with self.assertRaises(ValueError):
            verify_receipt([header, *records, tail])

    def test_complete_deterministic_tuning_only_pairs(self):
        schedule = list(assignments(42))
        self.assertEqual(schedule, list(assignments(42)))
        self.assertEqual(len(schedule), 128)
        for start in range(0, len(schedule), 4):
            block = schedule[start:start + 4]
            self.assertEqual(len({case for case, _ in block}), 1)
            self.assertEqual({arm for _, arm in block}, set("ABCD"))
            self.assertTrue(all(case[1] == "tuning" for case, _ in block))

    def test_declarative_projection_keeps_order_and_no_extra_fields(self):
        rows = [{"id": "b", "slides": 1, "title": "R", "notes": "redact"},
                {"id": "x", "slides": 2, "title": "R extra"},
                {"id": "a", "slides": 3, "title": "R"}]
        self.assertEqual(declarative_projection(rows, "R"),
                         [{"id": "b", "slides": 1}, {"id": "a", "slides": 3}])
