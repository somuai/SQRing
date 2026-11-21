"""Reproduce the local tuning evidence table from checksummed synthetic receipts."""
import argparse
import hashlib
import json
from pathlib import Path
import re

from verify_action_pilot import verify


def read_verified(path, expected, *, program_store=None):
    with path.open("rb") as handle:
        raw = handle.read(128 * 1024 + 1)
    if len(raw) > 128 * 1024 or hashlib.sha256(raw).hexdigest() != expected:
        raise ValueError(f"checksum mismatch or oversized receipt: {path.name}")
    return verify([json.loads(row) for row in raw.decode("utf-8").splitlines()],
                  program_store=program_store)


def read_inventory(inventory, inventory_sha256, name_pattern):
    with inventory.open("rb") as handle:
        raw = handle.read(64 * 1024 + 1)
    if len(raw) > 64 * 1024:
        raise ValueError("oversized tuning inventory")
    if inventory_sha256 is not None and hashlib.sha256(raw).hexdigest() != inventory_sha256:
        raise ValueError("inventory checksum mismatch")
    entries = raw.decode("utf-8").splitlines()
    if not entries:
        raise ValueError("empty tuning inventory")
    result = []
    for entry in entries:
        match = re.fullmatch(r"([0-9a-f]{64})  (" + name_pattern + r")", entry)
        if not match:
            raise ValueError("invalid tuning inventory entry")
        result.append(match.groups())
    return result


def replay(inventory, authored_receipts=(), *, inventory_sha256=None, authored_inventory=None):
    entries = read_inventory(inventory, inventory_sha256, r"code-mode-action-[a-z0-9-]+\.jsonl")
    if authored_inventory is not None:
        if inventory_sha256 is None:
            raise ValueError("complete replay requires a pinned shareable inventory")
        path, expected = authored_inventory
        want = read_inventory(Path(path), expected, r"authored(?:-[a-z0-9-]+)?\.jsonl")
        got = [(expected, Path(receipt).name) for expected, receipt, _ in authored_receipts]
        if got != want:
            raise ValueError("authored receipt set does not match the pinned inventory")
    lines = ["Tuning only — not a holdout, production benchmark, or adoption decision.", "",
             "| Profile | Model | Answered / scheduled | Error | Invalid | Timeout | Advancement | Receipt |",
             "|---|---|---:|---:|---:|---:|---|---|"]
    seen = set()
    def append(expected, path, store=None):
        name = path.name
        if not re.fullmatch(r"[a-z0-9-]+\.jsonl", name) or not re.fullmatch(r"[0-9a-f]{64}", expected):
            raise ValueError("invalid tuning receipt identity")
        if expected in seen:
            raise ValueError(f"repeated receipt: {name}")
        seen.add(expected)
        report = read_verified(path, expected, program_store=store)
        if store is not None and not report["profile"].startswith("authored"):
            raise ValueError(f"expected an authored receipt: {name}")
        counts, model = report["dispositions"], report["model"]
        if not isinstance(model, str) or not re.fullmatch(r"[A-Za-z0-9_.:/-]+", model):
            raise ValueError(f"invalid model label: {name}")
        passed = report["advances_to_broader_tuning"] or report["expanded_gate_passes"]
        lines.append(f"| {report['profile']} | {model} | {counts['answered']}/{sum(counts.values())} | "
                     f"{counts['error']} | {counts['invalid']} | {counts['timeout']} | "
                     f"{'pass' if passed else 'fail'} | `{name}` |")

    for expected, name in entries:
        append(expected, inventory.parent / name)
    for expected, receipt, store in authored_receipts:
        append(expected, Path(receipt), Path(store))
    return "\n".join(lines)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inventory", type=Path)
    parser.add_argument("--inventory-sha256", help="expected digest from an independent publication record")
    parser.add_argument("--authored-inventory", nargs=2, metavar=("INVENTORY", "SHA256"))
    parser.add_argument("--authored-receipt", nargs=3, metavar=("SHA256", "RECEIPT", "PROGRAM_STORE"),
                        action="append", default=[])
    args = parser.parse_args()
    try:
        print(replay(args.inventory, args.authored_receipt, inventory_sha256=args.inventory_sha256,
                     authored_inventory=args.authored_inventory))
    except (OSError, ValueError, KeyError, TypeError) as exc:
        parser.exit(2, f"evidence replay failed: {exc}\n")
