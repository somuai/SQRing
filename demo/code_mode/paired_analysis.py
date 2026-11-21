"""Analyze one prespecified stratum of complete paired terminal records."""
import argparse
import json
import random
from collections import defaultdict
from statistics import mean

ARMS = ("A", "B", "C", "D")
METRICS = ("correct", "input_tokens", "elapsed_ns")
OPTIONAL_METRICS = ("output_tokens", "cost_microusd")


def analyze(schedule, records, *, seed, resamples, extended_accounting=False):
    if not 1000 <= resamples <= 100000:
        raise ValueError("require 1,000–100,000 bootstrap draws")
    blocks = {}
    for row in schedule:
        block, unit = row["block"], row["unit"]
        if not all(isinstance(x, str) and x for x in (block, unit)) or block in blocks:
            raise ValueError("invalid or duplicate scheduled block")
        blocks[block] = unit
    expected = {(block, arm) for block in blocks for arm in ARMS}
    rows = {}
    metrics = METRICS + OPTIONAL_METRICS if extended_accounting else METRICS
    for row in records:
        key = row["block"], row["arm"]
        if key not in expected or key in rows:
            raise ValueError("unexpected or repeated terminal record")
        if type(row["correct"]) is not bool:
            raise ValueError("correctness must be oracle-scored boolean")
        for metric in metrics[1:]:
            value = row[metric]
            if metric != "elapsed_ns" and value is None:
                continue
            if type(value) is not int or value < 0:
                raise ValueError(f"invalid {metric}")
        rows[key] = row
    units = sorted(set(blocks.values()))
    if rows.keys() != expected or len(units) < 2:
        raise ValueError("incomplete trial or fewer than two independent units")

    output = {"seed": seed, "resamples": resamples, "blocks": len(blocks),
              "units": len(units), "contrasts": {}}
    for left, right in (("B", "A"), ("C", "B"), ("C", "D")):
        contrast = {}
        for metric in metrics:
            delta = defaultdict(list)
            positive_pairs = defaultdict(list)
            missing = 0
            for block, unit in sorted(blocks.items()):
                a, b = rows[block, left], rows[block, right]
                x, y = a[metric], b[metric]
                if x is None or y is None:
                    missing += 1
                    continue
                difference = (x - y) * (100 if metric == "correct" else 1)
                delta[unit].append(difference)
                if metric != "correct" and a["correct"] and b["correct"]:
                    positive_pairs[unit].append(difference)
            values = [mean(delta[u]) for u in units if delta[u]]
            paired_success = [mean(positive_pairs[u]) for u in units if positive_pairs[u]]
            ci = None
            if not missing:
                rng = random.Random(seed)
                boot = sorted(mean(rng.choices(values, k=len(values))) for _ in range(resamples))
                ci = [boot[int((resamples - 1) * p)] for p in (0.025, 0.975)]
            contrast[metric] = {
                "mean_difference": mean(values) if values else None,
                "interval_95": ci, "missing_pairs": missing, "observed_units": len(values),
            }
            if metric != "correct":
                contrast[metric].update(
                    success_pair_mean_difference=mean(paired_success) if paired_success else None,
                    success_pairs=sum(map(len, positive_pairs.values())),
                )
        output["contrasts"][f"{left}-{right}"] = contrast
    return output


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=argparse.FileType())
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--resamples", type=int, default=10000)
    args = parser.parse_args()
    data = json.load(args.input)
    print(json.dumps(analyze(data["schedule"], data["records"], seed=args.seed,
                             resamples=args.resamples), indent=2))
