import json
from pathlib import Path
import tempfile
import unittest

from evaluation_fixtures import FROZEN_SHA256, task
from local_pilot import ROUTES
from model_action_pilot import CONTRACT_FIXTURE_SHA256, action_schedule
from program_evidence import new_store, save_source
from sandbox_probe import DENIED
from verify_action_pilot import verify

RECEIPTS = Path(__file__).resolve().parents[2] / "docs/benchmarks"


class VerifyActionPilotTest(unittest.TestCase):
    def setUp(self):
        with (RECEIPTS / "code-mode-action-masked-2026-11-20.jsonl").open() as receipt:
            self.rows = [json.loads(line) for line in receipt]

    def test_existing_failures_are_not_lost(self):
        result = verify(self.rows)
        self.assertFalse(result["advances_to_broader_tuning"])
        self.assertEqual(result["dispositions"], {"answered": 4, "invalid": 4})
        with self.assertRaisesRegex(ValueError, "eight attempts"):
            verify(self.rows[:-2] + self.rows[-1:])

    def test_larger_model_cannot_be_relabelled_onto_a_different_profile(self):
        self.rows[0].update(model="qwen3-vl:8b-instruct", digest="0" * 64)
        with self.assertRaisesRegex(ValueError, "pinned model or profile mismatch"):
            verify(self.rows)

    def test_contract_receipt_refuses_pages_after_a_rejected_canary(self):
        with tempfile.TemporaryDirectory() as parent:
            store = new_store(parent)
            sha, size = save_source(store, "() => []")
            order = [[task(*case)["case_id"], arm] for case, arm in action_schedule("authored-contract", 1)]
            header = {"study": "local-model-directed-tuning-only", "model": "test",
                      "tuning_profile": "authored-contract", "fixture_sha256": FROZEN_SHA256,
                      "contract_fixture_sha256": CONTRACT_FIXTURE_SHA256, "sandbox_probe": DENIED,
                      "action_profile": "authored-contract-in-linux", "program_store": store.name,
                      "generation": {"seed": 1}, "schedule": order}
            attempts = [{"type": "attempt", "case_id": case, "arm": arm, "route": ROUTES[arm],
                         "status": "error", "turns": [], "model_turns": 0, "page_attempts": [],
                         "input_tokens": None, "output_tokens": None,
                         "interface_canary": {"status": "not-run"} if arm == "C" else None}
                        for case, arm in order]
            attempted = next(row for row in attempts if row["arm"] == "C")
            attempted.update(model_turns=1, turns=[{"phase": "author", "done_reason": "stop",
                             "source_sha256": sha, "source_bytes": size,
                             "input_tokens": None, "output_tokens": None}],
                             interface_canary={"status": "rejected"})
            receipt = [header, *attempts, {"type": "summary", "scheduled": len(attempts)}]
            self.assertEqual(verify(receipt, program_store=store)["dispositions"], {"error": 32})
            attempted["page_attempts"] = [1]
            with self.assertRaisesRegex(ValueError, "interface canary disposition"):
                verify(receipt, program_store=store)

    def test_rejects_underreported_usage_and_unearned_success(self):
        self.rows[1]["input_tokens"] = 0
        with self.assertRaisesRegex(ValueError, "token accounting"):
            verify(self.rows)
        self.rows[1]["input_tokens"] = sum(turn["input_tokens"] for turn in self.rows[1]["turns"])
        next(row for row in self.rows if row.get("status") == "invalid")["status"] = "answered"
        with self.assertRaisesRegex(ValueError, "answer lacks"):
            verify(self.rows)

    def test_authored_failures_still_require_source_evidence(self):
        with tempfile.TemporaryDirectory() as parent:
            store = new_store(parent)
            digest, size = save_source(store, "rows => []\n")
            schedule = [[task(*case)["case_id"], arm] for case, arm in action_schedule("authored", 1)]
            header = {"study": "local-model-directed-tuning-only", "model": "test",
                      "fixture_sha256": FROZEN_SHA256, "tuning_profile": "authored",
                      "sandbox_probe": DENIED, "action_profile": "authored-in-linux",
                      "program_store": store.name, "generation": {"seed": 1},
                      "schedule": schedule}
            attempts = [{"type": "attempt", "case_id": case, "arm": arm, "route": ROUTES[arm],
                         "status": "invalid", "turns": [], "model_turns": 0,
                         "input_tokens": None, "output_tokens": None} for case, arm in schedule]
            attempt = next(row for row in attempts if row["arm"] == "C")
            attempt.update(model_turns=1, turns=[{"phase": "author", "done_reason": "stop",
                                                  "source_sha256": digest, "source_bytes": size,
                                                  "input_tokens": None, "output_tokens": None}])
            receipt = [header, *attempts, {"type": "summary", "scheduled": len(attempts)}]
            self.assertEqual(verify(receipt, program_store=store)["verified_programs"], 1)
            with self.assertRaisesRegex(ValueError, "missing or mismatched"):
                verify(receipt)
            extra, _ = save_source(store, "rows => rows\n")
            with self.assertRaisesRegex(ValueError, "unreferenced program"):
                verify(receipt, program_store=store)
            (store / (extra + ".js")).unlink()
            (store / (digest + ".js")).write_text("rows => {}\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "missing or altered"):
                verify(receipt, program_store=store)
