#!/usr/bin/env python3
"""Export only compact metadata; raw samples/logs stay at the external root."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil


def digest(path):
    h=hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda:stream.read(1024*1024),b""):
            h.update(chunk)
    return h.hexdigest()


def export(raw, out):
    repo=Path(__file__).resolve().parents[1]
    raw=raw.resolve();out=out.resolve()
    if raw==repo or repo in raw.parents or raw==out or raw in out.parents or out in raw.parents:
        raise ValueError("Require separate external raw root and summary output")
    out.mkdir(parents=True,exist_ok=True)
    allowed=re.compile(r"(?:platform|readiness-initial|pilot-estimate|attempts-manifest|aa-noise-summary|gateway-run\d+|.*\.hdr)\.json$")
    files=[]
    for p in sorted(raw.rglob("*")):
        if not p.is_file():continue
        relative=p.relative_to(raw)
        if p.suffix in (".csv",".stderr",".log"):
            files.append({"relative_path":str(relative),"bytes":p.stat().st_size,"sha256":digest(p)})
        elif allowed.fullmatch(p.name):
            if p.stat().st_size>5_000_000:raise ValueError(f"Unexpected large manifest {relative}")
            target=out/relative;target.parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(p,target)
    manifest={"schema_version":1,"raw_root_environment_variable":"W2_RAW_ROOT",
              "raw_directory_name":raw.name,"raw_files_retained_outside_git":True,
              "raw_bytes":sum(x["bytes"] for x in files),"raw_files":files}
    (out/"raw-artifacts-manifest.json").write_text(json.dumps(manifest,indent=2)+"\n")
    if (raw/"SHA256SUMS").exists():shutil.copyfile(raw/"SHA256SUMS",out/"RAW-SHA256SUMS")
    write_checksums(out)
    return manifest


def write_checksums(out):
    paths=sorted(p for p in out.rglob("*") if p.is_file() and p!=out/"SHA256SUMS")
    (out/"SHA256SUMS").write_text("".join(f"{digest(p)}  {p.relative_to(out)}\n" for p in paths))


if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--raw-root",type=Path);p.add_argument("--out",type=Path,required=True)
    p.add_argument("--checksums-only",action="store_true");a=p.parse_args()
    if a.checksums_only:write_checksums(a.out.resolve())
    elif a.raw_root:
        m=export(a.raw_root,a.out);print(json.dumps({"raw_files":len(m["raw_files"]),"raw_bytes":m["raw_bytes"],"copied_raw_files":0}))
    else:p.error("Require --raw-root or --checksums-only")
