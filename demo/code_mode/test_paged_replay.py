from pathlib import Path
import tempfile
import unittest

from evaluation_fixtures import RECIPES
from paged_replay import PagedSession, TOOL, replay


class PagedReplayTest(unittest.TestCase):
    def test_wire_attempts_for_final_match_and_final_failure(self):
        for recipe in RECIPES:
            if recipe.name not in {"pages-16", "page-failure"}:
                continue
            with self.subTest(recipe=recipe.name), tempfile.TemporaryDirectory() as tmp:
                result = replay((recipe, "tuning", 0), None, Path(tmp), "direct_fixed", None)
                self.assertTrue(result["trace_exact"])
                self.assertTrue(result["answer_exact"])
                self.assertEqual(result["pages"], recipe.pages)

    def test_catalog_requires_one_unchanged_reviewed_tool(self):
        PagedSession.validate_catalog({"tools": [TOOL, {"name": "other_tool"}]})
        for catalog in ({"tools": [TOOL, TOOL]}, {"tools": [TOOL], "nextCursor": "x"},
                        {"tools": [{**TOOL, "description": "changed"}]}):
            with self.assertRaises(ValueError):
                PagedSession.validate_catalog(catalog)
