import hashlib
from pathlib import Path
import stat
import tempfile
import unittest

from program_evidence import load_source, new_store, save_source


class ProgramEvidenceTest(unittest.TestCase):
    def test_round_trip_retains_exact_utf8_and_permissions(self):
        with tempfile.TemporaryDirectory() as root:
            store = new_store(root)
            source = "() => 'π'\n"
            sha, length = save_source(store, source)
            self.assertEqual(sha, hashlib.sha256(source.encode()).hexdigest())
            self.assertEqual(length, len(source.encode()))
            self.assertEqual(load_source(store, sha, length), source)
            self.assertEqual(save_source(store, source), (sha, length))
            self.assertEqual(stat.S_IMODE(store.stat().st_mode), 0o700)
            self.assertEqual(stat.S_IMODE((store / (sha + ".js")).stat().st_mode), 0o600)

    def test_tamper_symlink_and_oversize_fail(self):
        with tempfile.TemporaryDirectory() as root:
            store = new_store(root)
            sha, length = save_source(store, "() => 0")
            path = store / (sha + ".js")
            path.write_text("() => 1")
            with self.assertRaises(ValueError):
                load_source(store, sha, length)
            path.unlink()
            path.symlink_to(Path(root) / "not-in-store")
            with self.assertRaises(OSError):
                load_source(store, sha, length)
            with self.assertRaises(ValueError):
                save_source(store, "a" * 8193)
