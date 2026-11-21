"""Bounded model-directed tool pilot on local Ollama and frozen tuning cases."""
import argparse
from functools import partial
from http.client import HTTPException
import json
from pathlib import Path
import random
import re
import subprocess
import tempfile

from evaluation_fixtures import (FROZEN_SHA256, RECIPES, cases, corpus, digest, expected_selection,
                                 manifest, oracle, task)
from isolated import evaluate
from local_model_pilot import MODEL, OPTIONS, RESULT, request, usage
from local_pilot import ROUTES, sha256
from paged_replay import PROJECTION, declarative_projection, observe
from program_evidence import MAX_SOURCE_BYTES, new_store, save_source
from terminal_selection import SELECTION_SCHEMA, render_selection

ACTION_SCHEMA = {"type": "object", "additionalProperties": False,
                 "required": ["action", "answer"], "properties": {
                     "action": {"enum": ["read", "finish"]}, "answer": RESULT}}
GENERATION = {**OPTIONS, "num_predict": 512}
STAGED_GENERATION = {**GENERATION, "num_ctx": 32768}
DECISION_CAP = 64
AUTHOR_CAP = 512
SESSION_SECONDS = 90
PINNED_MODEL_DIGESTS = {
    "qwen3-vl:8b-instruct": "0533d74300e4f9bc367d675d4e64ffd073d50ff16a2b4096cc2e8a1cf8c96319",
}
LOCAL_MODELS = (MODEL, "qwen2.5:3b-instruct", *PINNED_MODEL_DIGESTS)
AUTHORED_PROFILES = {"authored": "authored-in-linux", "authored-contract": "authored-contract-in-linux",
                     "authored-status": "authored-status-in-linux",
                     "authored-selection": "authored-selection-in-linux"}
PROFILES = ("screen", "expanded", "staged", *AUTHORED_PROFILES)
CONTRACT_FIXTURE_SHA256 = "96179db28768dfe82fea6462dccfd0cef8c805cd97b358c90741031277a96e4f"
STATUS_FIXTURE_SHA256 = "3b35a5d7ddf052aa97cc25cac1d5f56ac23088f50f4867e55f3447ecd4accd1d"
CONTRACT_BANKS = {"authored-contract": ("author-contract-tuning", CONTRACT_FIXTURE_SHA256),
                  "authored-status": ("answer-status-tuning", STATUS_FIXTURE_SHA256),
                  "authored-selection": ("selection-tuning",
                                         "462913576b65e2290856ab6d3830e884ccacdd7feb68e6c81fad54c30af7d63e")}


def contract_cases(profile="authored-contract"):
    return [(recipe, CONTRACT_BANKS[profile][0], 0) for recipe in RECIPES]


def verify_cached_model(tags, name):
    if not isinstance(tags, dict) or not isinstance(tags.get("models"), list):
        raise ValueError("invalid cached model inventory")
    matching = [row for row in tags["models"] if isinstance(row, dict) and row.get("name") == name]
    if len(matching) != 1 or matching[0].get("remote_model") or matching[0].get("remote_host"):
        raise ValueError("unique cached local model not available")
    observed = matching[0].get("digest")
    if not isinstance(observed, str) or not re.fullmatch(r"[a-f0-9]{64}", observed):
        raise ValueError("invalid cached model digest")
    if name in PINNED_MODEL_DIGESTS and observed != PINNED_MODEL_DIGESTS[name]:
        raise ValueError("cached model digest mismatch")
    return observed


def contract_fixture_digest(profile="authored-contract"):
    return digest([{**task(*case), "corpus_sha256": digest(corpus(*case)),
                    "oracle_sha256": digest(oracle(*case)),
                    **({"selection_sha256": digest(expected_selection(*case))}
                       if profile == "authored-selection" else {})} for case in contract_cases(profile)])


