#!/usr/bin/env python3
"""Small fail-closed checks for final-video evidence provenance."""

import importlib.util
from pathlib import Path
import unittest


PATH = Path(__file__).with_name("export-video-data.py")
SPEC = importlib.util.spec_from_file_location("export_video_data", PATH)
assert SPEC is not None and SPEC.loader is not None
module = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(module)


class ProvenanceTests(unittest.TestCase):
    def test_clean_sources_and_ledger_are_accepted(self) -> None:
        module.require_committed_sources([{"path": "raw.json", "clean": True}], False)

    def test_uncommitted_source_or_ledger_is_rejected(self) -> None:
        with self.assertRaisesRegex(ValueError, "raw.json"):
            module.require_committed_sources([{"path": "raw.json", "clean": False}], False)
        with self.assertRaisesRegex(ValueError, "claims-ledger.md"):
            module.require_committed_sources([{"path": "raw.json", "clean": True}], True)


if __name__ == "__main__":
    unittest.main()
