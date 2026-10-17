#!/usr/bin/env bash
# Pull partial/complete T9 raw outputs from an AWS or Azure Ubuntu VM. No --delete, ever.
set -euo pipefail

usage='usage: bash scripts/pull-results.sh [--watch] ubuntu@HOST /home/ubuntu/sqring-t9-OUTPUT LOCAL_ABSOLUTE_DIR SSH_KEY'
watch=false
if [[ "${1:-}" == --watch ]]; then watch=true; shift; fi
(( $# == 4 )) || { echo "$usage" >&2; exit 2; }
host=$1
remote=$2
local_dir=$3
key=$4
[[ "$host" =~ ^[a-zA-Z0-9_-]+@[a-zA-Z0-9._-]+$ ]] || { echo 'Invalid SSH destination.' >&2; exit 2; }
[[ "$remote" == /home/ubuntu/sqring-t9-* && "$remote" != *..* ]] || {
  echo 'Remote source must be a specific /home/ubuntu/sqring-t9-* directory.' >&2; exit 2;
}
[[ "$local_dir" == /* && "$local_dir" != / && "$local_dir" != *..* ]] || {
  echo 'Local destination must be a specific absolute directory.' >&2; exit 2;
}
[[ -f "$key" ]] || { echo "SSH key not found: $key" >&2; exit 2; }
[[ "$key" != *' '* ]] || { echo 'SSH key path cannot contain spaces for rsync transport.' >&2; exit 2; }
if [[ "$local_dir" == '/Volumes/T7 Shield/'* ]] && ! mount | grep -F ' on /Volumes/T7 Shield (' >/dev/null; then
  echo 'T7 Shield is not mounted; refusing to copy into a lookalike internal path.' >&2
  exit 2
fi
mkdir -p -- "$local_dir"

pull_once() {
  printf 'Pulling T9 output at %s UTC\n' "$(date -u +%FT%TZ)"
  RSYNC_RSH="ssh -i $key -o BatchMode=yes -o IdentitiesOnly=yes" \
    rsync -az --partial --checksum "$host:$remote/" "$local_dir/"
  printf 'Pull complete at %s UTC: %s\n' "$(date -u +%FT%TZ)" "$local_dir"
}

if [[ "$watch" == true ]]; then
  trap 'echo "Stopped hourly pulls; run once more before the host shutdown deadline." >&2' INT TERM
  while true; do
    pull_once
    sleep 3600
  done
else
  pull_once
fi
