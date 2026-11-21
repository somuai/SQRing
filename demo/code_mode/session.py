"""Bounded POSIX stdio transport for synthetic Code Mode sessions."""
from contextlib import contextmanager
import json
import math
import os
import selectors
import signal
import subprocess
import threading
import time

from workflow import check_catalog


class Cancelled(RuntimeError):
    pass


class Overloaded(RuntimeError):
    pass


class Admission:
    def __init__(self, limit):
        if type(limit) is not int or limit <= 0:
            raise ValueError("admission limit must be a positive integer")
        self.slots = threading.BoundedSemaphore(limit)

    @contextmanager
    def lease(self):
        if not self.slots.acquire(blocking=False):
            raise Overloaded("no fixture session slot available")
        try:
            yield
        finally:
            self.slots.release()


class FixtureSession:
    OUT_LIMIT = 128 * 1024
    AUDIT_LIMIT = 256 * 1024
    FIELDS = {"search_decks": "query", "read_deck": "id"}
    MAX_CALLS = 4
    validate_catalog = staticmethod(check_catalog)

    def __init__(self, command, log, *, timeout=5.0, cancel=None, cooperative=False, journal=None):
        if not math.isfinite(timeout) or timeout <= 0:
            raise ValueError("deadline must be finite and positive")
        self.command = command
        self.log = log
        self.timeout = timeout
        self.cancel = cancel
        self.cooperative = cooperative
        self.journal = journal
        self.child = None
        self.selector = None
        self.deadline = None
        self.audit = None
        self.out = bytearray()
        self.out_bytes = 0
        self.audit_bytes = 0
        self.next_id = 1
        self.terminal = []
        self.ready = False

    def remaining(self):
        if self.cancel is not None and self.cancel.is_set():
            raise Cancelled("fixture session cancelled")
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("fixture session deadline exceeded")
        return remaining

    def __enter__(self):
        if self.deadline is not None:
            raise RuntimeError("fixture session is single-use")
        self.deadline = time.monotonic() + self.timeout
        try:
            self.remaining()
            self.audit = open(self.log, "xb")
            self.child = subprocess.Popen(self.command, start_new_session=True, bufsize=0,
                                          stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                          stderr=subprocess.PIPE)
            self.selector = selectors.DefaultSelector()
            for pipe in (self.child.stdin, self.child.stdout, self.child.stderr):
                os.set_blocking(pipe.fileno(), False)
            self.selector.register(self.child.stdout, selectors.EVENT_READ, "out")
            self.selector.register(self.child.stderr, selectors.EVENT_READ, "audit")
            result = self._exchange("initialize", {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "sqring-bounded-fixture", "version": "1"}})
            if result["protocolVersion"] != "2025-06-18":
                raise ValueError("fixture protocol negotiation mismatch")
            self._write({"jsonrpc": "2.0", "method": "notifications/initialized"})
            self.validate_catalog(self._exchange("tools/list", {}))
            self.ready = True
            return self
        except BaseException:
            self.__exit__(None, None, None)
            raise

    def _capture(self, chunk):
        available = self.AUDIT_LIMIT - self.audit_bytes
        self.audit.write(chunk[:available])
        self.audit_bytes += min(len(chunk), available)
        return len(chunk) <= available

    def _poll(self):
        for key, _ in self.selector.select(min(0.025, self.remaining())):
            if key.data == "in":
                yield True
                continue
            try:
                chunk = os.read(key.fd, 4096)
            except BlockingIOError:
                continue
            if not chunk:
                self.selector.unregister(key.fileobj)
                if key.data == "out":
                    raise RuntimeError("fixture stdout closed")
            elif key.data == "audit":
                if not self._capture(chunk):
                    raise ValueError("fixture diagnostics limit")
            else:
                self.out_bytes += len(chunk)
                if self.out_bytes > self.OUT_LIMIT:
                    raise ValueError("fixture response limit")
                self.out.extend(chunk)

    def _write(self, obj):
        wire = memoryview(json.dumps(obj, allow_nan=False).encode() + b"\n")
        if len(wire) > 4096:
            raise ValueError("fixture request limit")
        self.selector.register(self.child.stdin, selectors.EVENT_WRITE, "in")
        try:
            while wire:
                for writable in self._poll():
                    if writable:
                        self.remaining()
                        try:
                            wire = wire[os.write(self.child.stdin.fileno(), wire):]
                        except BlockingIOError:
                            pass
        finally:
            self.selector.unregister(self.child.stdin)

    def _exchange(self, method, params):
        seq = self.next_id
        self.next_id += 1
        self._write({"jsonrpc": "2.0", "id": seq, "method": method, "params": params})
        while True:
            self.remaining()
            while b"\n" in self.out:
                line, _, rest = self.out.partition(b"\n")
                self.out = rest
                reply = json.loads(line)
                if not isinstance(reply, dict) or reply.get("jsonrpc") != "2.0":
                    raise ValueError("invalid fixture JSON-RPC frame")
                if "id" not in reply and "method" in reply:
                    continue
                if type(reply.get("id")) is not int or reply["id"] != seq:
                    raise ValueError("uncorrelated fixture response")
                if "error" in reply or not isinstance(reply.get("result"), dict):
                    raise ValueError("fixture RPC unsuccessful")
                return reply["result"]
            for _ in self._poll():
                pass

    def call(self, name, args):
        if not self.ready:
            raise RuntimeError("fixture session not ready")
        self.remaining()
        field = self.FIELDS.get(name)
        if (field is None or not isinstance(args, dict) or set(args) != {field}
                or not isinstance(args[field], str) or len(args[field]) > 128
                or len(self.terminal) >= self.MAX_CALLS):
            raise ValueError("outside fixture capability or call budget")
        status = "failure_unknown"
        receipt = self.journal.begin(name) if self.journal is not None else None
        try:
            result = self._exchange("tools/call", {"name": name, "arguments": args})
            if result.get("isError"):
                raise ValueError("fixture tool error")
            payload = json.loads(result["content"][0]["text"])
            status = "success"
            return payload
        except Cancelled:
            status = "cancelled_unknown"
            raise
        except TimeoutError:
            status = "timeout_unknown"
            raise
        finally:
            self.terminal.append({"tool": name, "status": status})
            try:
                if receipt is not None:
                    self.journal.finish(receipt, status)
            except BaseException:
                self.__exit__(None, None, None)
                raise
            finally:
                if status != "success":
                    self.__exit__(None, None, None)

    def __exit__(self, exc_type, exc, tb):
        self.ready = False
        if self.selector is not None:
            self.selector.close()
            self.selector = None
        if self.child is not None and self.child.returncode is None:
            acknowledged = False
            if self.cooperative and self.terminal and self.terminal[-1]["status"] in {
                    "cancelled_unknown", "timeout_unknown"}:
                acknowledged = self._request_cooperative_stop()
            # Kill before reaping the group leader, so the group identity is
            # still owned. No cleanup signal is ever sent to our own group.
            try:
                os.killpg(self.child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            except PermissionError:
                # Darwin can return EPERM for an already-exited group.
                # Never suppress it for an unacknowledged or nonclean exit.
                if not acknowledged or self.child.wait(timeout=0.1) != 0:
                    raise
            self.child.wait(timeout=2)
        if self.child is not None and not self.child.stderr.closed:
            while True:
                try:
                    chunk = os.read(self.child.stderr.fileno(), 4096)
                except BlockingIOError:
                    break
                if not chunk or not self._capture(chunk):
                    break
            for pipe in (self.child.stdin, self.child.stdout, self.child.stderr):
                pipe.close()
        if self.audit is not None and not self.audit.closed:
            self.audit.close()

    def _request_cooperative_stop(self):
        # Signal only the gateway. Do not reap the leader until group cleanup.
        try:
            os.kill(self.child.pid, signal.SIGTERM)
        except ProcessLookupError:
            return False
        deadline = time.monotonic() + 0.5
        captured = bytearray()
        with selectors.DefaultSelector() as drain:
            drain.register(self.child.stderr, selectors.EVENT_READ)
            while time.monotonic() < deadline:
                if not drain.select(max(0, deadline - time.monotonic())):
                    break
                try:
                    chunk = os.read(self.child.stderr.fileno(), 4096)
                except BlockingIOError:
                    continue
                if not chunk or not self._capture(chunk):
                    break
                captured.extend(chunk)
        return b"SQRing cooperative gateway shutdown complete" in captured.splitlines()
