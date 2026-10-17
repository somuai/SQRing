# Azure for Students T9 host preparation (2026-10-15)

This is a review-only provisioning plan; no Azure resource is created by
authoring or testing these scripts. T9 performance remains pending until a
student-credit host passes the existing Linux and A/A gates. The subscription
policy permits `uaenorth`, `southeastasia`, `austriaeast`, `centralindia`, and
`malaysiawest`. Read-only SKU checks showed an unrestricted D4ps_v6 in UAE
North and unrestricted D4ps_v5/D4pls_v5 in Southeast Asia. The permitted
`az vm list-usage -l REGION -o table` returned no quota rows, so a usable
four-vCPU quota is **not established**. The creation script requires the user
to supply independently verified **available** regional and family vCPUs
(limit minus current usage) before it can
run. SKU availability is not a reservation or capacity guarantee.

The [Azure Retail Prices API](https://prices.azure.com/api/retail/prices?currencyCode=USD&%24filter=armRegionName%20eq%20%27uaenorth%27%20and%20armSkuName%20eq%20%27Standard_D4ps_v6%27%20and%20priceType%20eq%20%27Consumption%27)
returned **USD 0.171 per hour** for UAE North D4ps v6 on-demand (meter
`D4ps v6`, not Spot) when checked 2026-10-15. For T9 `--max-hours H`, the
compute-only worst case is USD `0.171 × H`; at 12 hours this is **USD 2.052**.
The 64-GiB OS disk, public IP, egress, taxes, and any changed retail rate are
additional. The subscription's remaining student credit and expiry were not
read by the permitted CLI commands and must be checked by the user.

Choice: one Ubuntu 24.04 Arm64 VM in a new, fixed-name resource group; a
64-GiB OS disk; SSH public-key authentication; a dedicated NSG with only one
inbound SSH allow rule from the launching user's current IPv4 /32; no VM
identity; daily UTC auto-shutdown at an explicit user-chosen time. The scripts
print the intended spend and require an exact confirmation token. The user
must also set an independent local reminder and delete the entire resource
group afterward: Azure auto-shutdown deallocates compute but does not erase
disks or public IPs.

Alternatives rejected: using the Mac or a two-core/free VM for publishable
T9 timing; opening SSH to the internet; relying on guest `shutdown -h` as a
billing guard; and creating a VM before the subscription's actual quota and
credit balance are verified. The user remains responsible for credit-plan,
quota, actual launch, hourly result pulls, and final deletion. No Azure
action is run by Codex under this plan.
