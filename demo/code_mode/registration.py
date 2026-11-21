"""Produce and validate a proposed Code Mode study registration; never run trials."""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import random
import re
import sys

from evaluation_fixtures import (FROZEN_SHA256, canonical, cases, digest,
                                 manifest, oracle, score, task)
from local_pilot import ROUTES
from paired_analysis import ARMS, analyze

IDENTITIES = ("gateway_sha256", "runner_sha256", "host_manifest_sha256",
              "provider_model", "executor_revision", "transport")
LIMITS = ("quality_margin_pp", "min_input_tokens_saved", "latency_ceiling_ns",
          "cost_ceiling_microusd", "attempt_deadline_ns")
RECEIPT_LINE_LIMIT = 64 * 1024
RECEIPT_TOTAL_LIMIT = 32 * 1024 * 1024
TERMINAL_STATUSES = {"answered", "timeout", "error", "invalid"}


def _threshold_checks(report, limits):
    comparison = report["contrasts"]["C-B"]
    quality = comparison["correct"]["interval_95"]
    tokens = comparison["input_tokens"]["interval_95"]
    minimum_quality = -limits["quality_margin_pp"]
    maximum_tokens = -limits["min_input_tokens_saved"]

    quality_check = "inconclusive"
    if quality is not None:
        if quality[0] > minimum_quality:
            quality_check = "pass"
        elif quality[1] <= minimum_quality:
            quality_check = "fail"
    token_check = "inconclusive"
    if tokens is not None:
        if tokens[1] <= maximum_tokens:
            token_check = "pass"
        elif tokens[0] > maximum_tokens:
            token_check = "fail"

    arm = report["arms"]["C"]
    cost = arm["cost_microusd"]
    cost_check = "inconclusive"
    if cost["over_ceiling"]:
        cost_check = "fail"
    elif cost["observed"] == report["blocks"]:
        cost_check = "pass"
    return {
        "quality_c_minus_b": quality_check,
        "input_tokens_c_minus_b": token_check,
        "c_attempt_deadline": "fail" if arm["over_attempt_deadline"] else "pass",
        "c_attempt_elapsed_ceiling": "fail" if arm["elapsed_over_ceiling"] else "pass",
        "c_attempt_cost_ceiling": cost_check,
    }


def build(config):
    if set(config) != {"seed", "repetitions", "resamples", "setup", "limits"}:
        raise ValueError("incomplete registration configuration")
    seed, repetitions, resamples = (config[k] for k in ("seed", "repetitions", "resamples"))
    if (any(type(x) is not int for x in (seed, repetitions, resamples))
            or not 0 <= seed < 2**64 or not 1 <= repetitions <= 64
            or not 1000 <= resamples <= 100000):
        raise ValueError("invalid seed, repetitions or resamples")
    for key, fields in (("setup", IDENTITIES), ("limits", LIMITS)):
        if set(config[key]) != set(fields):
            raise ValueError(f"invalid {key} fields")
    for key, value in config["setup"].items():
        if not isinstance(value, str) or not value.strip() or value != value.strip():
            raise ValueError(f"missing identity: {key}")
        if key.endswith("_sha256") and not re.fullmatch(r"[0-9a-f]{64}", value):
            raise ValueError(f"invalid digest: {key}")
    for key, value in config["limits"].items():
        if type(value) is not int or value <= 0 or (key == "quality_margin_pp" and value >= 100):
            raise ValueError(f"invalid limit: {key}")
    if digest(manifest()) != FROZEN_SHA256:
        raise ValueError("frozen workload mismatch")
    rng = random.Random(seed)
    units = [task(*case) for case in cases("holdout")]
    rng.shuffle(units)
    schedule = []
    for unit in units:
        for rep in range(repetitions):
            if rep % 4 == 0:
                base = list(ARMS)
                rng.shuffle(base)
            shift = rep % 4
            # Adjacent index differences are 1, 2, 3 modulo four. Shifting
            # all indices covers each directed pair and position once.
            order = [base[(i + shift) % 4] for i in (0, 1, 3, 2)]
            schedule.append({"block": f"{unit['case_id']}/{rep}", "unit": unit["case_id"],
                             "stratum": unit["case_id"].split("/")[-2],
                             "order": order})
    return {"version": "sqring-registration-v3", "split": "holdout", "cache": "off",
            "inference_scope": "fixed-fixture-bank",
            "workload_sha256": FROZEN_SHA256, "config": config, "schedule": schedule}


