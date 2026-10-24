#!/usr/bin/env python3
"""Collect read-only macOS readiness without authentication or settings changes."""
import argparse
import datetime
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile


def probe(argv):
    try:
        result = subprocess.run(argv, capture_output=True, text=True, timeout=15)
        return {"command": argv, "exit_code": result.returncode,
                "stdout": result.stdout.strip(), "stderr": result.stderr.strip()}
    except (OSError, subprocess.TimeoutExpired) as exc:
        return {"command": argv, "exit_code": None, "stdout": "", "stderr": str(exc)}


def spotlight_status(result):
    text = result["stdout"].lower()
    if result["exit_code"] != 0:
        return "unknown"
    if re.search(r"indexing(?: and searching)? disabled", text):
        return "disabled"
    if re.search(r"indexing enabled", text):
        return "enabled"
    return "unknown"


def collect():
    commands = {"spotlight": ["mdutil", "-s", "/"], "pmset": ["pmset", "-g"],
                "power_source": ["pmset", "-g", "batt"],
                "power_configuration": ["pmset", "-g", "custom"],
                "thermal_limits": ["pmset", "-g", "therm"],
                "thermal_state": ["osascript", "-l", "JavaScript", "-e",
                                  'ObjC.import("Foundation"); $.NSProcessInfo.processInfo.thermalState'],
                "top_cpu_consumers": ["top", "-l", "1", "-o", "cpu", "-n", "10",
                                      "-stats", "pid,command,cpu,threads,state"],
                "time_machine": ["tmutil", "status"],
                "user_processes": ["ps", "-U", str(os.getuid()), "-o", "comm="],
                "sleep_prevention": ["pgrep", "-x", "caffeinate"]}
    data = {key: probe(argv) for key, argv in commands.items()}
    processes = data.pop("user_processes")
    apps = sorted({match.group(1) for match in re.finditer(r"/([^/]+\.app)/", processes["stdout"])})
    data["running_user_applications"] = {"source_command": processes["command"],
                                         "exit_code": processes["exit_code"], "names": apps,
                                         "scope": "user-owned processes with .app bundle paths; includes helper-hosted applications"}
    status = spotlight_status(data["spotlight"])
    reasons = []
    if status != "disabled":
        reasons.append("Spotlight indexing enabled or unverified; root indexing must be disabled")
    power = data["power_source"]["stdout"]
    ac = "AC Power" in power
    if not ac:
        reasons.append("AC power is unverified or disconnected")
    match = re.search(r"\blowpowermode\s+(\d+)", data["pmset"]["stdout"])
    low_power = int(match.group(1)) if match else None
    if low_power == 1:
        reasons.append("Low Power Mode is enabled")
    thermal_text = data["thermal_state"]["stdout"].strip()
    thermal = int(thermal_text) if thermal_text in ("0", "1", "2", "3") else None
    if thermal in (2, 3):
        reasons.append("Thermal state is serious or critical")
    return {"recorded_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
            "status": "fail" if reasons else "pass", "failure_reasons": reasons,
            "spotlight_indexing": status,
            "spotlight_gate_definition": "mdutil enabled is conservatively blocked; mdutil does not prove current indexing work is idle",
            "ac_power": ac, "low_power_mode": low_power,
            "low_power_mode_note": "unverified if null; powermode is not silently interpreted as lowpowermode",
            "thermal_state": thermal,
            "thermal_enum": {"0": "nominal", "1": "fair", "2": "serious", "3": "critical"},
            "top_note": "Single top snapshot requested; first-sample CPU values can be uninformative",
            "probes": data}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--manifest", type=Path, help="merge readiness into this JSON manifest")
    args = parser.parse_args()
    readiness = collect()
    if args.manifest:
        doc = json.loads(args.manifest.read_text()) if args.manifest.exists() else {}
        doc["readiness"] = readiness
        args.manifest.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile("w", dir=args.manifest.parent, delete=False) as stream:
            json.dump(doc, stream, indent=2); stream.write("\n"); temp = stream.name
        os.replace(temp, args.manifest)
    print(json.dumps(readiness, indent=2))
    return 0 if readiness["status"] == "pass" else 2


if __name__ == "__main__":
    raise SystemExit(main())
