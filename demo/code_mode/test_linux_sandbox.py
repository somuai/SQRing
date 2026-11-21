from contextlib import ExitStack
import unittest
from unittest.mock import patch

import linux_sandbox


class LinuxSandboxTest(unittest.TestCase):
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
