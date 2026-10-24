#!/usr/bin/env python3
"""Check source tags, links and selected raw-backed numerical report tables.

Unmapped numerical claims still require manual review.
"""

import json
from pathlib import Path
import re
import sys
import subprocess


ROOT = Path(__file__).resolve().parents[1]
REPORT = ROOT / "docs/report/PROJECT-REPORT-DRAFT.md"
FINAL_REPORT = ROOT / "docs/report/build/report-source.md"
LEDGER = ROOT / "docs/claims-ledger.md"
PROTOCOL = ROOT / "docs/preregistration.md"
TAG = re.compile(r"\[(ledger|protocol): ([^\]]+)\]")
LINK = re.compile(r"\[[^\]]+\]\(([^)]+)\)")
NUMERIC = re.compile(r"(?<![\w/])[0-9]+(?:[.,][0-9]+)*(?:%|×|[–-][0-9]+)?")


def check_cell(report: str, section: str, row_label: str, cell: int,
               expected: str, errors: list[str]) -> None:
    marker = report.find(section)
    if marker < 0:
        errors.append(f"missing numerical section: {section}")
        return
    table_start = report.find("\n|", marker)
    if table_start < 0:
        errors.append(f"missing table after {section}")
        return
    table_lines = []
    for line in report[table_start + 1:].splitlines():
        if not line.startswith("|"):
            break
        table_lines.append(line)
    block = "\n".join(table_lines)
    matching = [line for line in block.splitlines()
                if line.split("|")[1].strip().strip("`") == row_label]
    if len(matching) != 1:
        errors.append(f"expected one row {row_label!r} in {section}, got {len(matching)}")
        return
    cells = [value.strip() for value in matching[0].strip().strip("|").split("|")]
    if len(cells) <= cell or cells[cell] != expected:
        actual = cells[cell] if len(cells) > cell else "<missing>"
        errors.append(f"{section} / {row_label} / cell {cell}: {actual!r} != raw {expected!r}")


def verify_numeric_tables(report: str, errors: list[str], final: bool = False) -> list[str]:
    historical = json.loads((ROOT / "docs/benchmarks/phase-a-local-2026-10-13.json").read_text())
    historical_rows = (
        ("100", "baseline_100"),
        ("1,000", "baseline_1000_steady_calls_2_to_5"),
        ("5,000", "baseline_5000"),
    )
    for label, source_key in historical_rows:
        values = historical["persistent_ann_scaling"]["means_us"][source_key]
        check_cell(report, "Historical total mean", label, 1, f"{values['total']/1000:.3f} ms", errors)
        check_cell(report, "Historical total mean", label, 2, f"{values['preflight']/1000:.3f} ms", errors)

    text = (ROOT / "docs/benchmarks/preflight-incremental-macos-2026-10-13-verified.txt").read_text()
    current = {}
    for line in text.splitlines():
        if not line.startswith("persistent_scale_summary "):
            continue
        fields = dict(field.split("=", 1) for field in line.split()[1:] if "=" in field)
        current[int(fields["target_records"])] = fields
    for records in (100, 1000, 5000, 10000):
        fields = current.get(records)
        if fields is None:
            errors.append(f"preflight raw summary missing N={records}")
            continue
        label = f"{records:,}"
        check_cell(report, "Current preflight mean", label, 1, f"{float(fields['preflight_mean_us']):.3f} µs", errors)
        check_cell(report, "Current preflight mean", label, 2, f"{float(fields['total_p50_us']):.3f} µs", errors)

    w3_path = ROOT / "docs/benchmarks/w3-longmemeval-macos-2026-10-16.json"
    w3 = json.loads(w3_path.read_text())["methods"]["methods"]
    for label, method in (("Exact dense", "dense"), ("BM25", "bm25"), ("RRF hybrid", "hybrid")):
        values = w3[method]["20"]
        marker = "#### 4.3.2" if final else "### 7.3"
        check_cell(report, marker, label, 1, f"{values['recall']:.4f}", errors)
        check_cell(report, marker, label, 2, f"{values['ndcg']:.4f}", errors)

    hnsw_path = ROOT / "docs/benchmarks/t9-recall-round3-macos-2026-10-15/summary.json"
    hnsw = json.loads(hnsw_path.read_text())["conditions"]
    for label, condition, tuple_ in (
        ("Synthetic random", "synthetic-1536", (16, 256, 512)),
        ("Synthetic random control", "synthetic-1024", (16, 256, 512)),
        ("Goal 12 cached real vectors", "goal12-1024", (16, 256, 512)),
        *(([("Synthetic with tuned tuple M=32/efC=512/efS=1024", "synthetic-1536", (32, 512, 1024))]) if not final else []),
    ):
        rows = [r for r in hnsw[condition]["rows"] if (r["m"], r["ef_construction"], r["ef_search"]) == tuple_]
        if len(rows) != 1:
            errors.append(f"HNSW raw tuple missing or duplicated: {condition} {tuple_}")
            continue
        row = rows[0]
        marker = "#### 4.3.3" if final else "### 7.4"
        check_cell(report, marker, label, 1, f"{hnsw[condition]['dimensions']:,}", errors)
        ci = row["query_bootstrap_ci95"]
        check_cell(report, marker, label, 2,
                   f"{row['recall_at_10']:.4f} [{ci[0]:.4f}, {ci[1]:.4f}]", errors)

    if final:
        soak = (
            ("Original", "docs/benchmarks/goal11-soak-72dc293.json"),
            ("44e0812", "docs/benchmarks/goal11-soak-44e0812-2026-10-16.json"),
        )
        for label, relative in soak:
            path = ROOT / relative
            if not path.is_file():
                errors.append(f"missing raw soak file: {relative}")
                continue
            raw = json.loads(path.read_text())
            first = raw["samples"][0]["http_latency"]["p99_9_ns"] / 1_000_000
            last = raw["samples"][-1]["http_latency"]["p99_9_ns"] / 1_000_000
            check_cell(report, "#### 4.3.5", label, 1, f"{first:.3f} ms", errors)
            check_cell(report, "#### 4.3.5", label, 2, f"{last:.3f} ms", errors)

    for source in (w3_path, hnsw_path):
        tracked = subprocess.run(["git", "ls-files", "--error-unmatch", str(source.relative_to(ROOT))],
                                 cwd=ROOT, capture_output=True, check=False).returncode == 0
        if not tracked:
            print(f"PENDING: raw source not yet committed: {source.relative_to(ROOT)}")
    return [
        "Recovery-stage and checkpoint table numbers: raw text / separate-run conditions need manual check.",
        "Goal 11 historical comparison, Goal 12 answer scores, and other prose numbers: manual check.",
        "External bibliography and pitch comparison: source document/manual check pending.",
    ]


