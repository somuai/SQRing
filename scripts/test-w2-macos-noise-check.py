#!/usr/bin/env python3
"""Synthetic unit tests for the Mac exploratory A/A gate calculation."""
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

SOURCE = Path(__file__).with_name("w2-macos-noise-check.py")
SPEC = importlib.util.spec_from_file_location("w2_macos_noise_check", SOURCE)
NOISE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(NOISE)


def run(index, gateway_p95_scale=1.0):
    trials = []
    for trial in range(1, 11):
        for arm in (("direct", "gateway") if trial % 2 else ("gateway", "direct")):
            scale = gateway_p95_scale if arm == "gateway" and trial > 5 else 1.0
            summary = {"p50_ns": 1000, "p95_ns": int(1200 * scale),
                       "p99_ns": int(1300 * scale), "p99_9_ns": 1500}
            trials.append({"trial": trial, "arm": arm, "summary": summary})
    return {"run_index": index, "warmup": 1000, "measured": 300_000,
            "trials": trials}


class NoiseGateTests(unittest.TestCase):
    def test_nonfinite_percentiles_fail_closed(self):
        broken=run(1)
        broken["trials"][0]["summary"]["p99_ns"]=float("nan")
        with self.assertRaises(ValueError):NOISE.summarize([broken,run(2)])
    def test_stable_two_run_fixture_passes(self):
        result = NOISE.summarize([run(1), run(2)])
        self.assertEqual(result["status"], "pass")
        self.assertEqual(result["noisy_conditions"], [])

    def test_high_gateway_tail_variation_fails(self):
        result = NOISE.summarize([run(1, 1.2), run(2, 1.2)])
        self.assertEqual(result["status"], "fail")
        self.assertIn("gateway:p95_ns", result["noisy_conditions"])
        self.assertIn("gateway:p99_ns", result["noisy_conditions"])


class AttemptSummaryTests(unittest.TestCase):
    def test_elapsed_counts_contributors_and_discard_exclusion(self):
        spec=importlib.util.spec_from_file_location("reporter",SOURCE.with_name("summarize-w2-macos-attempt.py"))
        reporter=importlib.util.module_from_spec(spec);spec.loader.exec_module(reporter)
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp);runs=[run(1,1.2),run(2,1.2)]
            for result in runs:
                index=result["run_index"];folder=root/f"gateway-aa-{index}";folder.mkdir()
                (folder/f"gateway-run{index:02d}.json").write_text(json.dumps(result))
            (root/"discarded-warmup").mkdir()
            (root/"discarded-warmup"/"gateway-run01.json").write_text("not measured")
            gate=NOISE.summarize(runs)
            (root/"aa-noise-summary.json").write_text(json.dumps(gate))
            (root/"platform.json").write_text(json.dumps({"source_sha":"source",
                "protocol_commit":"protocol","source_worktree_dirty":True}))
            (root/"attempts-manifest.json").write_text(json.dumps({"attempts":[{
                "attempt":2,"started_utc":"2026-10-23T18:00:00+00:00",
                "finished_utc":"2026-10-23T18:01:00+00:00"}]}))
            result=reporter.summarize(root,2)
            self.assertEqual(result["elapsed_seconds"],60)
            self.assertEqual(result["measured_calls"],12000000)
            self.assertEqual(result["discarded_calls"],1200000)
            self.assertEqual(len(result["rows"]),8)
            self.assertEqual(len(result["failed_cv_contributors"]),2)
            self.assertFalse(result["w2_started"])
            gate["status"]="pass"
            (root/"aa-noise-summary.json").write_text(json.dumps(gate))
            with self.assertRaises(ValueError):reporter.summarize(root,2)


if __name__ == "__main__":
    unittest.main()
