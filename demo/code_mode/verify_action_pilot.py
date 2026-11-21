"""Verify model-action pilot accounting and exact successful task evidence."""
import argparse
from collections import Counter, defaultdict
import json
import re
from pathlib import Path

from evaluation_fixtures import FROZEN_SHA256, expected_selection, oracle, score, task
from local_pilot import ROUTES
from model_action_pilot import (AUTHORED_PROFILES, CONTRACT_BANKS, PINNED_MODEL_DIGESTS,
                                action_schedule, contract_fixture_digest)
from program_evidence import load_source
from sandbox_probe import DENIED


def verify(rows, *, program_store=None):
    if len(rows) < 2 or rows[0].get("study") != "local-model-directed-tuning-only":
        raise ValueError("invalid pilot receipt")
    header, tail = rows[0], rows[-1]
    if header["fixture_sha256"] != FROZEN_SHA256:
        raise ValueError("fixture digest mismatch")
    profile = header.get("tuning_profile", "screen")
    pinned = PINNED_MODEL_DIGESTS.get(header["model"])
    if pinned is not None and (profile != "authored-selection" or header.get("digest") != pinned):
        raise ValueError("pinned model or profile mismatch")
    authored = profile in AUTHORED_PROFILES
    explicit_contract = profile in CONTRACT_BANKS
    if explicit_contract and (header.get("contract_fixture_sha256") != CONTRACT_BANKS[profile][1]
                              or contract_fixture_digest(profile) != CONTRACT_BANKS[profile][1]):
        raise ValueError("authored contract fixture digest mismatch")
    if authored and (header.get("sandbox_probe") != DENIED
                     or header.get("action_profile") != AUTHORED_PROFILES[profile]):
        raise ValueError("missing Linux isolation receipt")
    if authored and (program_store is None or program_store.name != header.get("program_store")):
        raise ValueError("missing or mismatched program evidence directory")
    plan = action_schedule(profile, header["generation"]["seed"])
    if len(rows) != len(plan) + 2:
        count = "eight" if profile == "screen" else "32"
        raise ValueError(f"expected one manifest, {count} attempts and one summary")
    refs = {task(*case)["case_id"]: oracle(*case) for case, _ in plan}
    selections = {task(*case)["case_id"]: expected_selection(*case) for case, _ in plan}
    attempts = rows[1:-1]
    schedule = [[row["case_id"], row["arm"]] for row in attempts]
    if (header["schedule"] != schedule
            or schedule != [[task(*case)["case_id"], arm] for case, arm in plan]
            or tail != {"type": "summary", "scheduled": len(attempts)}):
        raise ValueError("missing, repeated or reordered attempt")
    disposition = Counter()
    per_recipe = defaultdict(Counter)
    limit_stops = 0
    programs = set()
    for row in attempts:
        arm, case = row["arm"], row["case_id"]
        if row["type"] != "attempt" or row["route"] != ROUTES[arm]:
            raise ValueError("unexpected route")
        status = row["status"]
        turns = row["turns"]
        if profile == "authored-selection":
            proposal = turns[-1].get("selected_ids") if turns and turns[-1].get("phase") == "answer" else None
            exact = proposal == selections[case]
            if row["selection_exact"] is not exact or (status == "answered" and not exact):
                raise ValueError("selection receipt does not match exact fixture IDs")
        limit_stops += sum(turn.get("done_reason") == "length" for turn in turns)
        staged = profile == "staged" or authored
        author_expected = authored and arm == "C"
        authors = [t for t in turns if t.get("phase") == "author"]
        if authors and (not author_expected or len(authors) != 1 or authors[0] is not turns[0]):
            raise ValueError("unplanned authoring call")
        if authors:
            sha, size = (authors[0].get(key) for key in ("source_sha256", "source_bytes"))
            if sha is not None or size is not None:
                try:
                    load_source(program_store, sha, size)
                except (OSError, ValueError) as exc:
                    raise ValueError("missing or altered authored program evidence") from exc
                programs.add(sha + ".js")
        if explicit_contract:
            canary = row["interface_canary"]
            if author_expected:
                if not isinstance(canary, dict) or set(canary) != {"status"}:
                    raise ValueError("invalid interface canary receipt")
                state = canary["status"]
                if (state not in {"not-run", "rejected", "timeout", "passed"}
                        or (state != "not-run" and not (authors and authors[0].get("source_sha256")))
                        or (state != "passed" and (row["page_attempts"] or status == "answered"))
                        or (state == "rejected" and status != "error")
                        or (state == "timeout" and status != "timeout")):
                    raise ValueError("invalid interface canary disposition")
            elif canary is not None:
                raise ValueError("unplanned interface canary")
        max_turns = len(refs[case]["page_attempts"]) + 1 + staged + author_expected
        if row["model_turns"] != len(turns) or len(turns) > max_turns:
            raise ValueError("model turn budget mismatch")
        for key in ("input_tokens", "output_tokens"):
            counters = [turn[key] for turn in turns]
            if any(value is not None and (type(value) is not int or value < 0)
                   for value in counters):
                raise ValueError("invalid reported token count")
            total = sum(counters) if counters and None not in counters else None
            if row[key] != total:
                raise ValueError("token accounting mismatch")
        if status == "answered":
            if (not all(score(refs[case], row["answer"], row["page_attempts"]).values())
                    or row["audit_ok"] is not (None if arm == "A" else True)
                    or not turns
                    or (not staged and turns[-1].get("action") != "finish")
                    or (staged and (len(turns) < 2 or turns[-1].get("phase") != "answer"
                                    or turns[-2].get("action") != "finish"
                                    or any(t.get("phase") != "decision"
                                           for t in turns[int(author_expected):-1])))
                    or (author_expected and
                        (turns[0].get("phase") != "author"
                         or not re.fullmatch(r"[0-9a-f]{64}", turns[0].get("source_sha256") or "")))
                    or any(t["done_reason"] != "stop" for t in turns)):
                raise ValueError("answer lacks exact oracle, trace or terminal evidence")
        elif status not in {"timeout", "error", "invalid"}:
            raise ValueError("unknown disposition")
        disposition[status] += 1
        per_recipe[case.split("/")[-2]][f"{arm}:{status}"] += 1
    if authored and {path.name for path in program_store.iterdir()} != programs:
        raise ValueError("unreferenced program evidence")
    return {"model": header["model"], "dispositions": disposition, "profile": profile,
            "by_recipe": dict(per_recipe), "output_limit_stops": limit_stops,
            "verified_programs": len(programs),
            "advances_to_broader_tuning": profile == "screen" and disposition == {"answered": 8},
            "expanded_gate_passes": (profile in {"expanded", "staged"} or authored)
            and disposition == {"answered": 32}}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("receipt", type=argparse.FileType())
    parser.add_argument("--program-store", type=Path)
    args = parser.parse_args()
    print(json.dumps(verify([json.loads(line) for line in args.receipt],
                            program_store=args.program_store), sort_keys=True))
