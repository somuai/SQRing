"""Synthetic stdio cancellation gate; writes only metadata, not a benchmark."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import random
import sys
import tempfile
import threading
import time

from deck_fixture import handle
from driver_attestation import DRIVERS, attest_linux_driver, require_driver_environment
from receipt_journal import ReceiptJournal
from workflow import HERE, client


def upstream(marker):
    for line in sys.stdin:
        request = json.loads(line)
        if "id" not in request:
            continue
        if request["method"] == "tools/call" and marker:
            with marker.open("a") as out:
                print(request["params"]["name"], file=out)
            time.sleep(30)
        result = handle(request["method"], request.get("params", {}))
        print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}), flush=True)


def audits(path, *, interruptions_only=False):
    rows = []
    for line in path.read_text().splitlines():
        if not line.startswith("{"):
            continue
        row = json.loads(line)
        if row.get("event") == "sqring_gateway_audit":
            if interruptions_only and row.get("interrupted") is not True:
                continue
            rows.append((row["tool"], row["source"], row["status"]))
    return rows


def exercise(gateway, strategy, work, *, cooperative, driver=None):
    from session import Admission, Cancelled, FixtureSession, Overloaded

    admission = Admission(2)
    cancel = threading.Event()
    receipt = work / "accepted"

    def command(delayed):
        fixture = [sys.executable, str(HERE / "fault_gate.py"), "--upstream"]
        if delayed:
            fixture += ["--marker", str(receipt)]
        result = client.arm_command("gateway", "none", fixture, str(gateway), 0, 0)
        return result + (["--gateway-abort-on-signal"] if cooperative else [])

    def healthy(log, *, composed=False):
        with FixtureSession(command(False), log, timeout=4) as conn:
            attest_linux_driver(conn.child.pid, driver)
            tools = ["search_decks"]
            if composed:
                from isolated import broker, evaluate

                def guest(source, data):
                    return evaluate(source, data, remaining=conn.remaining,
                                    require_linux_sandbox=driver is not None)

                result = broker(conn.call, "Release", (HERE / "project_deck.js").read_text(),
                                guest=guest)
                expected = {"title": "Release", "slides": 12}
                tools += ["read_deck"]
            else:
                result = conn.call("search_decks", {"query": "Release"})
                expected = [{"id": "d1", "title": "Release"}, {"id": "d2", "title": "Release notes"}]
            if result != expected:
                raise AssertionError("healthy call returned wrong data")
        if audits(log) != [(tool, "upstream", "success") for tool in tools]:
            raise AssertionError("healthy audit missing or duplicated")

    def fault():
        timeout = 1.0 if strategy == "timeout" else 4.0
        log = work / "fault.log"
        conn = FixtureSession(command(True), log, timeout=timeout, cancel=cancel,
                              cooperative=cooperative)
        with admission.lease(), ReceiptJournal(work / "receipts.sqlite3") as journal:
            conn.journal = journal
            try:
                with conn:
                    attest_linux_driver(conn.child.pid, driver)
                    conn.call("search_decks", {"query": "Release"})
            except (Cancelled, TimeoutError) as exc:
                if not isinstance(exc, Cancelled if strategy == "cancel" else TimeoutError):
                    raise AssertionError("wrong terminal fault outcome") from exc
            else:
                raise AssertionError("delayed call succeeded despite fault")
            expected = "cancelled_unknown" if strategy == "cancel" else "timeout_unknown"
            if journal.rows() != [(1, "search_decks", expected)]:
                raise AssertionError("missing or duplicate durable broker disposition")
        expected = "cancelled_unknown" if strategy == "cancel" else "timeout_unknown"
        if conn.child.poll() is None or conn.terminal != [{"tool": "search_decks", "status": expected}]:
            raise AssertionError(f"worker or terminal disposition mismatch: {conn.terminal}")
        found = audits(log)
        if len(found) > 1 or any(t != "search_decks" or status in {"success", "cache_hit"}
                                 for t, _, status in found):
            raise AssertionError("unexpected gateway audit disposition")
        return int(audits(log, interruptions_only=True) ==
                   [("search_decks", "gateway", "transport_error")])

    with ThreadPoolExecutor(max_workers=1) as pool:
        future = pool.submit(fault)
        try:
            deadline = time.monotonic() + 5
            while not receipt.is_file() or not receipt.stat().st_size:
                if future.done():
                    future.result()
                    raise AssertionError("fault finished before upstream acceptance")
                if time.monotonic() > deadline:
                    raise AssertionError("upstream did not accept delayed request")
                time.sleep(0.005)
            with admission.lease():
                try:
                    with admission.lease():
                        raise AssertionError("third lease was admitted")
                except Overloaded:
                    pass
                healthy(work / "parallel.log")
                if strategy == "cancel":
                    if future.done():
                        future.result()
                        raise AssertionError("delayed call did not remain in flight")
                    cancel.set()
                observed = future.result(timeout=5)
                with admission.lease():
                    healthy(work / "refill.log", composed=True)
            if receipt.read_text().splitlines() != ["search_decks"]:
                raise AssertionError("aborted call retried or not recorded")
        finally:
            cancel.set()
    return observed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", action="store_true")
    parser.add_argument("--marker", type=Path)
    parser.add_argument("--gateway", type=Path)
    parser.add_argument("--trials", type=int, default=100)
    parser.add_argument("--seed", type=int, default=20261120)
    parser.add_argument("--require-gateway-audit", action="store_true")
    parser.add_argument("--hard-stop", action="store_true", help="skip cooperative shutdown")
    parser.add_argument("--expect-linux-driver", choices=DRIVERS)
    args = parser.parse_args()
    if args.upstream:
        upstream(args.marker)
        return
    if not args.gateway or not 1 <= args.trials <= 1000:
        parser.error("specify --gateway and 1–1000 trials")
    try:
        require_driver_environment(args.expect_linux_driver)
    except ValueError as exc:
        parser.error(str(exc))
    randomizer = random.Random(args.seed)
    cases = Counter()
    observed = 0
    for index in range(args.trials):
        strategy = randomizer.choice(("cancel", "timeout"))
        with tempfile.TemporaryDirectory(prefix="sqring-fault-") as tmp:
            try:
                observed += exercise(args.gateway.resolve(), strategy, Path(tmp),
                                     cooperative=not args.hard_stop, driver=args.expect_linux_driver)
            except Exception as exc:
                raise RuntimeError(f"fault trial {index + 1} ({strategy}) failed") from exc
        cases[strategy] += 1
    print(json.dumps({"trials": args.trials, "seed": args.seed, "passed_lifecycle": dict(cases),
                      "attested_driver": args.expect_linux_driver,
                      "observed_abort_gateway_audit": observed,
                      "abort_gateway_audit_qualified": observed == args.trials}, sort_keys=True))
    if args.require_gateway_audit and observed != args.trials:
        sys.exit("gateway terminal audit qualification failed")


if __name__ == "__main__":
    main()
