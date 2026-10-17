# SQRing T9/W2 handoff — read before agreeing

## Rules for the friend's Codex

Work only as the dedicated benchmark user under `/home/sqringbench/sqring-t9`
and its results directory, except for the human-approved package manager,
`/home/sqringbench/.cargo` toolchain, and read-only system diagnostics. Do not
inspect or change other personal files. Use
the network only for approved Ubuntu packages, the pinned Rust toolchain and
Cargo/npm dependencies. **Ask the human before every sudo command** and show
them the command first. Never use the owner's GitHub or Azure credentials.

Do not edit `scripts/t9-*`, `crates/*bench*`, measurement code, this runbook's
protocol, `docs/preregistration.md`, thresholds, or raw results. If a command,
preflight, pilot, A/A gate, or workload fails, **stop**, retain its stage logs,
write a dated `deviations.md`, and report. No retry loop or silent fix. Installing
a missing package is an environment-only change, permitted only with the
human's approval and recorded in `deviations.md`; do not silently rerun a
failed measurement. Do not commit, push, publish, upload results, or send data.

## Two-minute summary for the friend

This is a CPU/network/storage benchmark on your own Linux PC, not a model run.
It starts Redis on **127.0.0.1:6399**, launches a pinned MCP Everything fixture
and SQRing as child processes, and runs millions of local requests while
recording raw timing and profiler data. It installs development packages and
may set the CPU governor to `performance`; the runner attempts to restore the
previous governor at exit, and the human must check the restoration. It may
make the PC busy for hours. Please do not lend a daily-use PC if you cannot
leave it plugged in and idle. The expected total duration is **unknown until
the pilot has run**; the pilot records a W2 A/A projection, and stage budgets
must then fit inside the `--max-hours` ceiling. You can stop it with `--abort`.
All results stay local until you choose to return a checked archive privately.
No licensed LongMemEval/Goal 12 cache, account secrets, or GitHub token is sent.

## What will change on this PC

Only after you approve the commands: `scripts/setup-linux-bench-host.sh`
installs build-essential, cmake, clang, pkg-config, curl, CA certificates,
redis-server, strace, Linux perf tools, jq, git, Node/npm, Python, util-linux,
Rust via rustup, and `flamegraph` via Cargo. It stops the system Redis service
if one is present; tell the owner if this would disrupt your work. The script
currently expects Ubuntu 24.04 and uses sudo. The later preflight may write
`performance` to `/sys/devices/system/cpu/cpu*/cpufreq/scaling_governor` using
sudo; it does **not** disable turbo. `target/`, npm modules, and outputs need
up to the stage disk floors: prepare **18 GiB build + 2 GiB output**, A/A **2
GiB output each**, sweep **2 GiB**, profiling **1 GiB**. These are planning
floors, not measured peak usage. The PC needs at least 8 GiB RAM, four
distinct physical cores, Linux kernel >=6.1, usable forced io_uring, and a
governor that can be controlled. The only listener is Redis on localhost
6399; MCP is stdio, not a public port. Do not change firewall rules.

The runner saves `governors-before.tsv` and attempts restoration on all exits.
The human checks each governor afterward; if sudo's approval has expired,
restore manually using the saved file after reviewing it:

```sh
while IFS=$'\t' read -r file value; do printf '%s\n' "$value" | sudo tee "$file" >/dev/null; done < /home/sqringbench/sqring-t9-results/FULL/governors-before.tsv
```

If you changed turbo manually, record its old value before doing so and
restore it manually; no supplied script changes it. With the human's consent,
temporarily prevent suspend and, if required by the local benchmark policy,
screen locking; record and restore the previous settings. Neither supplied
script disables a security policy automatically. The human remains
responsible for restarting a stopped system Redis service if needed.

## Owner prepares the offline handoff

The owner first reviews and commits only the T9 kit and W2 harness on their
own machine, without licensed data or secrets, then uses a **clean checkout**:

```sh
mkdir -p /path/to/empty-handoff
bash scripts/make-t9-bundle.sh FULL_40_CHARACTER_SOURCE_SHA /path/to/empty-handoff
```

