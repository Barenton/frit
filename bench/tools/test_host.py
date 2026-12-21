#!/usr/bin/env python3
"""Tests for the host checks receive.py keeps and summarize.py reads. Run with
`python3 bench/tools/test_host.py`."""

import http.server
import json
import os
import pathlib
import sys
import tempfile
import threading
import unittest
import urllib.error
import urllib.request
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import idle  # noqa: E402
import receive  # noqa: E402
import summarize  # noqa: E402

LEFT = {
    "Idle": False,
    "Problems": ["1 Studio test processes are running"],
    "Seconds": 10.1,
    "EditorCores": 0.6,
    "OtherCores": 0.4,
    "TestProcesses": [
        {
            "Id": 7,
            "Parent": 1,
            "Created": "2026-12-21T05:00:00Z",
            "Task": "StartServer",
            "Place": "bench.rbxl",
        }
    ],
    "Busiest": [{"Name": "someones-editor", "Cores": 0.6}],
}


class Directory(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.path = pathlib.Path(self.directory.name)


class CheckHost(Directory):
    def test_keeps_the_check_without_names_ids_or_paths(self):
        result = receive.check_host(self.path, "short-1-Frit-1", lambda seconds, wait: LEFT)
        with open(self.path / "short-1-Frit-1.host.json", encoding="utf-8") as file:
            kept = json.load(file)
        self.assertEqual(kept, result)
        self.assertEqual(kept["Idle"], False)
        self.assertEqual(
            kept["TestProcesses"],
            [{"Task": "StartServer", "Place": "bench.rbxl", "Created": "2026-12-21T05:00:00Z"}],
        )
        self.assertNotIn("Busiest", kept)

    def test_keeps_a_check_that_could_not_be_made(self):
        def failing(seconds, wait):
            raise idle.Unchecked("PowerShell did not run")

        with mock.patch("sys.stderr"):
            kept = receive.check_host(self.path, "a", failing)
        self.assertEqual(kept, {"Idle": None, "Problems": ["the host could not be checked"]})


class Receive(Directory):
    def post(self, name, checking, check_host=lambda directory, name: None):
        checked = threading.Event()

        def checks(directory, name):
            check_host(directory, name)
            checked.set()

        server = http.server.HTTPServer(("localhost", 0), receive.handler_for(self.path, checking))
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        request = urllib.request.Request(
            f"http://localhost:{server.server_port}/{name}", data=b'{"Runs": []}', method="POST"
        )
        with mock.patch.object(receive, "check_host", checks):
            try:
                with urllib.request.urlopen(request) as response:
                    status = response.status
            except urllib.error.HTTPError as problem:
                status = problem.code
            checked.wait(5 if checking and status == 200 else 0)
        return status

    def test_checks_the_host_after_a_report_when_asked(self):
        self.assertEqual(self.post("short-1-Frit-1", checking=True), 200)
        self.assertTrue((self.path / "short-1-Frit-1.json").exists())
        self.assertTrue((self.path / "short-1-Frit-1.host.json").exists())

    def test_a_report_is_unchecked_until_its_check_is_made(self):
        seen = {}

        def check_host(directory, name):
            seen.update(idle.read_record(str(directory / f"{name}.json")))

        self.assertEqual(self.post("a", checking=True, check_host=check_host), 200)
        self.assertEqual(seen, idle.pending_record())
        # What the check says then takes its place.
        with mock.patch("sys.stderr"):
            receive.check_host(self.path, "a", lambda seconds, wait: LEFT)
        self.assertEqual(idle.read_record(str(self.path / "a.json"))["Idle"], False)
        self.assertEqual(sorted(path.name for path in self.path.iterdir()),
                         ["a.host.json", "a.json"])

    def test_does_not_check_unless_asked(self):
        self.assertEqual(self.post("short-1-Frit-1", checking=False), 200)
        self.assertFalse((self.path / "short-1-Frit-1.host.json").exists())

    def test_refuses_a_name_that_would_be_a_check(self):
        self.assertEqual(self.post("short-1-Frit-1.host", checking=True), 400)
        self.assertEqual(list(self.path.iterdir()), [])


class Verdict(unittest.TestCase):
    ORIGIN = {
        "Build": {"Commit": "a" * 40, "Changed": False, "Limits": "raised"},
        "ServerEngine": "1",
        "ClientEngines": ["1"],
        "Studio": True,
        "Machine": "test",
    }

    def test_a_busy_host_or_an_unchecked_one_gives_no_verdict(self):
        origins = [self.ORIGIN, self.ORIGIN]
        self.assertEqual(summarize.unauthoritative(origins, [None, None]), [])
        self.assertEqual(summarize.unauthoritative(origins, [{"Idle": True}, None]), [])
        self.assertEqual(
            summarize.unauthoritative(origins, [{"Idle": True}, {"Idle": False}]),
            ["a host check found the machine busy or a test process still running"],
        )
        self.assertEqual(
            summarize.unauthoritative(origins, [{"Idle": None}]),
            ["a host check could not be made"],
        )

    def test_the_build_line_says_how_the_host_was(self):
        report = {"Subject": "Frit", "Clients": 1, "Provenance": dict(self.ORIGIN)}
        report["Provenance"]["Build"] = dict(self.ORIGIN["Build"], Frit="0.3.0")
        self.assertNotIn("host", summarize.describe_build("a.json", report))
        self.assertTrue(
            summarize.describe_build("a.json", report, {"Idle": False}).endswith(
                "host not idle after it"
            )
        )


if __name__ == "__main__":
    unittest.main()
