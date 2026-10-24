#!/usr/bin/env python3
"""Read external ordered CSVs in place; retain aggregates and at most two plots."""
import argparse
import datetime
import hashlib
import json
import platform
import re
from pathlib import Path

import numpy as np

METRICS = {"p50_ns": .50, "p95_ns": .95, "p99_ns": .99, "p99_9_ns": .999}


def cv(values):
    return float(np.std(values, ddof=1) / np.mean(values) * 100)


def quantile(a, q):
    return int(np.quantile(a, q, method="inverted_cdf"))


def analyze_trial(path, manifest, run):
    rows = np.loadtxt(path, delimiter=",", skiprows=1, dtype=np.int64)
    if rows.shape != (300000, 2) or not np.array_equal(rows[:, 0], np.arange(300000)):
        raise ValueError(f"Incomplete or reordered trial: {path.name}")
    a = rows[:, 1]
    if np.any(a <= 0):
        raise ValueError(f"Nonpositive duration: {path.name}")
    pct = {key: quantile(a, q) for key, q in METRICS.items()}
    for key, value in pct.items():
        if value != manifest["summary"][key]:
            raise ValueError(f"Raw/manifest mismatch {path.name}: {key}")
    windows = a.reshape(-1, 5000)
    counts = (windows > pct["p99_ns"]).sum(axis=1)
    flags = a > pct["p99_ns"]
    adjacent_rate = float(np.mean(flags[1:][flags[:-1]])) if flags[:-1].any() else 0
    lag = np.correlate(counts-counts.mean(), counts-counts.mean(), mode="full")[len(counts)-1:]
    acf = lag / lag[0] if lag[0] else np.zeros_like(lag)
    peak_lag = int(np.argmax(acf[1:21]))+1
    block_pct = {key: [quantile(w, q) for w in windows] for key, q in METRICS.items()}
    audit_blocks = None
    if manifest["arm"] == "gateway":
        stamps = []; count = 0
        pattern = re.compile(rb'"timestamp":"([^"]+)"')
        with path.with_suffix(".stderr").open("rb") as stream:
            for line in stream:
                if b'"event":"sqring_gateway_audit"' not in line:
                    continue
                count += 1
                if count == 1001 or (count > 1000 and (count-1000) % 5000 == 0):
                    match = pattern.search(line)
                    if not match:
                        raise ValueError("Missing audit timestamp")
                    second, _, fraction = match[1].decode().rstrip("Z").partition(".")
                    stamps.append(datetime.datetime.fromisoformat(second+"+00:00").timestamp()
                                  + (float("0."+fraction) if fraction else 0))
        if count != 301000 or len(stamps) != 61:
            raise ValueError(f"Audit/warmup alignment changed: {path.name}, records={count}")
        audit_blocks = {"audit_records": count, "excluded_warmup_records": 1000,
                        "block_completion_seconds_since_first_measured_audit": [x-stamps[0] for x in stamps[1:]],
                        "block_wall_seconds": np.diff(stamps).tolist(),
                        "interpretation": "gateway server audit completion-time proxy, not client request start time"}
    peak_intervals = []
    if audit_blocks:
        b = np.array(block_pct["p99_ns"]); median = np.median(b)
        threshold = median + 2*np.median(abs(b-median))
        peaks = np.where((b[1:-1]>b[:-2]) & (b[1:-1]>=b[2:]) & (b[1:-1]>threshold))[0]+1
        times = np.array(audit_blocks["block_completion_seconds_since_first_measured_audit"])
        peak_intervals = np.diff(times[peaks]).tolist()
    return {"run": run, "trial": manifest["trial"], "arm": manifest["arm"],
            "position": 1 if (manifest["trial"] % 2 == 1) == (manifest["arm"] == "direct") else 2,
            "samples": len(a), "percentiles_ns": pct,
            "duration_sum_seconds": float(a.sum()/1e9),
            "first_5000_p99_ns": quantile(a[:5000], .99),
            "last_5000_p99_ns": quantile(a[-5000:], .99),
            "first_5000_vs_rest_p99_ratio": quantile(a[:5000], .99)/quantile(a[5000:], .99),
            "p99_exceedances": int(flags.sum()),
            "adjacent_p99_exceedance_probability": adjacent_rate,
            "unconditional_p99_exceedance_probability": float(flags.mean()),
            "block_tail_count_fano": float(np.var(counts, ddof=1)/np.mean(counts)),
            "largest_block_share_of_tail": float(counts.max()/counts.sum()),
            "block_tail_count_acf_lag1": float(acf[1]),
            "largest_positive_acf_lag_blocks_1_to_20": peak_lag,
            "largest_positive_acf_value": float(acf[peak_lag]),
            "block_p99_exceedance_counts": counts.tolist(),
            "block_percentiles_ns": block_pct,
            "audit_block_timing": audit_blocks,
            "diagnostic_gateway_peak_intervals_seconds": peak_intervals,
            "raw_csv_sha256": hashlib.sha256(path.read_bytes()).hexdigest()}


