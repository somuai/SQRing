#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != "Linux" ]]; then
  printf 'This script requires Linux; current OS is %s.\n' "$(uname -s)" >&2
  exit 2
fi

printf '%s\n' '=== Linux host ==='
uname -a
lscpu
rustc --version --verbose
printf '\n%s\n' '=== sqring-shard forced io_uring runtime ==='
cargo test --locked -p sqring-shard --no-default-features --features io-uring-runtime
printf '\n%s\n' '=== sqring-persist forced io_uring runtime ==='
cargo test --locked -p sqring-persist --no-default-features \
  --features io-uring-runtime -- --nocapture --test-threads=1
SQRING_PERSIST_DIFF_CASES=2000 cargo test --locked -p sqring-persist \
  --no-default-features --features io-uring-runtime --lib \
  incremental_preview_matches_full_reconstruction -- --nocapture --test-threads=1
cargo test --locked --release -p sqring-persist --no-default-features \
  --features io-uring-runtime --lib dense_snapshot_record_ceiling_under_format_v1_limit \
  -- --ignored --nocapture
cargo test --locked --release -p sqring-persist --no-default-features \
  --features io-uring-runtime --lib default_record_cap_with_small_records_snapshots_and_recovers \
  -- --ignored --nocapture

cargo test --locked --release -p sqring-persist --no-default-features \
  --features io-uring-runtime --lib \
  persistent_ann_writes_scale_at_100_1000_and_5000_records -- --ignored --nocapture
SQRING_ANN_DIAGNOSTIC_SIZES=50000,100000 SQRING_ANN_DIAGNOSTIC_COMPACT=1 \
  cargo test --locked --release -p sqring-persist --no-default-features \
  --features io-uring-runtime --lib \
  persistent_ann_writes_scale_at_100_1000_and_5000_records -- --ignored --nocapture
cargo test --locked --release -p sqring-shard --no-default-features \
  --features io-uring-runtime --lib same_shard_read_delay_during_persistent_write \
  -- --ignored --nocapture
SQRING_RECOVERY_DIAGNOSTIC=1 cargo test --locked --release -p sqring-persist \
  --no-default-features --features io-uring-runtime --lib \
  checkpoint_and_recovery_cost_at_declared_sizes -- --ignored --nocapture
cargo test --locked --release -p sqring-shard --no-default-features \
  --features io-uring-runtime --lib checkpoint_queues_only_its_own_shard \
  -- --ignored --nocapture
cargo test --locked --features goal7-security-test --test goal7_security -- --nocapture --test-threads=1
cargo test --locked --features registered-buffers,goal7-security-test \
  --test goal7_security -- --nocapture --test-threads=1
cargo test --locked -p sqring-persist --no-default-features \
  --features io-uring-runtime,registered-buffers -- --nocapture --test-threads=1
cargo test --locked -p sqring-shard --no-default-features --features legacy-runtime
cargo test --locked -p sqring-persist --no-default-features --features legacy-runtime \
  -- --nocapture --test-threads=1
SQRING_PERSIST_DIFF_CASES=2000 cargo test --locked -p sqring-persist \
  --no-default-features --features legacy-runtime --lib \
  incremental_preview_matches_full_reconstruction -- --nocapture --test-threads=1
cargo test --locked --release -p sqring-persist --no-default-features \
  --features legacy-runtime --lib default_record_cap_with_small_records_snapshots_and_recovers \
  -- --ignored --nocapture
SQRING_RECOVERY_DIAGNOSTIC=1 cargo test --locked --release -p sqring-persist \
  --no-default-features --features legacy-runtime --lib \
  checkpoint_and_recovery_cost_at_declared_sizes -- --ignored --nocapture
cargo test --locked --release -p sqring-shard --no-default-features \
  --features legacy-runtime --lib checkpoint_queues_only_its_own_shard \
  -- --ignored --nocapture
