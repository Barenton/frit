#!/usr/bin/env python3
"""Keep the reports benchmark sessions post.

Usage: receive.py [--check-host] DIRECTORY [PORT]

Listens on localhost, port 8765 unless another is given, and writes the body of each POST to
DIRECTORY, named after the request's path: a session started with
`ResultsUrl = "http://localhost:8765/mixed-8-fritbatched-a"` leaves its report in
DIRECTORY/mixed-8-fritbatched-a.json, which summarize.py reads.

A name may hold letters, digits, dots, dashes and underscores. A body that is not JSON or did
not arrive whole is refused, and so is a name that already has a report, so a session run again
under the same name cannot replace the one before it. A report that cannot be evaluated, or some
of whose measurements cannot, is kept as it is, to find out why, and the answer and the log say
so. summarize.py leaves those out.

With --check-host, once a report is written it runs idle.py's check: it waits for the
session's test processes to end, measures how busy the machine is and leaves the result in
DIRECTORY/NAME.host.json. summarize.py gives no budget verdict when one says the machine was
not idle. Start the next session once the result is printed, or the check sees its processes.
"""

import http.server
import json
import os
import pathlib
import re
import sys
import threading

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import evidence  # noqa: E402
import idle  # noqa: E402

DEFAULT_PORT = 8765
NAME = re.compile(r"[A-Za-z0-9._-]+")
CHECK_SECONDS = 10
# A session's processes end a few seconds after it posts its report.
CHECK_WAIT_SECONDS = 60


def keep_check(directory, name, result):
    """Keeps a host check, in the place of the one there is, if any."""
    path = directory / f"{name}{idle.HOST_SUFFIX}"
    written = path.with_suffix(".tmp")
    with open(written, "w", encoding="utf-8") as file:
        json.dump(result, file, indent=2, sort_keys=True)
        file.write("\n")
    os.replace(written, path)


def check_host(directory, name, check=idle.check):
    """Checks the machine after the session that posted `name` and keeps the result."""
    try:
        result = idle.record(check(CHECK_SECONDS, CHECK_WAIT_SECONDS))
    except idle.Unchecked as problem:
        print(f"{name}: {problem}", file=sys.stderr)
        result = idle.unchecked_record()
    keep_check(directory, name, result)
    if result["Idle"]:
        print(f"{name}: the host is idle", file=sys.stderr)
    else:
        print(f"{name}: the host is not idle: {'; '.join(result['Problems'])}", file=sys.stderr)
    return result


def marks(body):
    """What cannot be evaluated in a report. A failed session's, the probes' and the wide
    benchmark's hold no runs, and are not looked at."""
    try:
        report = evidence.read(body)
    except evidence.Unreadable as problem:
        return [str(problem)]
    # A session's report that lost its runs still has how long the subject took to load.
    if isinstance(report, dict) and ("Runs" in report or "ServerLoadSeconds" in report):
        return evidence.problems(report)
    return []


def handler_for(directory, checking=False):
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            name = self.path.strip("/")
            # A name ending in .host would take the place of another report's check.
            if not NAME.fullmatch(name) or name.endswith(".host"):
                return self.answer(400, f"not a report name: {self.path}")
            length = self.headers.get("Content-Length", "")
            if not length.isdecimal():
                return self.answer(411, f"{name}: the request does not give its length")
            body = self.rfile.read(int(length))
            if len(body) < int(length):
                return self.answer(400, f"{name}: {len(body)} of {length} bytes arrived")
            try:
                json.loads(body)
            except (ValueError, RecursionError):
                return self.answer(400, f"{name}: the body is not JSON")
            path = directory / f"{name}.json"
            try:
                file = open(path, "xb")
            except FileExistsError:
                return self.answer(409, f"{name}: a report of that name exists")
            except OSError as problem:
                return self.answer(500, f"{name}: not written: {problem.strerror}")
            try:
                with file:
                    # Before the report, which would otherwise have no check until this one is
                    # made, or for good if this program ends before then.
                    if checking:
                        keep_check(directory, name, idle.pending_record())
                    file.write(body)
            except OSError as problem:
                # Part of a report would keep the whole one from being sent again.
                path.unlink()
                if checking:
                    (directory / f"{name}{idle.HOST_SUFFIX}").unlink(missing_ok=True)
                return self.answer(500, f"{name}: not written: {problem.strerror}")
            marked = "".join(f"\n  not to be evaluated: {line}" for line in marks(body))
            self.answer(200, f"{name}: {len(body)} bytes{marked}")
            if checking:
                threading.Thread(target=check_host, args=(directory, name), daemon=True).start()

        def answer(self, status, message):
            self.log_message("%s", message)
            self.send_response(status)
            self.send_header("Content-Type", "text/plain; charset=utf-8")
            self.end_headers()
            self.wfile.write(message.encode())

    return Handler


def main(arguments):
    checking = bool(arguments) and arguments[0] == "--check-host"
    if checking:
        arguments = arguments[1:]
    # An option, such as --help, is never taken for a directory to create.
    if not 1 <= len(arguments) <= 2 or arguments[0].startswith("-"):
        sys.exit(__doc__)
    directory = pathlib.Path(arguments[0])
    directory.mkdir(parents=True, exist_ok=True)
    port = int(arguments[1]) if len(arguments) == 2 else DEFAULT_PORT
    server = http.server.HTTPServer(("localhost", port), handler_for(directory, checking))
    print(f"Writing reports posted to http://localhost:{port}/NAME to {directory}")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main(sys.argv[1:])