def analyze(root):
    trials = []
    for run in (1, 2):
        folder = root/f"gateway-aa-{run}"
        m = json.loads((folder/f"gateway-run{run:02d}.json").read_text())
        if "error" in m or len(m["trials"]) != 20:
            raise ValueError(f"Incomplete A/A repetition {run}")
        for item in m["trials"]:
            print(f"Analysing repetition {run}, trial {item['trial']}, {item['arm']}", flush=True)
            trials.append(analyze_trial(folder/item["raw"], item, run))
    arms = {}
    for arm in ("direct", "gateway"):
        group = [t for t in trials if t["arm"] == arm]
        stats = {}
        for key in METRICS:
            vals = [t["percentiles_ns"][key] for t in group]
            first = np.median([t["percentiles_ns"][key] for t in group if t["run"] == 1])
            second = np.median([t["percentiles_ns"][key] for t in group if t["run"] == 2])
            stats[key] = {"cv_percent": cv(vals), "run1_median_ns": float(first),
                          "run2_median_ns": float(second), "run_to_run_percent": float((second/first-1)*100)}
        p99 = np.array([t["percentiles_ns"]["p99_ns"] for t in group])
        contributions = (p99-p99.mean())**2
        order = np.argsort(contributions)[::-1]
        influential = [{"run": group[i]["run"], "trial": group[i]["trial"],
                        "p99_ns": int(p99[i]),
                        "p99_squared_deviation_share": float(contributions[i]/contributions.sum())}
                       for i in order[:3]]
        pos = [float(np.median([t["percentiles_ns"]["p99_ns"] for t in group if t["position"] == p])) for p in (1, 2)]
        arms[arm] = {"metrics": stats, "p99_median_first_position_ns": pos[0],
                     "p99_median_second_position_ns": pos[1],
                     "second_vs_first_position_p99_percent": (pos[1]/pos[0]-1)*100,
                     "median_first5000_vs_rest_p99_ratio": float(np.median([t["first_5000_vs_rest_p99_ratio"] for t in group])),
                     "median_tail_count_fano": float(np.median([t["block_tail_count_fano"] for t in group])),
                     "median_adjacent_tail_probability": float(np.median([t["adjacent_p99_exceedance_probability"] for t in group])),
                     "influential_p99_trials": influential}
    intervals=[gap for t in trials for gap in t["diagnostic_gateway_peak_intervals_seconds"]]
    return {"schema_version": 1, "scope": "attempt 1 exploratory macOS A/A noise diagnosis",
            "samples": sum(t["samples"] for t in trials), "trial_arms": len(trials),
            "block_requests": 5000, "arms": arms, "trials": trials,
            "gateway_peak_gap_diagnostic": {"method": "post-hoc local block-p99 maxima above median + 2*MAD; diagnostic only, no workload/threshold tuning",
                                            "interval_count":len(intervals),
                                            "q25_median_q75_seconds":np.quantile(intervals,[.25,.5,.75]).tolist()},
            "timing_limit": "CSV has ordered durations, without request start timestamps or wall-clock gaps. Blocks represent request order; cumulative duration is only a service-time proxy.",
            "warmup_limit": "Excluded warmup latencies were not retained. First measured block tests residual startup association only.",
            "periodicity_limit": "Autocorrelation peaks are exploratory in request-index space. Gateway audit block times add a completion-time proxy; no synchronized host telemetry establishes a periodic cause."}


