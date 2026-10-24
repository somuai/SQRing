#!/usr/bin/env python3
"""External, locked attempt ledger: interrupted attempts count, W2 starts once."""
import argparse
import datetime
import fcntl
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess


def host_id():
    data = subprocess.check_output(["ioreg", "-rd1", "-c", "IOPlatformExpertDevice"], text=True)
    match = re.search(r'"IOPlatformUUID"\s*=\s*"([^"]+)"', data)
    if not match:
        raise ValueError("Host UUID unavailable; refusing ambiguous attempt count")
    return hashlib.sha256(match[1].encode()).hexdigest()


def update(doc, action, attempt, host, evidence=None):
    if doc["host_id_sha256"] != host:
        raise ValueError("Attempt registry belongs to another host")
    attempts = doc["attempts"]
    if action == "begin":
        if doc.get("w2_reserved_by_attempt") is not None:
            raise ValueError("This host already reserved its only W2 execution")
        if len(attempts) >= 3 or attempt != len(attempts)+1:
            raise ValueError("Require next attempt number; maximum three attempts including attempt 1")
        if any(a["status"] in ("running", "gate_passed", "w2_started") for a in attempts):
            raise ValueError("Another attempt remains active; report it before continuing")
        attempts.append({"attempt": attempt, "status": "running",
                         "started_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
                         "evidence_directory": evidence})
    else:
        item = next((a for a in attempts if a["attempt"] == attempt), None)
        if item is None:
            raise ValueError("Attempt not begun")
        if action == "gate-pass":
            if item["status"] != "running":
                raise ValueError("Gate can pass only a running attempt")
            item["status"] = "gate_passed"
        elif action == "reserve-w2":
            if item["status"] != "gate_passed" or doc.get("w2_reserved_by_attempt") is not None:
                raise ValueError("Require passed gate and unused W2 reservation")
            doc["w2_reserved_by_attempt"] = attempt
            item["status"] = "w2_started"
        elif action in ("noise-fail", "complete", "interrupt"):
            if item["status"] in ("failed_noise", "completed", "interrupted"):
                return doc
            if action == "complete" and item["status"] != "w2_started":
                raise ValueError("Completion requires a W2 reservation")
            item["status"] = {"noise-fail":"failed_noise", "complete":"completed", "interrupt":"interrupted"}[action]
            item["finished_utc"] = datetime.datetime.now(datetime.timezone.utc).isoformat()
        else:
            raise ValueError("Unknown registry action")
    if len(attempts) == 3 and not any(a["status"] in ("gate_passed", "w2_started", "completed") for a in attempts):
        doc["host_outcome"] = "not measurable on this host"
    return doc


def main():
    p=argparse.ArgumentParser();p.add_argument("action",choices=["init","begin","gate-pass","reserve-w2","noise-fail","complete","interrupt"])
    p.add_argument("--state",type=Path,required=True);p.add_argument("--attempt",type=int)
    p.add_argument("--baseline",type=Path);p.add_argument("--evidence")
    a=p.parse_args()
    repo=Path(__file__).resolve().parents[1]
    if a.state.resolve()==repo or repo in a.state.resolve().parents:
        raise SystemExit("Attempt registry must be outside the checkout")
    a.state.parent.mkdir(parents=True,exist_ok=True)
    with a.state.with_suffix(a.state.suffix+".lock").open("a+") as lock:
        fcntl.flock(lock,fcntl.LOCK_EX)
        host=host_id()
        if a.action=="init":
            if a.state.exists():
                raise ValueError("Refusing to replace an existing attempt registry")
            if not a.baseline:
                raise ValueError("Require attempt 1 baseline evidence")
            baseline=json.loads(a.baseline.read_text())
            if baseline.get("status")!="fail" or len(baseline.get("rows",[]))!=8:
                raise ValueError("Attempt 1 baseline must contain all eight failed-gate rows")
            doc={"schema_version":1,"host_id_sha256":host,"attempt_limit":3,
                 "w2_reserved_by_attempt":None,"host_outcome":"pending",
                 "attempts":[{"attempt":1,"status":"failed_noise",
                              "evidence_sha256":hashlib.sha256(a.baseline.read_bytes()).hexdigest(),
                              "evidence_directory":a.evidence,"cv_rows":baseline["rows"]}]}
        else:
            doc=json.loads(a.state.read_text());doc=update(doc,a.action,a.attempt,host,a.evidence)
        temp=a.state.with_suffix(a.state.suffix+".tmp")
        temp.write_text(json.dumps(doc,indent=2)+"\n");os.replace(temp,a.state)
    print(json.dumps({"attempt_count":len(doc["attempts"]),"w2_reserved_by_attempt":doc["w2_reserved_by_attempt"],
                      "host_outcome":doc["host_outcome"]}))


if __name__=="__main__":
    main()
