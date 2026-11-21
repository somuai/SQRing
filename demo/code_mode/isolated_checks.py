"""Explicit test entry point: absence of the optional engine is a failure."""
import unittest

from isolated import broker, evaluate


class GuestChecks(unittest.TestCase):
    def test_deadline_mode_accepts_bounded_input_larger_than_pipe(self):
        self.assertEqual(evaluate("s => s.length", "x" * 32768,
                                  remaining=lambda: 2), 32768)

    def test_guest_has_no_ambient_host_bindings(self):
        self.assertEqual(evaluate("() => [typeof process,typeof require,typeof fetch,"
                                  "typeof std,typeof os,typeof WebSocket]", {}),
                         ["undefined"] * 6)

    def test_context_discarded(self):
        self.assertEqual(evaluate("() => (globalThis.marker = 42)", {}), 42)
        self.assertEqual(evaluate("() => typeof marker", {}), "undefined")

    def test_engine_refusals(self):
        for program in ("() => {while(true){}}", "() => 'x'.repeat(4096)",
                        "() => new ArrayBuffer(32 * 1024 * 1024)",
                        "() => {function f(){return 1+f()} return f()}"):
            with self.subTest(program=program), self.assertRaises(ValueError):
                evaluate(program, {})

    def test_request_size_refused(self):
        with self.assertRaisesRegex(ValueError, "input limit"):
            evaluate("x => x", "x" * 65536)

    def test_wrong_id_never_reaches_detail(self):
        calls = []

        def call(name, args):
            calls.append(name)
            return [{"title": "Release", "id": "d1"}]

        with self.assertRaisesRegex(ValueError, "unauthorized"):
            broker(call, "Release", "() => ({read:'d2'})")
        self.assertEqual(calls, ["search_decks"])

    def test_no_fabricated_projection(self):
        def call(name, args):
            row = {"title": "Release", "id": "d1", "slides": 12}
            return [row] if name == "search_decks" else row

        with self.assertRaisesRegex(ValueError, "invalid projection"):
            broker(call, "Release", "x => x.phase === 'select' ? {read:'d1'} : "
                   "{title:'Release',slides:99}")


if __name__ == "__main__":
    unittest.main()
