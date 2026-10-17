#!/usr/bin/env bash
# REVIEW-ONLY: the USER runs this to remove the dedicated T9 resource group.
set -euo pipefail
group='sqring-t9-rg'
echo "Resources that would be removed with $group:"
az resource list -g "$group" -o table
echo 'This permanently deletes the VM, managed OS disk, public IP, NSG, and any other resources in this group.'
read -r -p 'Type DELETE-SQRING-T9-RG to delete all listed resources: ' confirmation
[[ "$confirmation" == 'DELETE-SQRING-T9-RG' ]] || exit 1
az group delete -n "$group" --yes
if [[ "$(az group exists -n "$group")" != 'false' ]]; then
  echo 'Deletion is not yet verified; inspect Azure Portal and retry the check.' >&2
  exit 1
fi
echo "Verified: $group no longer exists. Check the Billing page for residual charges."
