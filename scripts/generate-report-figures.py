#!/usr/bin/env python3
"""Generate report PNGs directly from benchmark artifacts."""

import json
from pathlib import Path
import re
import subprocess

import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "docs/report/figures"
OUT.mkdir(parents=True, exist_ok=True)


def require_tracked(path: Path) -> bool:
    return subprocess.run(
        ["git", "ls-files", "--error-unmatch", str(path.relative_to(ROOT))],
        cwd=ROOT, capture_output=True, check=False,
    ).returncode == 0


historical_path = ROOT / "docs/benchmarks/phase-a-local-2026-10-13.json"
current_path = ROOT / "docs/benchmarks/preflight-incremental-macos-2026-10-13-verified.txt"
assert require_tracked(historical_path) and require_tracked(current_path)
historical = json.loads(historical_path.read_text())["persistent_ann_scaling"]["means_us"]
before = {
    100: historical["baseline_100"]["preflight"] / 1000,
    1000: historical["baseline_1000_steady_calls_2_to_5"]["preflight"] / 1000,
    5000: historical["baseline_5000"]["preflight"] / 1000,
}
after = {}
for line in current_path.read_text().splitlines():
    if line.startswith("persistent_scale_summary "):
        fields = dict(item.split("=", 1) for item in line.split()[1:] if "=" in item)
        after[int(fields["target_records"])] = float(fields["preflight_mean_us"]) / 1000
common = sorted(set(before) & set(after))
fig, ax = plt.subplots(figsize=(7.4, 4.2))
ax.plot(common, [before[n] for n in common], "o-", label="Historical full-image preflight")
ax.plot(common, [after[n] for n in common], "o-", label="Incremental preflight")
ax.set(xlabel="Baseline records", ylabel="Preflight mean (ms)", title="Persistent-write preflight, macOS legacy runtime")
ax.set_yscale("log")
ax.legend()
ax.grid(alpha=0.25)
fig.text(0.02, 0.01, "Different Mac runs; historical 5 writes vs post-fix 20 writes per N.", fontsize=8)
fig.tight_layout(rect=(0, 0.05, 1, 1))
fig.savefig(OUT / "preflight-scaling.png", dpi=170)
plt.close(fig)

trace_path = ROOT / "docs/benchmarks/recovery-hypotheses-macos-2026-10-14.txt"
assert require_tracked(trace_path)
trace = trace_path.read_text()
def field(pattern: str) -> int:
    match = re.search(pattern, trace)
    if not match:
        raise ValueError(f"missing recovery field: {pattern}")
    return int(match.group(1))

recovery_parts = {
    "Snapshot read": field(r"recovery_stage snapshot_read_us=(\d+)"),
    "Snapshot decode": field(r"recovery_stage snapshot_read_us=\d+ snapshot_decode_us=(\d+)"),
    "First import": field(r"memory_image_load records=10000 record_import_us=(\d+)"),
    "WAL apply": field(r"recovery_stage first_import_total_us=\d+ wal_read_us=\d+ wal_decode_us=\d+ wal_apply_us=(\d+)"),
    "Final import": field(r"memory_image_load records=11000 record_import_us=(\d+)"),
    "ANN rebuild": field(r"memory_image_load records=11000 record_import_us=\d+ ann_rebuild_us=(\d+)"),
}
fig, ax = plt.subplots(figsize=(7.4, 4.2))
labels, values = list(recovery_parts), [n / 1_000_000 for n in recovery_parts.values()]
ax.barh(labels, values)
ax.invert_yaxis()
ax.set(xlabel="Measured stage duration (s)", title="Fresh-process recovery with 1,000 WAL frames, 10,000-record snapshot")
fig.text(0.02, 0.01, "Selected non-overlapping stages; their sum is not the total elapsed time.", fontsize=8)
fig.tight_layout(rect=(0, 0.05, 1, 1))
fig.savefig(OUT / "recovery-stage-breakdown.png", dpi=170)
plt.close(fig)

hnsw_path = ROOT / "docs/benchmarks/t9-recall-round3-macos-2026-10-15/summary.json"
hnsw = json.loads(hnsw_path.read_text())["conditions"]
labels = ["Synthetic 1536-d", "Synthetic 1024-d", "Real 1024-d"]
conditions = ["synthetic-1536", "synthetic-1024", "goal12-1024"]
tuples = [(16, 256, 512), (16, 512, 1024), (32, 256, 512), (32, 512, 1024)]
fig, ax = plt.subplots(figsize=(7.4, 4.2))
for condition, label in zip(conditions, labels):
    rows = hnsw[condition]["rows"]
    by_tuple = {(r["m"], r["ef_construction"], r["ef_search"]): r for r in rows}
    if set(by_tuple) != set(tuples):
        raise ValueError(f"HNSW grid mismatch: {condition}")
    ax.plot(range(4), [by_tuple[t]["recall_at_10"] for t in tuples], "o-", label=label)
ax.set_xticks(range(4), [f"M={m}\nefC={c}\nefS={s}" for m, c, s in tuples])
ax.set_ylim(0.82, 1.01)
ax.set(ylabel="Recall@10 vs exact cosine", title="Exploratory HNSW recall, macOS (300 queries)")
ax.legend()
ax.grid(alpha=0.25)
fig.tight_layout()
fig.savefig(OUT / "hnsw-recall-PROVISIONAL.png", dpi=170)
plt.close(fig)
if not require_tracked(hnsw_path):
    print("PENDING: HNSW source JSON is untracked; figure is provisional, not submission evidence")
print("Generated preflight, recovery and provisional HNSW figures from source artifacts")
