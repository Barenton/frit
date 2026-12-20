#!/usr/bin/env python3
"""Keep the reports benchmark sessions post.

Usage: receive.py DIRECTORY [PORT]

Listens on localhost, port 8765 unless another is given, and writes the body of each POST to
DIRECTORY, named after the request's path: a session started with
`ResultsUrl = "http://localhost:8765/mixed-8-fritbatched-a"` leaves its report in
DIRECTORY/mixed-8-fritbatched-a.json, which summarize.py reads.

A name may hold letters, digits, dots, dashes and underscores. A body that is not JSON is
refused, and so is a name that already has a report, so a session run again under the same name
cannot replace the one before it.
"""

import http.server
import json
import pathlib
import re
import sys

DEFAULT_PORT = 8765
NAME = re.compile(r"[A-Za-z0-9._-]+")


def handler_for(directory):
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            name = self.path.strip("/")
            if not NAME.fullmatch(name):
                return self.answer(400, f"not a report name: {self.path}")
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            try:
                json.loads(body)
            except ValueError:
                return self.answer(400, f"{name}: the body is not JSON")
            path = directory / f"{name}.json"
            try:
                with open(path, "xb") as file:
                    file.write(body)
            except FileExistsError:
                return self.answer(409, f"{name}: a report of that name exists")
            self.answer(200, f"{name}: {len(body)} bytes")

        def answer(self, status, message):
            self.log_message("%s", message)
            self.send_response(status)
            self.send_header("Content-Type", "text/plain; charset=utf-8")
            self.end_headers()
            self.wfile.write(message.encode())

    return Handler


def main(arguments):
    # An option, such as --help, is never taken for a directory to create.
    if not 1 <= len(arguments) <= 2 or arguments[0].startswith("-"):
        sys.exit(__doc__)
    directory = pathlib.Path(arguments[0])
    directory.mkdir(parents=True, exist_ok=True)
    port = int(arguments[1]) if len(arguments) == 2 else DEFAULT_PORT
    server = http.server.HTTPServer(("localhost", port), handler_for(directory))
    print(f"Writing reports posted to http://localhost:{port}/NAME to {directory}")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main(sys.argv[1:])
