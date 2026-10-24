#!/usr/bin/env python3
"""Pre-registered direct/gateway echo latency client. No model calls or cache.

Raw durations are written before any summary; a failed/incomplete trial stays
visible as partial CSV plus stderr and aborts the run.
"""

import argparse
import csv
import hashlib
import json
import os
import selectors
import subprocess
import sys
import time
from pathlib import Path


class McpProcess:
    def __init__(self, command, stderr_path):
        self.stderr_file = open(stderr_path, "wb")
        self.child = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=self.stderr_file, bufsize=0)
        self.selector = selectors.DefaultSelector()
        self.selector.register(self.child.stdout, selectors.EVENT_READ)
        self.buffer = bytearray()
        self.next_id = 1

    def response(self, request_id, timeout=30):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if b"\n" in self.buffer:
                line, _, remainder = self.buffer.partition(b"\n")
                self.buffer = bytearray(remainder)
                try:
                    obj = json.loads(line)
                except json.JSONDecodeError as exc:
                    raise RuntimeError("non-JSON MCP response") from exc
                if obj.get("id") == request_id:
                    return obj
                if "id" in obj:
                    raise RuntimeError(f"uncorrelated MCP response id {obj['id']!r}")
                continue
            remaining = deadline - time.monotonic()
            if not self.selector.select(max(0, remaining)):
                break
            chunk = os.read(self.child.stdout.fileno(), 65536)
            if not chunk:
                raise RuntimeError(f"MCP server exited early, code={self.child.poll()}")
            self.buffer.extend(chunk)
            if len(self.buffer) > 4 * 1024 * 1024:
                raise RuntimeError("MCP line exceeded 4 MiB")
        raise TimeoutError(f"MCP response timeout for id {request_id}")

    def exchange(self, method, params, timed=False):
        request_id = self.next_id
        self.next_id += 1
        start = time.perf_counter_ns() if timed else None
        wire = json.dumps({"jsonrpc": "2.0", "id": request_id, "method": method,
                           "params": params}, separators=(",", ":")).encode() + b"\n"
        self.child.stdin.write(wire)
        self.child.stdin.flush()
        response = self.response(request_id)
        elapsed = time.perf_counter_ns() - start if timed else None
        if "error" in response:
            raise RuntimeError(f"MCP error for {method}: {response['error']}")
        return response.get("result"), elapsed

    def notify_initialized(self):
        self.child.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
        self.child.stdin.flush()

    def close(self):
        try:
            self.child.stdin.close()
            self.child.wait(timeout=5)
        except (BrokenPipeError, subprocess.TimeoutExpired):
            self.child.terminate()
            try:
                self.child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.child.kill()
                self.child.wait()
        self.selector.close()
        self.stderr_file.close()


def bin_sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def affinity_prefix(mode, cpu):
    """Return the launcher prefix; macOS records lack of pinning explicitly."""
    return ["taskset", "-c", str(cpu)] if mode == "taskset" else []


def arm_command(arm, mode, upstream, gateway, driver_cpu, upstream_cpu):
    if arm == "direct":
        return affinity_prefix(mode, upstream_cpu) + upstream
    command = affinity_prefix(mode, driver_cpu) + [gateway, "--gateway-upstream-stdio",
                                                   "taskset" if mode == "taskset" else upstream[0]]
    upstream_args = ([("-c", str(upstream_cpu), *upstream)] if mode == "taskset"
                     else upstream[1:])
    for token in upstream_args:
        command += ["--gateway-upstream-arg", token]
    return command + ["--gateway-shards", "1", "--gateway-max-agents", "100",
                      "--gateway-max-records", "1000", "--gateway-max-bytes", "104857600"]