def action_schedule(profile, seed):
    if profile not in PROFILES:
        raise ValueError("unknown tuning profile")
    rng = random.Random(seed)
    schedule = []
    bank = contract_cases(profile) if profile in CONTRACT_BANKS else cases("tuning")
    for case in bank:
        if profile in CONTRACT_BANKS:
            selected = True
        elif profile == "authored":
            selected = case[2] == 3
        elif profile == "staged":
            selected = case[2] == 2
        elif profile == "expanded":
            selected = case[2] == 1
        else:
            selected = case[0].name in {"single", "pages-4"} and case[2] == 0
        if selected:
            arms = list(ROUTES)
            rng.shuffle(arms)
            schedule.extend((case, arm) for arm in arms)
    return schedule


def policy(conn, spec, arm, choose, finish=None, projection=None):
    pages_read, evidence, available = 0, [], True
    max_pages = spec["max_page_attempts"]
    for _ in range(max_pages + 1):
        conn.remaining()
        state = {"task": spec["prompt"], "pages_read": pages_read,
                 "pages_total": max_pages, "page_failure": not available, "rows": evidence}
        action = choose(state, projected=arm in "CD")
        conn.remaining()
        if (not isinstance(action, dict) or set(action) != {"action", "answer"}
                or action["action"] not in ("read", "finish")):
            raise ValueError("invalid fixture action")
        if action["action"] == "finish":
            if finish is not None:
                answer = finish(state, projected=arm in "CD")
                conn.remaining()
                return answer
            return action["answer"]  # Independent oracle checks answer and trace.
        if not available or pages_read >= max_pages:
            raise ValueError("read outside page budget")
        pages_read += 1
        page = conn.call("read_page", {"page": str(pages_read)})
        if page == {"status": "unavailable"}:
            evidence.clear()
            available = False
            continue
        if page.get("status") != "ok":
            raise ValueError("unexpected fixture response")
        rows = page["rows"]
        if arm in "AB":
            evidence.extend(rows)
        else:
            expected = declarative_projection(rows, spec["query"])
            if arm == "C":
                data = {"rows": rows, "query": spec["query"]}
                projected = (projection(data, remaining=conn.remaining) if projection is not None
                             else evaluate(PROJECTION, data, remaining=conn.remaining))
                if digest(projected) != digest(expected):
                    raise ValueError("invalid guest projection")
                evidence.extend(projected)
            else:
                evidence.extend(expected)
    raise ValueError("turn budget exhausted")


def choose_action(port, input_value, projected, turns, *, model=MODEL, remaining=None):
    instruction = (
        "Choose read if pages_read is less than pages_total and page_failure is false. "
        "Otherwise finish. When reading, set answer to status ok and empty records as a placeholder. "
        "When finishing, return the task's actual answer. "
        + ("Rows are already exact matches. " if projected else "Filter rows by exact title. ")
        + "Do not invent IDs or slide counts. Task state: "
        + json.dumps(input_value, separators=(",", ":"))
    )
    read_available = (not input_value["page_failure"]
                      and input_value["pages_read"] < input_value["pages_total"])
    available_actions = ["read", "finish"] if read_available else ["finish"]
    schema = {**ACTION_SCHEMA, "properties": {
        **ACTION_SCHEMA["properties"], "action": {"enum": available_actions}}}
    turn = {"prompt_bytes": len(instruction.encode()), "input_tokens": None,
            "output_tokens": None, "done_reason": None, "action": None}
    turns.append(turn)
    reply = request(port, "/api/generate", {
        "model": model, "stream": False, "prompt": instruction, "format": schema,
        "options": GENERATION, "keep_alive": "5m",
    }, remaining=remaining)
    turn.update(input_tokens=usage(reply, "prompt_eval_count"), output_tokens=usage(reply, "eval_count"),
                done_reason=reply.get("done_reason"))
    if reply.get("done") is not True or turn["done_reason"] != "stop":
        raise ValueError("provider output did not finish")
    action = json.loads(reply["response"])
    if isinstance(action, dict) and action.get("action") in ("read", "finish"):
        turn["action"] = action["action"]
    return action


