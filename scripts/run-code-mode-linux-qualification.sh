#!/usr/bin/env bash
# Run synthetic fixture checks on a disposable Linux correctness runner.
set -euo pipefail
py=${1:?usage: run-code-mode-linux-qualification.sh PYTHON GATEWAY DRIVER OUTPUT_DIR}
bin=${2:?missing gateway binary}
driver=${3:?missing expected driver}
out=${4:?missing output directory}
mkdir -p -- "$out"
sha256sum "$bin" > "$out/binary.sha256"
bwrap --version > "$out/bwrap.txt"

profile=
loaded=0
restriction=
profile_list=/sys/kernel/security/apparmor/profiles
cleanup() {
  local result=$?
  if [[ $loaded == 1 ]]; then
    if ! sudo -n apparmor_parser -R "$profile"; then
      echo 'Could not unload the fixture AppArmor profile' >&2
      exit 5
    fi
    local remaining
    if ! remaining=$(sudo -n cat "$profile_list") ||
      grep -Eq '^(bwrap|unpriv_bwrap) ' <<< "$remaining" ||
      [[ $(sysctl -n kernel.apparmor_restrict_unprivileged_userns) != "$restriction" ]]; then
      echo 'Could not verify AppArmor cleanup or the unchanged global restriction' >&2
      exit 5
    fi
    printf 'profile_unloaded=yes\nglobal_restriction_after=%s\n' "$restriction" >> "$out/policy.txt"
  fi
  exit "$result"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

if "$py" -B demo/code_mode/sandbox_probe.py > "$out/sandbox.json" 2> "$out/sandbox-initial.stderr"; then
  printf 'profile=existing-runner-policy\n' > "$out/policy.txt"
else
  status=$?
  if [[ $status != 78 ]]; then
    cat "$out/sandbox-initial.stderr" >&2
    exit "$status"
  fi
  # shellcheck disable=SC1091
  . /etc/os-release
  restriction=$(sysctl -n kernel.apparmor_restrict_unprivileged_userns)
  [[ $ID == ubuntu && $VERSION_ID == 24.04 && $restriction == 1 ]]
  [[ $(readlink -f "$(command -v bwrap)") == /usr/bin/bwrap ]]
  [[ $(stat -c %u /usr/bin/bwrap) == 0 && ! -u /usr/bin/bwrap && ! -g /usr/bin/bwrap ]]
  profiles=$(sudo -n cat "$profile_list")
  if grep -Eq '^(bwrap|unpriv_bwrap) ' <<< "$profiles"; then
    echo 'Refusing to replace an existing Bubblewrap profile' >&2
    exit 5
  fi
  pkg_dir=$(mktemp -d "${RUNNER_TEMP:-/tmp}/sqring-bwrap-policy.XXXXXX")
  (cd "$pkg_dir" && apt-get -o Acquire::Retries=1 -o Acquire::http::Timeout=30 download apparmor-profiles)
  packages=("$pkg_dir"/apparmor-profiles_*.deb)
  [[ ${#packages[@]} == 1 && -f ${packages[0]} ]]
  dpkg-deb -x "${packages[0]}" "$pkg_dir/unpacked"
  profile="$pkg_dir/unpacked/usr/share/apparmor/extra-profiles/bwrap-userns-restrict"
  test -f "$profile"
  {
    printf 'profile=ubuntu-packaged-bwrap-userns-restrict\nglobal_restriction_before=%s\n' "$restriction"
    dpkg-deb -f "${packages[0]}" Version
    sha256sum "${packages[0]}" "$profile"
  } > "$out/policy.txt"
  sudo -n apparmor_parser -a -K "$profile"
  loaded=1
  profiles=$(sudo -n cat "$profile_list")
  grep -Fx 'bwrap (enforce)' <<< "$profiles" >> "$out/policy.txt"
  grep -Fx 'unpriv_bwrap (enforce)' <<< "$profiles" >> "$out/policy.txt"
  if "$py" -B demo/code_mode/sandbox_probe.py > "$out/sandbox.json" 2> "$out/sandbox-retry.stderr"; then
    :
  else
    status=$?
    cat "$out/sandbox-retry.stderr" >&2
    exit "$status"
  fi
fi
cat "$out/sandbox.json"

"$py" -B demo/code_mode/isolated.py --gateway "$bin" --require-linux-sandbox \
  --expect-linux-driver "$driver" | tee "$out/sandbox-workflow.json"
"$py" -B demo/code_mode/scope_isolation.py --gateway "$bin" --require-linux-sandbox \
  --expect-linux-driver "$driver" --pairs 100 | tee "$out/fixture-scopes.json"
SQRING_FIXTURE_GATEWAY="$bin" SQRING_FIXTURE_EXPECT_LINUX_DRIVER="$driver" \
  "$py" -B -m unittest discover -s demo/code_mode -p test_receipt_journal.py -v 2>&1 | tee "$out/restart.txt"
"$py" -B demo/code_mode/fault_gate.py --gateway "$bin" --trials 100 \
  --require-gateway-audit --expect-linux-driver "$driver" | tee "$out/fault.json"