def check_report(path: Path, sources: dict[str, str], errors: list[str]) -> int:
    report = path.read_text(encoding="utf-8")
    final = path == FINAL_REPORT
    tag_count = 0
    for line_no, line in enumerate(report.splitlines(), 1):
        for kind, pointer in TAG.findall(line):
            if pointer == "...":
                continue  # Source-file syntax example, not a report claim.
            tag_count += 1
            if pointer not in sources[kind]:
                errors.append(f"{path.relative_to(ROOT)} line {line_no}: missing {kind} pointer: {pointer}")
        for target in LINK.findall(line):
            if target.startswith(("https://", "http://", "#")):
                continue
            linked = (path.parent / target.split("#", 1)[0]).resolve()
            if not linked.is_file():
                errors.append(f"{path.relative_to(ROOT)} line {line_no}: missing local link: {target}")

    if final:
        prior_table = False
        for line_no, line in enumerate(report.splitlines(), 1):
            if "/Users/" in line:
                errors.append(f"final report line {line_no}: absolute personal path")
            if line.startswith("|") and NUMERIC.search(line) and not line.startswith("|---"):
                repo_source = any(f"`{name}`" in line for name in ("Cargo.lock", "rust-toolchain.toml"))
                if prior_table and not TAG.search(line) and not repo_source:
                    errors.append(f"final report line {line_no}: numeric table row lacks a source tag")
            prior_table = line.startswith("|")

    quantitative = False
    for line_no, line in enumerate(report.splitlines(), 1):
        if line.strip() == "<!-- quantitative-claims:begin -->":
            if quantitative:
                errors.append(f"line {line_no}: nested quantitative section")
            quantitative = True
            continue
        if line.strip() == "<!-- quantitative-claims:end -->":
            if not quantitative:
                errors.append(f"line {line_no}: unmatched quantitative section end")
            quantitative = False
            continue
        is_table_header = line.startswith("|") and any(
            marker in line for marker in ("| Evidence |", "| Qualification |", "| Reading |")
        )
        if quantitative and NUMERIC.search(line) and not line.lstrip().startswith(("#", "|---")) and not is_table_header:
            if not TAG.search(line):
                errors.append(f"line {line_no}: quantitative statement lacks a ledger/protocol tag")
    if quantitative:
        errors.append("unterminated quantitative section")
    if tag_count == 0:
        errors.append("no evidence tags found")

    verify_numeric_tables(report, errors, final=final)

    return tag_count


def main() -> int:
    sources = {
        "ledger": LEDGER.read_text(encoding="utf-8"),
        "protocol": PROTOCOL.read_text(encoding="utf-8"),
    }
    errors: list[str] = []
    tag_count = 0
    for path in (REPORT, FINAL_REPORT):
        if not path.is_file():
            errors.append(f"missing report source: {path.relative_to(ROOT)}")
            continue
        tag_count += check_report(path, sources, errors)

    for error in errors:
        print(f"FAIL: {error}", file=sys.stderr)
    if errors:
        print(f"FAIL: {len(errors)} report traceability issue(s)", file=sys.stderr)
        return 1
    print(f"PASS: {tag_count} source tags resolve; links and selected W3/HNSW/preflight table numbers match raw sources")
    for item in (
        "Recovery-stage and checkpoint table numbers: raw text / separate-run conditions need manual check.",
        "Goal 11 historical comparison, Goal 12 answer scores, and other prose numbers: manual check.",
        "External bibliography and pitch comparison: source document/manual check pending.",
    ):
        print(f"MANUAL REVIEW: {item}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
