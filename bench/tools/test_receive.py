#!/usr/bin/env python3
"""Tests for what receive.py keeps of a request. Run with
`python3 bench/tools/test_receive.py`."""

import errno
import http.client
import http.server
import json
import os
import pathlib
import socket
import sys
import tempfile
import threading
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import receive  # noqa: E402
import test_summarize  # noqa: E402


class Receive(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = pathlib.Path(directory.name)
        handler = receive.handler_for(self.path)
        handler.log_message = lambda *_: None
        self.server = http.server.HTTPServer(("localhost", 0), handler)
        self.addCleanup(self.server.server_close)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.shutdown)

    def test_a_report_that_cannot_be_evaluated_is_kept_and_marked(self):
        nan = {"m": None, "t": "numeric", "v": "nan"}
        mean, load, count, unnamed = (test_summarize.session("Frit") for _ in range(4))
        mean["Runs"][0]["Server"]["Send"]["Mean"] = nan
        load["ServerLoadSeconds"] = nan
        count["Runs"][1]["Server"]["Packets"] = 10**400
        del unnamed["Messages"]
        without = test_summarize.session("Frit")
        del without["Runs"]
        cut = test_summarize.session("Frit")
        cut["Runs"][2]["Problems"] = ["the server did not finish the measured ticks"]
        sound = json.dumps(test_summarize.session("Frit"))
        twice = sound.replace('"Studio": true', '"Studio": false, "Studio": true')
        cases = {
            "mean": (json.dumps(mean), "Mixed, repeat 1: invalid measurements: Server.Send.Mean"),
            "load": (json.dumps(load), "ServerLoadSeconds is nan"),
            "count": (json.dumps(count), "Mixed, repeat 2: invalid measurements: Server.Packets"),
            "unnamed": (json.dumps(unnamed), "Messages is missing"),
            "twice": (twice, "Studio is given twice"),
            "unfinished": (json.dumps(cut), "the server did not finish the measured ticks"),
            "cut-off": (json.dumps(without), "it holds no runs"),
            "sound": (sound, None),
            "failed": ('{"Error": "no client joined"}', None),
            "wide": ('{"Kind": "Wide", "Rows": []}', None),
        }
        for name, (body, mark) in cases.items():
            with self.subTest(name):
                request = http.client.HTTPConnection(*self.server.server_address, timeout=10)
                self.addCleanup(request.close)
                request.request("POST", f"/{name}", body)
                answer = request.getresponse()
                self.assertEqual(answer.status, 200)
                said = answer.read().decode()
                self.assertEqual("not to be evaluated" in said, mark is not None, said)
                self.assertIn(mark or "", said)
                self.assertEqual(self.kept()[f"{name}.json"], body.encode())

    def send(self, headers, body):
        """Posts to /a, sends no more, and returns the status."""
        with socket.create_connection(self.server.server_address, timeout=10) as connection:
            connection.sendall(f"POST /a HTTP/1.0\r\n{headers}\r\n".encode() + body)
            connection.shutdown(socket.SHUT_WR)
            answer = http.client.HTTPResponse(connection)
            answer.begin()
            return answer.status

    def kept(self):
        return {path.name: path.read_bytes() for path in self.path.iterdir()}

    def test_a_body_that_did_not_arrive_whole_can_be_sent_again(self):
        self.assertEqual(self.send("Content-Length: 20\r\n", b"{}"), 400)
        self.assertEqual(self.send("", b"{}"), 411)
        self.assertEqual(self.send("Content-Length: -1\r\n", b"{}"), 411)
        self.assertEqual(self.kept(), {})
        self.assertEqual(self.send("Content-Length: 2\r\n", b"{}"), 200)
        self.assertEqual(self.kept(), {"a.json": b"{}"})

    def test_a_report_that_was_not_written_can_be_sent_again(self):
        def full(path, *arguments, **named):
            file = open(path, *arguments, **named)
            stub = mock.MagicMock()
            stub.__exit__.side_effect = lambda *_: file.close()

            def write(body):
                file.write(body[:3])
                raise OSError(errno.ENOSPC, "No space left on device")

            stub.write.side_effect = write
            return stub

        with mock.patch.object(receive, "open", full, create=True):
            self.assertEqual(self.send("Content-Length: 7\r\n", b"[12345]"), 500)
        self.assertEqual(self.kept(), {})
        self.assertEqual(self.send("Content-Length: 7\r\n", b"[12345]"), 200)
        self.assertEqual(self.send("Content-Length: 2\r\n", b"{}"), 409)
        self.assertEqual(self.kept(), {"a.json": b"[12345]"})


if __name__ == "__main__":
    unittest.main()
