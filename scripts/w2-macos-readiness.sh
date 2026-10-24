#!/usr/bin/env bash
# Read-only probes. Writes optional manifest metadata and fails closed on Spotlight.
set -euo pipefail
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
exec python3 "$repo/scripts/w2-macos-readiness.py" "$@"
