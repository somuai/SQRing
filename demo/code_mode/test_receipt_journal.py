import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import tempfile
import time
import unittest

from receipt_journal import ReceiptJournal
from session import FixtureSession

HERE = Path(__file__).resolve().parent


class ReceiptJournalTest(unittest.TestCase):
    def test_restart_classifies_killed_writer_once(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "receipts.sqlite3"
            source = """
import sys
import time
from pathlib import Path
from receipt_journal import ReceiptJournal
with ReceiptJournal(Path(sys.argv[1])) as journal:
    journal.finish(journal.begin('search_decks'), 'success')
    journal.begin('read_deck')
    print('ready', flush=True)
    time.sleep(15)
"""
            with subprocess.Popen([sys.executable, "-B", "-c", source, str(path)],
                                  cwd=HERE, stdout=subprocess.PIPE) as writer:
                try:
                    ready, _, _ = select.select([writer.stdout], [], [], 5)
                    self.assertTrue(ready, "writer failed to commit its intent")
                    self.assertEqual(writer.stdout.readline(), b"ready\n")
                    with self.assertRaises(BlockingIOError):
                        with ReceiptJournal(path):
                            self.fail("live writer must exclude recovery")
                finally:
                    writer.kill()
                    writer.wait(timeout=5)
            expected = [(1, "search_decks", "success"), (2, "read_deck", "restart_unknown")]
            for _ in range(2):
                with ReceiptJournal(path) as journal:
                    self.assertEqual(journal.rows(), expected)
                    with self.assertRaises(ValueError):
                        journal.finish(2, "success")

    def test_cap_refuses_call_before_transport(self):
        command = [sys.executable, str(HERE / "deck_fixture.py")]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            with ReceiptJournal(root / "receipts.sqlite3", max_rows=1) as journal:
                with FixtureSession(command, root / "fixture.log", journal=journal) as session:
                    session.call("search_decks", {"query": "Release"})
                    next_id = session.next_id
                    with self.assertRaisesRegex(ValueError, "receipt cap"):
                        session.call("read_deck", {"id": "d1"})
                    self.assertEqual(session.next_id, next_id)
                self.assertEqual(journal.rows(), [(1, "search_decks", "success")])

    @unittest.skipUnless(os.environ.get("SQRING_FIXTURE_GATEWAY"), "real gateway not supplied")
    def test_real_gateway_broker_loss_after_upstream_acceptance(self):
        # Only these local fixture processes are in scope. Kill the broker after
        # the fixture has observed dispatch, then reap the gateway group separately.
        source = """
import os
from pathlib import Path
import sys
from driver_attestation import attest_linux_driver
from receipt_journal import ReceiptJournal
from session import FixtureSession
from workflow import client, HERE
root = Path(sys.argv[1])
upstream = [sys.executable, str(HERE / 'fault_gate.py'), '--upstream',
            '--marker', str(root / 'accepted')]
command = client.arm_command('gateway', 'none', upstream, sys.argv[2], 0, 0)
with ReceiptJournal(root / 'receipts.sqlite3') as journal:
    with FixtureSession(command, root / 'gateway.log', timeout=15, journal=journal) as session:
        attest_linux_driver(session.child.pid, os.environ.get('SQRING_FIXTURE_EXPECT_LINUX_DRIVER'))
        print(session.child.pid, flush=True)
        session.call('search_decks', {'query': 'Release'})
"""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            command = [sys.executable, "-B", "-c", source, tmp,
                       os.environ["SQRING_FIXTURE_GATEWAY"]]
            with subprocess.Popen(command, cwd=HERE, stdout=subprocess.PIPE) as writer:
                group = None
                try:
                    ready, _, _ = select.select([writer.stdout], [], [], 5)
                    self.assertTrue(ready, "gateway did not initialize")
                    group = int(writer.stdout.readline())
                    self.assertGreater(group, 1)
                    self.assertEqual(os.getpgid(group), group)
                    deadline = time.monotonic() + 5
                    marker = root / "accepted"
                    while not marker.exists() or not marker.stat().st_size:
                        self.assertLess(time.monotonic(), deadline, "no upstream acceptance")
                        self.assertIsNone(writer.poll())
                        time.sleep(0.01)
                    writer.kill()
                    self.assertEqual(writer.wait(timeout=5), -signal.SIGKILL)
                finally:
                    if writer.poll() is None:
                        writer.kill()
                        writer.wait(timeout=5)
                    if group is not None:
                        try:
                            os.killpg(group, signal.SIGKILL)
                        except ProcessLookupError:
                            pass
            with ReceiptJournal(root / "receipts.sqlite3") as journal:
                self.assertEqual(journal.rows(), [(1, "search_decks", "restart_unknown")])
            self.assertEqual(marker.read_text().splitlines(), ["search_decks"])
