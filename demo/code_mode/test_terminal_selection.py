import unittest

from terminal_selection import render_selection


class TerminalSelectionTest(unittest.TestCase):
    def test_reports_ambiguity_without_repairing_an_omission(self):
        rows = [{"id": "a", "slides": 12}, {"id": "b", "slides": 17}]
        self.assertEqual(render_selection({"ids": ["a", "b"]}, rows, mode="unique", failed=False),
                         {"status": "ambiguous", "records": []})
        self.assertEqual(render_selection({"ids": ["b"]}, rows, mode="unique", failed=False),
                         {"status": "ok", "records": [{"id": "b", "slides": 17}]})
        self.assertEqual(render_selection({"ids": []}, rows, mode="unique", failed=False),
                         {"status": "missing", "records": []})

    def test_rejects_unobserved_and_duplicate_ids_and_retains_model_order(self):
        rows = [{"id": "a", "slides": 12}, {"id": "b", "slides": 17}]
        for ids in (["unknown"], ["a", "a"], ["x" * 129], ["a"] * 129):
            with self.subTest(ids=ids), self.assertRaises(ValueError):
                render_selection({"ids": ids}, rows, mode="projection", failed=False)
        self.assertEqual(render_selection({"ids": ["b", "a"]}, rows, mode="projection", failed=False),
                         {"status": "ok", "records": [rows[1], rows[0]]})

    def test_upstream_failure_cannot_be_returned_as_partial_data(self):
        self.assertEqual(render_selection({"ids": []}, [], mode="projection", failed=True),
                         {"status": "unavailable", "records": []})
        with self.assertRaisesRegex(ValueError, "partial selection"):
            render_selection({"ids": ["a"]}, [], mode="projection", failed=True)