def staged_request(port, state, projected, turns, *, model, phase, remaining=None,
                   answer_spec=None, selection_output=False):
    if phase == "decision":
        partial = {key: value for key, value in state.items() if key != "rows"}
        enabled = (not state["page_failure"] and state["pages_read"] < state["pages_total"])
        schema = {"type": "object", "required": ["action"], "additionalProperties": False,
                  "properties": {"action": {"enum": ["read", "finish"] if enabled else ["finish"]}}}
        instruction = "Read while another page is available; otherwise finish. State: "
        data = partial
    else:
        schema = RESULT
        instruction = ("Return the exact task answer in the requested schema. "
                       "If page_failure is true, return unavailable and no records. "
                       "For a sole match query, zero matches means missing and multiple means ambiguous. "
                       + ("All rows supplied are exact matches. " if projected
                          else "Filter by exact title, not by prefix. ")
                       + "For ok include all requested matches in page order. State: ")
        data = state
        if answer_spec is not None:
            instruction = (
                "Return status and records as JSON. Apply these rules in order. "
                "1) If page_failure is true, use unavailable and no records. Otherwise continue. "
                "2) Match only rows whose title equals query, not prefixes. "
                + ("The supplied rows have already been limited to exact matches. " if projected else "")
                + "3) In unique mode, zero matches means missing and no records; "
                "more than one match means ambiguous and no records; exactly one means ok "
                "with that record. In projection mode, use ok with every exact match in input "
                "order, including an empty array when there are no matches. "
                "Each output record contains only id and slides. Input: "
            )
            data = {"mode": answer_spec["mode"], "query": answer_spec["query"],
                    "page_failure": state["page_failure"], "rows": state["rows"]}
        if selection_output:
            schema = SELECTION_SCHEMA
            instruction = (
                'Return one JSON object with an "ids" list of strings only. '
                'If page_failure is true, return an empty list. Otherwise select every ID '
                'whose title exactly equals query, in the order of the input rows. Do not '
                'choose just one match: include all exact matches, even in unique mode. '
                + ('All supplied rows are exact matches. ' if projected else '')
                + 'Do not invent IDs or summarize. Input: '
            )
    prompt = instruction + json.dumps(data, separators=(",", ":"))
    turn = {"phase": phase, "prompt_bytes": len(prompt.encode()), "input_tokens": None,
            "output_tokens": None, "done_reason": None, "action": None}
    turns.append(turn)
    opts = {**STAGED_GENERATION, "num_predict": DECISION_CAP} if phase == "decision" else STAGED_GENERATION
    reply = request(port, "/api/generate",
                    {"model": model, "stream": False, "prompt": prompt, "format": schema,
                     "options": opts, "keep_alive": "5m"}, remaining=remaining)
    turn.update(input_tokens=usage(reply, "prompt_eval_count"), output_tokens=usage(reply, "eval_count"),
                done_reason=reply.get("done_reason"))
    if reply.get("done") is not True or turn["done_reason"] != "stop":
        raise ValueError("provider output did not finish")
    output = json.loads(reply["response"])
    if phase == "answer":
        if selection_output:
            answer = render_selection(output, state["rows"], mode=answer_spec["mode"],
                                      failed=state["page_failure"])
            turn["selected_ids"] = output["ids"]
            return answer
        return output
    if not isinstance(output, dict) or set(output) != {"action"} or output["action"] not in {"read", "finish"}:
        raise ValueError("invalid action-only response")
    turn["action"] = output["action"]
    return {"action": output["action"], "answer": None}


