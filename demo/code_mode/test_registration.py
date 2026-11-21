import hashlib
import json
from itertools import permutations
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from evaluation_fixtures import cases, digest, oracle
from registration import build, score_registered


def config(repetitions=1):
    # Synthetic values for the test, not proposed adoption thresholds.
    return {"seed": 42, "repetitions": repetitions, "resamples": 1000,
            "setup": {"gateway_sha256": "1" * 64, "runner_sha256": "2" * 64,
                      "host_manifest_sha256": "3" * 64, "provider_model": "fixture",
                      "executor_revision": "test", "transport": "stdio"},
            "limits": {"quality_margin_pp": 1, "min_input_tokens_saved": 2,
                       "latency_ceiling_ns": 3, "cost_ceiling_microusd": 4,
                       "attempt_deadline_ns": 5}}


class RegistrationTest(unittest.TestCase):
    def test_preflight_requires_matching_registration_and_setup_bytes(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            cfg = config()
            paths = {key: root / key for key in ("gateway", "runner", "host-manifest")}
            for key, path in paths.items():
                content = f"synthetic {key}".encode()
                path.write_bytes(content)
                cfg["setup"][key.replace("-", "_") + "_sha256"] = hashlib.sha256(content).hexdigest()
            frozen = build(cfg)
            registration = root / "registration.json"
            registration.write_text(json.dumps(frozen), encoding="utf-8")
            base = [sys.executable, "-B", str(Path(__file__).with_name("registration.py")),
                    "check-setup", str(registration)]
            for key, path in paths.items():
                base.extend(["--" + key, str(path)])

            def run(sha):
                return subprocess.run(base + ["--expected-digest", sha], capture_output=True,
                                      text=True, timeout=5)

            result = run(digest(frozen))
            self.assertEqual(result.returncode, 0, result.stderr)
            receipt = json.loads(result.stdout)
            self.assertEqual(receipt["check"], "setup-byte-identity-only")
            self.assertNotIn(directory, result.stdout)
            bad = run("0" * 64)
            self.assertEqual((bad.returncode, bad.stdout), (2, ""))
            self.assertIn("registration digest mismatch", bad.stderr)
            paths["runner"].write_bytes(b"modified runner")
            bad = run(digest(frozen))
            self.assertEqual((bad.returncode, bad.stdout), (2, ""))
            self.assertIn("runner_sha256 mismatch", bad.stderr)

    def test_schedule_is_deterministic_and_position_balanced(self):
        first = build(config(4))
        self.assertEqual(first, build(config(4)))
        self.assertEqual(len(first["schedule"]), 128)
        for start in range(0, 128, 4):
            cycle = first["schedule"][start:start + 4]
            self.assertEqual(len({r["unit"] for r in cycle}), 1)
            self.assertTrue(all(set(p) == set("ABCD") for p in zip(*(r["order"] for r in cycle))))
            pairs = [pair for row in cycle for pair in zip(row["order"], row["order"][1:])]
            self.assertCountEqual(pairs, list(permutations("ABCD", 2)))
            self.assertIn("/holdout/", cycle[0]["unit"])

    def test_requires_measured_setup_fields_and_explicit_limits(self):
        cfg = config()
        cfg["setup"]["runner_sha256"] = "TBD"
        with self.assertRaises(ValueError):
            build(cfg)
        cfg = config()
        del cfg["limits"]["quality_margin_pp"]
        with self.assertRaises(ValueError):
            build(cfg)

    def test_scoring_accounts_for_failures_and_checks_order_and_digest(self):
        frozen = build(config())
        sha = digest(frozen)
        # Test the scorer with deterministic synthetic observations, not runs.
        refs = {row["case_id"]: row for row in (oracle(*c) for c in cases("holdout"))}
        attempts = [
            {"block": block["block"], "arm": arm, "status": "answered",
             "case_id": block["unit"],
             "route": {"A": "direct_fixed", "B": "gateway_fixed", "C": "gateway_js",
                       "D": "gateway_declarative"}[arm],
             "answer": refs[block["unit"]]["answer"],
             "page_attempts": refs[block["unit"]]["page_attempts"],
             "gateway_audit": None if arm == "A" else (
                 [["read_page", "upstream", "success", False]]
                 * len(refs[block["unit"]]["page_attempts"])),
             "input_tokens": 10, "output_tokens": 7, "elapsed_ns": 20,
             "cost_microusd": 0 if arm == "B" else 5}
            for block in frozen["schedule"] for arm in block["order"]
        ]
        crash = next(row for row in attempts if row["arm"] == "C" and "/pages-16/" in row["block"])
        crash.update(status="timeout", input_tokens=None, cost_microusd=None)
        missed = next(row for row in attempts if row["arm"] == "C" and "/pages-4/" in row["block"])
        missed["page_attempts"] = [1]
        report = score_registered(frozen, sha, attempts)
        self.assertEqual(frozen["inference_scope"], "fixed-fixture-bank")
        for stratum in report.values():
            self.assertEqual(stratum["inference_scope"], "fixed-fixture-bank")
            self.assertEqual(stratum["interval_interpretation"], "case-resampling-sensitivity")
        wrong_scope = dict(frozen, inference_scope="population")
        with self.assertRaisesRegex(ValueError, "frozen scheduler"):
            score_registered(wrong_scope, digest(wrong_scope), attempts)
        row = report["pages-16"]["contrasts"]["C-B"]
        self.assertEqual(row["correct"]["mean_difference"], -25)
        self.assertIsNone(row["input_tokens"]["interval_95"])
        self.assertEqual(row["cost_microusd"]["mean_difference"], 5)
        self.assertIsNone(row["cost_microusd"]["interval_95"])
        self.assertEqual(row["output_tokens"]["interval_95"], [0, 0])
        arms = report["pages-16"]["arms"]
        self.assertEqual(arms["C"]["terminal_status"], {"answered": 3, "timeout": 1})
        self.assertEqual(arms["C"]["oracle_correct"], 3)
        self.assertEqual(arms["C"]["cost_microusd"], {"observed": 3, "over_ceiling": 3})
        self.assertEqual(arms["B"]["cost_microusd"], {"observed": 4, "over_ceiling": 0})
        self.assertEqual(arms["C"]["over_attempt_deadline"], 4)
        self.assertEqual(report["pages-16"]["threshold_checks"], {
            "quality_c_minus_b": "inconclusive", "input_tokens_c_minus_b": "inconclusive",
            "c_attempt_deadline": "fail", "c_attempt_elapsed_ceiling": "fail",
            "c_attempt_cost_ceiling": "fail"})
        self.assertEqual(report["single"]["threshold_checks"]["quality_c_minus_b"], "pass")
        self.assertEqual(report["single"]["threshold_checks"]["input_tokens_c_minus_b"], "fail")
        for attempt in attempts:
            if attempt["arm"] == "C" and "/single/" in attempt["block"]:
                attempt.update(input_tokens=8, elapsed_ns=3, cost_microusd=None)
        self.assertEqual(score_registered(frozen, sha, attempts)["single"]["threshold_checks"], {
            "quality_c_minus_b": "pass", "input_tokens_c_minus_b": "pass",
            "c_attempt_deadline": "pass", "c_attempt_elapsed_ceiling": "pass",
            "c_attempt_cost_ceiling": "inconclusive"})
        contrast = next(row for row in attempts if row["arm"] == "C" and "/single/" in row["block"])
        contrast["gateway_audit"] = None
        damaged = score_registered(frozen, sha, attempts)["single"]["arms"]["C"]
        self.assertEqual(damaged["terminal_status"], {"answered": 4})
        self.assertEqual(damaged["oracle_correct"], 3)
        self.assertEqual(damaged["answered_without_exact_gateway_audit"], 1)
        contrast["gateway_audit"] = [["read_page", "cache", "cache_hit", False]]
        cached = score_registered(frozen, sha, attempts)["single"]["arms"]["C"]
        self.assertEqual(cached["oracle_correct"], 3)
        contrast["route"] = "gateway_declarative"
        with self.assertRaisesRegex(ValueError, "route"):
            score_registered(frozen, sha, attempts)
        contrast["route"] = "gateway_js"
        self.assertEqual(report["pages-4"]["contrasts"]["C-B"]["correct"]["mean_difference"], -25)
        with self.assertRaisesRegex(ValueError, "count"):
            score_registered(frozen, sha, attempts[:-1])
        with self.assertRaisesRegex(ValueError, "order"):
            score_registered(frozen, sha, attempts[::-1])
        with self.assertRaisesRegex(ValueError, "digest"):
            score_registered(frozen, "0" * 64, attempts)
