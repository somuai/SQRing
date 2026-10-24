#!/usr/bin/env python3
"""Unit tests for preserving argv while switching W2 CPU-affinity launchers."""
import importlib.util
import unittest
from pathlib import Path

SOURCE = Path(__file__).with_name("t9-gateway-bench.py")
SPEC = importlib.util.spec_from_file_location("t9_gateway_bench", SOURCE)
BENCH = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BENCH)


class AffinityAdapterTests(unittest.TestCase):
    def setUp(self):
        self.upstream = ["node", "/fixture/server.js"]

    def test_linux_direct_command_keeps_taskset(self):
        self.assertEqual(BENCH.arm_command("direct", "taskset", self.upstream,
                                           "/bin/sqring", "2", "3"),
                         ["taskset", "-c", "3", "node", "/fixture/server.js"])

    def test_macos_direct_command_does_not_fake_affinity(self):
        self.assertEqual(BENCH.arm_command("direct", "none", self.upstream,
                                           "/bin/sqring", "unpinned", "unpinned"),
                         self.upstream)

    def test_linux_gateway_upstream_keeps_taskset_and_limits(self):
        command = BENCH.arm_command("gateway", "taskset", self.upstream,
                                    "/bin/sqring", "2", "3")
        self.assertEqual(command[:7], ["taskset", "-c", "2", "/bin/sqring",
                                       "--gateway-upstream-stdio", "taskset",
                                       "--gateway-upstream-arg"])
        self.assertIn("--gateway-max-records", command)
        self.assertIn("1000", command)

    def test_macos_gateway_uses_same_upstream_without_taskset(self):
        command = BENCH.arm_command("gateway", "none", self.upstream,
                                    "/bin/sqring", "unpinned", "unpinned")
        self.assertEqual(command[:4], ["/bin/sqring", "--gateway-upstream-stdio", "node",
                                       "--gateway-upstream-arg"])
        self.assertIn("/fixture/server.js", command)
        self.assertNotIn("taskset", command)


if __name__ == "__main__":
    unittest.main()
