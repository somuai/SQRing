#!/usr/bin/env python3
"""Summarize redacted live Codex S3/S4 captures without performance inference."""

import json
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
CAPTURES = ROOT / "docs/benchmarks/phase-d-live-codex-2026-10-16/s3-s4-review"


def events(name: str) -> dict:
    path = CAPTURES / name
    rows = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
    calls = [row["item"] for row in rows if row.get("type") == "item.completed"
             and row.get("item", {}).get("type") == "mcp_tool_call"]
    turns = [row for row in rows if row.get("type") == "turn.completed"]
    if len(turns) != 1:
        raise ValueError(f"expected one completed Codex turn in {name}")
    return {
        "source": name,
        "completed_tools": [call["tool"] for call in calls if call.get("status") == "completed"],
        "failed_tools": [call["tool"] for call in calls if call.get("status") != "completed"],
        "codex_usage": turns[0].get("usage", "not measured"),
    }


def main() -> None:
    summary = {"schema_version": 1, "client": "codex-cli 0.147.0",
               "scope": "local macOS live-client functional observations, not W2 latency",
               "s3": [], "s4": [], "s4_annotations": []}
    for n in (1, 2, 3):
        before = events(f"s3-before-{n if n > 1 else '1b'}.jsonl")
        after = events(f"s3-after-audit-{n}.jsonl")
        summary["s3"].append({"trial": n, "direct": before, "gateway": after})
        before = events(f"s4-before-{n}.jsonl")
        after = events(f"s4-after-{n}.jsonl")
        summary["s4"].append({"trial": n, "direct": before, "gateway": after})
        before = events(f"s4-annotations-before-{n}.jsonl")
        after = events(f"s4-annotations-after-{n}.jsonl")
        summary["s4_annotations"].append({"trial": n, "direct": before, "gateway": after})
    audit = [json.loads(line) for line in (CAPTURES / "s3-gateway-audit-clean.jsonl").read_text().splitlines()]
    summary["s3_audit"] = [
        {"tool": row["tool"], "source": row["source"], "status": row["status"]}
        for row in audit if row.get("event") == "sqring_gateway_audit"
    ]
    for trial in summary["s3"]:
        if trial["direct"]["completed_tools"] != ["trigger-long-running-operation"] * 2:
            raise ValueError("S3 direct did not complete both requested calls")
        if trial["gateway"]["completed_tools"] != ["trigger-long-running-operation"] * 2:
            raise ValueError("S3 gateway did not complete both requested calls")
    for condition in ("s4", "s4_annotations"):
        for trial in summary[condition]:
            if set(trial["direct"]["completed_tools"]) != {"mutable", "stable"}:
                raise ValueError(f"{condition} direct did not call both tools")
            if trial["gateway"]["completed_tools"] != ["stable"]:
                raise ValueError(f"{condition} gateway did not quarantine mutable and retain stable")
    if [(row["source"], row["status"]) for row in summary["s3_audit"]] != (
        [("upstream", "success")] + [("cache", "cache_hit")] * 5
    ):
        raise ValueError("S3 audit sequence differs from the observed six calls")
    summary["qualification"] = (
        "S3 cache remained warm across separate gateway processes; after trials 2 and 3 "
        "are not independent cold-cache runs. Codex token totals include model/system "
        "overhead and are not an efficiency comparison. S4 uses local mock description "
        "and annotation changes, not a real malicious third-party server."
    )
    target = CAPTURES / "summary.json"
    target.write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n")
    print(f"Wrote {target.relative_to(ROOT)}: S3 3 pairs, S4 description 3 pairs, "
          "S4 annotations 3 pairs, audit 6 entries")


if __name__ == "__main__":
    main()
