#!/usr/bin/env python3
"""Tests for the budget verdict of summarize.py. Run with
`python3 bench/tools/test_summarize.py`."""

import contextlib
import copy
import io
import itertools
import json
import os
import pathlib
import re
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import summarize  # noqa: E402

COMMIT = "0123456789abcdef0123456789abcdef01234567"
ENGINE = "0.751.0.1"
# Offered in a repeat of each session, and the checksum of all of them.
MESSAGES = {"SmallCommand": (True, 150, 11325), "Movement": (False, 15000, 367500)}
finished = itertools.count(1797832317)


def side(seconds):
    """What one side reports: `seconds` in a tick for sending and as much for receiving."""
    times = {"Total": seconds * 900, "Count": 900, "Mean": seconds, "Median": seconds,
             "P95": seconds, "P99": seconds, "Max": seconds}
    return {
        "Send": dict(times), "Receive": dict(times), "HandlerOrder": "ReverseOrder",
        "ListenersOutside": 0, "Unmatched": 0, "MeasureSeconds": 15.0, "Packets": 900,
        "BufferBytes": 9000, "MaxPacketBytes": 70, "MalformedSent": 0, "ScriptErrors": 0,
        "SendKbps": 20.0, "ReceiveKbps": 2.0, "MemoryStartKb": 1000, "MemoryEndKb": 1100,
    }


def session(subject, clients=1, seconds=10e-6, workload="Mixed"):
    """The report of one session of three repeats."""
    runs = []
    for index in range(3):
        runs.append({
            "Workload": workload, "Repeat": index + 1, "Problems": [], "Clients": clients,
            "Server": side(seconds),
            "ClientSides": [side(seconds) for _ in range(clients)],
            "Totals": {
                name: {"Offered": offered, "Delivered": offered, "Digest": digest}
                for name, (_, offered, digest) in MESSAGES.items()
            },
            "LatencyAll": {"Count": 150, "Median": 0.004, "P99": 0.009},
        })
    return {
        "Subject": subject, "Profile": "Short", "Clients": clients, "Only": workload,
        "FinishedAt": next(finished),
        "Provenance": {
            "Build": {"Commit": COMMIT, "Changed": False, "Limits": "raised", "Frit": "0.3.0",
                      "BlinkBlox": "1.6.4"},
            "ServerEngine": ENGINE, "ClientEngines": [ENGINE] * clients, "Studio": True,
        },
        "Messages": {name: {"Reliable": reliable} for name, (reliable, _, _) in MESSAGES.items()},
        "ServerLoadSeconds": 0.003, "ClientLoadSeconds": [0.002] * clients, "Runs": runs,
    }


def sessions(clients=1, frit=10e-6, reference=10e-6, subject="Frit"):
    """Three sessions of each subject: Frit's first, then BlinkBlox's."""
    return [session(subject, clients, frit) for _ in range(3)] + [
        session("BlinkBlox", clients, reference) for _ in range(3)
    ]


