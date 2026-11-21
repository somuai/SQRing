from http.server import BaseHTTPRequestHandler, HTTPServer
from threading import Event, Thread
from time import monotonic
import unittest

from local_model_pilot import request


class ProviderDeadlineTest(unittest.TestCase):
    def test_dripping_body_does_not_extend_attempt_deadline(self):
        stop = Event()

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_args):
                pass

            def do_GET(self):
                self.send_response(200)
                self.send_header("Content-Length", "100")
                self.end_headers()
                try:
                    for _ in range(100):
                        self.wfile.write(b" ")
                        if stop.wait(0.02):
                            break
                except OSError:
                    pass

        with HTTPServer(("127.0.0.1", 0), Handler) as server:
            thread = Thread(target=server.handle_request, daemon=True)
            server.timeout = 1
            thread.start()
            started = monotonic()
            try:
                with self.assertRaises(TimeoutError):
                    request(server.server_port, "/fixture", remaining=lambda: 0.30)
                self.assertLess(monotonic() - started, 1.25)
            finally:
                stop.set()
                thread.join(timeout=2)