def plots(doc, out):
    import matplotlib
    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    plt.rcParams.update({"font.size": 9, "axes.spines.top": False, "axes.spines.right": False})
    fig, axes = plt.subplots(2, 2, figsize=(11, 7), constrained_layout=True)
    for col, arm in enumerate(("direct", "gateway")):
        all_values = np.array([t["block_percentiles_ns"]["p99_ns"] for t in doc["trials"] if t["arm"] == arm])/1000
        lo, hi = float(all_values.min()), float(all_values.max())
        for row, run in enumerate((1, 2)):
            data = sorted([t for t in doc["trials"] if t["arm"] == arm and t["run"] == run], key=lambda t:t["trial"])
            image = axes[row, col].imshow(np.array([t["block_percentiles_ns"]["p99_ns"] for t in data])/1000,
                                         aspect="auto", origin="lower", extent=[0,100,.5,10.5],
                                         cmap="Greys", vmin=lo, vmax=hi)
            axes[row,col].set(title=f"{arm.capitalize()}, repetition {run}", xlabel="Measured trial completed (%)", ylabel="Trial")
            axes[row,col].set_yticks(range(1,11))
            fig.colorbar(image, ax=axes[row,col], label="Block p99 (µs)")
    fig.suptitle("Attempt 1: p99 in consecutive blocks of 5,000 requests\nRequest-order axis; wall-clock periodicity is unverified")
    fig.savefig(out/"noise-blocks.png", dpi=180); plt.close(fig)
    fig, axes = plt.subplots(1, 2, figsize=(11, 4), constrained_layout=True)
    for arm, color in (("direct", "#222222"), ("gateway", "#47677d")):
        for run, style in ((1,"-"),(2,"--")):
            group=sorted([t for t in doc["trials"] if t["arm"]==arm and t["run"]==run], key=lambda t:t["trial"])
            axes[0].plot([t["trial"] for t in group],[t["percentiles_ns"]["p99_ns"]/1000 for t in group],
                         style, color=color, label=f"{arm}, repetition {run}")
            for t in group:
                axes[0].scatter(t["trial"],t["percentiles_ns"]["p99_ns"]/1000, color=color,
                                marker="o" if t["position"]==1 else "s", s=25)
        group=[t for t in doc["trials"] if t["arm"]==arm]
        offset=0 if arm=="direct" else .18
        axes[1].scatter(np.arange(1,21)+offset,[t["first_5000_vs_rest_p99_ratio"] for t in group],
                        color=color, marker="o" if arm=="direct" else "s", label=arm, s=23)
    axes[0].set(xlabel="Trial (odd: direct first; even: gateway first)", ylabel="Trial p99 (µs)", title="Trial and arm order")
    axes[0].legend(fontsize=7)
    axes[1].axhline(1,color="#888888",linestyle="--")
    axes[1].set(xlabel="Trial-arm index across both repetitions", ylabel="First 5,000 / rest p99", title="Early measured requests (warmup excluded)")
    axes[1].legend()
    fig.savefig(out/"noise-trials.png",dpi=180); plt.close(fig)


