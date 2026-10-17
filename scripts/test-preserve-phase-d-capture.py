#!/usr/bin/env python3
"""Focused privacy-redaction regression checks for Codex capture preservation."""

import runpy
from pathlib import Path
import unittest


SANITIZE = runpy.run_path(str(Path(__file__).with_name("preserve-phase-d-capture.py")))["sanitize"]


class CaptureRedactionTests(unittest.TestCase):
    def test_numeric_usage_survives_but_secrets_do_not(self):
        counts = {key: 0 for key in (
            "account_email", "bearer_token", "personal_path",
            "uuid_or_session_identifier", "sensitive_field",
        )}
        value = SANITIZE({
            "usage": {"input_tokens": 42, "output_tokens": 7},
            "api_token": "secret-value",
            "input_tokens": "not-a-count",
        }, counts)
        self.assertEqual(value["usage"], {"input_tokens": 42, "output_tokens": 7})
        self.assertEqual(value["api_token"], "[REDACTED]")
        self.assertEqual(value["input_tokens"], "[REDACTED]")


if __name__ == "__main__":
    unittest.main()