The builder fails on a dirty checkout, uncommitted SHA, excluded historical
paths, key material, or any reachable blob over 20 MiB. It prints checkout
and reachable-history paths, file sizes, and `SCAN-INSTRUCTIONS.txt`. Run an
installed gitleaks/trufflehog history scan if available, or the printed
high-confidence `git grep` fallback, then inspect every candidate privately.
The fallback cannot prove the bundle is secret-free. The owner manually reviews
`INCLUDED-PATHS.txt` and the bundle before sharing. The optional
`--single-commit-archive` flag also emits `sqring-t9-source.tar` and
`SOURCE-ARCHIVE-SHA.txt`. That archive is for inspection only: it has no Git
history or preregistration tag and **cannot** run the current T9 runner.
Send `sqring-t9.bundle` and this runbook only
through a private channel (USB or restricted Drive link). Send their values
from `SHA256SUMS`, plus source and prereg SHAs from `source.json`, in a
**separate** message. Do not send the Goal 12 cache or the owner's `.env`.

## Friend verifies and sets up

The friend should share `lscpu`, `uname -a`, free disk and RAM with the owner
first. A battery-powered or thermally constrained laptop may not qualify. The
human should be present for the first 30 minutes and agree to the projected
hours and cleanup before a full run.

Save pasted diagnostics into six files under one directory, then run the
read-only offline checker before setup:

```sh
lscpu > lscpu.txt
lscpu -p=CPU,CORE,SOCKET,ONLINE > lscpu-p.txt
uname -a > uname.txt
cat /proc/sys/kernel/io_uring_disabled > io-uring.txt
cat /proc/meminfo > meminfo.txt
df -Pk . > df.txt
bash scripts/friend-host-check.sh /path/to/the-six-files
```

Missing fields fail closed. `QUALIFIED` only means the pasted evidence meets
the static gates; live preflight and forced-io_uring tests are still required.
For a command preview that runs no setup, benchmark, sudo or file writes:

```sh
bash scripts/t9-run-local-linux.sh --dry-run pilot
bash scripts/t9-run-local-linux.sh --dry-run full
```

The preview prints source command templates for both branches, not expanded
CPU IDs, budgets or paths. It cannot guarantee that a live conditional branch
will take a particular path. Read the printed setup and preflight commands.

1. As the human, review the two files and confirm the out-of-band SHA-256s.
   The exact values in the next commands come from the **separate message**,
   never from the untrusted bundle alone:

   ```sh
   sha256sum sqring-t9.bundle T9-FRIEND-RUNBOOK.md
   git bundle verify sqring-t9.bundle
   ```

