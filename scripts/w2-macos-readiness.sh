#!/usr/bin/env bash
# Read-only preparation checklist for the exploratory macOS W2 condition.
set -u

printf 'W2 exploratory Mac readiness (read-only)\n'
date '+Local time: %Y-%m-%d %H:%M:%S %Z'
printf 'Platform: '
uname -smr
printf '\nPower source:\n'
if command -v pmset >/dev/null 2>&1; then
  pmset -g batt
  printf '\nActive Low Power Mode: '
  low_power=$(pmset -g 2>/dev/null | awk '$1 == "lowpowermode" { print $2; found=1; exit } END { if (!found) print "unavailable" }')
  printf '%s\n' "$low_power"
  if [ "$low_power" = 1 ]; then
    printf 'WARNING: turn Low Power Mode off before an exploratory timing run.\n'
  fi
else
  printf 'pmset unavailable; power and Low Power Mode are unverified.\n'
fi

printf '\nSleep-prevention process:\n'
if pgrep -x caffeinate >/dev/null 2>&1; then
  pgrep -fl caffeinate
else
  printf 'No caffeinate process found; start one for the eventual run if needed.\n'
fi

printf '\nSpotlight indexing on root volume:\n'
if command -v mdutil >/dev/null 2>&1; then
  mdutil -s / 2>&1
else
  printf 'mdutil unavailable; Spotlight state is unverified.\n'
fi

printf '\nTime Machine status:\n'
if command -v tmutil >/dev/null 2>&1; then
  tmutil status 2>&1
else
  printf 'tmutil unavailable; backup state is unverified.\n'
fi

printf '\nBackup/indexer processes (presence alone is not proof of active work):\n'
if ! pgrep -fl 'backupd|mds|mdworker' 2>/dev/null; then
  printf 'None found.\n'
fi

printf '\nSystem load:\n'
uptime
printf '\nTop processes by current CPU (review and close unrelated apps yourself):\n'
ps -Ao pid,%cpu,comm | sort -k2,2nr | head -12

printf '\nNo settings were changed. Record this output with the exploratory raw manifest.\n'
printf 'The actual noise gate is the measured A/A CV; this checklist is not a pass.\n'
