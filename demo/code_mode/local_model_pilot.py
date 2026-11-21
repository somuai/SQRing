"""One-turn, tuning-only payload comparison against an existing local Ollama."""
import argparse
import http.client
import json
from pathlib import Path
import random
import socket
import tempfile
from threading import Timer
from time import monotonic, perf_counter_ns

from evaluation_fixtures import FROZEN_SHA256, cases, oracle, score, task
from isolated import evaluate
from local_pilot import ROUTES, sha256
from paged_replay import observe

MODEL = "qwen2.5:0.5b-instruct"
CASE_NAMES = {"projection-narrow", "pages-4"}
OPTIONS = {"num_ctx": 8192, "num_predict": 160, "temperature": 0, "seed": 20261120}
RESULT = {"type": "object", "required": ["status", "records"],
          "additionalProperties": False,
          "properties": {"status": {"enum": ["ok", "missing", "ambiguous", "unavailable"]},
                         "records": {"type": "array", "items": {
                             "type": "object", "required": ["id", "slides"],
                             "additionalProperties": False,
                             "properties": {"id": {"type": "string"},
                                            "slides": {"type": "integer"}}}}}}


def request(port, path, payload=None, *, remaining=None):
    budget = min(45, remaining()) if remaining is not None else 45
    if budget <= 0:
        raise TimeoutError("local provider deadline exceeded")
    deadline = monotonic() + budget
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=budget)
    watchdog = None
    try:
        connection.connect()
        sock = connection.sock

        def interrupt():
            try:
                sock.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

        watchdog = Timer(max(0, deadline - monotonic()), interrupt)
        watchdog.start()
        connection.request("GET" if payload is None else "POST", path,
                           body=None if payload is None else json.dumps(payload),
                           headers={"Content-Type": "application/json"})
        with connection.getresponse() as reply:
            if reply.status != 200:
                raise ValueError(f"local provider HTTP {reply.status}")
            body = reply.read(262145)
        if len(body) > 262144:
            raise ValueError("provider response exceeded bound")
        result = json.loads(body)
        if monotonic() >= deadline:
            raise TimeoutError("local provider deadline exceeded")
        return result
    except (OSError, http.client.HTTPException, ValueError) as exc:
        if monotonic() >= deadline or isinstance(exc, TimeoutError):
            raise TimeoutError("local provider deadline exceeded") from exc
        raise
    finally:
        if watchdog is not None:
            watchdog.cancel()
            watchdog.join()
        connection.close()


def prompt(query, rows):
    return ("Return status ok and only id and slides for rows whose title exactly matches the query. "
            "Preserve row order. Do not include other titles or fields. Query and rows as JSON:\n"
            + json.dumps({"query": query, "rows": rows}, separators=(",", ":")))


def usage(reply, name):
    value = reply.get(name)
    return value if type(value) is int and value >= 0 else None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gateway", type=Path, required=True)
    parser.add_argument("--port", type=int, required=True)
    args = parser.parse_args()
    tags = request(args.port, "/api/tags").get("models", [])
    models = [row for row in tags if row.get("name") == MODEL and not row.get("remote_model")]
    if len(models) != 1 or not models[0].get("digest"):
        parser.error("cached local model not present; do not download or use a cloud model")
    build = request(args.port, "/api/version")["version"]
    binary = args.gateway.resolve(strict=True)
    seed = OPTIONS["seed"]
    rng = random.Random(seed)
    plan = []
    for case in cases("tuning"):
        if case[0].name in CASE_NAMES and case[2] == 0:
            arms = list(ROUTES)
            rng.shuffle(arms)
            plan.extend((case, arm) for arm in arms)
    print(json.dumps({"type": "manifest", "study": "local-one-turn-payload-tuning-only",
                      "model": MODEL, "model_digest": models[0]["digest"], "ollama": build,
                      "gateway_sha256": sha256(binary), "fixture_sha256": FROZEN_SHA256,
                      "runner_sha256": sha256(Path(__file__)), "options": OPTIONS,
                      "schedule": [[task(*c)["case_id"], a] for c, a in plan]}), flush=True)
    for case, arm in plan:
        spec = task(*case)
        route = ROUTES[arm]
        raw = []
        row = {"type": "attempt", "case_id": spec["case_id"], "arm": arm, "route": route,
               "input_tokens": None, "output_tokens": None, "provider_requests": 0,
               "status": "error", "correct": False, "provider_status": None,
               "model_visible_bytes": None, "answer": None, "cost_microusd": None}
        start = perf_counter_ns()
        with tempfile.TemporaryDirectory(prefix="sqring-model-pilot-") as path:
            fixture = observe(case, binary, Path(path), route, evaluate, raw_rows=raw)
        row["page_attempts"] = fixture["page_attempts"]
        row["audit_ok"] = fixture["audit_ok"]
        if fixture["status"] == "answered":
            rows = raw if arm in "AB" else [
                {**value, "title": spec["query"]} for value in fixture["answer"]["records"]]
            text = prompt(spec["query"], rows)
            row["model_visible_bytes"] = len(text.encode())
            row["provider_requests"] = 1
            try:
                reply = request(args.port, "/api/generate",
                                {"model": MODEL, "prompt": text, "stream": False,
                                 "format": RESULT, "options": OPTIONS, "keep_alive": "5m"})
                row["input_tokens"] = usage(reply, "prompt_eval_count")
                row["output_tokens"] = usage(reply, "eval_count")
                row["provider_status"] = reply.get("done_reason")
                answer = json.loads(reply["response"])
                row.update(status="answered", answer=answer)
                row["correct"] = (reply.get("done") is True and reply.get("done_reason") == "stop"
                                  and all(score(oracle(*case), answer, row["page_attempts"]).values()))
            except (OSError, ValueError, KeyError, TypeError, http.client.HTTPException):
                pass
        row["elapsed_ns"] = perf_counter_ns() - start
        print(json.dumps(row), flush=True)
    print(json.dumps({"type": "summary", "completed_schedule": len(plan)}))


if __name__ == "__main__":
    main()
