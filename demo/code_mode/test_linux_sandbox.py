from contextlib import ExitStack
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import patch

import linux_sandbox


class LinuxSandboxTest(unittest.TestCase):
    def test_relocated_runtime_exports_only_its_read_only_library_directory(self):
        with ExitStack() as stack:
            stack.enter_context(patch.object(linux_sandbox.sys, "platform", "linux"))
            stack.enter_context(patch.object(linux_sandbox.os, "geteuid", return_value=1000))
            stack.enter_context(patch.object(linux_sandbox.shutil, "which", return_value="/usr/bin/bwrap"))
            stack.enter_context(patch.object(linux_sandbox.sys, "base_prefix", "/opt/sqring-python-fixture"))
            stack.enter_context(patch.object(linux_sandbox.sys, "executable", "/opt/sqring-python-fixture/bin/python3.11"))
            stack.enter_context(patch.dict(linux_sandbox.os.environ, {"LD_LIBRARY_PATH": "/host-private"}))
            command, executable = linux_sandbox.prefix()
        self.assertEqual(executable, "/runtime/bin/python3.11")
        offset = command.index("--clearenv")
        self.assertEqual(command[offset + 1:offset + 4], ["--setenv", "LD_LIBRARY_PATH", "/runtime/lib"])
        self.assertNotIn("/host-private", command)

    def test_probe_reports_unclassified_child_exit_without_requesting_policy_fallback(self):
        code = """
import runpy
import linux_sandbox
linux_sandbox.prefix = lambda: (
    ['/bin/sh', '-c', 'printf "fixture interpreter launch error\\\\n" >&2; exit 127'],
    '/runtime/bin/python3.11',
)
runpy.run_module('sandbox_probe', run_name='__main__')
"""
        result = subprocess.run([sys.executable, "-B", "-c", code],
                                cwd=Path(__file__).resolve().parent, text=True,
                                capture_output=True, timeout=5)
        self.assertEqual((result.returncode, result.stdout), (1, ""))
        self.assertIn("exit 127: fixture interpreter launch error", result.stderr)
        self.assertNotIn("Traceback", result.stderr)

    def test_requested_isolation_refuses_other_platforms(self):
        with patch.object(linux_sandbox.sys, "platform", "darwin"):
            with self.assertRaisesRegex(ValueError, "requires Linux"):
                linux_sandbox.prefix()

    def test_missing_launcher_does_not_route_to_local_worker(self):
        with ExitStack() as stack:
            stack.enter_context(patch.object(linux_sandbox.sys, "platform", "linux"))
            stack.enter_context(patch.object(linux_sandbox.os, "geteuid", return_value=1000))
            stack.enter_context(patch.object(linux_sandbox.shutil, "which", return_value=None))
            with self.assertRaisesRegex(ValueError, "no unsandboxed fallback"):
                linux_sandbox.prefix()
