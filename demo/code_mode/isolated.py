"""Local synthetic fixtures only; not a multi-tenant sandbox or an HTTP endpoint."""
import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from session import Admission, FixtureSession
from driver_attestation import DRIVERS, attest_linux_driver, require_driver_environment
from receipt_journal import ReceiptJournal
from workflow import EXPECTED, HERE, check_audit, client, run


def evaluate(source, data, *, remaining=None, require_linux_sandbox=False):
    wire = json.dumps([source, data], allow_nan=False).encode()
    if len(wire) > 65536 or len(source.encode()) > 8192:
        raise ValueError("fixture input limit")
    if require_linux_sandbox:
        from linux_sandbox import worker_command
        command = worker_command(HERE / "js_worker.py")
    else:
        import quickjs
        dep = Path(quickjs.__file__).resolve().parents[1]
        command = [sys.executable, "-I", "-B", str(HERE / "js_worker.py"), str(dep)]
    if remaining is None:
        child = subprocess.run(command, env={}, input=wire, stdout=subprocess.PIPE,
                               stderr=subprocess.DEVNULL, timeout=3, cwd=HERE)
        if child.returncode:
            raise ValueError("fixture guest rejected")
        return json.loads(child.stdout)
    remaining()
    # A bounded anonymous input file avoids retrying a partial PIPE write:
    # communicate(input=None) after a timeout does not resume that write on
    # every supported Python. No path or file API is passed to the JS guest.
    with tempfile.TemporaryFile() as incoming:
        incoming.write(wire)
        incoming.seek(0)
        remaining()
        with subprocess.Popen(command, env={}, stdin=incoming, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL, cwd=HERE) as child:
            try:
                while True:
                    limit = min(0.025, remaining())
                    try:
                        output, _ = child.communicate(timeout=limit)
                        break
                    except subprocess.TimeoutExpired:
                        continue
                remaining()
                if child.returncode:
                    raise ValueError("fixture guest rejected")
                return json.loads(output)
            finally:
                if child.poll() is None:
                    child.kill()


def broker(call, query, program, *, guest=evaluate):
    rows = call("search_decks", {"query": query})
    proposal = guest(program, {"phase": "select", "query": query, "rows": rows})
    exact = [r for r in rows if r["title"] == query]
    if len(exact) != 1:
        expected = {"status": "missing" if not exact else "ambiguous"}
        if proposal != expected:
            raise ValueError("invalid terminal proposal")
        return expected
    target = exact[0]["id"]
    if proposal != {"read": target}:
        raise ValueError("unauthorized detail proposal")
    detail = call("read_deck", {"id": target})
    if detail["id"] != target or detail["title"] != query or type(detail["slides"]) is not int:
        raise ValueError("inconsistent upstream detail")
    projected = guest(program, {"phase": "project", "detail": detail})
    expected = {"title": query, "slides": detail["slides"]}
    if projected != expected or type(projected["slides"]) is not int:
        raise ValueError("invalid projection")
    return expected


def execute(command, log, program, admission, *, timeout=5.0, cancel=None, journal=None,
            require_linux_sandbox=False, expected_driver=None):
    with admission.lease(), FixtureSession(command, log, timeout=timeout, cancel=cancel,
                                           journal=journal) as session:
        attest_linux_driver(session.child.pid, expected_driver)

        def guest(source, data):
            return evaluate(source, data, remaining=session.remaining,
                            require_linux_sandbox=require_linux_sandbox)

        answers = [broker(session.call, query, program, guest=guest)
                   for query in ("Release", "Missing", "Review")]
        if answers != EXPECTED:
            raise ValueError("oracle mismatch")
    return answers


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gateway", type=Path, required=True)
    parser.add_argument("--receipts", type=Path, help="journal in a private fixture output directory")
    parser.add_argument("--require-linux-sandbox", action="store_true")
    parser.add_argument("--expect-linux-driver", choices=DRIVERS)
    args = parser.parse_args()
    try:
        require_driver_environment(args.expect_linux_driver)
    except ValueError as exc:
        parser.error(str(exc))
    if args.expect_linux_driver and not args.require_linux_sandbox:
        parser.error("driver qualification requires the Linux namespace worker")
    if args.require_linux_sandbox:
        try:
            if evaluate("() => true", {}, require_linux_sandbox=True) is not True:
                raise ValueError("sandbox preflight returned an unexpected value")
        except (ValueError, OSError, subprocess.TimeoutExpired) as exc:
            parser.error(str(exc))
    upstream = [sys.executable, str(HERE / "deck_fixture.py")]
    program = (HERE / "project_deck.js").read_text()
    command = client.arm_command("gateway", "none", upstream, str(args.gateway.resolve()), 0, 0)
    with tempfile.TemporaryDirectory() as temp:
        direct = run(upstream, Path(temp) / "direct.log")
        log = Path(temp) / "gateway.log"
        with ReceiptJournal(args.receipts or Path(temp) / "receipts.sqlite3") as journal:
            isolated = execute(command, log, program, Admission(1), journal=journal,
                               require_linux_sandbox=args.require_linux_sandbox,
                               expected_driver=args.expect_linux_driver)
        if isolated != direct:
            raise ValueError("oracle mismatch")
        print(json.dumps({"answers": isolated, "audit": check_audit(log.read_text().splitlines()),
                          "attested_driver": args.expect_linux_driver}))
