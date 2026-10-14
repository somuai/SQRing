#!/usr/bin/env python3
"""Summarize two complete, unchanged-build T9 A/A repetitions; no discarded trials."""
import json
import statistics
import sys
from pathlib import Path


def cv(values):
    return statistics.stdev(values) / statistics.mean(values) * 100 if len(values) > 1 and statistics.mean(values) else None


def summarize(label, first, second):
    combined = first + second
    return {"condition": label, "trial_count": len(combined), "cv_percent": cv(combined),
            "run1_median": statistics.median(first), "run2_median": statistics.median(second),
            "run_to_run_percent": (statistics.median(second) / statistics.median(first) - 1) * 100}


def gate_status(noisy, allow_noisy):
    return 0 if not noisy or allow_noisy else 1


def main(root, allow_noisy=False):
    gateway = [json.loads((root / f"gateway-aa-{i}" / f"gateway-run{i:02d}.json").read_text()) for i in (1, 2)]
    redis = [json.loads((root / f"redis-aa-{i}.json").read_text()) for i in (1, 2)]
    results = []
    for arm in ("direct", "gateway"):
        for field in ("p50_ns", "p99_ns", "p99_9_ns"):
            arrays = [[trial["summary"][field] for trial in run["trials"] if trial["arm"] == arm]
                      for run in gateway]
            if any(len(a) != 10 for a in arrays) or any("error" in run for run in gateway):
                raise SystemExit("incomplete gateway A/A; no noise-floor conclusion")
            results.append(summarize(f"gateway:{arm}:{field}", *arrays))
    for run in redis:
        if not run.get("rows"):
            raise SystemExit("incomplete Redis A/A")
    for row in redis[0]["rows"]:
        key = (row["operation"], row["implementation"])
        matches = [[candidate for candidate in run["rows"] if (candidate["operation"], candidate["implementation"]) == key]
                   for run in redis]
        if any(len(group) != 1 for group in matches):
            raise SystemExit(f"Redis row changed between repetitions: {key}")
        for field in ("p50_ns", "p99_ns", "p99_9_ns", "operations_per_second"):
            results.append(summarize(f"redis:{key[0]}:{key[1]}:{field}",
                                     [matches[0][0]["summary"][field]], [matches[1][0]["summary"][field]]))
    noisy = [row["condition"] for row in results if row["cv_percent"] is not None and row["cv_percent"] > 5]
    output = {"schema_version": 1, "platform": json.loads((root / "platform.json").read_text()),
              "cv_definition": "sample standard deviation / arithmetic mean",
              "run_to_run_definition": "(run2 median / run1 median - 1) * 100",
              "noise_threshold_percent": 5, "noisy_conditions": noisy,
              "explicit_override": allow_noisy, "rows": results}
    (root / "aa-noise-summary.json").write_text(json.dumps(output, indent=2) + "\n")
    print(json.dumps({"noise_gate": "pass" if not noisy else ("overridden" if allow_noisy else "fail"),
                      "noisy_conditions": noisy,
                      "message": "A/A CV > 5%; sweep blocked" if noisy and not allow_noisy else None}, indent=2))
    return gate_status(noisy, allow_noisy)


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3) or (len(sys.argv) == 3 and sys.argv[2] != "--allow-noisy"):
        raise SystemExit("usage: t9-noise-check.py OUTPUT_DIRECTORY [--allow-noisy]")
    raise SystemExit(main(Path(sys.argv[1]), allow_noisy=len(sys.argv) == 3))