def report(doc, out):
    lines=["# macOS W2 attempt 1: noise diagnosis", "", "Analysis unit: each of 40 trial arms; 300,000 ordered samples per arm, two A/A repetitions. Raw samples were read in place outside Git. All recomputed per-trial percentiles match the original manifests.", "", "## Observations", ""]
    for arm,a in doc["arms"].items():
        influence=", ".join(f"R{t['run']}/T{t['trial']} ({t['p99_squared_deviation_share']*100:.1f}% of squared deviations)" for t in a["influential_p99_trials"])
        lines += [f"- **{arm.capitalize()}:** median 5,000-request tail-count Fano factor {a['median_tail_count_fano']:.2f}; median adjacent-tail probability {a['median_adjacent_tail_probability']*100:.2f}% (tail baseline approximately 1%). Largest p99 variance contributors: {influence}.",
                  f"- **{arm.capitalize()} order/start association:** second-position median p99 differs by {a['second_vs_first_position_p99_percent']:+.2f}% from first position. Median first-5,000/rest p99 ratio is {a['median_first5000_vs_rest_p99_ratio']:.3f}. Odd/even trial order is confounded with arm position; this is descriptive, not a randomized causal test."]
    lines += ["", "## Hypotheses and limits", "", "- **Hypothesis — temporal clustering:** tail events may occur in bursts if Fano factors exceed one and adjacent-tail probabilities exceed the approximately 1% marginal rate. Request windows reveal within-trial concentration; they do not identify the responsible component.",
              "- **Hypothesis — periodic activity:** recurring work (runtime/GC, audit I/O or OS scheduling) could produce recurring tails. Autocorrelation peaks are recorded per trial, but these request-index plots do not establish a fixed wall-clock period. No continuous, time-aligned host telemetry was captured.",
              "- **Hypothesis — order/startup:** arm order or remaining startup effects could change tails. The reported position groups and early-block ratios test association only. Excluded warmup latency is unavailable, so warmup adequacy cannot be established.",
              "- **Hypothesis — audit/logging cost or background load:** gateway stderr includes per-call audit output, and indexing/background activity was present. These are plausible contributors, but no logging ablation or synchronized process trace was recorded; neither is established as the cause.",
              "", f"Gateway audit timestamps align with 1,000 warmup plus 300,000 measured echo calls in every gateway arm. A post-hoc peak detector on the 5,000-request block p99 series (local maxima above median + 2*MAD) yields {doc['gateway_peak_gap_diagnostic']['interval_count']} inter-peak intervals: median {doc['gateway_peak_gap_diagnostic']['q25_median_q75_seconds'][1]:.2f} seconds, IQR {doc['gateway_peak_gap_diagnostic']['q25_median_q75_seconds'][0]:.2f}–{doc['gateway_peak_gap_diagnostic']['q25_median_q75_seconds'][2]:.2f} seconds. **Hypothesis:** recurring work contributes to gateway tails. The broad intervals and coarse, post-hoc detector do not establish a fixed periodic process. Direct-arm wall timestamps were not captured.",
              "", "## Scheduling controls (verified 2026-10-23)", "",
              "Apple documents nice/renice and setpriority as relative scheduling controls. The local renice(8) manual says an ordinary user cannot raise priority by lowering the nice value; that requires superuser privileges. No priority change was applied or authentication requested.",
              "Apple's taskpolicy(8) changes I/O, background and QoS policies: -B removes Darwin background status from an already backgrounded process, -b backgrounds it, -c applies utility/background/maintenance clamps, and -a requests application resource policies. Removing background treatment does not guarantee higher priority than an ordinary foreground process. These options cannot reserve a CPU, isolate a core, prevent preemption or guarantee latency. Apple's thread affinity policy is a cache-placement hint; this runner makes no CPU-pinning claim.",
              "Primary sources: [Apple scheduling guide](https://developer.apple.com/library/archive/documentation/Darwin/Conceptual/KernelProgramming/scheduler/scheduler.html), [Apple taskpolicy manual source](https://github.com/apple-oss-distributions/system_cmds/blob/main/taskpolicy/taskpolicy.8), [Apple XNU thread-policy header](https://github.com/apple-oss-distributions/xnu/blob/main/osfmk/mach/thread_policy.h); local man taskpolicy and man renice.",
              "", "## Figures", "", "![Block p99 by trial](noise-blocks.png)", "", "![Trial order and early measured requests](noise-trials.png)",
              "", "The original eight-metric gate remains failed (gateway p95 and p99 CV >5%). No W2 overhead comparison was executed and no overhead claim is supported."]
    (out/"NOISE-REPORT.md").write_text("\n".join(lines)+"\n")


if __name__ == "__main__":
    p=argparse.ArgumentParser();p.add_argument("--raw-root",type=Path);p.add_argument("--out",type=Path,required=True)
    p.add_argument("--from-summary",type=Path,help="regenerate narrative/plots from already computed aggregates")
    args=p.parse_args();args.out.mkdir(parents=True,exist_ok=True)
    if not args.raw_root and not args.from_summary:p.error("Require raw root or aggregate summary")
    data=json.loads(args.from_summary.read_text()) if args.from_summary else analyze(args.raw_root)
    data["analysis_runtime"]={"python":platform.python_version(),"numpy":np.__version__,
                              "analysis_script_sha256":hashlib.sha256(Path(__file__).read_bytes()).hexdigest()}
    (args.out/"noise-summary.json").write_text(json.dumps(data,indent=2)+"\n")
    plots(data,args.out);report(data,args.out)
