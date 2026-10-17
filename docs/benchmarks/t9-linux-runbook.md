# T9 Linux runbook (prepared, not yet measured)

## Host decision: GitHub Actions and Azure for Students (2026-10-15)

**No T9 performance measurement has run.** This repository is private. GitHub's
standard `ubuntu-24.04-arm` runner for a private repository has **2 vCPUs,
8 GiB RAM, and 14 GiB SSD**, not the public-repository 4-vCPU/16-GiB shape.
It cannot meet T9's unchanged four-distinct-core and 20-GiB-free-disk
preflight. It can run Linux/forced-`io_uring` **correctness** jobs, but must
not produce an A/A noise floor, concurrency sweep, QPS, syscall-performance
comparison, or other T9 performance claim. Private-repository runner minutes
also consume the account's Actions allowance; check remaining minutes and
spending settings before dispatch. Do not change repository visibility merely
to obtain a larger runner.

**Azure is conditional, not qualified yet.** Microsoft's documentation says
`Standard_D4ps_v5` (Ampere Altra) and `Standard_D4ps_v6` (Cobalt 100) each
have four vCPUs, 16 GiB RAM, and an entire physical core per vCPU. They are
non-burstable VM series, but ordinary VMs on a **shared physical host**, not
exclusive Dedicated Hosts. The subscription's permitted regions, SKU
restrictions, regional and family quotas, capacity, kernel, `io_uring`
policy, CPU affinity, governor control, disk space, and price remain
**unverified**. A visible SKU is not proof that a VM can be deployed. Azure
for Students may be unable to provision either size; do not upgrade the
subscription or remove its spending limit merely to run T9. Check the actual
credit balance and expiry first. Microsoft says Azure for Students credit is
limited and the subscription is disabled when exhausted unless upgraded;
verify the spending limit is active on *this* subscription before assuming
that no card charge is possible.

**Operator-only five-minute eligibility check (no VM creation):**

1. In the Azure portal, select the Azure for Students subscription. Check
   **Cost Management + Billing > Credits** or the **Azure Sponsorships**
   balance page for credit remaining and expiry; check **Subscriptions >
   subscription > Spending limit** and do not remove it. Under **Policy >
   Assignments**, inspect any **Allowed resource deployment regions** policy.
   The exact portal menu can vary by tenant; absence of this assignment is
   not proof of unrestricted regions.
2. For every permitted region, inspect **Subscriptions > subscription >
   Usage + quotas** for at least four *available* Total Regional vCPUs and
   four available vCPUs in the corresponding `Dpsv5` or `Dpsv6` family.
   These are separate quota checks. The portal's VM creation size picker is
   the final subscription-specific availability check.
3. Optionally, in Azure Cloud Shell (you run this yourself, in the correct
   subscription), inspect usage and candidate SKUs with these read-only
   commands (replace `REGION` with `uaenorth` or `southeastasia`):

   ```sh
   az account show --query '{name:name,id:id,state:state}' -o json
   az vm list-usage -l REGION --query "[].{Quota:name.localizedValue,Current:currentValue,Limit:limit}" -o table
   az vm list-skus -l REGION --resource-type virtualMachines --all --size Standard_D4ps --query "[?name=='Standard_D4ps_v5' || name=='Standard_D4ps_v6'].{Name:name,Restrictions:restrictions,Locations:locations}" -o json
   az vm list-skus -l REGION --resource-type virtualMachines --all --size Standard_D4pls_v5 --query "[?name=='Standard_D4pls_v5'].{Name:name,Restrictions:restrictions,Locations:locations}" -o json
   ```

   Read `Current` and `Limit` and calculate `Limit - Current`; require at
   least four free in both the `Total Regional vCPUs` row and the family row
   matching the selected SKU (`DPSv6`, `DPSv5`, or `DPLSv5`). An absent quota
   row or empty result means **unverified**, not zero or available. A SKU is
   eligible only if the exact name appears in the chosen region and
   `restrictions` is empty/`None`; `--all` includes restricted SKUs. The
   earlier read-only inventory found UAE North `Standard_D4ps_v6`, Southeast
   Asia `Standard_D4ps_v5`, and Southeast Asia `Standard_D4pls_v5` without
   listed restrictions; your subscription's quota, present capacity, and
   ability to deploy remain unverified. Microsoft's Dpsv5/Dpsv6 docs specify
   4 vCPUs/16 GiB and one physical core per vCPU for the 4-core Arm sizes.
   D4pls v5 is the lower-memory 4-vCPU/8-GiB option; confirm its actual
   topology with `lscpu` after launch and pass every preflight gate. Do not
   substitute B-series or an unverified x86 size.

