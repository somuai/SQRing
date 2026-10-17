"""Regression checks for the hand-maintained live Codex demo profiles."""

import tomllib
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parent


class CodexProfileTests(unittest.TestCase):
    def test_after_profile_scopes_tool_approval_to_everything_server(self):
        config = tomllib.loads((ROOT / "codex-config-after.toml").read_text())

        self.assertNotIn("default_tools_approval_mode", config)
        self.assertEqual(
            config["mcp_servers"]["everything"]["default_tools_approval_mode"],
            "approve",
        )
        self.assertEqual(
            config["mcp_servers"]["everything"]["command"],
            "/Users/soumyajitghosh/Downloads/SQRing/target/debug/iouring-mcp-redis",
        )

    def test_before_profile_stays_direct(self):
        config = tomllib.loads((ROOT / "codex-config-before.toml").read_text())

        self.assertIn("server-everything", config["mcp_servers"]["everything"]["args"][0])
        self.assertNotIn("--gateway-upstream-stdio", config["mcp_servers"]["everything"]["args"])


if __name__ == "__main__":
    unittest.main()
