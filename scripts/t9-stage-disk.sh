#!/usr/bin/env bash
# Free-space floors checked before each T9 stage. Planning limits, not measured output sizes.
set -euo pipefail
(( $# == 3 )) || { echo 'usage: t9-stage-disk.sh STAGE REPO_DIRECTORY OUTPUT_DIRECTORY' >&2; exit 2; }
stage=$1 repo_dir=$2 output_dir=$3
case "$stage" in
  prepare) repo_gib=18; output_gib=2 ;;
  aa-1|aa-2|w2) repo_gib=0; output_gib=2 ;;
  pilot-summary|noise) repo_gib=0; output_gib=0.25 ;;
  sweep) repo_gib=0; output_gib=2 ;;
  profile|hnsw) repo_gib=0; output_gib=1 ;;
  *) echo "Unknown T9 stage for disk check: $stage" >&2; exit 2 ;;
esac
python3 - "$stage" "$repo_dir" "$output_dir" "$repo_gib" "$output_gib" <<'PY'
import os
import sys

stage, repo, output = sys.argv[1:4]
repo_floor = int(float(sys.argv[4]) * 1024**3)
output_floor = int(float(sys.argv[5]) * 1024**3)
repo_stat = os.stat(repo)
output_stat = os.stat(output)
repo_free = os.statvfs(repo).f_bavail * os.statvfs(repo).f_frsize
output_free = os.statvfs(output).f_bavail * os.statvfs(output).f_frsize
same_volume = repo_stat.st_dev == output_stat.st_dev
required = repo_floor + output_floor if same_volume else None
print(
    f"T9 disk stage={stage} repo_floor_gib={repo_floor / 1024**3:g} "
    f"output_floor_gib={output_floor / 1024**3:g} "
    f"repo_free_gib={repo_free / 1024**3:.2f} "
    f"output_free_gib={output_free / 1024**3:.2f} "
    f"same_volume={str(same_volume).lower()}",
    flush=True,
)
if same_volume:
    if repo_free < required:
        raise SystemExit(f"Refusing T9 stage {stage}: need {required / 1024**3:g} GiB free on shared build/output volume")
elif repo_free < repo_floor or output_free < output_floor:
    raise SystemExit(f"Refusing T9 stage {stage}: build or output volume is below its stage floor")
PY
