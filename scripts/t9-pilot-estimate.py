#!/usr/bin/env python3
"""Cost planning from observed T9 pilot wall time; never benchmark evidence."""
import argparse
import json
from decimal import Decimal, InvalidOperation
from pathlib import Path

PILOT_TRIALS = 3
PILOT_MEASURED = 20_000
FULL_TRIALS = 10
FULL_MEASURED = 300_000


def positive_decimal(value, label):
    try:
        number = Decimal(str(value))
    except InvalidOperation as exc:
        raise ValueError(f"{label} must be a positive USD amount") from exc
    if not number.is_finite() or number <= 0:
        raise ValueError(f"{label} must be positive and finite")
    return number


def estimate(elapsed_seconds, hourly_price_usd, credit_balance_usd, max_hours):
    if elapsed_seconds <= 0:
        raise ValueError("pilot elapsed seconds must be positive")
    price = positive_decimal(hourly_price_usd, "hourly price")
    balance = positive_decimal(credit_balance_usd, "credit balance")
    hours = positive_decimal(max_hours, "max hours")
    ceiling = hours * price
    measured_call_ratio = (FULL_TRIALS * FULL_MEASURED) / (PILOT_TRIALS * PILOT_MEASURED)
    full_gateway_hours = elapsed_seconds * measured_call_ratio / 3600
    return {
        "pilot_gateway_aa_wall_seconds": elapsed_seconds,
        "pilot_measured_calls_both_repetitions_and_paths": 2 * 2 * PILOT_TRIALS * PILOT_MEASURED,
        "full_measured_calls_both_repetitions_and_paths": 2 * 2 * FULL_TRIALS * FULL_MEASURED,
        "full_gateway_aa_extrapolated_hours": full_gateway_hours,
        "full_gateway_aa_extrapolated_compute_usd": float(Decimal(str(full_gateway_hours)) * price),
        "one_hour_separate_soak_plus_gateway_hours_floor": full_gateway_hours + 1,
        "one_hour_separate_soak_plus_gateway_compute_usd_floor":
            float(Decimal(str(full_gateway_hours + 1)) * price),
        "user_supplied_compute_usd_per_hour": str(price),
        "user_reported_credit_balance_usd": str(balance),
        "runner_max_hours": str(hours),
        "max_hours_compute_cost_usd": float(ceiling),
        "exceeds_ten_percent_of_credit_balance": ceiling > balance * Decimal("0.10"),
        "credit_warning": "Runner compute ceiling exceeds 10% of reported credit balance"
            if ceiling > balance * Decimal("0.10") else None,
        "full_t9_total_duration": "unknown: Redis A/A, sweep, profiling, HNSW, and setup unmeasured",
        "qualification": "planning extrapolation only; pilot is not publishable or preregistered evidence",
        "assumption": "linear scaling by measured call count; fixed per-trial overhead is not separated; disk, public IP, transfer, and tax are excluded",
    }


def main(root, elapsed_seconds, hourly_price_usd, credit_balance_usd, max_hours):
    for run in (1, 2):
        path = root / f"gateway-aa-{run}" / f"gateway-run{run:02d}.json"
        result = json.loads(path.read_text())
        if "error" in result or len(result.get("trials", [])) != 2 * PILOT_TRIALS:
            raise SystemExit(f"incomplete pilot A/A: {path}")
    platform = json.loads((root / "platform.json").read_text())
    if positive_decimal(platform["hourly_price_usd"], "platform hourly price") != positive_decimal(hourly_price_usd, "hourly price"):
        raise SystemExit("hourly price disagrees with platform manifest")
    result = estimate(elapsed_seconds, hourly_price_usd, credit_balance_usd, max_hours)
    result["platform"] = platform
    (root / "pilot-estimate.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Max-hours compute cost: USD {result['max_hours_compute_cost_usd']:.4f} "
          f"({max_hours} h × USD {hourly_price_usd}/h); excludes setup before runner and other provider charges")
    if result["credit_warning"]:
        print(f"WARNING: {result['credit_warning']}")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("output_directory", type=Path)
    parser.add_argument("elapsed_seconds", type=int)
    parser.add_argument("--hourly-price", required=True)
    parser.add_argument("--credit-balance", required=True)
    parser.add_argument("--max-hours", required=True)
    args = parser.parse_args()
    main(args.output_directory, args.elapsed_seconds, args.hourly_price,
         args.credit_balance, args.max_hours)