def run_arm(args, run_index, trial_index, arm, upstream, gateway, expected):
    stem = f"run{run_index:02d}-trial{trial_index:02d}-{arm}"
    raw = args.out / f"{stem}.csv"
    err = args.out / f"{stem}.stderr"
    command = [*json.loads(args.gateway_wrapper_json), *arm_command(
        arm, args.affinity_mode, upstream, gateway, args.driver_cpu, args.upstream_cpu)]
    proc = McpProcess(command, err)
    try:
        init, _ = proc.exchange("initialize", {"protocolVersion": "2025-06-18",
            "capabilities": {}, "clientInfo": {"name": "sqring-t9", "version": "1"}})
        if not isinstance(init, dict) or not init.get("protocolVersion"):
            raise RuntimeError("invalid initialize response")
        proc.notify_initialized()
        catalog, _ = proc.exchange("tools/list", {})
        if not isinstance(catalog, dict):
            raise RuntimeError("tools/list returned no object")
        matches = [t for t in catalog.get("tools", []) if t.get("name") == "echo"]
        if len(matches) != 1:
            raise RuntimeError(f"expected one echo tool, found {len(matches)}")
        schema = matches[0].get("inputSchema", {})
        if schema.get("type") != "object" or "message" not in schema.get("properties", {}):
            raise RuntimeError(f"echo schema changed: {schema!r}")
        arguments = {"message": "x" * 256}
        result, _ = proc.exchange("tools/call", {"name": "echo", "arguments": arguments})
        result_wire = json.dumps(result, sort_keys=True, separators=(",", ":"))
        if expected is not None and result_wire != expected:
            raise RuntimeError("direct/gateway echo results differ")
        expected = result_wire
        for _ in range(args.warmup - 1):
            result, _ = proc.exchange("tools/call", {"name": "echo", "arguments": arguments})
            if json.dumps(result, sort_keys=True, separators=(",", ":")) != expected:
                raise RuntimeError("warmup echo result changed")
        samples = []
        measured_started = time.perf_counter_ns()
        with raw.open("w", newline="") as file:
            writer = csv.writer(file)
            writer.writerow(["request_index", "duration_ns"])
            for index in range(args.measured):
                result, ns = proc.exchange("tools/call", {"name": "echo", "arguments": arguments}, timed=True)
                if json.dumps(result, sort_keys=True, separators=(",", ":")) != expected:
                    raise RuntimeError(f"measured echo result changed at {index}")
                writer.writerow([index, ns])
                samples.append(ns)
        measured_elapsed = time.perf_counter_ns() - measured_started
        samples.sort()
        n = len(samples)
        summary = {"samples": n, "p50_ns": samples[(n * 50 + 99) // 100 - 1],
                   "p95_ns": samples[(n * 95 + 99) // 100 - 1],
                   "p99_ns": samples[(n * 99 + 99) // 100 - 1],
                   "p99_9_ns": samples[(n * 999 + 999) // 1000 - 1],
                   "mean_ns": sum(samples) / n,
                   "phase_elapsed_ns": measured_elapsed,
                   "operations_per_second": n / (measured_elapsed / 1e9)}
        return {"arm": arm, "raw": raw.name, "stderr": err.name,
                "protocol_version": init["protocolVersion"], "echo_schema": schema,
                "echo_result_sha256": hashlib.sha256(result_wire.encode()).hexdigest(),
                "summary": summary}, expected
    finally:
        proc.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--upstream-json", required=True, help="JSON argv for pinned Everything server")
    parser.add_argument("--gateway", required=True)
    parser.add_argument("--platform-json", type=Path, required=True)
    parser.add_argument("--upstream-cpu", required=True)
    parser.add_argument("--driver-cpu", required=True)
    parser.add_argument("--gateway-wrapper-json", default="[]", help="optional profiler argv prefix")
    parser.add_argument("--affinity-mode", choices=["taskset", "none"], default="taskset",
                        help="CPU pinning launcher; use none on macOS and record the limitation")
    parser.add_argument("--run-index", type=int, required=True)
    parser.add_argument("--trials", type=int, default=10)
    parser.add_argument("--warmup", type=int, default=1000)
    parser.add_argument("--measured", type=int, default=300000)
    parser.add_argument("--arm", choices=["both", "direct", "gateway"], default="both")
    args = parser.parse_args()
    if min(args.trials, args.warmup, args.measured) < 1:
        parser.error("trials, warmup, measured must be positive")
    args.out.mkdir(parents=True, exist_ok=True)
    upstream = json.loads(args.upstream_json)
    if not isinstance(upstream, list) or not upstream or not all(isinstance(x, str) for x in upstream):
        parser.error("upstream-json must be a nonempty string argv array")
    if args.arm == "both" and args.gateway_wrapper_json != "[]":
        parser.error("profiling wrapper must use a single arm, outside latency trials")
    manifest = {"schema_version": 1, "run_index": args.run_index, "warmup": args.warmup,
                "measured": args.measured, "trials": [],
                "platform": json.loads(args.platform_json.read_text()),
                "gateway_sha256": bin_sha(args.gateway),
                "upstream_entry_sha256": bin_sha(upstream[1]) if len(upstream) > 1 and Path(upstream[1]).is_file() else None,
                "upstream_argv": upstream,
                "client_cpu": (sorted(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else None),
                "affinity_mode": args.affinity_mode,
                "affinity_note": ("CPU affinity recorded by sched_getaffinity" if hasattr(os, "sched_getaffinity")
                                  else "not available on this platform; CPU pinning not applied"),
                "driver_cpu": args.driver_cpu, "upstream_cpu": args.upstream_cpu}
    output = args.out / f"gateway-run{args.run_index:02d}.json"
    expected = None
    try:
        for trial in range(1, args.trials + 1):
            arms = (["direct", "gateway"] if trial % 2 else ["gateway", "direct"])
            if args.arm != "both":
                arms = [args.arm]
            for arm in arms:
                result, expected = run_arm(args, args.run_index, trial, arm, upstream,
                                           args.gateway, expected)
                manifest["trials"].append({"trial": trial, **result})
                output.write_text(json.dumps(manifest, indent=2) + "\n")
    except BaseException as exc:
        manifest["error"] = repr(exc)
        output.write_text(json.dumps(manifest, indent=2) + "\n")
        raise


if __name__ == "__main__":
    main()