def author_projection(port, spec, turns, *, model, store, remaining=None, explicit_contract=False):
    instruction = ("Write one pure JavaScript function expression implementing a page projection. "
                   "Its input is an object with query (string) and rows (array of synthetic "
                   "objects with id, title, slides and notes). Return an array with only id "
                   "and slides for rows whose title equals query exactly, in input order. "
                   "Return [] when none match. Do not use external capabilities or mutate input. "
                   "Return the function expression as source, with no Markdown. Task: " + spec["prompt"])
    if explicit_contract:
        instruction = (
            'Return JSON with one string field, "source". Its value must be one standalone '
            'JavaScript arrow function with one destructured object parameter, starting '
            'with ({query, rows}) =>. The caller invokes the function; do not invoke it in '
            'your source or use arguments. query is a string; rows is a page of objects '
            'with id, title, slides and notes. Return an array with only id and slides '
            'for rows whose title exactly equals query, preserving page order. Return [] '
            'for no match. No Markdown, explanatory text, I/O, or mutation.'
        )
    turn = {"phase": "author", "prompt_bytes": len(instruction.encode()), "input_tokens": None,
            "output_tokens": None, "done_reason": None, "source_sha256": None,
            "source_bytes": None}
    turns.append(turn)
    reply = request(port, "/api/generate", {
        "model": model, "stream": False, "prompt": instruction,
        "format": {"type": "object", "required": ["source"], "additionalProperties": False,
                   "properties": {"source": {"type": "string"}}},
        "options": {**STAGED_GENERATION, "num_predict": AUTHOR_CAP}, "keep_alive": "5m",
    }, remaining=remaining)
    turn.update(input_tokens=usage(reply, "prompt_eval_count"), output_tokens=usage(reply, "eval_count"),
                done_reason=reply.get("done_reason"))
    if reply.get("done") is not True or turn["done_reason"] != "stop":
        raise ValueError("program authoring did not finish")
    output = json.loads(reply["response"])
    if not isinstance(output, dict) or set(output) != {"source"}:
        raise ValueError("program authoring returned an invalid object")
    source = output["source"]
    if not isinstance(source, str) or not source.strip() or len(source.encode()) > MAX_SOURCE_BYTES:
        raise ValueError("invalid authored source length")
    turn["source_sha256"], turn["source_bytes"] = save_source(store, source)
    return source


def preflight_authored():
    from sandbox_probe import check
    summary = check()
    if evaluate("() => true", {}, require_linux_sandbox=True) is not True:
        raise ValueError("sandbox engine preflight failed")
    return summary


