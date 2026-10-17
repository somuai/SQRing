#!/usr/bin/env python3
"""Preserve selected local MCP captures after deterministic privacy redaction."""

import argparse
import hashlib
import json
from pathlib import Path
import re

SOURCE = Path("/tmp/sqring-codex-probe")
DEST = Path(__file__).resolve().parents[1] / "docs/benchmarks/phase-d-live-codex-2026-10-16"
FILES = (
    "after-s3-codex-protocol.jsonl",
    "transcript.jsonl",
    "transcript2.jsonl",
    "upstream-direct-protocol.jsonl",
    "upstream-direct-process.txt",
    "fresh-after-1-events.jsonl",
    "fresh-after-1-final.txt",
    "fresh-after-2-events.jsonl",
    "fresh-after-2-final.txt",
    "fresh-after-3-events.jsonl",
    "fresh-after-3-final.txt",
)
SENSITIVE_KEY = re.compile(r"password|secret|token|authorization|session[_-]?id|api[_-]?key", re.I)
PUBLIC_USAGE_KEYS = frozenset({
    "input_tokens", "cached_input_tokens", "cache_write_input_tokens",
    "output_tokens", "reasoning_output_tokens",
})
EMAIL = re.compile(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b")
BEARER = re.compile(r"\bBearer\s+[A-Za-z0-9._~+/=-]+", re.I)
PERSONAL_PATH = re.compile(r"/Users/[^/\s\"']+")
UUID = re.compile(r"\b[0-9a-fA-F]{8}-(?:[0-9a-fA-F]{4}-){3}[0-9a-fA-F]{12}\b")


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sanitize_text(value: str, counts: dict[str, int]) -> str:
    for name, pattern, replacement in (
        ("account_email", EMAIL, "[REDACTED_EMAIL]"),
        ("bearer_token", BEARER, "[REDACTED_BEARER_TOKEN]"),
        ("personal_path", PERSONAL_PATH, "[REDACTED_USER_HOME]"),
        ("uuid_or_session_identifier", UUID, "[REDACTED_UUID]"),
    ):
        value, count = pattern.subn(replacement, value)
        counts[name] += count
    return value


def sanitize(value, counts: dict[str, int]):
    if isinstance(value, dict):
        result = {}
        for key, child in value.items():
            safe_key = sanitize_text(key, counts)
            if key in PUBLIC_USAGE_KEYS and isinstance(child, int) and not isinstance(child, bool):
                result[safe_key] = child
            elif SENSITIVE_KEY.search(key):
                result[safe_key] = "[REDACTED]"
                counts["sensitive_field"] += 1
            else:
                result[safe_key] = sanitize(child, counts)
        return result
    if isinstance(value, list):
        return [sanitize(child, counts) for child in value]
    if isinstance(value, str):
        return sanitize_text(value, counts)
    return value


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=SOURCE)
    parser.add_argument("--dest", type=Path, default=DEST)
    parser.add_argument("--file", action="append", dest="files")
    args = parser.parse_args()
    files = tuple(args.files) if args.files else FILES
    if any(Path(name).name != name for name in files):
        raise SystemExit("--file accepts only basenames")
    missing = [name for name in files if not (args.source / name).is_file()]
    if missing:
        raise SystemExit(f"capture files missing: {', '.join(missing)}")
    args.dest.mkdir(parents=True, exist_ok=True)
    manifest = {"source": "local Codex 0.147.0 fixture probe", "files": []}
    for name in files:
        raw = (args.source / name).read_bytes()
        counts = {key: 0 for key in (
            "account_email", "bearer_token", "personal_path",
            "uuid_or_session_identifier", "sensitive_field",
        )}
        if name.endswith(".jsonl"):
            sanitized_lines = []
            for line in raw.decode().splitlines():
                if not line.strip():
                    continue
                try:
                    row = json.loads(line)
                    prefix, marker = "", ""
                except json.JSONDecodeError:
                    prefix, marker, payload = line.partition(" {")
                    if not marker:
                        raise ValueError(f"invalid JSONL capture in {name}") from None
                    row = json.loads("{" + payload)
                sanitized_lines.append(sanitize_text(prefix, counts) + (" " if marker else "")
                                       + json.dumps(sanitize(row, counts), sort_keys=True) + "\n")
            output = "".join(sanitized_lines)
        else:
            output = sanitize_text(raw.decode(), counts)
        residual = [label for label, pattern in (
            ("email", EMAIL), ("bearer", BEARER),
            ("personal_path", PERSONAL_PATH), ("uuid", UUID)
        ) if pattern.search(output)]
        if residual:
            raise SystemExit(f"redaction check failed: {name}: {', '.join(residual)}")
        target = args.dest / name
        target.write_text(output, encoding="utf-8")
        manifest["files"].append({
            "name": name, "source_sha256": sha256(raw),
            "redacted_sha256": sha256(output.encode()), "redactions": counts,
        })
    (args.dest / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
