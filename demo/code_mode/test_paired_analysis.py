import unittest

from paired_analysis import analyze


class PairedAnalysisTest(unittest.TestCase):
    def fixture(self):
        schedule = [{"block": b, "unit": u} for b, u in
                    (("1", "x"), ("2", "x"), ("3", "y"))]
        records = [{"block": b["block"], "arm": arm,
                    "correct": not (arm == "C" and b["unit"] == "y"),
                    "input_tokens": (80 if b["unit"] == "x" else 90) if arm == "C" else 100,
                    "elapsed_ns": 1000}
                   for b in schedule for arm in ("A", "B", "C", "D")]
        return schedule, records

    def test_weights_independent_units_and_keeps_failure(self):
        result = analyze(*self.fixture(), seed=17, resamples=1000)["contrasts"]["C-B"]
        self.assertEqual(result["correct"]["mean_difference"], -50)
        self.assertEqual(result["input_tokens"]["mean_difference"], -15)
        self.assertEqual(result["input_tokens"]["interval_95"], [-20, -10])
        self.assertEqual(result["input_tokens"]["success_pair_mean_difference"], -20)

    def test_missing_usage_withholds_interval_not_failure(self):
        schedule, records = self.fixture()
        records[2]["input_tokens"] = None
        result = analyze(schedule, records, seed=17, resamples=1000)["contrasts"]["C-B"]
        self.assertEqual(result["input_tokens"]["missing_pairs"], 1)
        self.assertIsNone(result["input_tokens"]["interval_95"])
        self.assertEqual(result["correct"]["mean_difference"], -50)

    def test_missing_and_duplicate_terminal_entries_rejected(self):
        schedule, records = self.fixture()
        for invalid in (records[:-1], records + records[:1]):
            with self.assertRaises(ValueError):
                analyze(schedule, invalid, seed=17, resamples=1000)
