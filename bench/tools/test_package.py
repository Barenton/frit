#!/usr/bin/env python3
"""Tests for package.py. Run with `python3 bench/tools/test_package.py`."""

import gzip
import hashlib
import io
import json
import os
import sys
import tarfile
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import package  # noqa: E402
import test_summarize  # noqa: E402

COMMIT = "0123456789abcdef0123456789abcdef01234567"


def report(subject, clients=1, commit=COMMIT, provenance=True, changed=False):
    value = test_summarize.session(subject, clients)
    value["Provenance"]["Build"].update(Commit=commit, Changed=changed)
    value["Provenance"]["Machine"] = "test"
    if not provenance:
        del value["Provenance"]
    return value


class Package(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        # The tables and verdicts are summarize.py's, which has its own checks. These stand
        # in for it, record what it was given and, like it, print the paths of the reports
        # they read, which have to be there.
        self.given = []

        def tables(paths):
            self.given.append(("tables", list(paths)))
            for path in paths:
                with open(path, "rb"):
                    print(path)

        def budget(subject, paths):
            self.given.append(("budget", subject, list(paths)))
            print(f"budget for {subject} from {len(paths)}")
            return 2 if subject == "Frit" else 0

        patches = [
            mock.patch.object(package.summarize, "main", tables),
            mock.patch.object(package.summarize, "check_budget", budget),
        ]
        for patch in patches:
            patch.start()
            self.addCleanup(patch.stop)

    def write(self, name, value, folder=""):
        path = os.path.join(self.directory.name, folder, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as file:
            json.dump(value, file)
        return path

    def members(self, data):
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
            return {
                member.name: archive.extractfile(member).read() for member in archive.getmembers()
            }

    def test_packages_reports_with_their_builds_and_verdicts(self):
        paths = [
            self.write("b.json", report("FritBatched")),
            self.write("a.json", report("BlinkBlox")),
            self.write("c.json", report("Frit", 8)),
        ]
        name, data = package.build_archive("v9.9.9", COMMIT[:7], paths)
        self.assertEqual(name, "frit-bench-v9.9.9.tar.gz")
        files = self.members(data)
        stem = "frit-bench-v9.9.9/"
        self.assertEqual(
            sorted(files),
            [stem + path for path in [
                "BUDGET.md", "MANIFEST.json", "SUMMARY.md",
                "reports/a.json", "reports/b.json", "reports/c.json",
            ]],
        )
        with open(paths[0], "rb") as file:
            self.assertEqual(files[stem + "reports/b.json"], file.read())
        manifest = json.loads(files[stem + "MANIFEST.json"])
        self.assertEqual(manifest["Commit"], COMMIT)
        self.assertEqual(manifest["Verdicts"], {"Frit": "none", "FritBatched": "inside"})
        self.assertEqual([entry["File"] for entry in manifest["Reports"]],
                         ["reports/a.json", "reports/b.json", "reports/c.json"])
        entry = manifest["Reports"][1]
        digest = hashlib.sha256(files[stem + "reports/b.json"]).hexdigest()
        self.assertEqual(entry["Sha256"], digest)
        self.assertEqual(entry["Build"]["Commit"], COMMIT)
        described = (entry["Subject"], entry["Clients"], entry["Machine"])
        self.assertEqual(described, ("FritBatched", 1, "test"))
        names = ["reports/a.json", "reports/b.json", "reports/c.json"]
        summary = "".join(f"{name}\n" for name in names).encode()
        self.assertEqual(files[stem + "SUMMARY.md"], summary)
        self.assertIn(b"## Frit\n\nbudget for Frit from 3", files[stem + "BUDGET.md"])
        self.assertIn(b"## FritBatched\n\nbudget for FritBatched", files[stem + "BUDGET.md"])
        self.assertEqual(self.given[0], ("tables", names))

    def test_the_same_reports_give_the_same_bytes(self):
        reports = {"a.json": report("BlinkBlox"), "b.json": report("Frit")}
        here = [self.write(name, value, "here") for name, value in reports.items()]
        there = [self.write(name, value, "there/deeper") for name, value in reports.items()]
        _, first = package.build_archive("v1", COMMIT, here)
        _, second = package.build_archive("v1", COMMIT, list(reversed(there)))
        self.assertEqual(first, second)
        self.assertNotIn(self.directory.name.encode(), gzip.decompress(first))

    def test_without_the_reference_there_is_no_verdict(self):
        paths = [self.write("a.json", report("FritBatched"))]
        _, data = package.build_archive("v1", COMMIT, paths)
        manifest = json.loads(self.members(data)["frit-bench-v1/MANIFEST.json"])
        self.assertEqual(manifest["Verdicts"], {})
        self.assertNotIn("budget", [given[0] for given in self.given])

    def test_refuses(self):
        cases = {
            "does not record its build": [report("Frit", provenance=False)],
            "was built at fedcba987654": [
                report("Frit"),
                report("BlinkBlox", commit="fedcba9876543210" + "0" * 24),
            ],
            "Provenance.Build.Changed is 0": [report("Frit", changed=0)],
            "with uncommitted changes": [report("Frit"), report("BlinkBlox", changed=True)],
            "at least 7 characters": None,
            "there are no reports": [],
        }
        for problem, reports in cases.items():
            with self.subTest(problem):
                folder = problem.replace(" ", "-")
                paths = [
                    self.write(f"{index}.json", value, folder)
                    for index, value in enumerate(reports or [])
                ]
                commit = COMMIT[:6] if reports is None else COMMIT
                with self.assertRaisesRegex(package.Refused, problem):
                    package.build_archive("v1", commit, paths)

    def test_refuses_two_reports_of_one_name(self):
        paths = [
            self.write("a.json", report("Frit"), "one"),
            self.write("a.json", report("Frit"), "two"),
        ]
        with self.assertRaisesRegex(package.Refused, "two reports are named a.json"):
            package.build_archive("v1", COMMIT, paths)

    def test_refuses_two_commits_with_one_prefix(self):
        paths = [
            self.write("a.json", report("Frit")),
            self.write("b.json", report("BlinkBlox", commit=COMMIT[:7] + "f" * 33)),
        ]
        with self.assertRaisesRegex(package.Refused, "more than one commit"):
            package.build_archive("v1", COMMIT[:7], paths)

    def test_refuses_the_probes(self):
        probes = report("Probes")
        for field in ("Clients", "Profile", "Only", "Runs"):
            del probes[field]
        for index, value in enumerate((probes, dict(report("Frit"), Runs=[]), [], None)):
            with self.subTest(index):
                with self.assertRaisesRegex(package.Refused, "holds no benchmark runs"):
                    package.build_archive("v1", COMMIT, [self.write("a.json", value)])

    def test_refuses_what_summarize_refuses(self):
        def refusing(_paths):
            raise package.summarize.Refused("the reports use more than one profile: Long, Short")

        with mock.patch.object(package.summarize, "main", refusing):
            with self.assertRaisesRegex(package.Refused, "more than one profile"):
                package.build_archive("v1", COMMIT, [self.write("a.json", report("Frit"))])

    def test_refuses_what_cannot_be_read_one_way(self):
        path = self.write("a.json", report("Frit"))
        with open(path, encoding="utf-8") as file:
            text = file.read()
        with open(path, "w", encoding="utf-8") as file:
            file.write(text.replace('"Changed": false', '"Changed": true, "Changed": false'))
        with self.assertRaisesRegex(package.Refused, "Changed is given twice"):
            package.build_archive("v1", COMMIT, [path])

    def test_refuses_a_host_check_that_is_not_one(self):
        paths = [self.write("a.json", report("Frit"))]
        for host in (None, [], {"Idle": 0, "Problems": []}):
            self.write("a.host.json", host)
            with self.assertRaisesRegex(package.Refused, "the host check of a.json cannot be used"):
                package.build_archive("v1", COMMIT, paths)

    def test_packages_the_host_check_beside_a_report(self):
        host = {"Idle": False, "Problems": ["1 Studio test processes are running"]}
        paths = [self.write("a.json", report("BlinkBlox")), self.write("b.json", report("Frit"))]
        checked = self.write("b.host.json", host)
        # Given among the reports, as a pattern for both would give it, it is not one.
        _, data = package.build_archive("v1", COMMIT, paths + [checked])
        files = self.members(data)
        with open(checked, "rb") as file:
            self.assertEqual(files["frit-bench-v1/reports/b.host.json"], file.read())
        self.assertNotIn("frit-bench-v1/reports/a.host.json", files)
        entries = json.loads(files["frit-bench-v1/MANIFEST.json"])["Reports"]
        self.assertNotIn("Host", entries[0])
        self.assertEqual(entries[1]["Host"]["File"], "reports/b.host.json")
        self.assertEqual(entries[1]["Host"]["Idle"], False)
        self.assertEqual(entries[1]["Host"]["Problems"], host["Problems"])
        # summarize.py is given the reports alone, with their checks beside them.
        self.assertEqual(self.given[0], ("tables", ["reports/a.json", "reports/b.json"]))


class PackageWithSummaries(unittest.TestCase):
    """With summarize.py as it is."""

    def test_says_nothing_of_where_the_reports_were(self):
        reports = test_summarize.sessions()
        archives = []
        with tempfile.TemporaryDirectory() as directory:
            for folder in ("here", "there"):
                paths = []
                os.mkdir(os.path.join(directory, folder))
                for index, value in enumerate(reports):
                    paths.append(os.path.join(directory, folder, f"{index}.json"))
                    with open(paths[-1], "w", encoding="utf-8") as file:
                        json.dump(value, file)
                archives.append(package.build_archive("v1", COMMIT, paths)[1])
            self.assertEqual(archives[0], archives[1])
            contents = gzip.decompress(archives[0])
            self.assertNotIn(directory.encode(), contents)
        self.assertIn(b"Verdict: inside every budget judged here.", contents)
        self.assertNotIn(b"Invalid", contents)

    def test_keeps_an_invalid_report_as_it_was_and_marks_it(self):
        infinite = {"m": None, "t": "numeric", "v": "inf"}

        def load(report):
            report["ServerLoadSeconds"] = infinite

        def mean(report):
            report["Runs"][1]["Server"]["Send"]["Mean"] = infinite

        def text(report):
            report["Runs"][0]["Server"]["Packets"] = "nan"

        for damage, why in (
            (load, "ServerLoadSeconds is inf"),
            (mean, "Mixed, repeat 2: invalid measurements: Server.Send.Mean is inf"),
            (text, "Mixed, repeat 1: invalid measurements: Server.Packets is nan"),
        ):
            with self.subTest(why), tempfile.TemporaryDirectory() as directory:
                reports = test_summarize.sessions()
                damage(reports[0])
                paths = []
                for index, value in enumerate(reports):
                    paths.append(os.path.join(directory, f"{index}.json"))
                    with open(paths[-1], "w", encoding="utf-8") as file:
                        json.dump(value, file)
                _, data = package.build_archive("v1", COMMIT, paths)
                with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
                    files = {
                        member.name.split("/", 1)[1]: archive.extractfile(member).read()
                        for member in archive.getmembers()
                    }
                with open(paths[0], "rb") as file:
                    self.assertEqual(files["reports/0.json"], file.read())
                manifest = json.loads(files["MANIFEST.json"])
                self.assertEqual(manifest["Reports"][0]["Invalid"], [why])
                self.assertNotIn("Invalid", manifest["Reports"][1])
                self.assertEqual(manifest["Verdicts"], {"Frit": "none"})
                self.assertIn(why.split(": ")[-1].encode(), files["SUMMARY.md"])


if __name__ == "__main__":
    unittest.main()
