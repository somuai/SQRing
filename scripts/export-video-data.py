#!/usr/bin/env python3
"""Export a small, traceable video data file from local benchmark artifacts."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess


ROOT = Path(__file__).resolve().parents[1]
LEDGER = ROOT / "docs/claims-ledger.md"


def git_status(name: str) -> str:
    result = subprocess.run(
        ["git", "status", "--porcelain", "--", name],
        cwd=ROOT, capture_output=True, text=True, check=True,
    )
    return result.stdout.strip()


def source(name: str) -> tuple[dict, dict]:
    path = ROOT / name
    raw = path.read_bytes()
    tracked = subprocess.run(
        ["git", "ls-files", "--error-unmatch", name],
        cwd=ROOT, capture_output=True, check=False,
    ).returncode == 0
    return json.loads(raw), {
        "path": name,
        "sha256": hashlib.sha256(raw).hexdigest(),
        "tracked": tracked,
        "clean": tracked and not git_status(name),
    }


def require_ledger(anchor: str, ledger: str) -> None:
    if anchor not in ledger:
        raise ValueError(f"missing claims-ledger anchor: {anchor}")


def require_committed_sources(items: list[dict], ledger_dirty: bool) -> None:
    pending = [item["path"] for item in items if not item["clean"]]
    if ledger_dirty:
        pending.append("docs/claims-ledger.md")
    if pending:
        raise ValueError("final video requires committed evidence: " + ", ".join(pending))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", default="video/data.json")
    parser.add_argument("--require-committed", action="store_true",
                        help="reject any source or ledger not clean at HEAD")
    args = parser.parse_args()
    ledger = LEDGER.read_text(encoding="utf-8")
    for anchor in (
        "Goal 12 processed all 2,486 benchmark questions",
        "W3 committed-evaluator rerun",
        "T9 is pending",
        "A separate Goal 11 15-minute soak",
        "Provisional live Codex S3/S4 local observations",
    ):
        require_ledger(anchor, ledger)

    goal12, goal12_src = source("docs/benchmarks/goal12-v3-summary.json")
    w3, w3_src = source("docs/benchmarks/w3-longmemeval-macos-2026-10-16.json")
    old_soak, old_src = source("docs/benchmarks/goal11-soak-72dc293.json")
    new_soak, new_src = source("docs/benchmarks/goal11-soak-44e0812-2026-10-16.json")
    live, live_src = source("docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review/summary.json")
    scripted, scripted_src = source("demo/scripted-scenarios-2026-10-15.json")
    memory = next(
        scenario for scenario in scripted["scenarios"]
        if scenario["scenario"] == "S1_cross_session_memory"
    )
    methods = w3["methods"]["methods"]

    def soak_pair(value: dict) -> dict:
        samples = value["samples"]
        if len(samples) < 2:
            raise ValueError("soak artifact has fewer than two windows")
        return {
            "first_http_p99_9_ms": samples[0]["http_latency"]["p99_9_ns"] / 1_000_000,
            "last_http_p99_9_ms": samples[-1]["http_latency"]["p99_9_ns"] / 1_000_000,
            "measured_seconds": value["protocol"]["measured_seconds"],
        }

    output = {
        "schema_version": 1,
        "status": "draft; T9 and W2 Linux timing pending",
        "source_commit": subprocess.run(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True,
            text=True, check=True,
        ).stdout.strip(),
        "ledger": "docs/claims-ledger.md",
        "sources": [goal12_src, w3_src, old_src, new_src, live_src, scripted_src],
        "memory_demo": {
            "client": scripted["scope"],
            "before": memory["before"],
            "after": {
                "memory_tool_available": memory["after"]["memory_tool_available"],
                "recalled_after_restart": memory["after"]["recalled_after_restart"],
            },
            "qualification": "Scripted MCP client; not a live Codex before/after or model-answer test.",
        },
        "goal12": {
            "rows": goal12["row_counts"],
            "longmemeval_exact_match": goal12["answer_quality"]["longmemeval_all"]["exact_match"],
            "comparability": goal12["comparability"],
            "ledger_anchor": "Goal 12 processed all 2,486 benchmark questions",
        },
        "w3": {
            "answerable_questions": w3["methods"]["answerable_denominator"],
            "unanswerable_questions": w3["methods"]["abstention_denominator"],
            "at_20": {
                label: {
                    "recall": methods[key]["20"]["recall"],
                    "ndcg": methods[key]["20"]["ndcg"],
                }
                for label, key in (("dense", "dense"), ("bm25", "bm25"), ("hybrid", "hybrid"))
            },
            "qualification": "Hybrid non-inferiority passed; improvement claim failed. Retrieval only.",
            "ledger_anchor": "W3 committed-evaluator rerun",
        },
        "soak": {
            "historical": soak_pair(old_soak),
            "later": soak_pair(new_soak),
            "qualification": "Two different hosted-runner runs; cross-run gap and earlier drift unexplained.",
            "ledger_anchor": "A separate Goal 11 15-minute soak",
        },
        "t9": {
            "status": "not measured on a qualifying Linux host",
            "ledger_anchor": "T9 is pending",
        },
        "live_demo": {
            "s3": live["s3"],
            "s3_audit": live["s3_audit"],
            "s4": live["s4"],
            "s4_annotations": live["s4_annotations"],
            "qualification": live["qualification"],
            "ledger_anchor": "Provisional live Codex S3/S4 local observations",
        },
    }
    if args.require_committed:
        require_committed_sources(output["sources"], bool(git_status("docs/claims-ledger.md")))
    target = (ROOT / args.output).resolve()
    if not target.is_relative_to(ROOT):
        raise ValueError("output must stay inside the repository")
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(output, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"Wrote {target.relative_to(ROOT)} from {len(output['sources'])} artifacts")
    for item in output["sources"]:
        if not item["clean"]:
            print(f"PROVISIONAL: uncommitted source {item['path']}")


if __name__ == "__main__":
    main()
