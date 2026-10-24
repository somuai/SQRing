#!/usr/bin/env python3
"""A/A noise gate for the Mac-only exploratory W2 path."""
import json
import math
import statistics
import sys
from pathlib import Path

LIMIT_PERCENT = 5.0


def load_runs(root):
    runs = []
    for index in (1, 2):
        path = root / f"gateway-aa-{index}" / f"gateway-run{index:02d}.json"
        result = json.loads(path.read_text())
        if result.get("run_index") != index or result.get("warmup") != 1000 \
                or result.get("measured") != 300_000 or len(result.get("trials", [])) != 20:
            raise ValueError(f"A/A run {index} is incomplete or not the registered condition: {path}")
        if "error" in result:
            raise ValueError(f"A/A run {index} contains an error: {result['error']}")
        runs.append(result)
    return runs


def summarize(runs):
    rows = []
    for arm in ("direct", "gateway"):
        for metric in ("p50_ns", "p95_ns", "p99_ns", "p99_9_ns"):
            values = [trial["summary"][metric] for run in runs for trial in run["trials"]
                      if trial["arm"] == arm]
            if len(values) != 20:
                raise ValueError(f"Expected 20 samples for {arm}/{metric}, got {len(values)}")
            if any(not isinstance(v, (int, float)) or not math.isfinite(v) or v <= 0 for v in values):
                raise ValueError(f"Non-finite, missing or nonpositive metric: {arm}/{metric}")
            mean = statistics.mean(values)
            cv = statistics.stdev(values) / mean * 100 if mean else None
            first = statistics.median(trial["summary"][metric] for trial in runs[0]["trials"]
                                      if trial["arm"] == arm)
            second = statistics.median(trial["summary"][metric] for trial in runs[1]["trials"]
                                       if trial["arm"] == arm)
            rows.append({"arm": arm, "metric": metric, "sample_count": len(values),
                         "cv_percent": cv, "run1_median_ns": first,
                         "run2_median_ns": second,
                         "run_to_run_percent": (second / first - 1) * 100 if first else None})
    noisy = [row for row in rows if row["cv_percent"] is None or row["cv_percent"] > LIMIT_PERCENT]
    return {"schema_version": 1,
              "scope": "exploratory macOS A/A noise gate; not the registered Linux gate",
              "cv_definition": "sample standard deviation / arithmetic mean across trial percentiles",
              "limit_percent": LIMIT_PERCENT, "status": "pass" if not noisy else "fail",
              "noisy_conditions": [f"{r['arm']}:{r['metric']}" for r in noisy], "rows": rows}


def main(root):
    result = summarize(load_runs(root))
    (root / "aa-noise-summary.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps({"status": result["status"], "noisy_conditions": result["noisy_conditions"],
                      "limit_percent": LIMIT_PERCENT}, indent=2))
    return 0 if result["status"] == "pass" else 1


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: w2-macos-noise-check.py OUTPUT_DIRECTORY")
    raise SystemExit(main(Path(sys.argv[1])))
