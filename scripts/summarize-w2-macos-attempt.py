#!/usr/bin/env python3
"""Post-run CV reconciliation and arithmetic contributors; never runs a workload."""
import argparse
import datetime
import importlib.util
import json
from pathlib import Path
import statistics


def summarize(root, attempt):
    spec=importlib.util.spec_from_file_location("noise",Path(__file__).with_name("w2-macos-noise-check.py"))
    noise=importlib.util.module_from_spec(spec);spec.loader.exec_module(noise)
    runs=noise.load_runs(root)
    result=noise.summarize(runs)
    recorded=json.loads((root/"aa-noise-summary.json").read_text())
    if result != recorded:
        raise ValueError("Independent recomputation disagrees with recorded noise gate")
    registry=json.loads((root/"attempts-manifest.json").read_text())
    item=next(x for x in registry["attempts"] if x["attempt"]==attempt)
    start=datetime.datetime.fromisoformat(item["started_utc"])
    finish=datetime.datetime.fromisoformat(item["finished_utc"])
    platform=json.loads((root/"platform.json").read_text())
    contributors=[]
    for row in result["rows"]:
        if row["cv_percent"]<=5:continue
        values=[(run["run_index"],trial["trial"],trial["summary"][row["metric"]])
                for run in runs for trial in run["trials"] if trial["arm"]==row["arm"]]
        mean=statistics.mean(x[2] for x in values)
        total=sum((x[2]-mean)**2 for x in values)
        ranked=sorted(values,key=lambda x:(x[2]-mean)**2,reverse=True)
        contributors.append({"arm":row["arm"],"metric":row["metric"],"top_trials":[
            {"repetition":rep,"trial":trial,"value_ns":value,
             "squared_deviation_share_percent":100*(value-mean)**2/total}
            for rep,trial,value in ranked[:3]]})
    return {"schema_version":1,"attempt":attempt,"status":result["status"],
            "scope":"exploratory macOS A/A only; no W2 overhead result",
            "source_sha":platform["source_sha"],"protocol_commit":platform["protocol_commit"],
            "source_worktree_dirty":platform["source_worktree_dirty"],
            "started_utc":item["started_utc"],"finished_utc":item["finished_utc"],
            "elapsed_seconds":(finish-start).total_seconds(),
            "elapsed_definition":"attempt registry begin to gate result; includes discarded pairs, excludes initial builds and final checksum writing",
            "measured_calls":sum(t["summary"]["count"] if "count" in t["summary"] else run["measured"]
                                 for run in runs for t in run["trials"]),
            "discarded_calls":2*2*300000,"rows":result["rows"],
            "failed_cv_contributors":contributors,
            "interpretation":"Squared-deviation shares are arithmetic contributors, not causal attribution.",
            "w2_started":(root/"w2").exists()}


if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("raw_root",type=Path);p.add_argument("output",type=Path)
    p.add_argument("--attempt",type=int,required=True);a=p.parse_args()
    result=summarize(a.raw_root,a.attempt)
    a.output.parent.mkdir(parents=True,exist_ok=True)
    a.output.write_text(json.dumps(result,indent=2)+"\n")
    print(json.dumps(result,indent=2))
