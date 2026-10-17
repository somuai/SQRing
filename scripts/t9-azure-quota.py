#!/usr/bin/env python3
"""Read-only T9 Azure regional/family quota check. No retries or writes."""

import argparse
import json
import re
import subprocess
import sys


REGIONS = ("uaenorth", "southeastasia", "austriaeast", "centralindia", "malaysiawest")
FAMILIES = ("Dpsv6", "DPSv5", "Dplsv5", "Dpldsv6")
TOTAL = "Total Regional vCPUs"


def _number(row, field, region):
    raw = row.get(field, "<missing>")
    if isinstance(raw, bool) or not re.fullmatch(r"[0-9]+", str(raw)):
        raise ValueError(f"{region} {row.get('name', {}).get('localizedValue', '<missing name>')} "
                         f"{field} raw={raw!r}: expected non-negative integer")
    return int(raw)


def parse_usage(region, rows):
    if not isinstance(rows, list):
        raise ValueError(f"{region} response raw={rows!r}: expected JSON array")
    desired = {TOTAL.lower(): TOTAL}
    desired.update({f"standard {family} family vcpus".lower(): family for family in FAMILIES})
    found = {}
    for row in rows:
        if not isinstance(row, dict):
            raise ValueError(f"{region} row raw={row!r}: expected object")
        label = row.get("name", {}).get("localizedValue") if isinstance(row.get("name"), dict) else None
        if not isinstance(label, str) or label.lower() not in desired:
            continue
        key = desired[label.lower()]
        if key in found:
            raise ValueError(f"{region} duplicate quota row raw={label!r}")
        limit = _number(row, "limit", region)
        usage = _number(row, "currentValue", region)
        found[key] = (label, row["limit"], row["currentValue"], limit - usage)
    missing = [name for name in (TOTAL, *FAMILIES) if name not in found]
    if missing:
        raise ValueError(f"{region} missing quota rows raw={missing!r}")
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--region", choices=REGIONS, action="append",
                        help="Check one allowed region; default checks all five")
    args = parser.parse_args()
    for region in args.region or REGIONS:
        proc = subprocess.run(["az", "vm", "list-usage", "-l", region, "-o", "json"],
                              text=True, capture_output=True, check=False)
        if proc.returncode:
            raise RuntimeError(f"az vm list-usage failed region={region} exit={proc.returncode} stderr={proc.stderr!r}")
        rows = json.loads(proc.stdout)
        values = parse_usage(region, rows)
        parts = []
        for key in (TOTAL, *FAMILIES):
            label, raw_limit, raw_usage, headroom = values[key]
            parts.append(f"{label}:raw_limit={raw_limit!r},raw_usage={raw_usage!r},headroom={headroom}")
        print(f"{region} | " + " | ".join(parts), flush=True)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, RuntimeError, json.JSONDecodeError) as exc:
        print(f"QUOTA CHECK FAILED: {exc}", file=sys.stderr)
        sys.exit(1)