def verify_registration(registration, registered_digest):
    if digest(registration) != registered_digest:
        raise ValueError("registration digest mismatch")
    if build(registration["config"]) != registration:
        raise ValueError("registration does not match the frozen scheduler")


def check_setup(registration, registered_digest, *, gateway, runner, host_manifest):
    verify_registration(registration, registered_digest)
    paths = {"gateway_sha256": gateway, "runner_sha256": runner,
             "host_manifest_sha256": host_manifest}
    observed = {}
    for identity, path in paths.items():
        if not path.is_file():
            raise ValueError(f"file required for {identity}")
        value = hashlib.sha256()
        with path.open("rb") as stream:
            for chunk in iter(lambda: stream.read(65536), b""):
                value.update(chunk)
        observed[identity] = value.hexdigest()
        if observed[identity] != registration["config"]["setup"][identity]:
            raise ValueError(f"{identity} mismatch")
    return {"check": "setup-byte-identity-only", "registration_sha256": registered_digest,
            "observed_sha256": observed}


def _attempt_starts(registration):
    for block in registration["schedule"]:
        for arm in block["order"]:
            yield {"type": "start", "block": block["block"], "arm": arm,
                   "case_id": block["unit"], "route": ROUTES[arm]}


def _expected_manifest(registration, registered_digest):
    return {"type": "registered-run", "registration_sha256": registered_digest,
            "setup_sha256": {key: value for key, value in registration["config"]["setup"].items()
                             if key.endswith("_sha256")}}