**If a qualifying Azure size is actually available, you perform setup:**
On 2026-10-15, this subscription's read-only policy listed UAE North,
Southeast Asia, Austria East, Central India, and Malaysia West. `az vm
list-skus` showed unrestricted `Standard_D4ps_v6` in UAE North and
unrestricted `Standard_D4ps_v5` / `Standard_D4pls_v5` in Southeast Asia.
However, `az vm list-usage -l REGION -o table` returned **no quota rows in
all five regions**. That does not establish four available regional or
family vCPUs, so T9 is still pending. The review-only
[`azure-create-t9-vm.sh`](../../scripts/azure-create-t9-vm.sh) refuses to run
without operator-entered regional and family quotas of at least four;
[`azure-delete-t9.sh`](../../scripts/azure-delete-t9.sh) prints the group
contents and demands confirmation before deletion. Neither has been run.
The [Azure Retail Prices API](https://prices.azure.com/api/retail/prices?currencyCode=USD&%24filter=armRegionName%20eq%20%27uaenorth%27%20and%20armSkuName%20eq%20%27Standard_D4ps_v6%27%20and%20priceType%20eq%20%27Consumption%27)
returned USD 0.171/hour for UAE North D4ps v6 on-demand on that date;
`--max-hours 12` means at most USD 2.052 in **compute** at that rate, plus
disk, public IP, egress, and possible taxes. Verify the current rate and
student-credit balance before any launch.

create a dedicated T9 resource group; choose Ubuntu 24.04 arm64 and an OS disk
of at least 64 GiB. This is a provisioning recommendation, not a measured
consumption figure: Rust release artifacts, C++ dependencies, package caches,
and raw stage outputs can fill a smaller default disk. The prepare stage still
requires 20 GiB *free after setup*; verify it on the actual VM. Allow inbound SSH
only from your current public IP `/32`; avoid opening MCP, Redis, or profiler
ports. Record the Azure portal's estimated VM, disk, and public-IP costs and
the credit balance. Enable **VM > Operations > Auto-shutdown** immediately,
select a same-day time and time zone, and verify the setting. A guest-OS
`shutdown -h` normally leaves an Azure VM **Stopped (Allocated) and still
compute-billed**; do not use AWS's OS-shutdown/terminate guard as an Azure
substitute. At finish, pull outputs to the SSD, delete the **entire T9
resource group**, then verify its VM, disks, public IP, and any snapshots
are gone. Azure budgets and auto-shutdown are safeguards, not a guaranteed
hard cost cap.

The prepared Azure adapter is `scripts/t9-run-azure.sh`. It runs the **same**
T9 stages, Linux preflight, pinned-core assignments, forced-`io_uring` smoke,
A/A CV <=5% hard gate, `--max-hours`, per-stage time and disk gates, and raw
stage archiving as AWS. It has **no AWS-only call in its path**. You supply the
size, Region, actual hourly quote, and an epoch for the Azure portal
Auto-shutdown time, and explicitly attest that you verified that schedule.
The script cannot query or prove the portal setting; the manifest records
`azure-portal-autoshutdown-operator-attested` and
`provider_shutdown_policy_verified_by_runner=false` (also false for the
operator-verified EC2 termination policy). It refuses an absent, expired, or
more-than-24-hours-away deadline, and stops a stage that cannot fit before
30 minutes prior to the deadline. The full run requires the completed pilot's
receipt from the **same VM boot and exact source SHA**. Both artifacts retain
the label `Azure VM, shared host`; this is not bare metal. No Azure T9 result
exists yet, and successful deployment, portal guard, kernel, perf access,
preflight, runtime budget, and A/A noise qualification all remain unverified.

**Azure operator sequence, only after SKU/quota/credit checks pass:**

1. Create a dedicated SSH key locally if needed:
   `ssh-keygen -t ed25519 -f "$HOME/.ssh/sqring_t9_azure" -C sqring-t9-azure`.
   Keep its private half private. In Azure Portal choose **Virtual machines >
   Create > Azure virtual machine**, the confirmed region and SKU, Ubuntu
   24.04 Arm64, SSH public-key authentication, new resource group
   `sqring-t9-rg`, and an OS disk of at least 64 GiB. Use an NSG with exactly
   one inbound allow rule: TCP/22 from your current public IPv4 `/32`; add no
   MCP, Redis, or profiler ports. Do not attach a managed identity/role. Tag
   the VM `purpose=sqring-t9` and `created_date=YYYY-MM-DD`. The
   `azure-create-t9-vm.sh` helper is review-only and has not been run.

   Immediately turn on **VM > Operations >
   Auto-shutdown**, set a same-day time and time zone, and verify it in the
   portal. On your Mac, add two local reminders: pull results **60 minutes**
   and **15 minutes** before that time. The reminders are an operator action;
   the runner does not create or verify them. Do not use guest-OS shutdown
   as a cost guard. Record the VM resource group for deletion.
2. Before connecting, check that the VM public IP still matches the NSG
   source `/32`; after an ISP/public-IP change, SSH will fail until you update
   the NSG source rule in the portal. These are the read-only IP lookup and
   SSH login commands:

   ```sh
   az vm show -d -g sqring-t9-rg -n sqring-t9-vm --query publicIps -o tsv
   ssh -i "$HOME/.ssh/sqring_t9_azure" bench@VM_PUBLIC_IP
   ```

   On first login use a clean, reviewed, locally committed checkout; do not
   copy or run AWS `start-bench-timer.sh`. Keep Goal 12 v3 cache and manifest
   outside Git. In order, install pinned dependencies, run the forced-driver
   preflight, then start only the pilot:

   ```sh
   git clone git@github.com:somuai/SQRing.git ~/SQRing
   cd ~/SQRing
   bash scripts/setup-linux-bench-host.sh "$HOME/t9-host-setup.txt"
   source "$HOME/.cargo/env"
   ulimit -n 8192
   bash scripts/bench-host-preflight.sh
   cp scripts/t9-stage-budgets.example.json "$HOME/t9-stage-budgets.json"
   ```

   Setup requires passwordless `sudo -n true`; if that fails, stop and resolve
   the operator account rather than weakening the script. Preflight enforces
   kernel, four distinct physical cores, forced `io_uring`, and other host
   gates.
3. In a fresh SSH shell, set values from your actual Azure VM and portal:

   ```sh
   cd ~/SQRing
   source "$HOME/.cargo/env"
   ulimit -n 8192
   export T9_INSTANCE_TYPE='Standard_D4ps_v5' # or the actually deployed size
   export T9_REGION='REPLACE_WITH_ACTUAL_REGION'
   export T9_HOURLY_PRICE_USD='REPLACE_WITH_PORTAL_QUOTE'
   export T9_AZURE_AUTOSHUTDOWN_CONFIRMED=1 # only after verifying in portal
   export T9_AZURE_AUTOSHUTDOWN_EPOCH='REPLACE_WITH_UTC_UNIX_EPOCH'
   export T9_CREDIT_BALANCE_USD='REPLACE_WITH_CURRENT_CREDIT_BALANCE'
   export T9_MAX_HOURS='REPLACE_WITH_HOURS_BEFORE_AUTOSHUTDOWN_RESERVE'
   bash scripts/t9-run-azure.sh "$HOME/sqring-t9-azure-pilot" --pilot \
     --max-hours "$T9_MAX_HOURS" --stage-budgets "$HOME/t9-stage-budgets.json" \
     --credit-balance "$T9_CREDIT_BALANCE_USD"
   ```

   Review every allocation in `$HOME/t9-stage-budgets.json` before this
   pilot. The epoch must correspond to the
   **portal's actual configured date/time**, converted to UTC; check it with
   `date -u -d "@$T9_AZURE_AUTOSHUTDOWN_EPOCH"` on Ubuntu. The pilot is
   planning-only and may fail on a small stage allocation. Pull its outputs
   before continuing. Do not treat it as a T9 result.
4. If the pilot completes, A/A projection and available credit/time are
   acceptable, and the same VM is still up, copy the external Goal 12 v3
   cache and manifest. Set `T9_GOAL12_V3_CACHE` and
   `T9_GOAL12_V3_MANIFEST` to their **VM paths**, then run:

   ```sh
   bash scripts/t9-run-azure.sh "$HOME/sqring-t9-azure-full" \
     --pilot-receipt "$HOME/sqring-t9-azure-pilot" \
     --max-hours "$T9_MAX_HOURS" --stage-budgets "$HOME/t9-stage-budgets.json" \
     --credit-balance "$T9_CREDIT_BALANCE_USD"
   ```

   The full runner checks the receipt's provider, size, Region, tenancy,
   source SHA, and boot ID. Any mismatch refuses the run. A/A CV >5% stops
   before the sweep unless explicitly overridden for **exploration only**.
5. On the Mac, use the existing `scripts/pull-results.sh --watch` every
   hour with the Azure SSH destination, full output path, SSD destination,
   and SSH key. The SSD must be mounted **writable** for this later transfer;
   the current read-only mount used for local recall inspection is not a
   transfer destination. Do a final pull before Auto-shutdown. Then delete the entire
   T9 Azure resource group and verify VM, disks, public IP, and snapshots
   are gone. Neither Auto-shutdown nor a budget email guarantees zero cost.

**Stage-specific disk floors:** the preflight still checks Linux, kernel,
four distinct physical cores, `io_uring`, tools, and governor, but no
longer applies a single 20-GiB free-space gate. Immediately before each
stage, `scripts/t9-stage-disk.sh` checks free space on the actual build and
output filesystems. If both paths share a filesystem, the two floors are
added. The stage refuses to start if it cannot fit; earlier completed
stage directories are never deleted to make space.

| Stage | Build-filesystem floor | Output-filesystem floor | Same-filesystem floor |
| --- | ---: | ---: | ---: |
| prepare (npm, Cargo release builds, Redis smoke) | 18 GiB | 2 GiB | 20 GiB |
| A/A repetition 1 | 0 | 2 GiB | 2 GiB |
| A/A repetition 2 | 0 | 2 GiB | 2 GiB |
| pilot summary or A/A noise analysis | 0 | 0.25 GiB | 0.25 GiB |
| Redis concurrency sweep | 0 | 2 GiB | 2 GiB |
| syscall/perf/flamegraph profiling | 0 | 1 GiB | 1 GiB |
| HNSW synthetic and v3-cache sweep | 0 | 1 GiB | 1 GiB |

These are **conservative configured minimum free-space floors**, not
measured output sizes, exact disk forecasts, or replacements for runtime
write-error detection. The first real pilot may show they need adjustment;
any change must be dated and reviewed before a full run. The 20-GiB
initial floor is preserved for `prepare` on a shared filesystem, then
space is checked again before each later stage. The core-count,
forced-driver, and A/A gates are unchanged. The runner rejects an externally
set `CARGO_TARGET_DIR` so the build floor applies to the actual `target/`
filesystem in the checkout.

Sources: [GitHub hosted runner sizes and private-repo billing](https://docs.github.com/en/actions/reference/runners/github-hosted-runners),
[Dpsv5 specifications](https://learn.microsoft.com/en-us/azure/virtual-machines/sizes/general-purpose/dpsv5-series),
[Dpsv6 specifications](https://learn.microsoft.com/en-us/azure/virtual-machines/sizes/general-purpose/dpsv6-series),
[subscription-aware SKU listing](https://learn.microsoft.com/en-us/cli/azure/vm#az-vm-list-skus),
[SKU restrictions](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/error-sku-not-available),
[regional vCPU quotas](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/error-resource-quota),
[Azure for Students balance](https://learn.microsoft.com/en-us/azure/education-hub/faq),
[spending-limit behavior](https://learn.microsoft.com/en-us/azure/cost-management-billing/manage/spending-limit),
[VM states and billing](https://learn.microsoft.com/en-us/azure/virtual-machines/states-billing),
[portal auto-shutdown](https://learn.microsoft.com/en-us/azure/virtual-machines/auto-shutdown-vm).

## AWS path (existing, not launched)

Target: Ubuntu 24.04 **arm64** on EC2 `c7g.xlarge` in **eu-north-1
(Stockholm)**, On-Demand and shared tenancy. AWS lists four Graviton3 cores,
one hardware thread per core, and 8 GiB RAM for this size. These are four
cores exposed to the VM, **not an exclusive Dedicated Host or bare-metal
machine**. Label every result `cloud VM, shared host`; the A/A CV gate must
qualify this particular VM before interpreting driver gaps. A shared GitHub
runner or Docker Desktop VM is not a substitute. `c7g.xlarge` is non-burstable.
The preflight requires four distinct allowed cores and working `io_uring`.
If the VM exposes CPU governor controls, it sets `performance` and the
operator must restore the previous setting later. If controls are hidden,
record `unavailable` and rely on the A/A noise gate. It probes hardware and
software `perf` events; missing hardware counters are recorded, not invented.
Do not use a host with production Redis data: T9 runs `FLUSHDB` on its own
fixed port 6399.

**Cost/credit gate before launch:** In the AWS console, open **Console Home >
Cost and Usage** to read the current **Free/Paid plan**. Open **Billing and
Cost Management > Credits** to read each credit's **Amount remaining** and
**Expiration date**; note whether its terms cover EC2. The Free plan limits
service/instance access; `c7g.xlarge` is not on AWS's published
Free-Tier-eligible EC2 list; the operator reports that this account requires
Paid plan for `c7g.xlarge`. **Do not upgrade automatically**. First read the
actual balance, expiry,
eligibility, and estimated full cost. The console's **Upgrade plan** action
keeps eligible unexpired credits but switches the account to **pay-as-you-go
for uncovered or over-credit usage**. With a zero-card-spend requirement,
Paid-plan launch remains a financial risk. A Budgets email, the OS shutdown
timer, and the T9 runtime limit are layered safeguards, **not a billing hard
cap**. Do not upgrade or launch unless you personally accept that residual
risk; there is no agent authorization to upgrade or spend. An external
price listing suggests **USD 0.1547/hour** for Linux On-Demand `c7g.xlarge`
in Stockholm, but I could not verify that quote from the AWS account's own
pricing display; **enter the current EC2 launch/Calculator quote** as
`T9_HOURLY_PRICE_USD`. This is compute only: EBS, public IPv4, transfer, and
tax may add cost. The pilot multiplies your entered hourly quote by its
measured and projected wall time; it does not claim a full T9 cost.

**AWS console setup (you perform it; no agent cloud actions):**

1. Select `Europe (Stockholm) / eu-north-1`. Complete the plan-and-credit
   checks above **before** any Paid-plan upgrade. In **Service Quotas > AWS
   services > Amazon EC2**, search **Running
   On-Demand Standard (A, C, D, H, I, M, R, T, Z) instances**. Confirm at
   least four unused vCPUs in Stockholm (AWS documents a default quota of
   five, but your account's actual quota can differ).
2. Open **Billing and Cost Management > Budgets > Create budget**. Select a
   **daily cost budget**, set an amount below the credits you are willing to
   use that day, add an **actual-cost** email alert, and confirm the email.
   Budgets can lag billing by hours; check Billing/Credits manually before
   and during the run. A daily budget resets daily and does not terminate EC2.
3. Open **EC2 > Key Pairs > Create key pair** in Stockholm. Use a unique
   T9-only name, ED25519, `.pem`, and save the private key outside this repo
   with mode `0600`. Never upload it to Git or the instance.
4. Open **EC2 > Security Groups > Create security group** in the chosen VPC.
   Add exactly one inbound rule: SSH/TCP 22 from **My IP** (`your-current-public-IP/32`).
   Remove any `0.0.0.0/0` or `::/0` SSH rule. Do not expose Redis (6399), MCP,
   or profiler ports. Outbound HTTPS must work for setup; restrict further
   only if you can still install the pinned dependencies.
5. Open **EC2 > Instances > Launch instances**. Choose a verified Ubuntu
   24.04 **arm64** AMI, `c7g.xlarge`, **On-Demand**, shared tenancy, the T9
   key and security group. Use an encrypted gp3 root EBS volume sized for
   at least 20 GiB *free* after setup (recommend an OS disk of at least
   64 GiB; verify the EBS price separately),
   and set **Delete on termination = Yes**. Under **Advanced details > Shutdown
   behavior**, choose **Terminate**, not Stop; leave termination protection
   off. Under **Advanced details > Metadata version**, require **IMDSv2**;
   select **no IAM instance profile/role**.
   Use an auto-assigned public IPv4 for SSH, not an Elastic IP. Review the
   launch-page hourly estimate and credit eligibility before clicking Launch.
6. Record instance ID, public IP, AMI ID, root-volume ID, Region, exact
   displayed USD/hour compute price, credit balance and launch time in your
   private operator notes. SSH as `ubuntu` using your key; verify `uname -m`
   returns `aarch64`. **As your first setup command**, run
   `bash /home/ubuntu/start-bench-timer.sh 720` on the instance; it invokes
   `sudo shutdown -h +720` and saves the deadline. Do this before apt,
   compilation, or benchmark work. In the EC2 console, verify the instance's
   **Actions > Instance settings > Change shutdown behavior** still shows
   **Terminate**. A reboot cancels the scheduled OS shutdown; the runner
   detects the changed boot ID and refuses to resume until you run the
   timer script again and verify the EC2 setting. Then run setup and preflight below. Shutdown will
   irreversibly delete a root volume configured for deletion; pull raw
   output regularly and never rely on the instance as the only copy.
7. After copying all raw outputs back, **terminate** the instance (do not
   merely stop it), confirm the root EBS volume was deleted, and delete any
   preserved data volumes, unused Elastic IPs, and snapshots made for T9.
   Check Billing/Credits again for delayed charges. Delete the T9-only
   security group and key pair if no longer needed; keep the local key only
   as long as needed for review.

AWS source links: [C7g specifications](https://docs.aws.amazon.com/ec2/latest/instancetypes/co.html),
[Free/Paid plans](https://docs.aws.amazon.com/awsaccountbilling/latest/aboutv2/free-tier-plans.html),
[Free-Tier-eligible EC2 types](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-free-tier-usage.html),
[vCPU quotas](https://docs.aws.amazon.com/ec2/latest/instancetypes/ec2-instance-quotas.html),
[EC2 launch wizard](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-launch-instance-wizard.html),
[shutdown behavior](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/Using_ChangingInstanceInitiatedShutdownBehavior.html),
[plan and credits](https://docs.aws.amazon.com/awsaccountbilling/latest/aboutv2/free-tier-FAQ.html),
[Budgets alert lag](https://docs.aws.amazon.com/cost-management/latest/userguide/budgets-managing-costs.html),
[EBS deletion](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/preserving-volumes-on-termination.html),
[public IPv4 charges](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/using-instance-addressing.html).
The indicative external Stockholm price is from
[DoiT](https://www.doit.com/compute/compute/aws/eu-north-1/c7g.xlarge),
not an AWS account quote.

## From the Mac, after reviewing and committing the T9 files locally

The run script requires a clean committed source tree. This kit may be
committed locally after review; do not push, tag or connect to the host
without separate authorization. Export a clean local clone at the
reviewed T9 commit so unrelated uncommitted workspace files are not copied
to AWS. Replace the SSH destination, AWS
console price, and balance below; never paste passwords or private keys into
chat. Copy only the timer script first and start its timer **before** the
rest of the setup. Do not reset that timer for the full run.

```sh
cd /Users/soumyajitghosh/Downloads/SQRing
git status --short
export T9_EXPORT_DIR="$(mktemp -d)"
git clone --no-hardlinks . "$T9_EXPORT_DIR/SQRing"
git -C "$T9_EXPORT_DIR/SQRing" status --short
export T9_SSH_KEY='/absolute/path/to/downloaded-t9-key.pem'
chmod 600 "$T9_SSH_KEY"
export T9_HOST='ubuntu@REPLACE_WITH_EC2_PUBLIC_IP'
scp -i "$T9_SSH_KEY" scripts/start-bench-timer.sh "$T9_HOST:/home/ubuntu/start-bench-timer.sh"
ssh -i "$T9_SSH_KEY" "$T9_HOST" 'bash /home/ubuntu/start-bench-timer.sh 720'
ssh -i "$T9_SSH_KEY" "$T9_HOST" 'mkdir -p ~/SQRing'
rsync -e "ssh -i $T9_SSH_KEY" -az --exclude '/target/' --exclude '.DS_Store' "$T9_EXPORT_DIR/SQRing/" "$T9_HOST:SQRing/"
ssh -i "$T9_SSH_KEY" "$T9_HOST" 'cd ~/SQRing && bash scripts/setup-linux-bench-host.sh "$HOME/t9-host-setup.txt"'
cp scripts/t9-stage-budgets.example.json "$HOME/t9-stage-budgets.json"
# Edit every null in the copy to your own positive whole-minute safety allocation.
# The allocations are not benchmark measurements; leave the committed example unchanged.
rsync -e "ssh -i $T9_SSH_KEY" -az "$HOME/t9-stage-budgets.json" "$T9_HOST:/home/ubuntu/t9-stage-budgets.json"
```

The operator allocation file must include `prepare`, `aa-1`, `aa-2`,
`pilot-summary`, `noise`, `sweep`, `profile`, and `hnsw`. Pilot uses the first
four; full run uses all except `pilot-summary`. `--max-hours` is mandatory.
The runner refuses a stage when its whole allocation does not fit before
the earlier of its `--max-hours` deadline and **30 minutes before** the
saved OS shutdown deadline. Each external command is additionally bounded
by its stage's remaining allocation. These are safety ceilings, not
forecasts; too-small allocations produce an incomplete, retained run.

Do not reuse a nonempty output directory. If an interrupted run leaves partial
CSV/JSON, preserve it and choose a fresh output directory for any authorized
retry. Never replace a failed trial. The setup script installs exactly the
Rust toolchain specified by `rust-toolchain.toml` and flamegraph 0.6.14; the
T9 script installs the pinned Everything 2026.7.4 package before timing.
It uses the repository's committed `tests/fixtures/mcp-everything/package-lock.json`
through `npm ci`, so transitive package versions are pinned too.
The Goal 12 v3 cache and manifest are copied separately from the T7 Shield into
the host's home directory, never into the Git checkout. The cache contains
dataset-derived embeddings; do not commit or publish it. The run records the
SHA-256s, row count, model and dimensions in `hnsw-goal12-v3-source.json` and
the result artifact. A missing or incompatible manifest stops the run.
If `perf stat` hardware counters are blocked by the VM, preflight reports
which events are unavailable and the profiler uses available software events
plus `strace`. If the flamegraph's sampling event is also unavailable, its
failure log is retained and no flamegraph claim is made. The scripts do not
weaken kernel profiling restrictions automatically; do not change host-wide
`perf_event_paranoid` merely to make a cloud VM pass T9.

Before copying the Goal 12 cache or funding a full run, the operator runs
`bash scripts/t9-run.sh "$HOME/sqring-t9-pilot-2026-10-14" --pilot ...` on the
qualified host with the same `T9_PROVIDER`, `T9_INSTANCE_TYPE`, `T9_REGION`,
`T9_TENANCY`, and user-supplied `T9_HOURLY_PRICE_USD` settings. This runs
two gateway A/A repetitions with **three paired trials of
20,000 measured calls per path**, then stops. It does not require the Goal 12
cache and does not run the Redis sweep, profiles, HNSW, or soak. Its
`pilot-estimate.json` scales observed gateway wall time by measured-call count
and prints a compute-only planning estimate using the hourly USD quote you
passed in, plus a separate one-hour-soak lower bound. The remaining T9 stages
are unmeasured; it cannot
provide an exact total runtime or a publishable noise/performance result.
Pilot and full runs need fresh, different output directories.

On the host, an explicit pilot invocation is:

```sh
cd ~/SQRing
source "$HOME/.cargo/env"
ulimit -n 8192
export T9_PROVIDER=aws T9_INSTANCE_TYPE=c7g.xlarge T9_REGION=eu-north-1 T9_TENANCY=shared
export T9_HOURLY_PRICE_USD='REPLACE_WITH_AWS_CONSOLE_QUOTE'
export T9_CREDIT_BALANCE_USD='REPLACE_WITH_CURRENT_CREDITS'
export T9_MAX_HOURS='REPLACE_WITH_RUNNER_HOURS_WITHIN_TIMER'
bash scripts/bench-host-preflight.sh
bash scripts/t9-run.sh "$HOME/sqring-t9-pilot-2026-10-14" --pilot \
  --max-hours "$T9_MAX_HOURS" --stage-budgets "$HOME/t9-stage-budgets.json" \
  --credit-balance "$T9_CREDIT_BALANCE_USD"
```

The pilot estimator also accepts `--hourly-price`, `--credit-balance`, and
`--max-hours` directly. It prints `max-hours × price` as a **compute-only
ceiling for this runner invocation** and warns if that exceeds 10% of the
operator-reported credit balance. It cannot include setup time before the
runner, EBS, IPv4, transfer, taxes, or delayed billing. Inspect the pilot's
measured gateway runtime before choosing the full-run allocations.

Only after reviewing the pilot, copy the external Goal 12 v3 input and run
the full condition on the **same still-running instance**. Recheck credits
and the remaining shutdown time first; update the reported balance. The
runner will not reset the shutdown timer.

```sh
# On the Mac:
ssh -i "$T9_SSH_KEY" "$T9_HOST" 'mkdir -p ~/sqring-goal12-v3-input'
rsync -e "ssh -i $T9_SSH_KEY" -az --checksum '/Volumes/T7 Shield/SQRing-goal12/results/qwen3-embedding-0.6b-v3/embedding-cache.jsonl' "$T9_HOST:sqring-goal12-v3-input/"
rsync -e "ssh -i $T9_SSH_KEY" -az --checksum '/Volumes/T7 Shield/SQRing-goal12/results/qwen3-embedding-0.6b-v3/run-manifest.json' "$T9_HOST:sqring-goal12-v3-input/"

# On the instance, after setting the same T9_* variables shown for the pilot:
export T9_GOAL12_V3_CACHE="$HOME/sqring-goal12-v3-input/embedding-cache.jsonl"
export T9_GOAL12_V3_MANIFEST="$HOME/sqring-goal12-v3-input/run-manifest.json"
bash scripts/t9-run.sh "$HOME/sqring-t9-raw-2026-10-14" \
  --pilot-receipt "$HOME/sqring-t9-pilot-2026-10-14" \
  --max-hours "$T9_MAX_HOURS" --stage-budgets "$HOME/t9-stage-budgets.json" \
  --credit-balance "$T9_CREDIT_BALANCE_USD"
```

While either run is active, use a **second Mac terminal** for hourly pulls:

```sh
bash scripts/pull-results.sh --watch "$T9_HOST" \
  '/home/ubuntu/sqring-t9-raw-2026-10-14' \
  '/Volumes/T7 Shield/SQRing-t9-raw-2026-10-14' "$T9_SSH_KEY"
```

Use the pilot directory name instead for pilot pulls. Run the same command
without `--watch` once more **before** the shutdown timer fires, then inspect
the copied manifests and raw files. `rsync` never uses `--delete`. Termination
may cut a transfer short; do not treat a partial file as a completed result.

## Order and interpretation

1. Host preflight records kernel, allowed core topology, governor availability
   and usable `perf` software/hardware counters. It assigns distinct cores to Redis, client
   driver, load generator, and Everything upstream. Source SHA, protocol tag
   SHA, binary SHA-256s, AWS instance type, Region, shared tenancy, user-supplied
   USD/hour compute price, kernel and arch
   are retained in the raw manifest and copied into JSON results.
2. A/A: two full W2 direct/gateway runs, each with the pre-registered ten
   paired trials and 300,000 measured requests per arm/trial. Two unchanged
   Goal 11 Redis comparison runs follow on the same build/host. The A/A report
   gives sample CV and run-to-run median difference. A CV above 5% exits
   nonzero **before the sweep**. The only override is an explicit
   `--allow-noisy` argument to `t9-run.sh`; that marks the A/A artifact as
   overridden and cannot support a stable-winner claim. A/A happens before
   the sweep.
3. The Redis sweep uses 1/16/64/256 connections, at least 300,000 completed
   requests per driver/point, one in-flight request per connection. This is
   closed-loop, **not** an open-loop or pipelined result. A crossover is only
   located between tested connection counts, never interpolated exactly.
   In this RESP2 client comparison, the SQRing/Tokio process is also its own
   load generator; it cannot be pinned to a *separate* load-generator core.
   Redis and the client are pinned to distinct physical cores. The gateway
   A/A condition does use three separately pinned processes (Python client,
   gateway, upstream); the fourth core is reserved for Redis. Do not describe
   the RESP2 row as a three-process setup.
4. `strace -c` and any available `perf stat` events run on separate
   10,000-request, one-driver
   profiles. Counts include startup and 100 warmups, so normalized counts
   are upper-bound process-level diagnostics rather than isolated syscall
   costs of the timed request alone. Missing hardware counters are reported
   as unavailable; software events are used when accessible. The gateway
   flamegraph is a separate 10,000-call profile; if sampling is blocked by
   the VM, retain the failure log and report the flamegraph as unavailable.
   Inspect whether upstream child samples are included
   before attributing a hot stack to SQRing. None of these profiled latencies
   replace uninstrumented benchmark rows.
5. HNSW runs three predeclared 10,000-record variants with Goal 10's
   deterministic 1,536-dimensional fixture and exact cosine oracle. It then
   repeats the same M, efConstruction (`expansion_add`) and efSearch
   (`expansion_search`) tuples on 10,000 real 1,024-dimensional Goal 12 v3
   cache vectors, using the next 20 distinct rows as disjoint queries. Both
   artifacts report recall@10 against exact cosine search for each tuple.
   The real-cache condition is an ANN geometry diagnostic, not a labelled
   retrieval-quality score. No production parameters change. The existing
   production equivalents are M=16, expansion_add=256, and
   expansion_search=512. T9 changes no registered hypothesis or threshold;
   a motivated fix must be re-measured under the original conditions.

The requested diagnosis of environment noise vs workload shape vs
implementation cost is written **after** inspecting all raw outputs. No
numbers or winner claims are present in this preparation document.

## 2026-10-17 Azure student-offer outcome

**T9 pending: quota not granted.** The request for four Dpsv6-family vCPUs in
UAE North, `70c3bd8a-cb9d-4177-9cad-748e3866abe2`, was submitted on
2026-10-16 at 07:05:56 UTC and reached `Failed` with
`ResourceNotAvailableForOffer`; it was not left awaiting review. The latest
read-only checks of UAE North, Southeast Asia, Austria East, Central India,
and Malaysia West each returned Total Regional vCPUs limit/usage/headroom
`6/0/6`, but `0/0/0` for each checked Dpsv6, DPSv5, DPLSv5, and Dpldsv6
family. A read-only Support-ticket API request returned `Forbidden`. No VM
was created, no paid-plan upgrade was made, and no dedicated-host T9 or W2
performance measurement was run. The historical forced-`io_uring` Linux CI
result remains correctness evidence only. Retain the kit for a qualifying
host; do not substitute a burstable or fewer-than-four-core VM.
