#!/usr/bin/env bash
# Ubuntu 24.04 guest: correctness only. Never interpret these results as benchmarks.
set -euo pipefail
source_sha=${1:?usage: lima-guest-correctness.sh SOURCE_SHA}
repo_dir="$HOME/SQRing-committed"
cd "$repo_dir"
echo 'NON-PERFORMANCE CORRECTNESS ONLY: Lima guest shares the macOS host.'
echo "source_sha=$source_sha"
uname -a
cat /etc/os-release
cat /proc/sys/kernel/io_uring_disabled
sudo apt-get update
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y \
  build-essential cmake clang pkg-config curl ca-certificates git libssl-dev
if [[ ! -f "$HOME/.cargo/env" ]]; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
# shellcheck disable=SC1091 # rustup creates this file inside the guest.
source "$HOME/.cargo/env"
rustc --version --verbose
test "$(cat /proc/sys/kernel/io_uring_disabled)" != 2 || {
  echo 'io_uring disabled in guest; forced-driver checks cannot pass.' >&2; exit 1;
}

# This real kernel submission check must fail if the forced io_uring driver
# cannot initialize. A fallback result is not accepted as io_uring evidence.
cargo test --locked --features goal7-security-test --test goal7_security \
  real_disallowed_nop_is_rejected_before_kernel_submission \
  -- --exact --nocapture --test-threads=1

for driver in io-uring-runtime legacy-runtime; do
  echo "NON-PERFORMANCE correctness driver=$driver"
  cargo test --locked -p sqring-shard --no-default-features --features "$driver" \
    -- --nocapture
  cargo test --locked -p sqring-persist --no-default-features --features "$driver" \
    -- --nocapture --test-threads=1
  SQRING_PERSIST_DIFF_CASES=2000 cargo test --locked -p sqring-persist \
    --no-default-features --features "$driver" --lib \
    incremental_preview_matches_full_reconstruction \
    -- --nocapture --test-threads=1
done

cargo test --locked --features goal7-security-test --test goal7_security \
  -- --nocapture --test-threads=1
cargo test --locked --features registered-buffers,goal7-security-test \
  --test goal7_security -- --nocapture --test-threads=1
cargo test --locked -p sqring-persist --no-default-features \
  --features io-uring-runtime,registered-buffers -- --nocapture --test-threads=1
echo 'NON-PERFORMANCE correctness checks passed for this exact source SHA.'
