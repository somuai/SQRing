"""Correctness-only replay of the frozen corpus over real MCP stdio."""
import argparse
import json
from pathlib import Path
import sys
import tempfile
from time import perf_counter_ns

from evaluation_fixtures import (FROZEN_SHA256, cases, corpus, digest,
                                 manifest, oracle, score, task)
from session import FixtureSession
from workflow import HERE, client

TOOL = {
    "name": "read_page", "description": "Read a page of synthetic records.",
    "annotations": {"readOnlyHint": True},
    "inputSchema": {"type": "object", "properties": {"page": {"type": "string"}},
                    "required": ["page"], "additionalProperties": False},
}
PROJECTION = """x => x.rows.filter(r => r.title === x.query)
                          .map(r => ({id:r.id, slides:r.slides}))"""


class PagedSession(FixtureSession):
    FIELDS = {"read_page": "page"}
    MAX_CALLS = 16

    @staticmethod
    def validate_catalog(catalog):
        if "nextCursor" in catalog or [tool for tool in catalog["tools"]
                                       if tool["name"] == "read_page"] != [TOOL]:
            raise ValueError("unexpected page catalog")


def upstream(path, trace):
    fixture = json.loads(path.read_text())
    pages = fixture["pages"]
    with trace.open("x") as receipt:
        attempts = 0
        for line in sys.stdin:
            request = json.loads(line)
            if "id" not in request:
                continue
            method = request["method"]
            if method == "initialize":
                result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                          "serverInfo": {"name": "sqring-frozen-pages", "version": "1"}}
            elif method == "tools/list":
                result = {"tools": [TOOL]}
            elif method == "tools/call":
                arguments = request["params"]["arguments"]
                if (request["params"]["name"] != "read_page" or attempts >= len(pages)
                        or arguments != {"page": str(attempts + 1)}):
                    raise ValueError("fixture requires one sequential attempt per page")
                attempts += 1
                print(attempts, file=receipt, flush=True)
                payload = ({"status": "unavailable"} if attempts == fixture["failed_page"]
                           else {"status": "ok", "rows": pages[attempts - 1]})
                result = {"content": [{"type": "text", "text": json.dumps(payload)}]}
            else:
                raise ValueError("unexpected fixture method")
            print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}), flush=True)


def declarative_projection(rows, query):
    # The schema and operator are fixed; this is data projection, not eval.
    fields = ("id", "slides")
    return [dict(zip(fields, values)) for values in
            (tuple(row[field] for field in fields) for row in rows if row["title"] == query)]


def collect(connection, spec, guest=None, *, declarative=False, raw_rows=None):
    records = []
    for page in range(1, spec["max_page_attempts"] + 1):
        payload = connection.call("read_page", {"page": str(page)})
        if payload == {"status": "unavailable"}:
            return {"status": "unavailable", "records": []}
        if not isinstance(payload, dict) or payload.get("status") != "ok":
            raise ValueError("unexpected page disposition")
        rows = payload["rows"]
        if raw_rows is not None:
            raw_rows.extend(rows)
        expected = (declarative_projection(rows, spec["query"]) if declarative else
                    [{"id": row["id"], "slides": row["slides"]} for row in rows
                     if row["title"] == spec["query"]])
        if guest is not None:
            projected = guest(PROJECTION, {"rows": rows, "query": spec["query"]},
                              remaining=connection.remaining)
            if digest(projected) != digest(expected):
                raise ValueError("guest projection is inconsistent with page")
            records.extend(projected)
        else:
            records.extend(expected)
    if spec["mode"] == "unique" and len(records) != 1:
        return {"status": "ambiguous" if records else "missing", "records": []}
    return {"status": "ok", "records": records}


def observe(case, binary, split_dir, route, guest, *, raw_rows=None, run_policy=None, timeout=15):
    if route not in ("direct_fixed", "gateway_fixed", "gateway_js", "gateway_declarative"):
        raise ValueError("unknown replay route")
    spec = task(*case)
    trace = split_dir / "pages.log"
    fixture = split_dir / "fixture.json"
    fixture.write_text(json.dumps(corpus(*case)))
    command = [sys.executable, str(HERE / "paged_replay.py"),
               "--upstream", str(fixture), str(trace)]
    via_gateway = route != "direct_fixed"
    if via_gateway:
        command = client.arm_command("gateway", "none", command, str(binary), 0, 0)
    log = split_dir / "gateway.log"
    answer = None
    started = perf_counter_ns()
    try:
        with PagedSession(command, log, timeout=timeout) as connection:
            if run_policy is None:
                answer = collect(connection, spec, guest if route == "gateway_js" else None,
                                 declarative=route == "gateway_declarative", raw_rows=raw_rows)
            else:
                answer = run_policy(connection, spec)
        status = "answered"
    except TimeoutError:
        status = "timeout"
        answer = None
    except (RuntimeError, ValueError, OSError, KeyError, TypeError):
        status = "error"
        answer = None
    elapsed = perf_counter_ns() - started
    attempts = [int(line) for line in trace.read_text().splitlines()] if trace.exists() else []
    outcome = score(oracle(*case), answer, attempts)
    audit_ok = None
    audits = None
    if via_gateway:
        try:
            events = [json.loads(line) for line in log.read_text().splitlines() if line.startswith("{")]
            audits = [[e["tool"], e["source"], e["status"], e["interrupted"]] for e in events
                      if e.get("event") == "sqring_gateway_audit"]
            audit_ok = status == "answered" and audits == [
                ["read_page", "upstream", "success", False]] * len(attempts)
        except (OSError, ValueError, KeyError, AttributeError, TypeError):
            audit_ok = False
    if status == "answered" and (not all(outcome.values()) or audit_ok is False):
        status = "invalid"
    return {"case_id": spec["case_id"], "route": route, "page_attempts": attempts,
            "status": status, "answer": answer, "audit_ok": audit_ok, "gateway_audit": audits,
            "elapsed_ns": elapsed, "input_tokens": None, "output_tokens": None,
            "model_turns": None, "cost_microusd": None, **outcome}


def replay(case, binary, split_dir, route, guest):
    observation = observe(case, binary, split_dir, route, guest)
    if observation["status"] != "answered":
        raise ValueError(f"{observation['case_id']} {route}: replay {observation['status']}")
    return {"case_id": observation["case_id"], "route": route,
            "pages": len(observation["page_attempts"]),
            "gateway_audited": observation["audit_ok"] is True,
            "trace_exact": True, "answer_exact": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", nargs=2, type=Path, help=argparse.SUPPRESS)
    parser.add_argument("--gateway", type=Path)
    parser.add_argument("--split", choices=("tuning",), default="tuning")
    args = parser.parse_args()
    if args.upstream:
        upstream(*args.upstream)
        return
    if args.gateway is None:
        parser.error("--gateway is required")
    if digest(manifest()) != FROZEN_SHA256:
        parser.error("frozen workload mismatch")
    from isolated import evaluate
    for case in cases(args.split):
        for route in ("direct_fixed", "gateway_fixed", "gateway_js"):
            with tempfile.TemporaryDirectory(prefix="sqring-page-replay-") as directory:
                print(json.dumps(replay(case, args.gateway.resolve(), Path(directory),
                                        route, evaluate)), flush=True)


if __name__ == "__main__":
    main()
