import hashlib
import json
from pathlib import Path
import tempfile
import unittest

import registration
from evaluation_fixtures import digest
from test_registration import config


class RegisteredRecordingTest(unittest.TestCase):
    def test_complete_and_interrupted_receipts_are_distinct(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            cfg = config()
            setup = {}
            for name in ("gateway", "runner", "host_manifest"):
                setup[name] = root / name
                setup[name].write_bytes(b"stub only")
                cfg["setup"][name + "_sha256"] = hashlib.sha256(b"stub only").hexdigest()
            frozen = registration.build(cfg)
            sha = digest(frozen)
            path = root / "trial.jsonl"
            count = 0

            def observe(unit, arm, deadline_ns):
                nonlocal count
                count += 1
                latest = json.loads(path.read_bytes().splitlines()[-1])
                self.assertEqual((latest["type"], latest["case_id"], latest["arm"]),
                                 ("start", unit, arm))
                self.assertEqual(deadline_ns, 5)
                return {"case_id": unit, "route": registration.ROUTES[arm], "answer": None,
                        "page_attempts": [], "gateway_audit": None, "status": "timeout",
                        "input_tokens": None, "output_tokens": None, "cost_microusd": None,
                        "elapsed_ns": 5}

            def interrupted(unit, arm, deadline_ns):
                row = observe(unit, arm, deadline_ns)
                if count == 2:
                    raise KeyboardInterrupt
                return row

            with self.assertRaises(KeyboardInterrupt):
                registration.record_registered(frozen, sha, path, interrupted, **setup)
            with path.open("rb") as receipt, self.assertRaisesRegex(ValueError, "incomplete"):
                registration.score_receipt(frozen, sha, receipt)
            with self.assertRaises(FileExistsError):
                registration.record_registered(frozen, sha, path, observe, **setup)
            self.assertEqual(count, 2)
            path = root / "complete.jsonl"
            registration.record_registered(frozen, sha, path, observe, **setup)
            with path.open("rb") as receipt:
                report = registration.score_receipt(frozen, sha, receipt)
            self.assertEqual(report["single"]["arms"]["B"]["terminal_status"], {"timeout": 4})
            self.assertEqual(count, 130)
