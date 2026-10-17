#!/usr/bin/env bash
# Create/reuse a local Ubuntu VM and run committed-HEAD Linux correctness checks.
# This is not a T9 performance host and does not alter the T9 runner.
set -euo pipefail
out_dir=${1:?usage: lima-linux-correctness.sh OUTPUT_DIRECTORY}
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
vm_name=sqring-correctness
command -v limactl >/dev/null || {
  echo 'Lima is required; install it yourself with: brew install lima' >&2; exit 2;
}
[[ ! -e "$out_dir" ]] || {
  echo "Output path already exists; choose a fresh directory: $out_dir" >&2; exit 2;
}
mkdir -p -- "$out_dir"
out_dir=$(cd -- "$out_dir" && pwd)
tmp_dir=$(mktemp -d)
trap 'rm -f -- "$tmp_dir/sqring-head.tar"; rmdir -- "$tmp_dir"' EXIT
cd "$repo"
source_sha=$(git rev-parse HEAD)
git archive --format=tar -o "$tmp_dir/sqring-head.tar" HEAD
echo 'NON-PERFORMANCE CORRECTNESS ONLY: no latency/throughput inference.' | tee "$out_dir/manifest.txt"
printf 'source_sha=%s\n' "$source_sha" | tee -a "$out_dir/manifest.txt"
printf 'host_arch=%s\n' "$(uname -m)" | tee -a "$out_dir/manifest.txt"
printf 'guest_image=%s\n' ubuntu-24.04 | tee -a "$out_dir/manifest.txt"

if ! limactl list --format '{{.Name}}' | grep -Fxq "$vm_name"; then
  limactl start --name="$vm_name" --cpus=4 --memory=6 --disk=40 \
    template:ubuntu-24.04
else
  limactl start "$vm_name"
fi
limactl copy "$tmp_dir/sqring-head.tar" "$vm_name:/tmp/sqring-head.tar"
limactl copy "$repo/scripts/lima-guest-correctness.sh" \
  "$vm_name:/tmp/lima-guest-correctness.sh"
# shellcheck disable=SC2016 # Expand HOME inside the guest, not on macOS.
limactl shell "$vm_name" -- bash -lc \
  'mkdir -p "$HOME/SQRing-committed" && tar -xf /tmp/sqring-head.tar -C "$HOME/SQRing-committed"'
set +e
limactl shell "$vm_name" -- bash \
  /tmp/lima-guest-correctness.sh "$source_sha" \
  >"$out_dir/correctness.log" 2>&1
result=$?
set -e
cat "$out_dir/correctness.log"
printf 'result=%s\n' "$result" | tee -a "$out_dir/manifest.txt"
printf 'Saved non-performance output: %s\n' "$out_dir"
exit "$result"
