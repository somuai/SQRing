#!/usr/bin/env bash
# Azure entry point. The portal Auto-shutdown deadline is operator-attested.
set -euo pipefail
[[ -n "${T9_INSTANCE_TYPE:-}" && -n "${T9_REGION:-}" && -n "${T9_HOURLY_PRICE_USD:-}" ]] || {
  echo 'Set T9_INSTANCE_TYPE, T9_REGION, and T9_HOURLY_PRICE_USD from the Azure portal.' >&2
  exit 2
}
[[ "${T9_AZURE_AUTOSHUTDOWN_CONFIRMED:-}" == 1 && -n "${T9_AZURE_AUTOSHUTDOWN_EPOCH:-}" ]] || {
  echo 'Verify Azure VM Auto-shutdown in the portal, then set T9_AZURE_AUTOSHUTDOWN_CONFIRMED=1 and its UTC deadline as T9_AZURE_AUTOSHUTDOWN_EPOCH.' >&2
  exit 2
}
export T9_PROVIDER=azure T9_TENANCY=shared
exec bash "$(dirname -- "${BASH_SOURCE[0]}")/t9-run.sh" "$@"