def record_registered(registration, registered_digest, output, observe, **setup):
    """Record an externally approved run through a separately qualified adapter."""
    check_setup(registration, registered_digest, **setup)
    deadline_ns = registration["config"]["limits"]["attempt_deadline_ns"]
    fd = os.open(output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    written = 0
    with os.fdopen(fd, "wb") as stream:
        def append(row):
            nonlocal written
            line = canonical(row) + b"\n"
            written += len(line)
            if len(line) > RECEIPT_LINE_LIMIT or written > RECEIPT_TOTAL_LIMIT:
                raise ValueError("registered receipt exceeds its byte limit")
            stream.write(line)
            stream.flush()
            os.fsync(stream.fileno())

        append(_expected_manifest(registration, registered_digest))
        count = 0
        for start in _attempt_starts(registration):
            append(start)
            observed = observe(start["case_id"], start["arm"], deadline_ns)
            if (observed["case_id"] != start["case_id"] or observed["route"] != start["route"]
                    or observed["status"] not in TERMINAL_STATUSES):
                raise ValueError("adapter did not return the scheduled terminal observation")
            append({**observed, **start, "type": "terminal"})
            count += 1
        append({"type": "complete", "attempts": count})


def score_receipt(registration, registered_digest, receipt):
    verify_registration(registration, registered_digest)
    consumed = 0

    def read():
        nonlocal consumed
        line = receipt.readline(RECEIPT_LINE_LIMIT + 1)
        consumed += len(line)
        if len(line) > RECEIPT_LINE_LIMIT or consumed > RECEIPT_TOTAL_LIMIT:
            raise ValueError("registered receipt exceeds its byte limit")
        if not line.endswith(b"\n"):
            raise ValueError("incomplete registered receipt")
        return json.loads(line)

    if read() != _expected_manifest(registration, registered_digest):
        raise ValueError("registered receipt manifest mismatch")
    attempts = []
    for start in _attempt_starts(registration):
        if read() != start:
            raise ValueError("registered start record mismatch")
        terminal = read()
        if not isinstance(terminal, dict) or terminal.get("type") != "terminal":
            raise ValueError("registered terminal record missing")
        attempts.append(terminal)
    if read() != {"type": "complete", "attempts": len(attempts)} or receipt.read(1):
        raise ValueError("registered receipt completion mismatch")
    return score_registered(registration, registered_digest, attempts)


def score_registered(registration, registered_digest, attempts):
    verify_registration(registration, registered_digest)
    references = {task(*case)["case_id"]: oracle(*case) for case in cases("holdout")}
    schedule = registration["schedule"]
    expected = [(block, arm) for block in schedule for arm in block["order"]]
    if len(attempts) != len(expected):
        raise ValueError("attempt count differs from registered schedule")
    per_stratum = {}
    for observed, (block, arm) in zip(attempts, expected):
        if (observed["block"], observed["arm"]) != (block["block"], arm):
            raise ValueError("attempt order differs from registered schedule")
        if observed["case_id"] != block["unit"] or observed["route"] != ROUTES[arm]:
            raise ValueError("attempt case or route differs from registered schedule")
        if observed["status"] not in TERMINAL_STATUSES:
            raise ValueError("invalid attempt status")
        audit = observed["gateway_audit"]
        if arm == "A" and audit is not None:
            raise ValueError("direct route must not carry gateway audit metadata")
        expected_pages = references[block["unit"]]["page_attempts"]
        expected_audit = [["read_page", "upstream", "success", False]] * len(expected_pages)
        audit_ok = arm == "A" or canonical(audit) == canonical(expected_audit)
        evidence = score(references[block["unit"]], observed["answer"], observed["page_attempts"])
        row = {"block": block["block"], "arm": arm,
               "correct": observed["status"] == "answered" and audit_ok and all(evidence.values()),
               "answered_without_exact_gateway_audit": observed["status"] == "answered" and not audit_ok,
               "status": observed["status"], "input_tokens": observed["input_tokens"],
               "output_tokens": observed["output_tokens"], "cost_microusd": observed["cost_microusd"],
               "elapsed_ns": observed["elapsed_ns"]}
        per_stratum.setdefault(block["stratum"], []).append(row)
    config = registration["config"]
    limits = config["limits"]
    result = {}
    for key, rows in sorted(per_stratum.items()):
        report = analyze([block for block in schedule if block["stratum"] == key], rows,
                         seed=config["seed"], resamples=config["resamples"], extended_accounting=True)
        report["inference_scope"] = registration["inference_scope"]
        report["interval_interpretation"] = "case-resampling-sensitivity"
        report["arms"] = {}
        for arm in ARMS:
            group = [row for row in rows if row["arm"] == arm]
            costs = [row["cost_microusd"] for row in group if row["cost_microusd"] is not None]
            report["arms"][arm] = {
                "terminal_status": dict(Counter(row["status"] for row in group)),
                "oracle_correct": sum(row["correct"] for row in group),
                "answered_without_exact_gateway_audit": sum(
                    row["answered_without_exact_gateway_audit"] for row in group),
                "input_tokens_observed": sum(row["input_tokens"] is not None for row in group),
                "output_tokens_observed": sum(row["output_tokens"] is not None for row in group),
                "cost_microusd": {"observed": len(costs), "over_ceiling": sum(
                    value > limits["cost_ceiling_microusd"] for value in costs)},
                "over_attempt_deadline": sum(
                    row["elapsed_ns"] > limits["attempt_deadline_ns"] for row in group),
                "elapsed_over_ceiling": sum(
                    row["elapsed_ns"] > limits["latency_ceiling_ns"] for row in group),
            }
        report["threshold_checks"] = _threshold_checks(report, limits)
        result[key] = report
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="mode", required=True)
    freeze = sub.add_parser("freeze")
    freeze.add_argument("config", type=argparse.FileType())
    preflight = sub.add_parser("check-setup")
    preflight.add_argument("registration", type=argparse.FileType())
    preflight.add_argument("--expected-digest", required=True)
    for option in ("gateway", "runner", "host-manifest"):
        preflight.add_argument(f"--{option}", type=Path, required=True)
    verify = sub.add_parser("score")
    verify.add_argument("registration", type=argparse.FileType())
    verify.add_argument("--expected-digest", required=True)
    verify.add_argument("attempts", type=argparse.FileType("rb"))
    args = parser.parse_args()
    if args.mode == "freeze":
        registration = build(json.load(args.config))
        sys.stdout.buffer.write(canonical(registration) + b"\n")
        print(digest(registration), file=sys.stderr)
    elif args.mode == "check-setup":
        try:
            receipt = check_setup(json.load(args.registration), args.expected_digest,
                                  gateway=args.gateway, runner=args.runner,
                                  host_manifest=args.host_manifest)
        except (OSError, ValueError, KeyError, TypeError) as exc:
            parser.exit(2, f"setup verification failed: {exc}\n")
        print(json.dumps(receipt, sort_keys=True))
    else:
        try:
            result = score_receipt(json.load(args.registration), args.expected_digest, args.attempts)
        except (OSError, ValueError, KeyError, TypeError) as exc:
            parser.exit(2, f"receipt verification failed: {exc}\n")
        print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
