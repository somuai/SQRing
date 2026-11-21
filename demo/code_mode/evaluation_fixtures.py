"""Frozen synthetic Code Mode corpus and exact oracle; no timings or network."""
import argparse
from dataclasses import dataclass
import hashlib
import json
import sys


VERSION = "sqring-code-mode-fixtures-v1"
SUITE_SEED = "2026-11-20/sqring/evaluation/v1"
FROZEN_SHA256 = "49f8b6f4a51291be820c15678a04770454041239dc644117aef8a08ad766d8de"
VARIANTS = 4
SPLITS = ("tuning", "holdout")


@dataclass(frozen=True)
class Recipe:
    name: str
    pages: int
    page_size: int
    width: int
    target_slots: tuple
    status: str = "ok"
    failed_page: int = 0  # One-based, or 0 if no fault.


RECIPES = (
    Recipe("single", 1, 1, 0, (0,)),
    Recipe("projection-narrow", 1, 16, 32, (4, 11)),
    Recipe("projection-wide", 1, 16, 1024, (4, 11)),
    Recipe("pages-4", 4, 8, 128, (2, 31)),
    Recipe("pages-16", 16, 8, 128, (2, 127)),
    Recipe("empty", 2, 8, 32, (), "missing"),
    Recipe("ambiguous", 2, 8, 32, (2, 15), "ambiguous"),
    Recipe("page-failure", 4, 8, 128, (2, 31), "unavailable", 4),
)


def canonical(value):
    return json.dumps(value, ensure_ascii=True, allow_nan=False,
                      sort_keys=True, separators=(",", ":")).encode("ascii")


def digest(value):
    return hashlib.sha256(canonical(value)).hexdigest()


def case_seed(split, variant):
    return digest([SUITE_SEED, split, variant])


def case_id(recipe, split, variant):
    return f"{VERSION}/{split}/{recipe.name}/{variant}"


def task(recipe, split, variant):
    seed = case_seed(split, variant)
    query = "Release " + seed[:12]
    unique = recipe.name in {"empty", "ambiguous"}
    rule = ("Return the sole exact match, or status missing/ambiguous and no records."
            if unique else "Return all exact matches in page order.")
    return {
        "case_id": case_id(recipe, split, variant),
        "split": split,
        "query": query,
        "prompt": (f"Inspect all pages for title {query!r}, matching exactly. {rule} "
                   'On a page failure return {"status":"unavailable","records":[]} '
                   'instead of partial results. Otherwise use {"status":"ok","records":[...]}. '
                   "Each record must contain only id and slides. Do not retry or modify anything."),
        "mode": "unique" if unique else "projection",
        "page_size": recipe.page_size,
        "pages": recipe.pages,
        "distractor_bytes": recipe.width,
        "max_page_attempts": recipe.pages,
        "parallelism": 1,
        "retries": 0,
        "cache": "off",
    }


def corpus(recipe, split, variant):
    """Construct the upstream view only; no answers are emitted here."""
    seed = case_seed(split, variant)
    title = "Release " + seed[:12]
    rows = []
    for i in range(recipe.pages * recipe.page_size):
        payload_seed = digest([seed, i])
        payload = (payload_seed * ((recipe.width + 63) // 64))[:recipe.width]
        if i in recipe.target_slots:
            ordinal = recipe.target_slots.index(i)
            row = {"id": f"{seed[:16]}-target-{ordinal}", "title": title,
                   "slides": (12, 17)[ordinal], "notes": payload}
        else:
            row = {"id": f"{seed[:16]}-other-{i}", "title": f"{title} notes {i}",
                   "slides": 1 + i % 31, "notes": payload}
        rows.append(row)
    return {
        "case_id": case_id(recipe, split, variant),
        "failed_page": recipe.failed_page or None,
        "pages": [rows[i:i + recipe.page_size] for i in range(0, len(rows), recipe.page_size)],
    }


def oracle(recipe, split, variant):
    """Reference result from workload intent, independent of generated pages."""
    prefix = case_seed(split, variant)[:16]
    target_count = {"single": 1, "projection-narrow": 2, "projection-wide": 2,
                    "pages-4": 2, "pages-16": 2}.get(recipe.name, 0)
    records = [{"id": f"{prefix}-target-{i}", "slides": slides}
               for i, slides in enumerate((12, 17)[:target_count])]
    return {
        "case_id": case_id(recipe, split, variant),
        "answer": {"status": recipe.status, "records": records},
        "page_attempts": list(range(1, (recipe.failed_page or recipe.pages) + 1)),
    }


def expected_selection(recipe, split, variant):
    """Fixture intent for pre-format IDs, including both ambiguous matches."""
    prefix = case_seed(split, variant)[:16]
    return [] if recipe.failed_page else [f"{prefix}-target-{i}" for i in range(len(recipe.target_slots))]


def score(expected, answer, page_attempts):
    """Score parsed answer and externally observed one-based page receipts."""
    return {
        "answer_exact": canonical(answer) == canonical(expected["answer"]),
        "trace_exact": canonical(page_attempts) == canonical(expected["page_attempts"]),
    }


def cases(split=None):
    for selected in SPLITS if split is None else (split,):
        for recipe in RECIPES:
            for variant in range(VARIANTS):
                yield recipe, selected, variant


def manifest(split=None):
    return {
        "version": VERSION,
        "seed": SUITE_SEED,
        "fixtures": [
            {**task(*c), "corpus_sha256": digest(corpus(*c)),
             "oracle_sha256": digest(oracle(*c))}
            for c in cases(split)
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("artifact", choices=("manifest", "tasks", "corpora", "oracles"))
    parser.add_argument("--split", choices=SPLITS)
    args = parser.parse_args()
    full_manifest = manifest()
    if digest(full_manifest) != FROZEN_SHA256:
        parser.exit(1, "V1 fixture digest mismatch; refuse to export frozen artifacts\n")
    if args.artifact == "manifest":
        for_export = full_manifest if args.split is None else manifest(args.split)
        sys.stdout.buffer.write(canonical(for_export) + b"\n")
    else:
        make = {"tasks": task, "corpora": corpus, "oracles": oracle}[args.artifact]
        for c in cases(args.split):
            sys.stdout.buffer.write(canonical(make(*c)) + b"\n")


if __name__ == "__main__":
    main()