2. Ask approval before creating a dedicated user or running sudo. The human
   may create `sqringbench` and place the two handoff files in its home. Avoid
   granting passwordless sudo permanently; run `sudo -v` interactively just
   before setup and preflight. The setup script currently requires a valid
   sudo timestamp (`sudo -n true`) and may fail if it expires. A failure is
   a stop, not permission to edit or retry measurement code. If Git is not
   installed, ask approval to install it before cloning and record that
   environment-only change in `deviations.md`.

   ```sh
   sudo useradd -m -s /bin/bash sqringbench
   sudo install -d -o sqringbench -g sqringbench /home/sqringbench/sqring-t9-results
   sudo -u sqringbench git clone -b t9-friend-handoff /home/sqringbench/sqring-t9.bundle /home/sqringbench/sqring-t9
   sudo -u sqringbench git -C /home/sqringbench/sqring-t9 rev-parse HEAD
   sudo -u sqringbench git -C /home/sqringbench/sqring-t9 rev-parse 'prereg-2026-10-14^{commit}'
   ```

   Compare both commit IDs with the separate message; stop on mismatch. Before
   package installation, save the package inventory as the benchmark user:

   ```sh
   dpkg-query -W -f='${binary:Package}\n' | sort > /home/sqringbench/packages-before.txt
   ```

   Review the setup script; then, as that user, run:

   ```sh
   sudo -v
   cd /home/sqringbench/sqring-t9
   for file in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
     [ -r "$file" ] && printf '%s\t%s\n' "$file" "$(<"$file")"
   done > /home/sqringbench/governors-original.tsv
   systemctl is-active --quiet redis-server.service && {
     echo 'System Redis is active; stop and ask the human before setup.'; exit 2;
   }
   bash scripts/setup-linux-bench-host.sh /home/sqringbench/setup.txt
   # If the offline checker listed online SMT siblings, use its four candidate
   # pins below only after the human has reviewed the plan and approved sudo.
   # Replace 0,2,4,6 with the four IDs actually printed by the checker.
   bash scripts/t9-smt-isolation.sh plan 0,2,4,6 /home/sqringbench/smt-original.json
   # Human-approved, SMT hosts only:
   # bash scripts/t9-smt-isolation.sh offline 0,2,4,6 /home/sqringbench/smt-original.json
   bash scripts/bench-host-preflight.sh
   ```

   Preflight requires four distinct allowed physical cores, kernel >=6.1,
   `io_uring_disabled=0`, essential tools, and CPU affinity. It prints usable
   perf events; absent hardware counters are marked unavailable, not zero.
   An SMT-enabled x86 machine can qualify **only** when four pinned CPUs map
   to four different physical `(socket, core)` pairs and their sibling logical
   CPUs are offline. Merely pinning the benchmark processes does not keep the
   siblings idle; the preflight now fails if any sibling remains online. The
   human must approve offlining after reviewing `plan`. The exact original
   online states are saved *before* changes in `smt-original.json`. On every
   exit, including a failed preflight or abort, restore with the **same pins**:

   ```sh
   bash scripts/t9-smt-isolation.sh restore 0,2,4,6 /home/sqringbench/smt-original.json
   ```

   The operator checks the restored state in sysfs; retain the JSON until
   verified. A reboot may also restore CPUs, but is not the verification plan.
   The original governor
   values are in `/home/sqringbench/governors-original.tsv`; restore them
   after the session even if the runner's later snapshot captured an already
   changed `performance` state.
   Save its output. With the friend present, run the forced-io_uring correctness
   subset (the full `linux-verify.sh` contains longer diagnostics):

   ```sh
   cargo test --locked -p sqring-shard --no-default-features --features io-uring-runtime
   cargo test --locked -p sqring-persist --no-default-features --features io-uring-runtime
   ```

   The local runner repeats that subset and a forced-driver smoke test in its
   prepare stage. Any forced-driver failure stops; fallback is not accepted.

3. Record machine hygiene before each run: AC power, other users/processes,
   thermal/clock state, screen/suspend settings, kernel command line,
   microcode, distro, disks, and temperatures. Close browsers and other CPU
   workloads; do not disable somebody else's backup or service silently.
   The runner saves before/after host state and its CPU governor snapshot.

## Pilot first, then the gates

The human chooses `MAX_HOURS` and writes a JSON file of whole-minute **stage
ceilings**, not performance claims. Keys for the pilot: `prepare`, `aa-1`,
`aa-2`, `pilot-summary`. The last stage includes one planning Redis A/A pass,
reduced 1/16/64/256 sweep rows, and reduced profiler passes. The sum must fit
within `MAX_HOURS`; each stage
refuses to start if its allocation exceeds time remaining. Do not use the
example cloud budget file with `null` fields. The pilot is three paired
trials × 20,000 measured calls per path in each of two identical runs; it is
**not** preregistered evidence.

```sh
mkdir /home/sqringbench/sqring-t9-results/PILOT
cd /home/sqringbench/sqring-t9
sudo -v  # human approval, before the runner's preflight changes governors
bash scripts/t9-run-local-linux.sh /home/sqringbench/sqring-t9-results/PILOT \
  --max-hours MAX_HOURS --stage-budgets /home/sqringbench/pilot-budgets.json --pilot
```

Read `PILOT/pilot-estimate.json`. It extrapolates gateway A/A calls by the fixed
50× measured-call ratio and the separate post-gate W2 stage by 25×, Redis A/A
by 2×, reduced sweep calls by 15×, and reduced profiling by 10×. It includes
the observed prepare time and prints `projected_total_hours`. These are
planning extrapolations, **not guaranteed ceilings**; fixed costs and thermal
changes make the estimate uncertain. The runner refuses a pilot projecting
more than `--max-hours`. The human then sets conservative stage ceilings whose
sum fits the agreed maximum and explicitly approves the projected hours.
Do not shrink registered sample counts. A pilot that cannot support a credible
full-run allocation is a valid stopping point.

