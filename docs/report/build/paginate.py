#!/usr/bin/env python3
"""Extract body, subsection, figure and table pages from a rendered report PDF."""

import argparse
import json
from pathlib import Path
import re
import subprocess

import build_report
from build_report import catalogue, parse_sections

ROOT = Path(__file__).resolve().parents[3]
parser = argparse.ArgumentParser()
parser.add_argument("--variant", choices=("internal", "submission"), required=True)
args = parser.parse_args()
build_report.VARIANT = args.variant
PDF = ROOT / f"docs/report/out/render-{args.variant}/SQRing_Project_Report_{args.variant}.pdf"
OUT = ROOT / f"docs/report/out/page-map-{args.variant}.json"

raw = subprocess.check_output(["pdftotext", "-layout", str(PDF), "-"]).decode()
pages = [part for part in raw.split("\f") if part.strip()]
source = (ROOT / "docs/report/build/report-source.md").read_text()
figures, tables = catalogue(parse_sections(source))
from build_report import CONTENTS
headings = [title.strip() for title in CONTENTS]
body_start = None
for index, page in enumerate(pages):
    if re.search(r"(?m)^\s*1 Introduction\s*$", page):
        body_start = index
        break
if body_start is None:
    raise SystemExit("body start was not found")

mapping = {}
for title in headings + figures + tables:
    needle = title.split(":", 1)[0] if title.startswith(("Figure ", "Table ")) else title
    hits = [i for i, page in enumerate(pages) if i >= body_start and
            re.search(r"(?m)^\s*" + re.escape(needle) + r"(?:\s|:|$)", page)]
    if not hits:
        raise SystemExit(f"rendered heading {title!r} not found")
    mapping[title] = hits[0] - body_start + 1

OUT.parent.mkdir(parents=True, exist_ok=True)
OUT.write_text(json.dumps(mapping, indent=2, sort_keys=True) + "\n")
print(f"PDF pages={len(pages)}, front={body_start}, body={len(pages)-body_start}")
print(json.dumps(mapping, indent=2, sort_keys=True))