def authored_policy(conn, spec, arm, choose, finish, author, *, contract_receipt=None):
    projection = None
    if arm == "C":
        conn.remaining()
        source = author(spec)
        conn.remaining()

        def projection(data, *, remaining):
            return evaluate(source, data, remaining=remaining, require_linux_sandbox=True)

        if contract_receipt is not None:
            query = "abi-test"
            rows = [{"id": "first", "title": query, "slides": 13, "notes": "synthetic"},
                    {"id": "miss", "title": "abi-test extra", "slides": 7, "notes": ""}]
            try:
                for sample, expected in (([], []), (rows, [{"id": "first", "slides": 13}])):
                    received = projection({"query": query, "rows": sample}, remaining=conn.remaining)
                    if digest(received) != digest(expected):
                        raise ValueError("authored program failed the interface canary")
            except TimeoutError:
                contract_receipt["status"] = "timeout"
                raise
            except ValueError:
                contract_receipt["status"] = "rejected"
                raise
            contract_receipt["status"] = "passed"
    return policy(conn, spec, arm, choose, finish, projection=projection)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True, type=int)
    parser.add_argument("--gateway", required=True, type=Path)
    parser.add_argument("--model", choices=LOCAL_MODELS, default=MODEL)
    parser.add_argument("--profile", choices=PROFILES,
                        default="screen")
    parser.add_argument("--program-evidence-parent", type=Path,
                        help="existing private parent for a new authored program store")
    args = parser.parse_args()
    if digest(manifest()) != FROZEN_SHA256:
        parser.error("frozen workload mismatch")
    if args.model in PINNED_MODEL_DIGESTS and args.profile != "authored-selection":
        parser.error("the larger pinned candidate is scoped to authored-selection tuning")
    authored = args.profile in AUTHORED_PROFILES
    explicit_contract = args.profile in CONTRACT_BANKS
    contract_digest = CONTRACT_BANKS[args.profile][1] if explicit_contract else None
    if explicit_contract and contract_fixture_digest(args.profile) != contract_digest:
        parser.error("authored contract fixture digest mismatch")
    if not authored and args.program_evidence_parent is not None:
        parser.error("program evidence applies only to the authored profile")
    sandbox = None
    if authored:
        try:
            sandbox = preflight_authored()
        except (ValueError, RuntimeError, OSError, subprocess.SubprocessError) as exc:
            parser.error(f"model-authored execution not qualified: {exc}")
        if args.program_evidence_parent is None:
            parser.error("authored profile requires --program-evidence-parent")
    try:
        model_digest = verify_cached_model(request(args.port, "/api/tags"), args.model)
    except (ValueError, OSError, HTTPException) as exc:
        parser.error(str(exc))
    binary = args.gateway.resolve(strict=True)
    store = new_store(args.program_evidence_parent) if authored else None
    schedule = action_schedule(args.profile, GENERATION["seed"])
    staged = args.profile == "staged" or authored
    print(json.dumps({"type": "manifest", "study": "local-model-directed-tuning-only",
                      "model": args.model, "digest": model_digest,
                      "generation": STAGED_GENERATION if staged else GENERATION,
                      "decision_cap": DECISION_CAP if staged else None,
                      "author_cap": AUTHOR_CAP if authored else None, "sandbox_probe": sandbox,
                      "program_store": store.name if store is not None else None,
                      "action_profile": (AUTHORED_PROFILES[args.profile] if authored else
                                         "staged-masking" if staged else "live-capability-masking"),
                      "tuning_profile": args.profile,
                      "fixture_sha256": FROZEN_SHA256, "gateway_sha256": sha256(binary),
                      **({"contract_fixture_sha256": contract_digest} if explicit_contract else {}),
                      "runner_sha256": sha256(Path(__file__)),
                      "ollama": request(args.port, "/api/version")["version"],
                      "schedule": [[task(*case)["case_id"], arm] for case, arm in schedule]}), flush=True)
    for case, arm in schedule:
        turns = []
        contract = {"status": "not-run"} if explicit_contract and arm == "C" else None

        def choose(value, *, projected, remaining):
            try:
                if staged:
                    return staged_request(args.port, value, projected, turns,
                                          model=args.model, phase="decision", remaining=remaining)
                return choose_action(args.port, value, projected, turns, model=args.model,
                                     remaining=remaining)
            except TimeoutError:
                raise
            except (OSError, HTTPException, KeyError, ValueError) as exc:
                raise ValueError("local provider output unavailable") from exc

        def finish(value, *, projected, remaining, spec):
            try:
                return staged_request(args.port, value, projected, turns,
                                      model=args.model, phase="answer", remaining=remaining,
                                      answer_spec=spec if args.profile in {"authored-status", "authored-selection"} else None,
                                      selection_output=args.profile == "authored-selection")
            except TimeoutError:
                raise
            except (OSError, HTTPException, KeyError, ValueError) as exc:
                raise ValueError("local provider answer unavailable") from exc

        def author(spec, *, remaining):
            try:
                return author_projection(args.port, spec, turns, model=args.model, store=store,
                                         remaining=remaining, explicit_contract=explicit_contract)
            except TimeoutError:
                raise
            except (OSError, HTTPException, KeyError, ValueError) as exc:
                raise ValueError("local provider program unavailable") from exc

        def run_policy(conn, spec):
            bounded_choose = partial(choose, remaining=conn.remaining)
            bounded_finish = partial(finish, remaining=conn.remaining, spec=spec)
            if authored:
                return authored_policy(conn, spec, arm, bounded_choose, bounded_finish,
                                       partial(author, remaining=conn.remaining), contract_receipt=contract)
            return policy(conn, spec, arm, bounded_choose, bounded_finish if staged else None)

        with tempfile.TemporaryDirectory(prefix="sqring-model-actions-") as temp:
            row = observe(case, binary, Path(temp), ROUTES[arm], evaluate,
                          run_policy=run_policy,
                          timeout=SESSION_SECONDS)
        row.update(type="attempt", arm=arm, turns=turns, model_turns=len(turns))
        if explicit_contract:
            row["interface_canary"] = contract
        if args.profile == "authored-selection":
            proposal = turns[-1].get("selected_ids") if turns and turns[-1].get("phase") == "answer" else None
            row["selection_exact"] = proposal == expected_selection(*case)
            if row["status"] == "answered" and not row["selection_exact"]:
                row["status"] = "invalid"
        for key in ("input_tokens", "output_tokens"):
            row[key] = sum(t[key] for t in turns) if turns and all(
                t[key] is not None for t in turns) else None
        print(json.dumps(row), flush=True)
    print(json.dumps({"type": "summary", "scheduled": len(schedule)}))


if __name__ == "__main__":
    main()
