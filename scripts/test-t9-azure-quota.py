#!/usr/bin/env python3
"""Saved-response tests for the Azure quota parser; no Azure calls."""

import importlib.util
import json
from pathlib import Path
import unittest


HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location("t9_azure_quota", HERE / "t9-azure-quota.py")
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)
SAMPLE = json.loads((HERE / "fixtures/t9-azure-quota-sample.json").read_text())


class QuotaParserTest(unittest.TestCase):
    def test_string_numbers_compute_headroom(self):
        result = MODULE.parse_usage("uaenorth", SAMPLE["valid"])
        self.assertEqual(result[MODULE.TOTAL][3], 4)
        self.assertEqual(result["Dpsv6"][3], 4)
        self.assertEqual(result["Dpsv6"][1:3], ("4", "0"))

    def test_missing_value_fails_with_raw_value(self):
        with self.assertRaisesRegex(ValueError, "currentValue raw='<missing>'"):
            MODULE.parse_usage("uaenorth", SAMPLE["missing"])

    def test_non_numeric_value_fails_with_raw_value(self):
        rows = [dict(row) for row in SAMPLE["valid"]]
        rows[1]["limit"] = "unknown"
        with self.assertRaisesRegex(ValueError, "limit raw='unknown'"):
            MODULE.parse_usage("uaenorth", rows)


if __name__ == "__main__":
    unittest.main()
