#!/usr/bin/env bash
set -euo pipefail

test_name='metrics_health_rate_limits_connection_backpressure_and_sigterm'
iterations="${1:-200}"
passes=0
failures=0
for run in $(seq 1 "$iterations"); do
  if output=$(cargo test --locked --offline --test goal8_production "$test_name" -- --exact --nocapture 2>&1); then
    passes=$((passes + 1))
    printf 'run=%03d/%03d PASS\n' "$run" "$iterations"
  else
    result=$?
    failures=$((failures + 1))
    printf 'run=%03d/%03d FAIL exit=%d\n%s\n' "$run" "$iterations" "$result" "$output" >&2
  fi
done
printf 'rate-limit repetitions: pass=%d fail=%d total=%d\n' "$passes" "$failures" "$iterations"
[[ "$failures" -eq 0 ]]