For the full run, the JSON keys are `prepare`, `aa-1`, `aa-2`, `noise`,
`w2`, `sweep`, `profile`. Use the same commit and machine; no code changes. Stage
output is saved immediately in `FULL/stages/<stage>/` and remains available
after a failure. Keep the owner informed of the pilot projection and maximum
hours before starting. Run inside tmux so a terminal disconnect does not kill
the benchmark:

```sh
mkdir /home/sqringbench/sqring-t9-results/FULL
tmux new -s sqring-t9
cd /home/sqringbench/sqring-t9
sudo -v  # obtain the human's approval before preflight/governor writes
bash scripts/t9-run-local-linux.sh /home/sqringbench/sqring-t9-results/FULL \
  --max-hours MAX_HOURS --stage-budgets /home/sqringbench/full-budgets.json \
  --full --pilot-receipt /home/sqringbench/sqring-t9-results/PILOT
```

The sequence is: prepare/preflight and forced io_uring → unchanged-build A/A
of the gateway workload and Redis, twice → A/A CV <=5% hard gate → a **separate**
preregistered W2 run (ten paired trials, each arm with 1,000 excluded warmups
and 300,000 measured calls; odd trials direct first, even trials gateway
first) → Redis closed-loop depth-one 1/16/64/256-connection sweep →
separate 10,000-call strace/perf passes and gateway flamegraph. A/A is **not
silently repeated** after a noisy result. The pinned independently built
Everything server is `2026.7.4`, `echo`, 256 ASCII characters, caching off.
No HNSW or licensed-data stage runs on this PC. This is a **partial T9**
diagnosis; do not call the whole T9 plan complete.

To abort from another terminal:

```sh
bash /home/sqringbench/sqring-t9/scripts/t9-run-local-linux.sh \
  --abort /home/sqringbench/sqring-t9-results/FULL
```

An abort or gate failure retains raw output and logs. Record the reason in
`deviations.md` and do not patch/retry without the owner's new instruction.

## Returning evidence and cleanup

On full success, the runner writes `FULL.tar.gz` and `FULL.tar.gz.sha256`
beside the results directory. It contains all raw CSV/JSON, manifests with
source and prereg SHAs, host state, logs, deviations, internal `SHA256SUMS`,
and stage status. Send the archive privately and send its SHA-256 by a second
channel. The friend's own analysis is not evidence; the owner runs
`scripts/verify-t9-return.sh` on a Mac against the raw archive and original
bundle, which re-checks hashes and reruns W2, A/A, Redis and profile summaries.

After the owner confirms receipt, the human restores CPU governor, turbo and
suspend settings and confirms Redis on port 6399 is gone. Compare package
inventory after with `/home/sqringbench/packages-before.txt`. Review the
package difference before any removal; do **not** blindly purge libraries
other users may need. If the benchmark user and all results are no longer
needed, the human may run these destructive cleanup commands after checking
the exact targets:

```sh
dpkg-query -W -f='${binary:Package}\n' | sort > /home/sqringbench/packages-after.txt
comm -13 /home/sqringbench/packages-before.txt /home/sqringbench/packages-after.txt
while IFS=$'\t' read -r file value; do printf '%s\n' "$value" | sudo tee "$file" >/dev/null; done < /home/sqringbench/governors-original.tsv
 # On an SMT host, restore siblings first using the exact pins saved above:
 # bash scripts/t9-smt-isolation.sh restore PINS /home/sqringbench/smt-original.json
redis-cli -h 127.0.0.1 -p 6399 ping  # should fail; investigate if it succeeds
sudo userdel -r sqringbench
# Optional, only after reviewing the package difference and dependencies:
# sudo apt-get purge PACKAGE_NAMES_APPROVED_BY_HUMAN
# sudo apt-get autoremove --dry-run
```

No cleanup command is run by the owner's Codex. Nothing from this PC should
be called a measured result until the owner verifies the return archive.
