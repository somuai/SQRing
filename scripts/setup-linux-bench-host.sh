#!/usr/bin/env bash
# Ubuntu 24.04, run as the unprivileged benchmark user with passwordless sudo.
set -euo pipefail

if [[ "$(uname -s)" != Linux ]] || [[ ! -r /etc/os-release ]]; then
  echo 'Requires Ubuntu 24.04 Linux.' >&2
  exit 2
fi
source /etc/os-release
if [[ "$ID" != ubuntu ]] || [[ "$VERSION_ID" != 24.04 ]]; then
  echo 'Requires Ubuntu 24.04 Linux.' >&2
  exit 2
fi
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
report=${1:-"$HOME/t9-host-setup.txt"}
mkdir -p -- "$(dirname -- "$report")"
sudo -n true || { echo 'Passwordless sudo is required for unattended setup.' >&2; exit 2; }
sudo apt-get update
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y \
  build-essential cmake clang pkg-config curl ca-certificates redis-server \
  strace linux-tools-common linux-tools-generic jq git nodejs npm python3 \
  util-linux tmux
# Kernel-specific tools may not exist for a provider kernel; the preflight
# checks the actual perf executable and usable counters separately.
sudo apt-get install -y "linux-tools-$(uname -r)" || true
sudo systemctl stop redis-server.service || true
if pgrep -x redis-server >/dev/null; then
  echo 'A redis-server remains running; stop it before T9.' >&2
  exit 2
fi

if ! command -v rustup >/dev/null 2>&1; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
fi
source "$HOME/.cargo/env"
toolchain=$(sed -n 's/^channel = "\([^"]*\)"/\1/p' "$repo/rust-toolchain.toml")
[[ -n "$toolchain" ]] || { echo 'Cannot read rust-toolchain.toml channel.' >&2; exit 2; }
rustup toolchain install "$toolchain" --profile minimal
cargo install flamegraph --version 0.6.14 --locked

{
  printf 'date_utc=%s\n' "$(date -u +%FT%TZ)"
  printf 'uname_a='; uname -a
  printf 'kernel_version='; uname -r
  printf 'rust_toolchain=%s\n' "$toolchain"
  printf 'rustc='; rustc --version
  printf 'cargo='; cargo --version
  printf 'io_uring_disabled='; cat /proc/sys/kernel/io_uring_disabled
  printf 'cpu_governors='; for file in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
    [[ -e "$file" ]] || continue
    printf '%s:%s ' "${file%/cpufreq/scaling_governor}" "$(cat "$file")"
  done; printf '\n'
  printf 'turbo_control_paths='; for file in /sys/devices/system/cpu/intel_pstate/no_turbo /sys/devices/system/cpu/cpufreq/boost; do
    [[ -e "$file" ]] && printf '%s:%s ' "$file" "$(cat "$file")"
  done; printf '\n'
  printf 'frequency_scaling_paths='; find /sys/devices/system/cpu -path '*/cpufreq/scaling_governor' -print | sort
  printf '\n=== lscpu ===\n'; lscpu
  printf '\n=== tool paths ===\n'; command -v redis-server strace perf jq git node cargo rustc taskset
} | tee "$report"
printf 'Saved host setup report to %s\n' "$report"