class Budget(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)

    def paths(self, reports):
        folder = tempfile.mkdtemp(dir=self.directory.name)
        paths = []
        for index, report in enumerate(reports):
            paths.append(os.path.join(folder, f"{index}.json"))
            with open(paths[-1], "w", encoding="utf-8") as file:
                json.dump(report, file)
        return paths

    def judge(self, reports, subject="Frit"):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            status = summarize.check_budget(subject, self.paths(reports))
        return status, output.getvalue()

    def refused(self, reports, why, subject="Frit"):
        status, text = self.judge(reports, subject)
        self.assertEqual(status, 2, text)
        self.assertIn(why, text)
        self.assertNotIn("Verdict:", text)

    def test_judges_whole_sets(self):
        self.assertEqual(self.judge(sessions() + sessions(8))[0], 0)
        self.assertEqual(self.judge(sessions() + sessions(8, frit=20e-6))[0], 1)

    def test_a_report_given_twice_is_one_session(self):
        reports = [session("Frit"), session("BlinkBlox")]
        self.refused(reports * 3, "are the same report")

    def test_a_client_count_with_one_subject_has_no_verdict(self):
        self.refused(sessions() + [session("Frit", 2)], "no usable sessions of BlinkBlox")
        self.refused(sessions() + sessions(2)[3:], "no usable sessions of Frit")

    def test_a_client_count_whose_runs_were_left_out_has_no_verdict(self):
        broken = sessions(2)
        for report in broken[3:]:
            for run in report["Runs"]:
                run["Problems"] = ["1 clients did not report"]
        self.refused(sessions() + broken, "no usable sessions of BlinkBlox")

    def test_sessions_of_other_workloads_and_subjects_do_not_count(self):
        others = [session("Frit", 4, workload="Burst/500"), session("Zap", 8)]
        self.assertEqual(self.judge(sessions() + others)[0], 0)

    def test_reports_that_disagree_on_a_message_are_refused(self):
        reports = sessions()
        reports[0]["Runs"][0]["Totals"]["SmallCommand"]["Delivered"] -= 1
        reports[-1]["Messages"]["SmallCommand"]["Reliable"] = False
        self.refused(reports, "does not declare the same messages")
        self.refused(reports[::-1], "does not declare the same messages")

    def test_a_message_never_delivered_whole_was_not_compared(self):
        reports = sessions()
        for report in reports:
            for run in report["Runs"]:
                run["Totals"]["Movement"]["Delivered"] -= 1
        self.refused(reports, "no repeat of Frit delivered all of Movement")
        # One whole repeat of each is enough to have compared its checksum.
        for report in (reports[0], reports[3]):
            report["Runs"][0]["Totals"]["Movement"]["Delivered"] += 1
        self.assertEqual(self.judge(reports)[0], 0)
        reports[0]["Runs"][0]["Totals"]["Movement"]["Digest"] += 1
        self.refused(reports, "did not do the same work")

    def test_engine_versions(self):
        reports = sessions()
        reports[0]["Provenance"]["ClientEngines"] = ["0.752.0.1"]
        self.refused(reports, "the clients ran more than one engine version")
        # A live server's version need not be its clients'.
        for report in reports:
            report["Provenance"]["ClientEngines"] = ["0.752.0.1"]
        self.assertEqual(self.judge(reports)[0], 0)

    def test_runs_with_other_clients_than_the_report_says_are_left_out(self):
        reports = sessions()
        for report in reports:
            report["Clients"] = 8
        self.refused(reports, "No Mixed sessions of both")

    def test_times_that_mean_nothing_are_not_judged(self):
        for value in (0, -1e-6, float("nan"), float("inf")):
            with self.subTest(value):
                reports = sessions()
                for report in reports[3:]:
                    for run in report["Runs"]:
                        run["Server"]["Send"]["Mean"] = run["Server"]["Receive"]["Mean"] = value
                self.refused(reports, "not a positive number" if value == 0 else
                             f"Server.Send.Mean is {'negative' if value == -1e-6 else value}")

    def test_the_way_studio_writes_a_number_json_has_not(self):
        reports = sessions()
        reports[0]["Runs"][1]["Server"]["Receive"]["Mean"] = {
            "m": None, "t": "numeric", "v": "nan",
        }
        self.refused(reports, "repeat 2: invalid measurements: Server.Receive.Mean is nan")

    def test_one_invalid_repeat_is_enough_for_no_verdict(self):
        changes = {
            "Totals.Movement.Digest is missing":
                lambda run: run["Totals"]["Movement"].pop("Digest"),
            "ClientSides.0.Send is missing": lambda run: run["ClientSides"][0].update(Send=None),
            "Server is missing": lambda run: run.pop("Server"),
            "0 of 1 clients reported": lambda run: run["ClientSides"].clear(),
            "a side measured for no time": lambda run: run["Server"].update(MeasureSeconds=0),
            "1 clients did not report":
                lambda run: run["Problems"].append("1 clients did not report"),
        }
        for why, change in changes.items():
            for position in (0, -1):
                with self.subTest(why, report=position):
                    reports = sessions()
                    change(reports[position]["Runs"][2])
                    self.refused(reports, why if why != "Server is missing" else "Server.Send")

    def test_a_session_without_all_its_repeats_has_no_verdict(self):
        for keep in (slice(0, 2), slice(1, 3)):
            reports = sessions()
            reports[4]["Runs"] = reports[4]["Runs"][keep]
            self.refused(reports, "a session of BlinkBlox does not hold 3 repeats")
        reports = sessions()
        for report in reports:
            report["Runs"].pop()
        self.refused(reports, "a session of Frit does not hold 3 repeats")

    def test_a_session_that_did_not_finish_has_no_verdict(self):
        cut = session("Frit", 8)
        del cut["Runs"]
        empty = session("Frit", 8)
        empty["Runs"] = []
        for unfinished in ({"Error": "only 7 of 8 clients joined"}, cut, empty):
            self.refused(sessions() + [unfinished], "a session did not finish")
        self.assertEqual(self.judge(sessions() + [{"Subject": "Probes", "Probes": {}}])[0], 0)

    def test_a_smoke_run_is_not_judged(self):
        reports = sessions()
        for report in reports:
            report["Profile"] = "Smoke"
            del report["Runs"][1:]
        self.refused(reports, "the Smoke profile is not one to judge by")

    def test_a_run_that_was_offered_nothing_is_not_judged(self):
        reports = sessions()
        for report in reports:
            for run in report["Runs"]:
                for total in run["Totals"].values():
                    total.update(Offered=0, Delivered=0, Digest=0)
        self.refused(reports, "Frit was offered nothing")

    def test_the_repeats_are_the_harness_s(self):
        workloads = pathlib.Path(__file__).parents[1] / "src/shared/Workloads.luau"
        found = dict(re.findall(r"(\w+) = \{ WarmupSeconds.*Repeats = (\d+)",
                                workloads.read_text(encoding="utf-8")))
        self.assertEqual(found.pop("Smoke"), "1")
        self.assertEqual({name: int(count) for name, count in found.items()},
                         summarize.BUDGET_REPEATS)

    def test_reports_that_cannot_be_used_have_no_verdict(self):
        incomplete = sessions()
        del incomplete[0]["Provenance"]["Build"]
        self.refused(incomplete, "malformed (KeyError: 'Build')")
        self.refused(sessions() + [[]], "a session did not finish")
        profiles = sessions()
        profiles[0]["Profile"] = "Smoke"
        self.refused(profiles, "more than one profile")

    def test_raw_remotes_have_no_receive_time_to_judge(self):
        reports = sessions(subject="Raw")
        for report in reports[:3]:
            for run in report["Runs"]:
                for measured in (run["Server"], *run["ClientSides"]):
                    measured["HandlerOrder"] = "Unknown"
        self.refused(reports, "the receive time of Raw is not measured", "Raw")

    def test_tables_leave_out_what_the_verdict_does(self):
        reports = sessions()
        reports[0]["Runs"][0]["Clients"] = 2
        # After clients come and go, a repeat can start with fewer.
        churned = copy.deepcopy(session("Frit", 1, workload="JoinLeave"))
        churned["Runs"][1]["Clients"] = 7
        churned["Runs"][2]["ClientSides"][0]["MeasureSeconds"] = 0
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            summarize.main(self.paths(reports + [churned]))
        self.assertIn("Mixed, Frit, 1 client, repeat 1: ran with 2 clients, not 1",
                      output.getvalue())
        self.assertNotIn("JoinLeave, Frit, 1 client, repeat", output.getvalue())


if __name__ == "__main__":
    unittest.main()
