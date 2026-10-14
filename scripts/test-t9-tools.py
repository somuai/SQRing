#!/usr/bin/env python3
"""Small deterministic tests for T9 postprocessors; no benchmark execution."""
import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


def load(name):
    path = Path(__file__).with_name(name)
    spec = importlib.util.spec_from_file_location(name.replace('-', '_'), path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


noise = load('t9-noise-check.py')
pilot = load('t9-pilot-estimate.py')
profile = load('t9-profile-summary.py')


class ToolsTest(unittest.TestCase):
    def test_aa_sample_cv_and_signed_run_difference(self):
        row = noise.summarize('a', [100, 100], [110, 110])
        self.assertAlmostEqual(row['run_to_run_percent'], 10)
        self.assertGreater(row['cv_percent'], 0)
        self.assertEqual(row['trial_count'], 4)

    def test_aa_noise_is_hard_failure_unless_explicitly_overridden(self):
        self.assertEqual(noise.gate_status(['gateway:p99'], False), 1)
        self.assertEqual(noise.gate_status(['gateway:p99'], True), 0)
        self.assertEqual(noise.gate_status([], False), 0)

    def test_noisy_aa_cli_exits_before_sweep_without_override(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / 'platform.json').write_text('{}')
            for run in (1, 2):
                directory = root / f'gateway-aa-{run}'
                directory.mkdir()
                value = 100 if run == 1 else 200
                trials = [
                    {'arm': arm, 'summary': {'p50_ns': value, 'p99_ns': value,
                                             'p99_9_ns': value}}
                    for _ in range(10) for arm in ('direct', 'gateway')
                ]
                (directory / f'gateway-run{run:02d}.json').write_text(
                    json.dumps({'trials': trials}))
                (root / f'redis-aa-{run}.json').write_text(json.dumps({
                    'rows': [{'operation': 'set', 'implementation': 'io',
                              'summary': {'p50_ns': value, 'p99_ns': value,
                                          'p99_9_ns': value, 'operations_per_second': value}}]}))
            script = str(Path(__file__).with_name('t9-noise-check.py'))
            blocked = subprocess.run([sys.executable, script, str(root)], capture_output=True)
            self.assertEqual(blocked.returncode, 1)
            allowed = subprocess.run(
                [sys.executable, script, str(root), '--allow-noisy'], capture_output=True)
            self.assertEqual(allowed.returncode, 0)
            self.assertTrue(json.loads((root / 'aa-noise-summary.json').read_text())['explicit_override'])

    def test_pilot_cost_is_labeled_as_partial_extrapolation(self):
        result = pilot.estimate(360, '0.1547', '100', '12')
        self.assertEqual(result['pilot_measured_calls_both_repetitions_and_paths'], 240_000)
        self.assertEqual(result['full_measured_calls_both_repetitions_and_paths'], 12_000_000)
        self.assertEqual(result['full_gateway_aa_extrapolated_hours'], 5)
        self.assertEqual(result['full_gateway_aa_extrapolated_compute_usd'], 0.7735)
        self.assertEqual(result['user_supplied_compute_usd_per_hour'], '0.1547')
        self.assertEqual(result['max_hours_compute_cost_usd'], 1.8564)
        self.assertFalse(result['exceeds_ten_percent_of_credit_balance'])
        self.assertIn('unknown', result['full_t9_total_duration'])

    def test_pilot_rejects_missing_or_invalid_price(self):
        for value in ('', '0', '-0.1', 'NaN'):
            with self.assertRaises(ValueError):
                pilot.estimate(360, value, '100', '12')

    def test_pilot_warns_above_ten_percent_of_balance(self):
        result = pilot.estimate(360, '0.1547', '10', '12')
        self.assertTrue(result['exceeds_ten_percent_of_credit_balance'])
        self.assertIn('exceeds 10%', result['credit_warning'])

    def test_pilot_cli_records_operator_price_balance_and_limit(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / 'platform.json').write_text(json.dumps({'hourly_price_usd': '0.1547'}))
            for run in (1, 2):
                directory = root / f'gateway-aa-{run}'
                directory.mkdir()
                (directory / f'gateway-run{run:02d}.json').write_text(
                    json.dumps({'trials': [{}] * 6}))
            command = [sys.executable, str(Path(__file__).with_name('t9-pilot-estimate.py')),
                       str(root), '360', '--hourly-price', '0.1547',
                       '--credit-balance', '10', '--max-hours', '12']
            completed = subprocess.run(command, text=True, capture_output=True)
            self.assertEqual(completed.returncode, 0, completed.stderr)
            self.assertIn('WARNING:', completed.stdout)
            artifact = json.loads((root / 'pilot-estimate.json').read_text())
            self.assertEqual(artifact['user_reported_credit_balance_usd'], '10')
            self.assertEqual(artifact['max_hours_compute_cost_usd'], 1.8564)

    def test_strace_total_and_perf_counter(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            sc = root / 'strace.txt'
            pc = root / 'perf.txt'
            sc.write_text('100.00 0.007627 13 568 12 total\n')
            pc.write_text('     1,234      context-switches\n')
            self.assertEqual(profile.strace_calls(sc), 568)
            self.assertEqual(profile.perf_switches(pc), 1234)

    def test_missing_perf_counter_fails(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / 'perf.txt'
            path.write_text('<not counted> context-switches\n')
            with self.assertRaises(ValueError):
                profile.perf_switches(path)

    def test_profile_summary_marks_unavailable_perf_without_zero(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / 'platform.json').write_text('{}')
            for driver in ('io', 'epoll'):
                (root / f'profile-strace-{driver}.json').write_text(json.dumps({
                    'arms': [{'summary': {'samples': 10000}}],
                    'warmup_per_connection': 100, 'connections': 1}))
                (root / f'strace-{driver}.txt').write_text('100.00 0.007627 13 568 12 total\n')
            profile.main(root)
            rows = json.loads((root / 'profile-summary.json').read_text())['rows']
            self.assertEqual([row['perf_status'] for row in rows], ['unavailable'] * 2)
            self.assertTrue(all(row['context_switch_count_including_startup'] is None for row in rows))


if __name__ == '__main__':
    unittest.main()
