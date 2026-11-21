"""Durable, bounded fixture metadata; exclusively owned until close."""
from contextlib import ExitStack
import fcntl
import sqlite3


class ReceiptJournal:
    def __init__(self, path, *, max_rows=1024):
        if type(max_rows) is not int or not 1 <= max_rows <= 100000:
            raise ValueError("invalid receipt cap")
        self.path = path
        self.max_rows = max_rows
        self.resources = None

    def __enter__(self):
        if self.resources is not None:
            raise RuntimeError("journal is already open")
        with ExitStack() as stack:
            lock = stack.enter_context(open(str(self.path) + ".lock", "ab"))
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            self.db = sqlite3.connect(self.path, timeout=0)
            stack.callback(self.db.close)
            self.db.execute("PRAGMA synchronous=FULL")
            with self.db:
                self.db.execute("""
                    CREATE TABLE IF NOT EXISTS receipts (
                        id INTEGER PRIMARY KEY,
                        tool TEXT NOT NULL CHECK(tool IN ('search_decks', 'read_deck')),
                        status TEXT NOT NULL CHECK(status IN (
                          'pending', 'success', 'cancelled_unknown', 'timeout_unknown',
                          'failure_unknown', 'restart_unknown'))
                    )
                """)
                self.db.execute("UPDATE receipts SET status='restart_unknown' WHERE status='pending'")
            self.resources = stack.pop_all()
        return self

    def __exit__(self, *_):
        self.resources.close()
        self.resources = None

    def begin(self, tool):
        with self.db:
            if self.db.execute("SELECT COUNT(*) FROM receipts").fetchone()[0] >= self.max_rows:
                raise ValueError("fixture receipt cap")
            return self.db.execute(
                "INSERT INTO receipts(tool,status) VALUES (?,'pending')", (tool,)
            ).lastrowid

    def finish(self, receipt, status):
        if status not in ("success", "cancelled_unknown", "timeout_unknown", "failure_unknown"):
            raise ValueError("invalid terminal disposition")
        with self.db:
            result = self.db.execute(
                "UPDATE receipts SET status=? WHERE id=? AND status='pending'", (status, receipt)
            )
            if result.rowcount != 1:
                raise ValueError("receipt not pending")

    def rows(self):
        return self.db.execute("SELECT id, tool, status FROM receipts ORDER BY id").fetchall()
