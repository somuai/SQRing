from pathlib import Path
import subprocess
import sys
import unittest

from driver_attestation import assert_driver_descriptors


class DriverAttestationTest(unittest.TestCase):
    @unittest.skipIf(sys.platform.startswith("linux"), "requires a non-Linux host")
    def test_isolated_driver_qualification_refuses_non_linux_before_startup(self):
        runner = Path(__file__).with_name("isolated.py")
        result = subprocess.run([sys.executable, "-B", str(runner), "--gateway", "/nonexistent",
                                 "--expect-linux-driver", "forced-legacy"],
                                capture_output=True, text=True, timeout=5)
        self.assertEqual(result.returncode, 2)
        self.assertIn("Linux driver qualification cannot run on this host", result.stderr)
        self.assertEqual(result.stdout, "")

    def test_accepts_evidence_of_selected_driver(self):
        assert_driver_descriptors(["anon_inode:[io_uring]"], "restricted-uring")
        assert_driver_descriptors(["anon_inode:[eventpoll]"], "forced-legacy")

    def test_empty_or_wrong_descriptor_set_is_not_evidence(self):
        for descriptors, expected in (
            ([], "forced-legacy"),
            (["anon_inode:[eventpoll]"], "restricted-uring"),
            (["anon_inode:[io_uring]", "anon_inode:[eventpoll]"], "forced-legacy"),
        ):
            with self.subTest(expected=expected), self.assertRaises(ValueError):
                assert_driver_descriptors(descriptors, expected)
