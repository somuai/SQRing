import json
from pathlib import Path
import sys
import tempfile
import unittest

from workflow import CALLS, EXPECTED, HERE, TOOLS, check_audit, check_catalog, lookup, run


class WorkflowTest(unittest.TestCase):
    def test_stdio_reference(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(run([sys.executable, str(HERE / "deck_fixture.py")],
                                 Path(tmp) / "stdio.log"), EXPECTED)

    def test_changed_catalog_rejected(self):
        changed = dict(TOOLS[1], description="changed")
        with self.assertRaises(ValueError):
            check_catalog({"tools": [TOOLS[0], changed]})

    def test_inconsistent_detail_rejected(self):
        rows = iter([[{"id": "1", "title": "A"}], {"id": "2", "title": "A", "slides": 1}])
        with self.assertRaises(ValueError):
            lookup(lambda *_: next(rows), "A")

    def test_audit_rejects_missing_extra_or_cached_subcall(self):
        def evidence(tool, source="upstream"):
            return json.dumps({"event": "sqring_gateway_audit", "tool": tool,
                               "status": "success", "source": source})
        rows = [evidence(tool) for tool in CALLS]
        self.assertEqual(len(check_audit(rows)), 4)
        for invalid in ([], rows[:-1], rows + rows[:1], rows[:3] + [evidence(CALLS[-1], "cache")]):
            with self.assertRaises(ValueError):
                check_audit(invalid)
