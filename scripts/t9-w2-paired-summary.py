#!/usr/bin/env python3
"""Recompute W2 per-trial statistics from raw CSV, then paired bootstrap CIs."""
import csv
import json
import random
import statistics
import sys
from pathlib import Path


def quantile(values, permille):
    return values[(len(values) * permille + 999) // 1000 - 1]


def raw_summary(path, expected_count):
    values = []
    with path.open(newline='') as stream:
        reader = csv.DictReader(stream)
        if reader.fieldnames != ['request_index', 'duration_ns']:
            raise ValueError(f'Unexpected raw CSV header: {path}')
        for index, row in enumerate(reader):
            if int(row['request_index']) != index:
                raise ValueError(f'Missing or duplicate request index: {path} at {index}')
            value = int(row['duration_ns'])
            if value <= 0:
                raise ValueError(f'Nonpositive duration: {path} at {index}')
            values.append(value)
    if len(values) != expected_count:
        raise ValueError(f'Wrong sample count: {path}: {len(values)} != {expected_count}')
    values.sort()
    return {'samples': len(values), 'p50_ns': quantile(values, 500),
            'p95_ns': quantile(values, 950), 'p99_ns': quantile(values, 990),
            'p99_9_ns': quantile(values, 999), 'mean_ns': sum(values) / len(values)}


def bootstrap_median(values, seed):
    rng = random.Random(seed)
    medians = sorted(statistics.median(rng.choices(values, k=len(values))) for _ in range(10_000))
    return [medians[250], medians[9749]]


def dispersion(values):
    ordered = sorted(values)
    return {'median': statistics.median(ordered),
            'iqr': statistics.median(ordered[len(ordered)//2:])
                   - statistics.median(ordered[:len(ordered)//2]),
            'cv_percent': (statistics.stdev(ordered) / statistics.mean(ordered) * 100)
                          if len(ordered) > 1 and statistics.mean(ordered) else None}


def analyze(root):
    result = {'schema_version': 1, 'source': 'raw CSV, not friend-authored summaries',
              'bootstrap_resamples': 10_000, 'bootstrap_seed': 20261014,
              'runs': []}
    for run in (1, 2, 3):
        folder = root / (f'gateway-aa-{run}' if run < 3 else 'w2')
        manifest = json.loads((folder / f'gateway-run{run:02d}.json').read_text())
        if 'error' in manifest or manifest.get('measured') != 300_000 or manifest.get('warmup') != 1000:
            raise ValueError(f'Incomplete or changed W2 manifest for run {run}')
        trials = manifest.get('trials', [])
        if len(trials) != 20:
            raise ValueError(f'Expected 10 paired trials in run {run}, got {len(trials)} arms')
        pairs = []
        for trial in range(1, 11):
            pair = {}
            for item in [x for x in trials if x['trial'] == trial]:
                arm = item['arm']
                if arm in pair or arm not in ('direct', 'gateway'):
                    raise ValueError(f'Duplicate or unknown arm in run {run} trial {trial}')
                name = item['raw']
                if Path(name).name != name:
                    raise ValueError(f'Unsafe raw file name: {name}')
                computed = raw_summary(folder / name, 300_000)
                for metric in ('p50_ns', 'p95_ns', 'p99_ns', 'p99_9_ns', 'samples'):
                    if item['summary'][metric] != computed[metric]:
                        raise ValueError(f'Manifest/raw mismatch: run {run} trial {trial} {arm} {metric}')
                pair[arm] = computed
            if set(pair) != {'direct', 'gateway'}:
                raise ValueError(f'Missing paired arm in run {run} trial {trial}')
            pairs.append(pair)
        metrics = {}
        for metric in ('p50_ns', 'p95_ns', 'p99_ns', 'p99_9_ns'):
            deltas = [pair['gateway'][metric] - pair['direct'][metric] for pair in pairs]
            direct = [p['direct'][metric] for p in pairs]
            gateway = [p['gateway'][metric] for p in pairs]
            metrics[metric] = {'median_added_ns': statistics.median(deltas),
                               'paired_differences_ns': deltas,
                               'paired_bootstrap_median_ci95_ns': bootstrap_median(deltas, 20261014),
                               'direct_across_trials': dispersion(direct),
                               'gateway_across_trials': dispersion(gateway),
                               'added_across_pairs': dispersion(deltas)}
        result['runs'].append({'run_index': run,
                               'role': 'A/A noise floor' if run < 3 else 'post-gate registered W2',
                               'pair_count': 10, 'metrics': metrics,
                               'p50_target_context_only': metrics['p50_ns']['median_added_ns'] <= 250_000,
                               'p99_target_context_only': metrics['p99_ns']['median_added_ns'] <= 1_000_000})
    return result


if __name__ == '__main__':
    if len(sys.argv) != 3:
        raise SystemExit('usage: t9-w2-paired-summary.py RETURN_ROOT OUTPUT_JSON')
    output = analyze(Path(sys.argv[1]))
    Path(sys.argv[2]).write_text(json.dumps(output, indent=2) + '\n')
    print(json.dumps({'runs': [{'run': r['run_index'], 'p50_added_ns': r['metrics']['p50_ns']['median_added_ns'],
                                 'p99_added_ns': r['metrics']['p99_ns']['median_added_ns']}
                                for r in output['runs']]}, indent=2))
