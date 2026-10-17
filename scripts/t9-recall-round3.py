#!/usr/bin/env python3
"""Run the predeclared macOS recall control in fresh processes per setting."""

import argparse
import json
import platform
import subprocess
from pathlib import Path

SETTINGS = [(16, 256, 512), (16, 512, 1024), (32, 256, 512), (32, 512, 1024)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("index_jsonl", type=Path)
    parser.add_argument("query_jsonl", type=Path)
    parser.add_argument("selection_json", type=Path)
    parser.add_argument("output_dir", type=Path)
    args = parser.parse_args()
    if platform.system() != "Darwin":
        parser.error("round 3 is exploratory macOS-only")
    args.output_dir.mkdir(parents=True, exist_ok=True)
    if any(args.output_dir.iterdir()):
        parser.error("output directory must be empty; no partial results are overwritten")
    binary = args.binary.resolve(strict=True)
    conditions = {
        "synthetic-1536": ["--synthetic"],
        "synthetic-1024": ["--synthetic-1024"],
        "goal12-1024": [
            "--goal12-selected",
            str(args.index_jsonl.resolve(strict=True)),
            str(args.query_jsonl.resolve(strict=True)),
            str(args.selection_json.resolve(strict=True)),
        ],
    }
    artifacts = {}
    for condition, mode in conditions.items():
        rows = []
        for m, efc, efs in SETTINGS:
            name = f"{condition}-m{m}-efc{efc}-efs{efs}.json"
            output = args.output_dir / name
            cmd = [str(binary), "--exploratory-local", "--round3-single",
                   str(m), str(efc), str(efs), *mode, str(output)]
            print(f"running {name}", flush=True)
            subprocess.run(cmd, check=True)
            artifact = json.loads(output.read_text())
            if artifact["schema_version"] != 4 or len(artifact["rows"]) != 1:
                raise ValueError(f"bad round-3 output in {name}")
            rows.append(artifact["rows"][0])
        artifacts[condition] = {
            "dimensions": 1536 if condition == "synthetic-1536" else 1024,
            "raw_files": [f"{condition}-m{m}-efc{efc}-efs{efs}.json" for m, efc, efs in SETTINGS],
            "rows": rows,
        }
    summary = {
        "schema_version": 1,
        "scope": "exploratory macOS recall and fresh-process before/after index-build RSS; no QPS or Linux performance claim",
        "platform": {"system": platform.system(), "release": platform.release(), "machine": platform.machine()},
        "records": 10000,
        "queries": 300,
        "bootstrap": "10,000 deterministic query resamples; descriptive percentile 95% interval",
        "conditions": artifacts,
    }
    (args.output_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps({name: [{k: row[k] for k in (
        "m", "ef_construction", "ef_search", "recall_at_10", "query_bootstrap_ci95",
        "index_build_ns", "rss_before_bytes", "rss_after_bytes", "rss_delta_bytes")}
        for row in entry["rows"]] for name, entry in artifacts.items()}, indent=2))


if __name__ == "__main__":
    main()
