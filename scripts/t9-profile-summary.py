#!/usr/bin/env python3
"""Normalize strace/perf counts; mark unavailable VM counters, never invent zeroes."""
import json
import re
import sys
from pathlib import Path


def strace_calls(path):
    for line in path.read_text().splitlines():
        fields = line.split()
        if fields and fields[-1] == "total" and len(fields) >= 5:
            return int(fields[3].replace(",", ""))
    raise ValueError(f"strace total not found: {path}")


def perf_switches(path):
    match = re.search(r"^\s*([\d,]+)\s+context-switches\b", path.read_text(), re.M)
    if not match:
        raise ValueError(f"usable context-switches counter missing: {path}")
    return int(match.group(1).replace(",", ""))


def main(root):
    result = {"schema_version": 1, "platform": json.loads((root / "platform.json").read_text()),
              "warning": "Profiler runs are separate from uninstrumented latency runs; wrapper/startup costs are included.",
              "rows": []}
    for driver in ("io", "epoll"):
        sc = json.loads((root / f"profile-strace-{driver}.json").read_text())
        if len(sc["arms"]) != 1:
            raise ValueError("strace artifact must contain exactly one driver arm")
        ns = sc["arms"][0]["summary"]["samples"]
        if ns != 10000:
            raise ValueError("strace run did not complete 10000 requests")
        total_s = ns + sc["warmup_per_connection"] * sc["connections"]
        calls = strace_calls(root / f"strace-{driver}.txt")
        row = {"driver": driver, "strace_measured_requests": ns,
                               "strace_all_completed_requests_including_warmup": total_s,
                               "syscall_count_including_startup": calls,
                               "syscalls_per_completed_request_upper_bound": calls / total_s,
                               "perf_status": "unavailable",
                               "context_switch_count_including_startup": None,
                               "context_switches_per_completed_request_upper_bound": None}
        perf_json = root / f"profile-perf-{driver}.json"
        perf_text = root / f"perf-{driver}.txt"
        if perf_json.exists() and perf_text.exists():
            pc = json.loads(perf_json.read_text())
            if len(pc["arms"]) != 1 or pc["arms"][0]["summary"]["samples"] != 10000:
                raise ValueError("perf run did not complete 10000 requests")
            try:
                switches = perf_switches(perf_text)
            except ValueError:
                row["perf_status"] = "available_without_context_switch_counter"
            else:
                np = pc["arms"][0]["summary"]["samples"]
                total_p = np + pc["warmup_per_connection"] * pc["connections"]
                row.update({"perf_status": "context_switch_counter_available",
                            "perf_measured_requests": np,
                            "perf_all_completed_requests_including_warmup": total_p,
                            "context_switch_count_including_startup": switches,
                            "context_switches_per_completed_request_upper_bound": switches / total_p})
        result["rows"].append(row)
    (root / "profile-summary.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result["rows"], indent=2))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: t9-profile-summary.py OUTPUT_DIRECTORY")
    main(Path(sys.argv[1]))
