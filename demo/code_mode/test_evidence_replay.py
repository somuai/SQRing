from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


HERE = Path(__file__).resolve().parent
BENCHMARKS = HERE.parents[1] / "docs" / "benchmarks"
INVENTORY = "code-mode-action-tuning.sha256"


class EvidenceReplayTest(unittest.TestCase):
    def test_complete_replay_rejects_omitted_authored_inventory_entry(self):
        from hashlib import sha256

        inventory = BENCHMARKS / INVENTORY
        with tempfile.TemporaryDirectory() as directory:
            authored = Path(directory) / "authored.sha256"
            raw = ("1" * 64 + "  authored.jsonl\n").encode()
            authored.write_bytes(raw)
            result = subprocess.run([sys.executable, "-B", str(HERE / "evidence_replay.py"),
                                     str(inventory), "--inventory-sha256", sha256(inventory.read_bytes()).hexdigest(),
                                     "--authored-inventory", str(authored), sha256(raw).hexdigest()],
                                    capture_output=True, text=True, timeout=5)
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stdout, "")
        self.assertIn("authored receipt set does not match the pinned inventory", result.stderr)

    def test_pinned_inventory_rejects_an_omitted_valid_receipt(self):
        expected = "76239659523d732b78f7ce46ed8862e1f7e983e6d2adf084e1bbcb6d6ef14625"
        command = [sys.executable, "-B", str(HERE / "evidence_replay.py"),
                   "--inventory-sha256", expected]
        with tempfile.TemporaryDirectory() as directory:
            dest = Path(directory)
            inventory = BENCHMARKS / INVENTORY
            lines = inventory.read_bytes().splitlines(keepends=True)
            for line in lines:
                name = line.decode().split()[1]
                shutil.copyfile(BENCHMARKS / name, dest / name)
            copy = dest / INVENTORY
            shutil.copyfile(inventory, copy)
            full = subprocess.run(command + [str(copy)], capture_output=True, text=True, timeout=5)
            self.assertEqual(full.returncode, 0, full.stderr)
            copy.write_bytes(b"".join(lines[:-1]))
            partial = subprocess.run(command + [str(copy)], capture_output=True, text=True, timeout=5)
            self.assertNotEqual(partial.returncode, 0)
            self.assertEqual(partial.stdout, "")
            self.assertIn("inventory checksum mismatch", partial.stderr)

    def test_tuning_table_and_tamper_rejection(self):
        command = [sys.executable, "-B", str(HERE / "evidence_replay.py")]
        result = subprocess.run(command + [str(BENCHMARKS / INVENTORY)],
                                capture_output=True, text=True, check=True)
        self.assertIn("Tuning only", result.stdout)
        self.assertIn("| staged | qwen2.5:3b-instruct | 20/32 | 2 | 10 | 0 | fail |", result.stdout)
        with tempfile.TemporaryDirectory() as directory:
            dest = Path(directory)
            shutil.copyfile(BENCHMARKS / INVENTORY, dest / INVENTORY)
            receipts = []
            for line in (dest / INVENTORY).read_text().splitlines():
                name = line.split()[1]
                receipts.append(Path(shutil.copyfile(BENCHMARKS / name, dest / name)))
            with receipts[-1].open("ab") as handle:
                handle.write(b"\n")
            rejected = subprocess.run(command + [str(dest / INVENTORY)],
                                      capture_output=True, text=True, check=False)
            self.assertNotEqual(rejected.returncode, 0)
            self.assertIn("checksum mismatch", rejected.stderr)
            self.assertEqual(rejected.stdout, "")

    def test_private_receipt_cannot_be_republished_with_a_different_name(self):
        inventory = BENCHMARKS / INVENTORY
        expected, name = inventory.read_text().splitlines()[0].split()
        with tempfile.TemporaryDirectory() as directory:
            alias = Path(shutil.copyfile(BENCHMARKS / name, Path(directory) / "copy.jsonl"))
            result = subprocess.run([sys.executable, "-B", str(HERE / "evidence_replay.py"),
                                     str(inventory), "--authored-receipt", expected, str(alias), directory],
                                    capture_output=True, text=True, timeout=5)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertIn("repeated receipt", result.stderr)
