"""Check two separate, concurrent read-only fixture scopes, not production tenants."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys
import tempfile
from threading import Barrier

from deck_fixture import serve
from driver_attestation import DRIVERS, attest_linux_driver, require_driver_environment
from isolated import broker, evaluate
from session import Admission, FixtureSession
from workflow import HERE, client


SCOPES = {
    "alpha": ("Alpha private", 11, 31),
    "beta": ("Beta private", 22, 42),
}
CALLS = ["search_decks", "read_deck", "search_decks", "read_deck", "search_decks"]


class ScopedSession(FixtureSession):
    MAX_CALLS = len(CALLS)


def exercise_pair(gateway, root, *, linux, driver):
    admission = Admission(2)
    ready = Barrier(2, timeout=4)
    program = (HERE / "project_deck.js").read_text(encoding="utf-8")

    def run_scope(scope, foreign_scope):
        own_title, public_count, private_count = SCOPES[scope]
        foreign_title = SCOPES[foreign_scope][0]
        upstream = [sys.executable, "-B", str(Path(__file__).resolve()), "--serve", scope]
        command = client.arm_command("gateway", "none", upstream, str(gateway), 0, 0)
        log = root / (scope + ".log")
        try:
            with admission.lease(), ScopedSession(command, log, timeout=8) as session:
                attest_linux_driver(session.child.pid, driver)

                def guest(source, data):
                    return evaluate(source, data, remaining=session.remaining, require_linux_sandbox=linux)

                ready.wait(timeout=min(4, session.remaining()))
                if broker(session.call, "Shared release", program, guest=guest) != {
                        "title": "Shared release", "slides": public_count}:
                    raise ValueError("wrong result for shared lookup")
                ready.wait(timeout=min(4, session.remaining()))
                if broker(session.call, own_title, program, guest=guest) != {
                        "title": own_title, "slides": private_count}:
                    raise ValueError("own data missing from the bound fixture")
                if broker(session.call, foreign_title, program, guest=guest) != {"status": "missing"}:
                    raise ValueError("foreign data visible in the bound fixture")
            rows = [json.loads(line) for line in log.read_text().splitlines() if line.startswith("{")]
            audit = [(row["tool"], row["source"], row["status"], row["interrupted"])
                     for row in rows if row.get("event") == "sqring_gateway_audit"]
            if audit != [(name, "upstream", "success", False) for name in CALLS]:
                raise ValueError("unexpected gateway audit for the bound fixture")
        except BaseException:
            ready.abort()
            raise

    with ThreadPoolExecutor(max_workers=2) as pool:
        futures = [pool.submit(run_scope, "alpha", "beta"), pool.submit(run_scope, "beta", "alpha")]
        for future in futures:
            future.result()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--serve", choices=SCOPES)
    mode.add_argument("--gateway", type=Path)
    parser.add_argument("--pairs", type=int, default=100)
    parser.add_argument("--require-linux-sandbox", action="store_true")
    parser.add_argument("--expect-linux-driver", choices=DRIVERS)
    args = parser.parse_args()
    if args.serve:
        title, shared, own = SCOPES[args.serve]
        serve(({"id": "d1", "title": "Shared release", "slides": shared},
               {"id": "d2", "title": title, "slides": own}))
        return
    if not 1 <= args.pairs <= 100:
        parser.error("expected 1–100 pairs")
    require_driver_environment(args.expect_linux_driver)
    if args.expect_linux_driver and not args.require_linux_sandbox:
        parser.error("driver qualification requires the Linux namespace worker")
    gateway = args.gateway.resolve(strict=True)
    for _ in range(args.pairs):
        with tempfile.TemporaryDirectory(prefix="sqring-fixture-scope-") as temp:
            exercise_pair(gateway, Path(temp), linux=args.require_linux_sandbox,
                          driver=args.expect_linux_driver)
    print(json.dumps({"attested_driver": args.expect_linux_driver,
                      "namespace": args.require_linux_sandbox, "pairs": args.pairs,
                      "scoped_reads": 4 * args.pairs, "foreign_reads_denied": 2 * args.pairs,
                      "verified_audit_events": 2 * len(CALLS) * args.pairs}, sort_keys=True))


if __name__ == "__main__":
    main()
