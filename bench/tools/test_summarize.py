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
import evidence  # noqa: E402
import summarize  # noqa: E402

COMMIT = "0123456789abcdef0123456789abcdef01234567"
ENGINE = "0.751.0.1"
SHARED = pathlib.Path(__file__).parents[1] / "src/shared"
finished = itertools.count(1797832317)


def times(seconds):
    return {"Total": seconds * 900, "Count": 900, "Mean": seconds, "Median": seconds,
            "P95": seconds, "P99": seconds, "Max": seconds}


def side(seconds):
    """What one side reports: `seconds` in a tick for sending and as much for receiving."""
    return {
        "Send": times(seconds), "Receive": times(seconds), "HandlerOrder": "ReverseOrder",
        "ListenersOutside": 0, "Unmatched": 0, "MeasureSeconds": 15.0, "Packets": 900,
        "BufferBytes": 9000, "MaxPacketBytes": 70, "MalformedSent": 0, "ScriptErrors": 0,
        "SendKbps": 20.0, "ReceiveKbps": 2.0, "MemoryStartKb": 1000, "MemoryEndKb": 1100,
    }


def session(subject, clients=1, seconds=10e-6, workload="Mixed"):
    """The report of one session of three repeats, each a little slower than the one before."""
    runs = []
    finish = next(finished)
    for index in range(3):
        taken = seconds * (1 + (finish % 10000 * 3 + index) * 1e-12)
        totals = {
            name: {"Offered": rate * 15 * clients, "Delivered": rate * 15 * clients,
                   "Digest": rate * 7}
            for name, (_, _, rate) in summarize.BUDGET_MESSAGES.items()
        }
        timed = sum(totals[name]["Delivered"]
                    for name, (_, reliable, _) in summarize.BUDGET_MESSAGES.items() if reliable)
        runs.append({
            "Workload": workload, "Repeat": index + 1, "Problems": [], "Clients": clients,
            "Ticks": 900, "Server": side(taken),
            "ClientSides": [side(taken) for _ in range(clients)], "Totals": totals,
            "LatencyAll": {"Count": timed, "Total": timed * 0.004, "Mean": 0.004,
                           "Median": 0.004, "P95": 0.008, "P99": 0.009, "Max": 0.01},
        })
    return {
        "Subject": subject, "Profile": "Short", "Clients": clients, "Only": workload,
        "FinishedAt": finish,
        "Provenance": {
            "Build": {"Commit": COMMIT, "Changed": False, "Limits": "raised", "Frit": "0.3.0",
                      "BlinkBlox": "1.6.4"},
            "ServerEngine": ENGINE, "ClientEngines": [ENGINE] * clients, "Studio": True,
        },
        "Messages": {
            name: {"Name": name, "From": origin, "Reliable": reliable}
            for name, (origin, reliable, _) in summarize.BUDGET_MESSAGES.items()
        },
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
        return self.judge_paths(self.paths(reports), subject)

    def judge_paths(self, paths, subject="Frit"):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            status = summarize.check_budget(subject, paths)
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
        self.refused(reports * 3, "hold the same run, so it is one session")

    def test_a_copy_of_a_session_is_not_another(self):
        reports = [session("Frit"), session("BlinkBlox")]
        for index in range(2):
            for report in reports[:2]:
                copied = copy.deepcopy(report)
                copied["ServerLoadSeconds"] += 0.001 * (index + 1)
                copied["FinishedAt"] += index + 1
                reports.append(copied)
        self.refused(reports, "hold the same run")
        # Nor is a session of the other subject under this one's name, or a repeat of it.
        reports = sessions()
        reports[0] = dict(copy.deepcopy(reports[3]), Subject="Frit")
        self.refused(reports, "hold the same run")
        reports = sessions()
        reports[0]["Runs"][2] = dict(copy.deepcopy(reports[0]["Runs"][0]), Repeat=3)
        self.refused(reports, "hold the same run")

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
        reports = sessions()
        reports[-1]["Messages"]["Movement"]["From"] = "Client"
        self.refused(reports, "does not declare the same messages")

    def test_messages_that_are_not_the_workload_s_have_no_verdict(self):
        reports = sessions()
        for report in reports:
            del report["Messages"]["SmallCommand"]
        self.refused(reports, "the messages are not those of the Mixed workload")
        reports[0]["Runs"][0]["Totals"]["Other"] = {"Offered": 1, "Delivered": 1, "Digest": 1}
        self.assertIn("Totals.SmallCommand is of no declared message; Totals.Other is of no",
                      evidence.problems(reports[0])[0])
        for report in reports:
            for run in report["Runs"]:
                del run["Totals"]["SmallCommand"]
                run["Totals"].pop("Other", None)
        self.refused(reports, "the messages are not those of the Mixed workload")
        for report in reports:
            report["Messages"] = {}
        self.refused(reports, "Messages is missing")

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
        for report in (reports[0], reports[3]):
            report["Runs"][1]["Totals"]["Movement"]["Delivered"] += 1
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
            for run in report["Runs"]:
                run["Clients"] = 8
        self.refused(reports, "ran with 8 clients, not 1")

    def test_times_that_mean_nothing_are_not_judged(self):
        for value in (-1e-6, float("nan"), float("inf")):
            with self.subTest(value):
                reports = sessions()
                for report in reports[3:]:
                    for run in report["Runs"]:
                        run["Server"]["Send"]["Mean"] = run["Server"]["Receive"]["Mean"] = value
                self.refused(reports, f"Server.Send.Mean is {'negative' if value < 0 else value}")
        reports = sessions()
        for number, report in enumerate(reports[3:]):
            for index, run in enumerate(report["Runs"]):
                run["Server"].update(Send=times(0), Receive=times(0))
                run["ClientSides"][0].update(Send=times(1e-6 * (number * 3 + index + 1)))
        self.refused(reports, "not a positive number")

    def test_times_that_contradict_each_other_are_not_judged(self):
        def without_latency(run):
            run["LatencyAll"] = dict.fromkeys(evidence.SUMMARY_FIELDS, 0)

        changes = {
            "Server.Send.Total is not its count times its mean":
                lambda run: run["Server"]["Send"].update(Total=0.9),
            "a side did not time every tick":
                lambda run: run["ClientSides"][0]["Send"].update(Count=0, Total=0, Mean=0),
            "Server.Receive is not in order":
                lambda run: run["Server"]["Receive"].update(P99=1),
            "Server.HandlerOrder is garbage":
                lambda run: run["Server"].update(HandlerOrder="garbage"),
            "3600 ticks were measured, not 900": lambda run: run.update(Ticks=3600),
            "the latency of Frit is not that of every reliable message": without_latency,
        }
        for why, change in changes.items():
            with self.subTest(why):
                reports = sessions()
                for report in reports:
                    report["Provenance"]["Studio"] = False
                change(reports[0]["Runs"][1])
                self.refused(reports, why)

    def test_a_session_of_a_shorter_profile_is_not_one_of_a_longer(self):
        reports = sessions()
        for report in reports:
            report["Profile"] = "Baseline"
            for repeat, slower in ((4, 1.01), (5, 1.02)):
                run = copy.deepcopy(report["Runs"][0])
                run["Repeat"] = repeat
                for timed in ("Send", "Receive"):
                    run["Server"][timed] = times(run["Server"][timed]["Mean"] * slower)
                report["Runs"].append(run)
        self.refused(reports, "900 ticks were measured, not 3600")

    def test_a_session_that_holds_something_else_than_it_says_has_no_verdict(self):
        reports = sessions()
        reports[0]["Only"] = "Idle"
        self.refused(reports, "its runs are not of Idle")
        extra = session("Frit", 8, workload="Idle")
        extra["Runs"] = []
        self.refused(sessions() + [extra], "it holds no runs")
        skipping = session("Frit")
        skipping["Runs"] = [{"Workload": "Mixed", "Repeat": 1, "Skipped": "oops"}]
        self.refused(sessions() + [skipping], "a session of Frit skipped it")

    def test_only_a_known_subject_is_judged_against_the_reference(self):
        self.refused(sessions()[3:], "BlinkBlox is not a subject to judge", "BlinkBlox")
        self.refused(sessions(subject="Frti"), "Frti is not a subject to judge", "Frti")
        self.refused(sessions() + [session("Frti")], "there is no subject Frti")

    def test_provenance_that_says_nothing_has_no_verdict(self):
        for why, path, value in (
            ("the commit of a build is unknown", ("Build", "Commit"), "unknown"),
            ("Provenance.Build.Commit is 0123456", ("Build", "Commit"), "0123456"),
            ("Provenance.Build.Changed is 0", ("Build", "Changed"), 0),
            ("ClientEngines is not one for each client", ("ClientEngines",), []),
            ("Provenance.Studio is false", ("Studio",), "false"),
            ("an engine version is unknown", ("ServerEngine",), "unknown"),
        ):
            with self.subTest(why):
                reports = sessions()
                for report in reports:
                    holder = report["Provenance"]
                    for name in path[:-1]:
                        holder = holder[name]
                    holder[path[-1]] = value
                self.refused(reports, why)

    def test_a_host_check_that_cannot_be_read_was_not_made(self):
        for kept in ("null", "[]", "{", '{"Idle": 0, "Problems": ["busy"]}', '{"Problems": []}',
                     '{"Idle": true, "Problems": ["busy"]}', '{"Idle": true}'):
            with self.subTest(kept):
                paths = self.paths(sessions())
                pathlib.Path(paths[0]).with_suffix(".host.json").write_text(kept)
                status, text = self.judge_paths(paths)
                self.assertEqual(status, 2, text)
                self.assertIn("a host check could not be made", text)
        paths = self.paths(sessions())
        for path in paths:
            idle_host = '{"Idle": true, "Problems": []}'
            pathlib.Path(path).with_suffix(".host.json").write_text(idle_host)
        self.assertEqual(self.judge_paths(paths)[0], 0)

    def test_a_key_given_twice_is_not_read(self):
        paths = self.paths(sessions())
        text = pathlib.Path(paths[0]).read_text()
        self.assertIn('"Changed": false', text)
        twice = text.replace('"Changed": false', '"Changed": true, "Changed": false')
        pathlib.Path(paths[0]).write_text(twice)
        status, text = self.judge_paths(paths)
        self.assertEqual(status, 2, text)
        self.assertIn("Changed is given twice", text)

    def test_files_that_cannot_be_read_have_no_verdict(self):
        paths = self.paths(sessions())
        status, text = self.judge_paths(paths + [f"{paths[0]}.missing"])
        self.assertEqual(status, 2, text)
        self.assertIn("cannot be read", text)
        reports = sessions()
        reports[0]["Runs"][0]["Server"]["Packets"] = 10**400
        self.refused(reports, "Server.Packets is 1000")

    def test_a_ratio_on_the_limit_is_inside_it(self):
        for reference in (1.3, 1.0, 0.7, 3.0):
            for allowance in (0.15, 0.20):
                for ratio, verdict in ((1 + allowance, "inside"), (1.001 + allowance, "over"),
                                       (0.999 + allowance, "inside")):
                    given = summarize.budget_verdict([reference * ratio] * 3, [reference] * 3,
                                                     allowance)[0]
                    self.assertEqual(given, verdict, (reference, ratio))

    def test_one_count_over_and_another_without_evidence_has_no_verdict(self):
        reports = sessions(frit=20e-6) + [session("Frit", 2)]
        self.refused(reports, "a budget is inconclusive")

    def test_no_damage_to_a_report_is_inside(self):
        """Every member of a report, taken away and given values it cannot have."""
        told = {("FinishedAt",)}
        nan = {"m": None, "t": "numeric", "v": "nan"}
        base = sessions()

        def members(value, path=()):
            inner = (value.items() if isinstance(value, dict)
                     else enumerate(value) if isinstance(value, list) else ())
            for key, member in inner:
                yield (*path, key)
                yield from members(member, (*path, key))

        with tempfile.TemporaryDirectory(dir=self.directory.name) as folder:
            paths = []
            for index, report in enumerate(base):
                paths.append(os.path.join(folder, f"{index}.json"))
                pathlib.Path(paths[-1]).write_text(json.dumps(report))
            self.assertEqual(self.judge_paths(paths)[0], 0)
            tried = 0
            for path in members(base[0]):
                if path in told or path[:2] in (("Runs", 0), ("Runs", 1)):
                    continue
                for junk in (None, "x", -1, True, [], {}, nan, 10**400, "gone"):
                    damaged = copy.deepcopy(base[0])
                    holder = damaged
                    for key in path[:-1]:
                        holder = holder[key]
                    if junk == "gone":
                        del holder[path[-1]]
                    elif holder[path[-1]] == junk and type(holder[path[-1]]) is type(junk):
                        continue
                    else:
                        holder[path[-1]] = junk
                    # A report without a machine and one that ran everything say so this way.
                    if path == ("Only",) and junk in (None, "gone"):
                        continue
                    pathlib.Path(paths[0]).write_text(json.dumps(damaged))
                    status, text = self.judge_paths(paths)
                    self.assertEqual((status, "Verdict:" in text), (2, False), (path, junk, text))
                    tried += 1
        self.assertGreater(tried, 500)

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
            "ClientSides.0.Send.Count is missing":
                lambda run: run["ClientSides"][0].update(Send=None),
            "Server.ListenersOutside is missing": lambda run: run.pop("Server"),
            "Server.Send.Max is missing": lambda run: run["Server"]["Send"].pop("Max"),
            "Server.Packets is nan": lambda run: run["Server"].update(Packets="nan"),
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
                    self.refused(reports, why)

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
        for unfinished in ({"Error": "only 7 of 8 clients joined"}, cut, [], 7, None):
            self.refused(sessions() + [unfinished], "no complete session is in")
        self.assertEqual(self.judge(sessions() + [{"Subject": "Probes", "Probes": {}}])[0], 0)

    def test_a_smoke_run_is_not_judged(self):
        reports = sessions()
        for report in reports:
            report["Profile"] = "Smoke"
            del report["Runs"][1:]
            report["Runs"][0]["Ticks"] = 180
        self.refused(reports, "the Smoke profile is not one to judge by")

    def test_a_run_that_was_offered_something_else_is_not_judged(self):
        for name in summarize.BUDGET_MESSAGES:
            for change in (0, 1):
                reports = sessions()
                for report in reports:
                    for run in report["Runs"]:
                        total = run["Totals"][name]
                        offered = total["Offered"] * change - change
                        total.update(Offered=max(offered, 0), Delivered=max(offered, 0))
                self.refused(reports, f"Frit was offered {max(offered, 0)} {name}, not")

    def test_the_numbers_are_the_harness_s(self):
        workloads = (SHARED / "Workloads.luau").read_text(encoding="utf-8")
        profiles = re.findall(r"(\w+) = \{ WarmupSeconds = \d+, MeasureSeconds = (\d+), "
                              r"DrainSeconds = \d+, Repeats = (\d+) \}", workloads)
        found = {name: (int(seconds), int(repeats)) for name, seconds, repeats in profiles}
        self.assertEqual(found, evidence.PROFILES)
        mixed = workloads[workloads.index("local MIXED"):workloads.index("local LIST")]
        rates = {name: int(rate) for name, rate in
                 re.findall(r'Message = "(\w+)", PerSecond = (\d+)', mixed)}
        entities, times_a_second = re.search(r"movement\((\d+), (\d+)\)", mixed).groups()
        rates["Movement"] = int(entities) * int(times_a_second)
        messages = re.findall(r'\{ Name = "(\w+)", From = "(\w+)", Reliable = (\w+) \}',
                              (SHARED / "Messages.luau").read_text(encoding="utf-8"))
        self.assertEqual({name: (origin, reliable == "true", rates.pop(name))
                          for name, origin, reliable in messages}, summarize.BUDGET_MESSAGES)
        self.assertEqual(rates, {})

    def test_reports_that_cannot_be_used_have_no_verdict(self):
        incomplete = sessions()
        del incomplete[0]["Provenance"]["Build"]
        self.refused(incomplete, "Provenance.Build is missing")
        incomplete[0]["Provenance"] = None
        self.refused(incomplete, "a report does not record its build")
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
