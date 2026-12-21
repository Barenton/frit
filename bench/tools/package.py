#!/usr/bin/env python3
"""Package the benchmark reports behind a release.

Usage: package.py VERSION COMMIT OUTPUT_DIR REPORT.json [REPORT.json ...]

Writes OUTPUT_DIR/frit-bench-VERSION.tar.gz and prints the line for it to add to the
release's SHA256SUMS. The archive holds one directory, frit-bench-VERSION, with:

- reports/, every report as the harness wrote it, and the host check receive.py left beside
  it, if there is one
- MANIFEST.json, each report's checksum, what it measured and the build it ran, and under
  Invalid what summarize.py leaves out of it. The report is kept as it was
- SUMMARY.md, the tables summarize.py prints for the reports
- BUDGET.md, the budget verdict for each Frit subject against BlinkBlox, as
  `summarize.py --budget` prints it

Every report has to record its build, and every build has to be COMMIT, the commit the
release is tagged at (a prefix of seven or more characters will do, and MANIFEST.json gives
the whole of it), with nothing uncommitted. A report that is not of runs, or does not say
soundly what it is of, is refused. The verdict is recorded as it comes out: an archive
can hold reports that give none, and MANIFEST.json says so. The same reports give the same
archive, byte for byte.
"""

import contextlib
import gzip
import hashlib
import io
import json
import os
import sys
import tarfile
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import evidence  # noqa: E402
import idle  # noqa: E402
import summarize  # noqa: E402

FRIT_SUBJECTS = ["Frit", "FritBatched"]
VERDICTS = {0: "inside", 1: "over", 2: "none"}
MINIMUM_PREFIX = 7


class Refused(Exception):
    pass


def read_reports(paths, commit):
    """Reads each report and checks its build. Returns (name, bytes, report, host bytes) in name
    order, with None for a report that has no host check beside it."""
    if len(commit) < MINIMUM_PREFIX:
        raise Refused(f"the commit has to be at least {MINIMUM_PREFIX} characters: {commit}")
    seen = {}
    # A host check goes with its report, so a pattern that matches both can be given.
    for path in [path for path in paths if not path.endswith(idle.HOST_SUFFIX)]:
        name = os.path.basename(path)
        if name in seen:
            raise Refused(f"two reports are named {name}: {seen[name]} and {path}")
        seen[name] = path
    reports = []
    commits = set()
    for name in sorted(seen):
        with open(seen[name], "rb") as file:
            data = file.read()
        try:
            report = evidence.read(data)
        except evidence.Unreadable as problem:
            raise Refused(f"{seen[name]}: {problem}") from None
        if not isinstance(report, dict) or not report.get("Runs"):
            raise Refused(f"{seen[name]} holds no benchmark runs")
        origin = report.get("Provenance")
        if origin is None:
            raise Refused(f"{seen[name]} does not record its build")
        problems = evidence.origin_problems(origin, report.get("Clients"))
        if problems:
            raise Refused(f"{seen[name]} does not record its build: {'; '.join(problems)}")
        built = origin["Build"]["Commit"]
        if not built.startswith(commit):
            raise Refused(f"{seen[name]} was built at {built[:12]}, not at {commit}")
        if origin["Build"]["Changed"]:
            raise Refused(f"{seen[name]} was built with uncommitted changes")
        commits.add(built)
        try:
            with open(idle.host_path(seen[name]), "rb") as file:
                host = file.read()
        except FileNotFoundError:
            host = None
        reports.append((name, data, report, host))
    if not reports:
        raise Refused("there are no reports")
    if len(commits) > 1:
        raise Refused(f"the reports were built at more than one commit starting with {commit}")
    return reports


def captured(function, *arguments):
    """Runs a summarize.py entry point and returns what it printed and what it returned."""
    output = io.StringIO()
    try:
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            returned = function(*arguments)
    except summarize.Refused as problem:
        raise Refused(f"summarize.py refused the reports: {problem}") from None
    return output.getvalue(), returned


