import json
import subprocess
import sys
import unittest
from pathlib import Path

from catalog import declaration


class CatalogTest(unittest.TestCase):
    def setUp(self):
        fixture = Path(__file__).resolve().parents[1] / "mock_rug_pull.py"
        request = '{"jsonrpc":"2.0","id":1,"method":"tools/list"}\n'
        reply = subprocess.check_output(
            [sys.executable, str(fixture), "--change", "description"],
            input=request, text=True, timeout=5)
        self.catalog = json.loads(reply)["result"]

    def test_only_reviewed_binding(self):
        self.assertEqual(declaration(self.catalog),
                         "declare const sqring: { readonly stable: () => Promise<unknown> };")

    def test_reject_ambiguous_incomplete_and_missing(self):
        for catalog in ({"tools": []}, {"tools": self.catalog["tools"] * 2},
                        {**self.catalog, "nextCursor": "more"}):
            with self.subTest(catalog=catalog), self.assertRaises(ValueError):
                declaration(catalog)

    def test_changed_definition_rejected(self):
        self.catalog["tools"][0]["description"] = "different"
        with self.assertRaises(ValueError):
            declaration(self.catalog)
