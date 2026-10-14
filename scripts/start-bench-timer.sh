#!/usr/bin/env bash
# Run as the FIRST command after SSH. Requires EC2 shutdown behavior=Terminate.
set -euo pipefail
minutes=${1:-720}
if [[ ! "$minutes" =~ ^[0-9]+$ ]] || (( minutes < 60 )); then
  echo 'Shutdown timer must be at least 60 whole minutes.' >&2; exit 2;
fi
deadline_file="$HOME/.sqring-t9-shutdown-deadline-epoch"
boot_file="$HOME/.sqring-t9-shutdown-boot-id"
boot_id=$(< /proc/sys/kernel/random/boot_id)
if [[ -e "$deadline_file" ]]; then
  if [[ ! -r "$boot_file" || "$(<"$boot_file")" == "$boot_id" ]]; then
    echo "Timer already recorded at $deadline_file for this boot; refusing to reset it." >&2
    exit 2
  fi
  echo 'Previous timer belongs to an earlier boot; re-arming for this boot.' >&2
fi
deadline=$(date -u -d "+$minutes minutes" +%s)
sudo -n shutdown -h "+$minutes"
printf '%s\n' "$deadline" >"$deadline_file"
printf '%s\n' "$boot_id" >"$boot_file"
printf 'OS shutdown scheduled in %s minutes; deadline epoch %s saved to %s\n' \
  "$minutes" "$deadline" "$deadline_file"
printf 'EC2 must have instance-initiated shutdown behavior=Terminate; verify in EC2 console.\n'
