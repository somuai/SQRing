#!/usr/bin/env python3
"""Render an interval-level crossover diagnosis; never interpolate an exact N."""
import json
import sys
from pathlib import Path


def main(root):
    rows = []
    for n in (1, 16, 64, 256):
        data = json.loads((root / f"redis-sweep-{n}.json").read_text())
        arms = {arm["driver"]: arm["summary"] for arm in data["arms"]}
        io = arms["monoio-forced-io_uring"]
        epoll = arms["redis-crate-Tokio-epoll"]
        rows.append({"connections": n, "measured_requests_per_arm": io["samples"],
                     "closed_loop_depth_per_connection": 1,
                     "io_uring": {k: io[k] for k in ("p50_ns", "p99_ns", "p99_9_ns", "operations_per_second")},
                     "epoll": {k: epoll[k] for k in ("p50_ns", "p99_ns", "p99_9_ns", "operations_per_second")}})
    crossings = {}
    for metric in ("p50_ns", "p99_ns", "p99_9_ns", "operations_per_second"):
        signs = []
        for row in rows:
            a, b = row["io_uring"][metric], row["epoll"][metric]
            signs.append(0 if a == b else (1 if a > b else -1))
        crossings[metric] = [f"between {rows[i-1]['connections']} and {rows[i]['connections']} connections"
                             for i in range(1, len(rows)) if signs[i] != signs[i-1]]
    noise = json.loads((root / "aa-noise-summary.json").read_text())
    out = {"schema_version": 1, "platform": json.loads((root / "platform.json").read_text()),
           "condition": "closed-loop RESP2 SET, one in-flight request/connection, not an open-loop or batched result",
           "aa_noise_gate": "investigate" if noise["noisy_conditions"] else "pass",
           "crossover_intervals_only": crossings, "rows": rows}
    (root / "redis-sweep-summary.json").write_text(json.dumps(out, indent=2) + "\n")
    print(json.dumps({"aa_noise_gate": out["aa_noise_gate"], "crossover_intervals_only": crossings}, indent=2))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: t9-sweep-report.py OUTPUT_DIRECTORY")
    main(Path(sys.argv[1]))
