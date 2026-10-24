#!/usr/bin/env python3
"""Render the checked-in Mermaid architecture as a print-friendly diagram."""

from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib.patches import FancyArrowPatch, FancyBboxPatch

ROOT = Path(__file__).resolve().parents[3]
MERMAID = ROOT / "docs/report/figures/architecture.mmd"
OUT = ROOT / "docs/report/figures/architecture.png"

source = MERMAID.read_text()
for label in ("Codex CLI", "SQRing gateway", "Upstream MCP server", "Thread-per-core shards",
              "Episodic memory and ANN", "WAL and snapshots", "Structured audit log",
              "RESP2 to Redis or Dragonfly for plain KV"):
    if label not in source:
        raise ValueError(f"architecture source lacks node: {label}")

fig, ax = plt.subplots(figsize=(6.6, 4.1))
ax.set_xlim(0, 6.6)
ax.set_ylim(0, 4.1)
ax.axis("off")

nodes = {
    "MCP clients\nCodex CLI / others": (0.18, 4.16, 1.60, 0.70),
    "SQRing gateway\nMCP route · opt-in cache\ntool integrity": (2.08, 3.98, 2.30, 1.03),
    "Upstream\nMCP server": (4.74, 4.13, 1.63, 0.72),
    "Single-owner\nnative shards": (2.08, 2.86, 2.30, 0.72),
    "Episodic records\nexact / ANN": (4.74, 2.86, 1.63, 0.72),
    "WAL · snapshots": (4.74, 1.58, 1.63, 0.72),
    "Audit log": (2.08, 1.58, 2.30, 0.72),
    "RESP2 → Redis /\nDragonfly\nplain KV": (0.18, 1.58, 1.60, 0.72),
}

for label, (x, y, w, h) in nodes.items():
    y -= 1.15
    ax.add_patch(FancyBboxPatch((x, y), w, h, boxstyle="round,pad=0.08",
                                facecolor="#F7FAFD", edgecolor="#1D2732", linewidth=1.3))
    ax.text(x + w / 2, y + h / 2, label, ha="center", va="center", fontsize=8.2,
            color="#162331", linespacing=1.3)

arrows = [
    ((1.82, 4.51), (2.01, 4.51), "MCP"),
    ((4.45, 4.51), (4.66, 4.51), "forward"),
    ((3.23, 3.91), (3.23, 3.67), "native"),
    ((4.45, 3.23), (4.66, 3.23), "search"),
    ((5.56, 2.78), (5.56, 2.40), "durability"),
    ((3.23, 2.77), (3.23, 2.41), "audit"),
    ((2.06, 4.03), (1.01, 2.41), "RESP2"),
]
for start, end, label in arrows:
    start = (start[0], start[1] - 1.15)
    end = (end[0], end[1] - 1.15)
    ax.add_patch(FancyArrowPatch(start, end, arrowstyle="-|>", mutation_scale=13,
                                 linewidth=1.25, color="#405A6B", connectionstyle="arc3,rad=0.0"))
    if label:
        ax.text((start[0] + end[0]) / 2, (start[1] + end[1]) / 2 + 0.13,
                label, fontsize=8, color="#405A6B", ha="center")

fig.text(0.5, 0.03, "Redis/Dragonfly persists plain KV; SQRing WAL persists native state.",
         ha="center", fontsize=8, color="#394B59")
fig.tight_layout(rect=(0, 0.06, 1, 1))
fig.savefig(OUT, dpi=180)
print(OUT.relative_to(ROOT))
