"""Generate a local four-route tuning receipt; never runs a model or holdout."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import platform
import random
import sys
import tempfile

from evaluation_fixtures import FROZEN_SHA256, cases, digest, manifest, oracle, score, task
from isolated import evaluate
from paged_replay import observe

ROUTES = {
    "A": "direct_fixed", "B": "gateway_fixed", "C": "gateway_js", "D": "gateway_declarative",
}


def assignments(seed):
    rng = random.Random(seed)
    bank = list(cases("tuning"))
    rng.shuffle(bank)
    for case in bank:
        arms = list(ROUTES)
        rng.shuffle(arms)
        for arm in arms:
            yield case, arm


def sha256(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_receipt(rows):
    if len(rows) < 2:
        raise ValueError("incomplete pilot receipt")
    header, tail = rows[0], rows[-1]
    if (header.get("type") != "manifest" or header.get("study") != "fixture-runtime-tuning-only"
            or header.get("workload_sha256") != FROZEN_SHA256 or tail.get("type") != "summary"):
        raise ValueError("invalid pilot manifest or terminal summary")
    schedule = [{"block": task(*case)["case_id"], "arm": arm}
                for case, arm in assignments(header["seed"])]
    if header["schedule"] != schedule or len(rows[1:-1]) != len(schedule):
        raise ValueError("pilot schedule mismatch")
    accounted = Counter()
    upstream_pages = Counter()
    references = {task(*case)["case_id"]: oracle(*case) for case in cases("tuning")}
    for expected, record in zip(schedule, rows[1:-1]):
        arm = expected["arm"]
        if (record["type"] != "attempt" or record["block"] != expected["block"]
                or record["arm"] != arm or record["route"] != ROUTES[arm]
                or record["status"] not in {"answered", "timeout", "error", "invalid"}
                or type(record["elapsed_ns"]) is not int or record["elapsed_ns"] <= 0
                or any(record[key] is not None for key in
                       ("input_tokens", "output_tokens", "model_turns", "cost_microusd"))):
            raise ValueError("invalid pilot observation")
        if record["status"] == "answered" and (
                record["trace_exact"] is not True or record["answer_exact"] is not True
                or not all(score(references[expected["block"]], record["answer"],
                                 record["page_attempts"]).values())
                or record["audit_ok"] is not (None if arm == "A" else True)):
            raise ValueError("answer without oracle and audit evidence")
        accounted[record["status"]] += 1
        upstream_pages[arm] += len(record["page_attempts"])
    if accounted != tail["dispositions"]:
        raise ValueError("summary and terminal observations disagree")
    return {"planned": len(schedule), "dispositions": accounted,
            "upstream_pages": upstream_pages, "qualified_agent_study": False}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--gateway", type=Path)
    action.add_argument("--verify", type=argparse.FileType(), help="verify an existing pilot JSONL")
    parser.add_argument("--seed", type=int, default=20261120)
    args = parser.parse_args()
    if args.verify:
        print(json.dumps(verify_receipt([json.loads(line) for line in args.verify]), indent=2))
        return 0
    if digest(manifest()) != FROZEN_SHA256:
        parser.error("frozen workload mismatch")
    binary = args.gateway.resolve(strict=True)
    import quickjs  # Fail preflight rather than silently scoring missing runtime as a trial.
    from importlib.metadata import version

    if version("quickjs") != "1.19.4":
        parser.error("pinned QuickJS version required")
    plan = list(assignments(args.seed))
    root = Path(__file__).parent
    files = ("local_pilot.py", "paged_replay.py", "isolated.py", "js_worker.py",
             "session.py", "evaluation_fixtures.py", "workflow.py")
    source_hashes = {name: sha256(root / name) for name in files}
    source_hashes["scripts/t9-gateway-bench.py"] = sha256(root.parents[1] / "scripts/t9-gateway-bench.py")
    print(json.dumps({"type": "manifest", "study": "fixture-runtime-tuning-only",
                      "seed": args.seed, "gateway_sha256": sha256(binary),
                      "workload_sha256": FROZEN_SHA256, "platform": platform.platform(),
                      "python": platform.python_version(),
                      "quickjs_wrapper_sha256": sha256(Path(quickjs.__file__)),
                      "source_sha256": source_hashes,
                      "schedule": [{"block": task(*case)["case_id"], "arm": arm}
                                   for case, arm in plan]}), flush=True)
    dispositions = Counter()
    for case, arm in plan:
        with tempfile.TemporaryDirectory(prefix="sqring-local-pilot-") as path:
            record = observe(case, binary, Path(path), ROUTES[arm], evaluate)
        record.update(type="attempt", block=record["case_id"], arm=arm)
        print(json.dumps(record), flush=True)
        dispositions[record["status"]] += 1
    print(json.dumps({"type": "summary", "dispositions": dispositions}), flush=True)
    return 0 if dispositions == {"answered": len(plan)} else 1


if __name__ == "__main__":
    sys.exit(main())
