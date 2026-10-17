#!/usr/bin/env python3
"""Small local tests for fail-closed raw W2 summary handling."""
import importlib.util
import pathlib
import tempfile
import unittest


path = pathlib.Path(__file__).with_name('t9-w2-paired-summary.py')
spec = importlib.util.spec_from_file_location('t9_w2_paired_summary', path)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class W2RawTest(unittest.TestCase):
    def test_exact_nearest_rank_and_dispersion(self):
        with tempfile.TemporaryDirectory() as temp:
            csv = pathlib.Path(temp) / 'trial.csv'
            csv.write_text('request_index,duration_ns\n0,4\n1,1\n2,3\n3,2\n')
            result = module.raw_summary(csv, 4)
            self.assertEqual(result['p50_ns'], 2)
            self.assertEqual(result['p99_ns'], 4)
            self.assertEqual(module.dispersion([1, 2, 3, 4])['iqr'], 2)

    def test_missing_index_or_row_fails(self):
        with tempfile.TemporaryDirectory() as temp:
            csv = pathlib.Path(temp) / 'trial.csv'
            csv.write_text('request_index,duration_ns\n0,4\n2,3\n')
            with self.assertRaisesRegex(ValueError, 'Missing or duplicate'):
                module.raw_summary(csv, 2)
            csv.write_text('request_index,duration_ns\n0,4\n')
            with self.assertRaisesRegex(ValueError, 'Wrong sample count'):
                module.raw_summary(csv, 2)

    def test_bootstrap_is_deterministic(self):
        self.assertEqual(module.bootstrap_median([1, 2, 3, 4], 20261014),
                         module.bootstrap_median([1, 2, 3, 4], 20261014))


if __name__ == '__main__':
    unittest.main()
