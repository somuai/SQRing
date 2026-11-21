import unittest
from unittest.mock import patch

from evaluation_fixtures import cases
from model_action_pilot import (CONTRACT_FIXTURE_SHA256, action_schedule, authored_policy,
                                contract_fixture_digest, policy, staged_request, verify_cached_model)


class FakeFixture:
    def __init__(self):
        self.calls = []

    def remaining(self):
        return 2

    def call(self, tool, args):
        self.calls.append((tool, args))
        return {"status": "ok", "rows": [{"id": "fixture", "title": "X", "slides": 2}]}


class ModelActionPilotTest(unittest.TestCase):
    spec = {"query": "X", "prompt": "X", "max_page_attempts": 1}

    def test_larger_candidate_requires_its_unique_cached_digest(self):
        name = "qwen3-vl:8b-instruct"
        pinned = "0533d74300e4f9bc367d675d4e64ffd073d50ff16a2b4096cc2e8a1cf8c96319"
        entry = {"name": name, "digest": pinned}
        self.assertEqual(verify_cached_model({"models": [entry]}, name), pinned)
        for rows in ([], [entry, entry], [{**entry, "digest": "0" * 64}],
                     [{**entry, "remote_model": "remote"}], [{**entry, "remote_host": "remote"}]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                verify_cached_model({"models": rows}, name)

    def test_status_answer_uses_structured_task_not_old_conflicting_prompt(self):
        state = {"task": "contradictory old prompt", "rows": [], "page_failure": False}
        with patch("model_action_pilot.request", return_value={
            "done": True, "done_reason": "stop", "response": '{"status":"missing","records":[]}'
        }) as generate:
            response = staged_request(1234, state, True, [], model="fixture", phase="answer",
                                      answer_spec={"mode": "unique", "query": "X"})
        self.assertEqual(response, {"status": "missing", "records": []})
        prompt = generate.call_args.args[2]["prompt"]
        self.assertNotIn("contradictory old prompt", prompt)
        self.assertIn('"mode":"unique"', prompt)
        self.assertIn("zero matches means missing", prompt)

    def test_selection_response_keeps_model_proposal_for_independent_scoring(self):
        state = {"task": "test", "rows": [{"id": "a", "slides": 12}, {"id": "b", "slides": 17}],
                 "page_failure": False}
        turns = []
        with patch("model_action_pilot.request", return_value={
            "done": True, "done_reason": "stop", "response": '{"ids":["b"]}'
        }):
            response = staged_request(1234, state, True, turns, model="fixture", phase="answer",
                                      answer_spec={"mode": "unique", "query": "X"},
                                      selection_output=True)
        self.assertEqual(response, {"status": "ok", "records": [{"id": "b", "slides": 17}]})
        self.assertEqual(turns[0]["selected_ids"], ["b"])

    def test_authored_contract_rejects_before_read_or_second_model_call(self):
        fixture = FakeFixture()
        receipt = {}
        with patch("model_action_pilot.evaluate", return_value=[]):
            with self.assertRaisesRegex(ValueError, "canary"):
                authored_policy(fixture, self.spec, "C", lambda *_a, **_k: self.fail("read planned"),
                                None, lambda _spec: "() => []", contract_receipt=receipt)
        self.assertEqual(fixture.calls, [])
        self.assertEqual(receipt, {"status": "rejected"})

    def test_authored_contract_uses_a_separate_pinned_tuning_bank(self):
        plan = action_schedule("authored-contract", 20261120)
        self.assertEqual(len(plan), 32)
        self.assertEqual(len({case for case, _ in plan}), 8)
        self.assertTrue({case for case, _ in plan}.isdisjoint(cases()))
        self.assertEqual(contract_fixture_digest(), CONTRACT_FIXTURE_SHA256)

    def test_authored_program_is_only_executed_through_required_sandbox(self):
        fixture = FakeFixture()
        choose = iter([{"action": "read", "answer": None}, {"action": "finish", "answer": None}])
        projected = [{"id": "fixture", "slides": 2}]
        with patch("model_action_pilot.evaluate", return_value=projected) as guest:
            result = authored_policy(
                fixture, self.spec, "C", lambda *_a, **_k: next(choose),
                lambda state, **_k: state["rows"], lambda _spec: "() => []")
        self.assertEqual(result, projected)
        self.assertEqual(guest.call_count, 1)
        self.assertIs(guest.call_args.kwargs["require_linux_sandbox"], True)

    def test_expanded_schedule_is_disjoint_from_screen_and_never_uses_holdout(self):
        short = action_schedule("screen", 20261120)
        broad = action_schedule("expanded", 20261120)
        self.assertEqual(len(broad), 32)
        self.assertEqual(len({case[0].name for case, _ in broad}), 8)
        self.assertTrue(set(short).isdisjoint(broad))
        self.assertTrue(all(case[1] == "tuning" and case[2] == 1 for case, _ in broad))
        for start in range(0, len(broad), 4):
            self.assertEqual({arm for _, arm in broad[start:start + 4]}, set("ABCD"))

    def test_staged_decision_hides_rows_and_disables_exhausted_read(self):
        state = {"task": "fixture", "pages_read": 1, "pages_total": 1,
                 "page_failure": False, "rows": [{"notes": "fixture-payload"}]}
        turns = []
        with patch("model_action_pilot.request", return_value={
            "done": True, "done_reason": "stop", "response": '{"action":"finish"}'
        }) as generate:
            self.assertEqual(staged_request(1234, state, False, turns, model="fixture",
                                            phase="decision"), {"action": "finish", "answer": None})
            _, _, payload = generate.call_args.args
            self.assertNotIn("fixture-payload", payload["prompt"])
            self.assertEqual(payload["options"]["num_predict"], 64)
            self.assertEqual(payload["format"]["properties"]["action"]["enum"], ["finish"])

    def test_model_answer_is_a_separate_generation_after_finish(self):
        fixture = FakeFixture()
        choices = iter([{"action": "read", "answer": None}, {"action": "finish", "answer": None}])
        expected = {"status": "ok", "records": [{"id": "fixture", "slides": 2}]}

        def finish(state, *, projected):
            self.assertTrue(projected)
            self.assertEqual(state["rows"], expected["records"])
            return expected

        self.assertEqual(policy(fixture, self.spec, "D", lambda *_a, **_k: next(choices), finish),
                         expected)
        self.assertEqual(fixture.calls, [("read_page", {"page": "1"})])

    def test_model_can_finish_without_hidden_reads(self):
        fixture = FakeFixture()
        answer = {"status": "missing", "records": []}
        self.assertEqual(policy(fixture, self.spec, "A",
                                lambda *_args, **_kw: {"action": "finish", "answer": answer}),
                         answer)
        self.assertEqual(fixture.calls, [])

    def test_model_cannot_select_a_tool_or_exceed_budget(self):
        fixture = FakeFixture()
        with self.assertRaisesRegex(ValueError, "outside page budget"):
            policy(fixture, self.spec, "B",
                   lambda *_args, **_kw: {"action": "read", "answer": {}})
        self.assertEqual(fixture.calls, [("read_page", {"page": "1"})])
        with self.assertRaisesRegex(ValueError, "invalid fixture action"):
            policy(fixture, self.spec, "A", lambda *_args, **_kw:
                   {"action": "read", "answer": {}, "page": "9"})
        self.assertEqual(len(fixture.calls), 1)