def describe_host(name, host):
    """The manifest's entry for a report's host check."""
    if host is None:
        return None
    try:
        checked = idle.parse_record(host)
    except (ValueError, RecursionError) as problem:
        raise Refused(f"the host check of {name} cannot be used: {problem}") from None
    return {
        "File": idle.host_path(f"reports/{name}"),
        "Sha256": hashlib.sha256(host).hexdigest(),
        "Idle": checked["Idle"],
        "Problems": checked["Problems"],
    }


def describe(name, data, report, host):
    origin = report["Provenance"]
    entry = {
        "File": f"reports/{name}",
        "Sha256": hashlib.sha256(data).hexdigest(),
        "Subject": report.get("Subject"),
        "Clients": report.get("Clients"),
        "Profile": report.get("Profile"),
        "Only": report.get("Only"),
        "Build": origin["Build"],
        "ServerEngine": origin["ServerEngine"],
        "ClientEngines": origin["ClientEngines"],
        "Studio": origin["Studio"],
        "Machine": origin.get("Machine"),
    }
    # Left out when there are none, so the archive of the reports of a past release is the same.
    invalid = evidence.problems(report)
    if invalid:
        entry["Invalid"] = invalid
    if host is not None:
        entry["Host"] = describe_host(name, host)
    return entry


def build_archive(version, commit, paths):
    """Returns the archive's name and bytes."""
    reports = read_reports(paths, commit)
    stem = f"frit-bench-{version}"
    files = [(f"reports/{name}", data) for name, data, _, _ in reports]
    report_paths = [path for path, _ in files]
    files += [
        (idle.host_path(f"reports/{name}"), host)
        for name, _, _, host in reports
        if host is not None
    ]
    subjects = [report.get("Subject") for _, _, report, _ in reports]
    verdicts = {}
    budget_text = []

    # summarize.py names each report by its path, so it reads copies laid out as the
    # archive holds them. The tables then say nothing about where the reports were.
    with tempfile.TemporaryDirectory() as staging:
        os.mkdir(os.path.join(staging, "reports"))
        for path, data in files:
            with open(os.path.join(staging, path), "wb") as file:
                file.write(data)
        working = os.getcwd()
        os.chdir(staging)
        try:
            summary, _ = captured(summarize.main, report_paths)
            for subject in FRIT_SUBJECTS:
                if subject not in subjects or summarize.BUDGET_REFERENCE not in subjects:
                    continue
                text, status = captured(summarize.check_budget, subject, report_paths)
                verdicts[subject] = VERDICTS[status]
                budget_text.append(f"## {subject}\n\n{text}")
        finally:
            os.chdir(working)
    budget = "\n".join(budget_text) or (
        f"No Frit subject and {summarize.BUDGET_REFERENCE} were both measured.\n"
    )

    manifest = {
        "Version": version,
        "Commit": reports[0][2]["Provenance"]["Build"]["Commit"],
        "Verdicts": verdicts,
        "Reports": [describe(*entry) for entry in reports],
    }
    files += [
        ("MANIFEST.json", (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode()),
        ("SUMMARY.md", summary.encode()),
        ("BUDGET.md", budget.encode()),
    ]

    tar_bytes = io.BytesIO()
    with tarfile.open(fileobj=tar_bytes, mode="w", format=tarfile.PAX_FORMAT) as archive:
        for path, data in sorted(files):
            info = tarfile.TarInfo(f"{stem}/{path}")
            info.size = len(data)
            info.mode = 0o644
            info.mtime = 0
            archive.addfile(info, io.BytesIO(data))
    compressed = io.BytesIO()
    with gzip.GzipFile(fileobj=compressed, mode="wb", mtime=0, filename="") as gz:
        gz.write(tar_bytes.getvalue())
    return f"{stem}.tar.gz", compressed.getvalue()


def main(arguments):
    if len(arguments) < 4 or arguments[0].startswith("-"):
        sys.exit(__doc__)
    version, commit, output, *paths = arguments
    try:
        name, data = build_archive(version, commit, paths)
    except Refused as problem:
        sys.exit(f"package.py: {problem}")
    os.makedirs(output, exist_ok=True)
    with open(os.path.join(output, name), "wb") as file:
        file.write(data)
    print(f"{hashlib.sha256(data).hexdigest()}  {name}")


if __name__ == "__main__":
    main(sys.argv[1:])
