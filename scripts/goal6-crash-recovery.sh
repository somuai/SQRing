#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" == "Linux" ]]; then
  cargo test -p sqring-persist --no-default-features --features io-uring-runtime \
    --test crash_recovery -- --nocapture --test-threads=1
fi

cargo test -p sqring-persist --no-default-features --features legacy-runtime \
  --test crash_recovery -- --nocapture --test-threads=1
