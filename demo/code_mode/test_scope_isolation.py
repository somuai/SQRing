import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import unittest


@unittest.skipUnless(os.environ.get("SQRING_FIXTURE_GATEWAY") and importlib.util.find_spec("quickjs"),
                     "requires the built fixture gateway and QuickJS")
class ScopeIsolationTest(unittest.TestCase):
    def test_concurrent_scopes_have_independent_results_and_audits(self):
        script = Path(__file__).with_name("scope_isolation.py")
        result = subprocess.run([sys.executable, "-B", str(script), "--gateway",
                                 os.environ["SQRING_FIXTURE_GATEWAY"], "--pairs", "1"],
                                capture_output=True, text=True, timeout=20)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout), {
            "attested_driver": None, "namespace": False, "pairs": 1,
            "scoped_reads": 4, "foreign_reads_denied": 2, "verified_audit_events": 10,
        })
