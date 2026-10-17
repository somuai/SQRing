#!/usr/bin/env bash
# REVIEW-ONLY: this script creates billable Azure resources when the USER runs it.
set -euo pipefail

usage() {
  echo 'Usage: azure-create-t9-vm.sh --region REGION --size SKU --ssh-public-key PATH --shutdown-utc HHMM --regional-available-vcpus N --family-available-vcpus N --confirm-create CREATE-SQRING-T9' >&2
  exit 2
}

region='uaenorth'
size='Standard_D4ps_v6'
family_label='Dpsv6'
group='sqring-t9-rg'
vm='sqring-t9-vm'
trap 'echo "Provisioning failed or was interrupted. Check $group in Azure Portal; delete it if unused. Auto-shutdown may not yet be configured." >&2' ERR
ssh_key=''
shutdown=''
regional_available=''
family_available=''
confirmation=''
while (($#)); do
  case "$1" in
    --region) region="${2:-}"; shift 2 ;;
    --size) size="${2:-}"; shift 2 ;;
    --ssh-public-key) ssh_key="${2:-}"; shift 2 ;;
    --shutdown-utc) shutdown="${2:-}"; shift 2 ;;
    --regional-available-vcpus) regional_available="${2:-}"; shift 2 ;;
    --family-available-vcpus) family_available="${2:-}"; shift 2 ;;
    --confirm-create) confirmation="${2:-}"; shift 2 ;;
    *) usage ;;
  esac
done
[[ -f "$ssh_key" && "$ssh_key" == *.pub ]] || usage
[[ "$shutdown" =~ ^([01][0-9]|2[0-3])[0-5][0-9]$ ]] || usage
[[ "$regional_available" =~ ^[0-9]+$ && "$family_available" =~ ^[0-9]+$ ]] || usage
[[ "$confirmation" == 'CREATE-SQRING-T9' ]] || usage
case "$region/$size" in
  uaenorth/Standard_D4ps_v6) family_label='Dpsv6' ;;
  southeastasia/Standard_D4ps_v5) family_label='Dpsv5' ;;
  southeastasia/Standard_D4pls_v5) family_label='Dpls_v5' ;;
  *) echo 'Only the previously observed candidate region/SKU pairs are allowed: uaenorth/Standard_D4ps_v6, southeastasia/Standard_D4ps_v5, southeastasia/Standard_D4pls_v5. Recheck subscription restrictions, quota and capacity first.' >&2; exit 2 ;;
esac
((regional_available >= 4 && family_available >= 4)) || { echo "At least four available regional vCPUs and four ${family_label} family vCPUs are required." >&2; exit 1; }
command -v az >/dev/null
command -v curl >/dev/null
command -v python3 >/dev/null
if [[ "$(az group exists -n "$group")" != 'false' ]]; then
  echo "Refusing: resource group $group already exists; inspect it manually." >&2
  exit 1
fi
public_ip="$(curl -4 -fsS --max-time 10 https://api.ipify.org)"
python3 - "$public_ip" <<'PY'
import ipaddress, sys
address = ipaddress.ip_address(sys.argv[1])
if address.version != 4 or not address.is_global:
    raise SystemExit('Current public address is not a global IPv4 address')
PY
cidr="${public_ip}/32"
created="$(date -u +%F)"
echo "About to create $size in $region, resource group $group, SSH only from $cidr."
echo "Ubuntu 24.04 Arm64, 64 GiB OS disk, UTC auto-shutdown $shutdown, no role/identity."
echo 'Retail compute is $0.171/hour as checked 2026-10-15; disk and public IP are extra.'
echo "Operator-supplied remaining quota: regional=$regional_available vCPUs, $family_label family=$family_available vCPUs."
echo 'Before proceeding, recheck Azure for Students credit/expiry and both quota rows in the selected region; SKU availability is not deployment capacity.'
echo "Portal path: Subscriptions > your Azure for Students subscription > Usage + quotas; require >=4 free Total Regional vCPUs and >=4 free ${family_label} family vCPUs (Limit - Current)."
echo "Read-only regional quota command: az vm list-usage -l '$region' --query \"[].{Quota:name.localizedValue,Current:currentValue,Limit:limit}\" -o table"
echo "Read-only SKU command: az vm list-skus -l '$region' --resource-type virtualMachines --all --size '$size' --query \"[?name=='$size'].{Name:name,Restrictions:restrictions,Locations:locations}\" -o json"
echo 'After launch: verify Auto-shutdown in Portal, then SSH, run setup-linux-bench-host.sh, bench-host-preflight.sh, and the T9 pilot before any full run.'
echo 'If your public IP changes, SSH is expected to stop working; update the NSG source /32 manually in the portal before reconnecting.'
echo 'Add local reminders to pull results hourly and shortly before Auto-shutdown; the runner cannot enforce or verify the portal setting.'
read -r -p 'Type CREATE-SQRING-T9 once more to proceed: ' typed
[[ "$typed" == 'CREATE-SQRING-T9' ]] || exit 1

az group create -n "$group" -l "$region" --tags "purpose=sqring-t9" "created_date=$created" -o none
az network nsg create -g "$group" -n sqring-t9-nsg -l "$region" -o none
az network nsg rule create -g "$group" --nsg-name sqring-t9-nsg -n AllowSshFromCurrentIp \
  --priority 100 --direction Inbound --access Allow --protocol Tcp \
  --source-address-prefixes "$cidr" --source-port-ranges '*' \
  --destination-address-prefixes '*' --destination-port-ranges 22 -o none
az vm create -g "$group" -n "$vm" -l "$region" --size "$size" \
  --image Canonical:ubuntu-24_04-lts:server-arm64:latest \
  --admin-username bench --authentication-type ssh --ssh-key-values "$ssh_key" \
  --nsg sqring-t9-nsg --nsg-rule NONE --public-ip-sku Standard \
  --os-disk-size-gb 64 --os-disk-delete-option Delete --nic-delete-option Delete \
  --tags "purpose=sqring-t9" "created_date=$created" -o table
az vm auto-shutdown -g "$group" -n "$vm" --time "$shutdown" -o none
echo 'Review Auto-shutdown in the portal. Pull results hourly; delete the whole resource group when done.'
