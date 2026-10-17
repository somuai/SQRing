#!/usr/bin/env python3
"""Dry-run-first conversion of this checkout's absolute report paths."""

import argparse
import os
import re
from pathlib import Path


LOCAL_ROOT = Path("/Users/soumyajitghosh/Downloads/SQRing")
PERSONAL_PATH = re.compile(r"/Users/soumyajitghosh/[^\s)>`'\";,]+")


def replacement_for(value: str, report_file: Path, repo_root: Path) -> str:
    suffix = ""
    match = re.search(r":\d+$", value)
    if match:
        suffix = match.group(0)
        value = value[: -len(suffix)]
    target = Path(value)
    try:
        repo_path = target.relative_to(LOCAL_ROOT)
    except ValueError as exc:
        raise ValueError("personal path is outside the repository") from exc
    relative = os.path.relpath(repo_root / repo_path, report_file.parent)
    return Path(relative).as_posix() + suffix


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--dry-run", action="store_true", help="print changes only (default)")
    mode.add_argument("--apply", action="store_true", help="rewrite report Markdown")
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parent.parent
    report_root = repo_root / "docs" / "report"
    changed = 0
    unsupported = 0
    updates: list[tuple[Path, str]] = []
    for report_file in sorted(report_root.rglob("*.md")):
        original = report_file.read_text(encoding="utf-8")
        replacements = 0

        def replace(match: re.Match[str]) -> str:
            nonlocal replacements, unsupported
            try:
                result = replacement_for(match.group(0), report_file, repo_root)
            except ValueError:
                unsupported += 1
                print(f"UNSUPPORTED (left unchanged): {report_file.relative_to(repo_root)}")
                return match.group(0)
            replacements += 1
            return result

        updated = PERSONAL_PATH.sub(replace, original)
        if replacements:
            changed += replacements
            action = "REWRITE" if args.apply else "WOULD REWRITE"
            print(f"{action}: {report_file.relative_to(repo_root)} ({replacements} path(s))")
            updates.append((report_file, updated))
    if unsupported:
        print("No files written: unsupported personal paths require manual review.")
        return 1
    if args.apply:
        for report_file, updated in updates:
            report_file.write_text(updated, encoding="utf-8")
    print(f"Report paths: {changed} convertible, {unsupported} unsupported; mode={'apply' if args.apply else 'dry-run'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
