#!/usr/bin/env python3
"""Tests for the budget verdict of summarize.py. Run with
`python3 bench/tools/test_summarize.py`."""

import contextlib
import copy
import io
import itertools
import json
import math
import os
import pathlib
import random
import re
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import evidence  # noqa: E402
import summarize  # noqa: E402

COMMIT = "0123456789abcdef0123456789abcdef01234567"
ENGINE = "0.751.0.1"
SHARED = pathlib.Path(__file__).parents[1] / "src/shared"
FIRST_FINISH = 1797832317
finished = itertools.count(FIRST_FINISH)


def times(seconds):
    return {"Total": seconds * 900, "Count": 900, "Mean": seconds, "Median": seconds,
            "P95": seconds, "P99": seconds, "Max": seconds}


def side(seconds, shift=0):
    """What one side reports: `seconds` in a tick for sending and as much for receiving, of
    which the `shift` moves a part from one to the other."""
    none = dict.fromkeys(summarize.BUDGET_MESSAGES, 0)
    return {
        "Send": times(seconds * (1 + shift)), "Receive": times(seconds * (1 - shift)),
        "HandlerOrder": "ReverseOrder",
        "ListenersOutside": 0, "Unmatched": 0, "MeasureSeconds": 15.0, "Packets": 900,
        "BufferBytes": 9000, "MaxPacketBytes": 70, "MalformedSent": 0, "ScriptErrors": 0,
        "MissedTicks": 0, "SendKbps": 20.0, "ReceiveKbps": 2.0, "MemoryStartKb": 1000,
        "MemoryEndKb": 1100, "Offered": dict(none), "Delivered": dict(none), "Digest": dict(none),
    }


def summary_of(values):
    """As src/shared/Samples.luau makes it."""
    ordered, count = sorted(values), len(values)
    median, p95, p99 = (ordered[max(1, math.ceil(share * count)) - 1]
                        for share in (0.5, 0.95, 0.99))
    return {"Count": count, "Total": sum(ordered), "Mean": sum(ordered) / count,
            "Median": median, "P95": p95, "P99": p99, "Max": ordered[-1]}


def latency(count):
    if count == 0:
        return dict.fromkeys(evidence.SUMMARY_FIELDS, 0)
    return summary_of([0.004] * count)


def add_up(run):
    """Has a run's totals say what its sides do."""
    server, clients = [run["Server"]], run["ClientSides"]
    run["Totals"] = {}
    for name, (origin, _) in summarize.BUDGET_MESSAGES.items():
        senders, receivers = (server, clients) if origin == "Server" else (clients, server)
        run["Totals"][name] = {
            "Offered": sum(side["Offered"][name] for side in senders),
            "Delivered": sum(side["Delivered"][name] for side in receivers),
            "Digest": sum(side["Digest"][name] for side in receivers),
        }


def change_message(run, name, **values):
    """Changes what the one client of a run and its server say of a message."""
    client, server = run["ClientSides"][0], run["Server"]
    from_client = summarize.BUDGET_MESSAGES[name][0] == "Client"
    for field, value in values.items():
        (client if (field == "Offered") == from_client else server)[field][name] = value
    add_up(run)


def session(subject, clients=1, seconds=10e-6, workload="Mixed"):
    """The report of one session of three repeats, all as fast."""
    runs = []
    finish = next(finished)
    for index in range(3):
        # No two runs take the same times.
        shift = ((finish - FIRST_FINISH) * 3 + index) * 4e-6
        run = {
            "Workload": workload, "Repeat": index + 1, "Problems": [], "Clients": clients,
            "Ticks": 900, "Server": side(seconds, shift),
            "ClientSides": [side(seconds, shift) for _ in range(clients)], "Latency": {},
        }
        for name, (origin, reliable) in summarize.BUDGET_MESSAGES.items():
            rate = evidence.WORKLOADS.get(workload, {}).get(name, 0)
            sent = rate * 15 + evidence.BURSTS.get(workload, {}).get(name, 0)
            for client in run["ClientSides"]:
                sender, receiver = client, run["Server"]
                if origin == "Server":
                    sender, receiver = receiver, sender
                sender["Offered"][name] += sent
                receiver["Delivered"][name] += sent
                receiver["Digest"][name] += sent * 7
            if reliable and sent and workload != "JoinLeave":
                run["Latency"][name] = latency(sent * clients)
        run["LatencyAll"] = latency(sum(each["Count"] for each in run["Latency"].values()))
        for client in run["ClientSides"]:
            if workload in evidence.MALFORMED_WORKLOADS:
                client["MalformedSent"] = 900
        if workload == "JoinLeave":
            run["Churn"] = dict.fromkeys(evidence.CHURN_FIELDS, 2) | {"ClientsAtEnd": clients}
        if subject == evidence.RAW:
            for each in (run["Server"], *run["ClientSides"]):
                each.update(HandlerOrder="Unknown", Packets=0, BufferBytes=0, MaxPacketBytes=0,
                            Receive=dict.fromkeys(evidence.SUMMARY_FIELDS, 0) | {"Count": 900})
        add_up(run)
        runs.append(run)
    return {
        "Subject": subject, "Profile": "Short", "Clients": clients, "Only": workload,
        "FinishedAt": finish,
        "Provenance": {
            "Build": {"Commit": COMMIT, "Changed": False, "Limits": "raised", "Frit": "0.3.0",
                      "Zap": "0.6.29", "Blink": "0.18.9", "BlinkBlox": "1.6.4"},
            "ServerEngine": ENGINE, "ClientEngines": [ENGINE] * clients, "Studio": True,
        },
        "Messages": {
            name: {"Name": name, "From": origin, "Reliable": reliable}
            for name, (origin, reliable) in summarize.BUDGET_MESSAGES.items()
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
                copied["Runs"][0]["Server"]["Send"]["Note"] = "copy"
                reports.append(copied)
        self.refused(reports, "hold the same run")
        # Written again with fewer digits.
        reports = sessions()
        reports[1] = json.loads(json.dumps(reports[0]),
                                parse_float=lambda text: float(f"{float(text):.9g}"))
        self.assertNotEqual(reports[1], reports[0])
        self.refused(reports, "hold the same run")
        # In whichever order the harness wrote its clients.
        reports = sessions(2)
        for run in reports[0]["Runs"]:
            run["ClientSides"][1].update(Send=times(9e-6))
        reports[1] = copy.deepcopy(reports[0])
        for run in reports[1]["Runs"]:
            run["ClientSides"].reverse()
        self.refused(reports, "hold the same run")
        # Two clients whose first times are the same once rounded change places.
        reports = sessions(2)
        for run in reports[0]["Runs"]:
            for client, more, receive in zip(run["ClientSides"], (1e-9, 0), (4e-6, 5e-6)):
                client.update(Send=times(9e-6 * (1 + more)), Receive=times(receive))
        reports[1] = json.loads(json.dumps(reports[0]),
                                parse_float=lambda text: float(f"{float(text):.7g}"))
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
        self.assertIn("Server.Offered.SmallCommand is of no declared message",
                      evidence.problems(reports[0])[0])
        for report in reports:
            report["Messages"] = {}
        self.refused(reports, "Messages is missing")

    def test_a_message_never_delivered_whole_was_not_compared(self):
        sent = 1000 * 15

        def deliver(run, count, digest=sent * 7):
            run["ClientSides"][0]["Delivered"]["Movement"] = count
            run["ClientSides"][0]["Digest"]["Movement"] = digest
            add_up(run)

        reports = sessions()
        for report in reports:
            for run in report["Runs"]:
                deliver(run, sent - 1)
        self.refused(reports, "no repeat of Frit delivered all of Movement")
        # One whole repeat of each is enough to have compared its checksum.
        for report in (reports[0], reports[3]):
            deliver(report["Runs"][0], sent)
        self.assertEqual(self.judge(reports)[0], 0)
        for report in (reports[0], reports[3]):
            deliver(report["Runs"][1], sent)
        deliver(reports[0]["Runs"][0], sent, 1)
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
        self.refused(reports, "a side got messages in no time")

    def test_times_that_contradict_each_other_are_not_judged(self):
        def without_latency(run):
            run["LatencyAll"] = dict.fromkeys(evidence.SUMMARY_FIELDS, 0)
            run["Latency"] = []

        def without_total(run):
            for summary in (run["LatencyAll"], *run["Latency"].values()):
                summary.update(Total=0, Mean=0)

        def of_another_message(run):
            run["Latency"]["Movement"] = run["Latency"].pop("SmallCommand")

        def of_a_longer_time(run):
            values = [0.001] * 70 + [0.004] * 80
            run["Latency"]["SmallCommand"] = summary_of(values)
            pooled = summary_of([0.004] * 45 + values)
            total = pooled["Total"] + 0.01
            run["LatencyAll"] = pooled | {"Total": total, "Mean": total / 195}

        def with_two_times_for_one_rank(run):
            values = [0.004] * 14 + [0.01]
            run["Latency"]["Inventory"] = summary_of(values) | {"P95": 0.005, "P99": 0.006}
            run["LatencyAll"] = summary_of([0.004] * 180 + values)

        def with_another_p99(run):
            # The two of 10 ms are the longest of 195, of which P99 is the 194th.
            values = [0.001] * 4 + [0.004] * 144 + [0.01] * 2
            run["Latency"]["SmallCommand"] = summary_of(values)
            run["LatencyAll"] = summary_of([0.004] * 45 + values)
            self.assertEqual(run["LatencyAll"]["P99"], 0.01)
            self.assertEqual(evidence.latency_problems(run, session("Frit")["Messages"], False), [])
            run["LatencyAll"]["P99"] = 0.004

        def with_a_p99_its_totals_rule_out(run):
            # All seven above the median of these fifteen have to be as long as the longest.
            inventory, commands = [0.004] * 8 + [0.01] * 7, [0.001] * 70 + [0.004] * 80
            run["Latency"]["Inventory"] = summary_of(inventory)
            run["Latency"]["SmallCommand"] = summary_of(commands)
            run["LatencyAll"] = summary_of(inventory + commands + [0.004] * 30) | {"P99": 0.004}

        def sent_by_the_server(run):
            run["Server"]["Offered"]["Input"] = 900

        def fewer_whole(run):
            change_message(run, "Input", Delivered=899.5)

        changes = {
            "Server.Send.Total is not its count times its mean":
                lambda run: run["Server"]["Send"].update(Total=0.9),
            "a side did not time every tick":
                lambda run: run["ClientSides"][0].update(
                    Send=dict.fromkeys(evidence.SUMMARY_FIELDS, 0)),
            "Server.Receive is not in order":
                lambda run: run["Server"]["Receive"].update(P99=1),
            "Server.Send.Total is not what its times can add up to":
                lambda run: run["Server"]["Send"].update(Max=1),
            "Server.Receive.Total is not what its times can add up to":
                lambda run: run["Server"]["Receive"].update(P99=0.0005, Max=0.0005),
            "LatencyAll.Total is not what its times can add up to": without_total,
            "Latency.SmallCommand is of 0 messages, not 150": of_another_message,
            "a side measured for less than the time":
                lambda run: run["Server"].update(MeasureSeconds=0.001),
            "Offered.Input is of the side that does not have it": sent_by_the_server,
            "Server.Delivered.Chat is of no declared message":
                lambda run: run["Server"]["Delivered"].update(Chat=1),
            "Latency.Inventory has two times for one rank": with_two_times_for_one_rank,
            "LatencyAll has times of nothing": lambda run: run.update(
                LatencyAll=latency(0) | {"Max": 1}),
            "LatencyAll is not that of its": of_a_longer_time,
            "LatencyAll is not that of its messages": with_another_p99,
            "a script had an error": lambda run: run["Server"].update(ScriptErrors=1),
            "listeners ran outside": lambda run: run["Server"].update(ListenersOutside=1),
            "timing edges did not pair up": lambda run: run["Server"].update(Unmatched=1),
            "each client did not send 0 malformed": lambda run: run["Server"].update(
                MalformedSent=1),
            "LatencyAll is not that of its messages; ": lambda run: (
                with_a_p99_its_totals_rule_out(run), run["Server"].update(ScriptErrors=1)),
            "a side got messages in no time": lambda run: run["Server"].update(Receive=times(0)),
            "a side was busy for longer than it measured":
                lambda run: run["Server"].update(Send=times(0.1)),
            "HandlerOrder is not that of": lambda run: run["ClientSides"][0].update(
                HandlerOrder="Unknown"),
            "a side got messages in no packets": lambda run: run["Server"].update(
                Packets=0, BufferBytes=0, MaxPacketBytes=0),
            "Server.HandlerOrder is garbage":
                lambda run: run["Server"].update(HandlerOrder="garbage"),
            "3600 ticks were measured, not 900": lambda run: run.update(Ticks=3600),
            "Latency.SmallCommand is of 0 messages, not": without_latency,
            "Server.Delivered.Input is 899.5": fewer_whole,
            "Totals.SmallCommand.Delivered is not that of its sides":
                lambda run: run["Server"]["Delivered"].update(SmallCommand=0),
            "Server.Packets do not hold its BufferBytes":
                lambda run: run["Server"].update(Packets=0),
            "ClientSides.0.Packets do not hold its BufferBytes": lambda run:
                run["ClientSides"][0].update(BufferBytes=0, MaxPacketBytes=0),
            "Churn is of another workload": lambda run: run.update(Churn={"Left": 1}),
        }
        for why, change in changes.items():
            with self.subTest(why):
                reports = sessions()
                for report in reports:
                    report["Provenance"]["Studio"] = False
                change(reports[0]["Runs"][1])
                self.refused(reports, why)

    def test_clients_that_got_different_messages_did_not_do_the_same_work(self):
        reports = sessions(2)
        run = reports[0]["Runs"][0]
        for field in ("Delivered", "Digest"):
            run["ClientSides"][0][field]["Inventory"] = 0
        add_up(run)
        run["Latency"]["Inventory"] = latency(15)
        run["LatencyAll"] = latency(run["LatencyAll"]["Count"] - 15)
        self.refused(reports, "the clients of Frit did not get as many Inventory")

    def test_a_pooled_summary_is_accepted_whatever_its_messages_took(self):
        random_times = random.Random(1)
        for _ in range(3000):
            groups = [
                [random_times.choice((0, 1e-3, 2e-3, 4e-3, random_times.random()))
                 for _ in range(random_times.randint(1, 60))]
                for _ in range(random_times.randint(1, 4))
            ]
            pooled = summary_of([time for group in groups for time in group])
            self.assertTrue(evidence.is_pooled(pooled, map(summary_of, groups)), groups)

    def test_times_too_close_to_divide_by_can_be_compared(self):
        close = summary_of([0] * 100 + [5e-324] + [0.004] * 49)
        others = summary_of([0.004] * 45)
        pooled = summary_of([0] * 100 + [5e-324] + [0.004] * 94)
        for field in ("Median", "P95", "P99"):
            for time in (0, 5e-324, 0.004):
                evidence.is_pooled(pooled | {field: time}, [close, others])
        self.assertTrue(evidence.is_pooled(pooled, [close, others]))
        # With a total as far below its least as is accepted, which leaves the seven at 0.
        lowest = summary_of([0] * 7 + [0.004] * 8)
        lowest["Total"] *= 1 - evidence.ROUNDING
        lowest["Mean"] = lowest["Total"] / lowest["Count"]
        self.assertEqual(evidence.summary_problems(lowest, "Latency"), [])
        self.assertEqual(evidence.counts_around(lowest, 5e-324), (7, 7))

    def test_a_total_limits_how_many_times_are_shorter(self):
        # The total has no room for more long times than the eight, so 142 are under 6 ms.
        groups = [[0] * 74 + [0.004] * 68 + [0.010] * 8, [0.006] * 45]
        summaries = [summary_of(group) for group in groups]
        pooled = summary_of(groups[0] + groups[1])
        self.assertEqual(pooled["P95"], 0.006)
        self.assertTrue(evidence.is_pooled(pooled, summaries))
        self.assertFalse(evidence.is_pooled(pooled | {"P95": 0.010}, summaries))

    def test_a_subject_has_the_handlers_it_is_known_to_have(self):
        raw = session("Raw")
        self.assertEqual(self.judge(sessions() + [raw])[0], 0)
        raw["Subject"] = "Zap"
        self.refused(sessions() + [raw], "HandlerOrder is not that of Zap")
        for change in ({"Receive": times(1e-6)},
                       {"Packets": 1, "BufferBytes": 1, "MaxPacketBytes": 1}):
            report = session("Raw")
            report["Runs"][0]["Server"].update(change)
            self.refused(sessions() + [report], "Raw has no handler to count or time packets")
        zap = session("Zap")
        zap["Subject"] = "Raw"
        self.refused(sessions() + [zap], "HandlerOrder is not that of Raw")
        skipped = {"Workload": "Malformed/Random", "Skipped": "it has no decoder"}
        for subject, why in (("Raw", None), ("Zap", "Zap has a decoder and skipped Malformed")):
            report = session(subject, workload="Malformed/Random")
            report["Runs"] = [skipped]
            if why:
                self.refused(sessions() + [report], why)
            else:
                self.assertEqual(self.judge(sessions() + [report])[0], 0)

    def test_the_server_gets_no_more_than_was_sent(self):
        report = session("Frit", workload="Idle")
        change_message(report["Runs"][0], "Input", Delivered=1)
        self.refused(sessions() + [report], "the server got more Input than it was sent")

    def test_a_client_gets_no_more_than_it_was_sent(self):
        reports = sessions(2)
        for client, count in zip(reports[0]["Runs"][0]["ClientSides"], (30000, 0)):
            client["Delivered"]["Movement"] = count
        self.refused(reports, "a client got more Movement than the 15000 it was sent")

    def test_a_faulty_run_of_another_workload_counts(self):
        report = session("Frit", workload="Malformed/Random")
        report["Runs"][0]["Server"]["ScriptErrors"] = 1
        self.assertEqual(self.judge(sessions() + [report])[0], 0)
        report["Runs"][0]["ClientSides"][0]["MalformedSent"] = 0
        self.refused(sessions() + [report], "each client did not send 900 malformed buffers")
        report["Runs"] = [
            {"Workload": "Malformed/Random", "Skipped": "no decoder", "Problems": ["cut"]}
        ]
        self.refused(sessions() + [report], "was skipped and holds measurements")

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
        self.refused(reports, "it holds Mixed, which it was not asked for")
        reports[0]["Only"] = "Mixed,Idle"
        self.refused(reports, "it does not hold 3 repeats of Idle")
        del reports[0]["Only"]
        self.refused(reports, "it does not hold 3 repeats of SmallCommand/1")
        self.refused(sessions() + [session("Frit", 2, workload="mixed")], "no workload mixed")
        extra = session("Frit", 8, workload="Idle")
        extra["Runs"] = []
        self.refused(sessions() + [extra], "it holds no runs")
        skipping = session("Frit")
        skipping["Runs"] = [{"Workload": "Mixed", "Skipped": "oops"}]
        self.refused(sessions() + [skipping], "Mixed is not a workload that can be skipped")
        relabelled = session("Frit")
        relabelled["Only"] = "Idle"
        for run in relabelled["Runs"]:
            run["Workload"] = "Idle"
        self.refused(sessions() + [relabelled], "150 SmallCommand were offered in all, not 0")

    def test_a_session_of_every_workload(self):
        def every(subject):
            report = session(subject)
            del report["Only"]
            report["Runs"] = []
            for name in evidence.WORKLOADS:
                report["Runs"] += session(subject, workload=name)["Runs"]
            return report

        reports = [every(subject) for subject in ("Frit", "BlinkBlox") for _ in range(3)]
        self.assertEqual(self.judge(reports), (0, mock.ANY))
        for report in reports:
            kept = [run for run in report["Runs"] if run["Workload"] != "JoinLeave"]
            report["Runs"] = kept + [{"Workload": "JoinLeave", "Skipped": "needs two clients"}]
        self.assertEqual(self.judge(reports), (0, mock.ANY))
        reports[0]["Runs"][-1] = session("Frit", workload="JoinLeave")["Runs"][0]
        self.refused(reports, "it does not hold 3 repeats of JoinLeave")

    def test_clients_that_come_and_go_excuse_only_what_they_change(self):
        for change, why in (
            (lambda run: run.pop("Ticks"), "None ticks were measured, not 900"),
            (lambda run: run.update(Clients=0), "it ran without clients"),
            (lambda run: run["Server"].update(Send=times(0) | {"Count": 1}), "time every tick"),
            (lambda run: run["Churn"].pop("Left"), "Churn.Left is missing"),
            (lambda run: run["Churn"].update(Left=99), "is not who was there, joined and left"),
            (lambda run: run["Churn"].update(JoinsRefused=3), "more than were requested"),
            (lambda run: run["Churn"].update(LeavesRequested=99), "more than JoinsRequested"),
            (lambda run: run["Server"].update(MalformedSent=1), "malformed buffers were sent"),
            (lambda run: (run["ClientSides"].append(copy.deepcopy(run["ClientSides"][0])),
                          add_up(run)), "more clients reported than were there"),
            (lambda run: run["ClientSides"][0].update(Send=times(0) | {"Count": 1}),
             "a client timed other ticks than it ran"),
            (lambda run: run.pop("Churn"), "Churn.ClientsAtEnd is missing"),
        ):
            with self.subTest(why):
                report = session("Frit", 2, workload="JoinLeave")
                change(report["Runs"][0])
                self.refused(sessions() + [report], why)

    def test_what_is_wrong_with_any_report_counts(self):
        beside = session("Zap")
        beside["Runs"].pop()
        self.refused(sessions() + [beside], "it does not hold 3 repeats of Mixed")
        self.refused(sessions() + [dict(session("Zap"), Provenance=None)],
                     "a report does not record its build")
        idling = session("Frit", 4, workload="Idle")
        idling["Runs"][0]["Server"]["Packets"] = -1
        self.refused(sessions() + [idling], "Server.Packets is negative")

    def test_only_a_known_subject_is_judged_against_the_reference(self):
        self.refused(sessions()[3:], "BlinkBlox is not a subject to judge", "BlinkBlox")
        self.refused(sessions(subject="Raw"), "Raw is not a subject to judge", "Raw")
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
        idle_host = ('{"Idle": true, "Problems": [], "EditorCores": 0.4, "OtherCores": 0.08, '
                     '"Seconds": 10, '
                     '"TestProcesses": []}')
        for kept in ("null", "[]", "{", '{"Idle": 0, "Problems": ["busy"]}', '{"Problems": []}',
                     '{"Idle": true, "Problems": ["busy"]}', '{"Idle": true}',
                     idle_host.replace('"Idle": true', '"Idle": false, "Idle": true'),
                     idle_host.replace("[]}", '[{"Task": "StartServer"}]}'),
                     idle_host.replace("0.08", "10"),
                     idle_host.replace('"Seconds": 10', '"Seconds": 0')):
            with self.subTest(kept):
                paths = self.paths(sessions())
                pathlib.Path(paths[0]).with_suffix(".host.json").write_text(kept)
                status, text = self.judge_paths(paths)
                self.assertEqual(status, 2, text)
                self.assertIn("a host check could not be made", text)
        paths = self.paths(sessions())
        for path in paths:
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
        nan = {"m": None, "t": "numeric", "v": "nan"}
        base = sessions()

        churned = session("Frit", 2, workload="JoinLeave")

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
                if path[:2] in (("Runs", 0), ("Runs", 1)):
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
                    pathlib.Path(paths[0]).write_text(json.dumps(damaged))
                    status, text = self.judge_paths(paths)
                    self.assertEqual((status, "Verdict:" in text), (2, False), (path, junk, text))
                    tried += 1
        self.assertGreater(tried, 500)
        self.assertEqual(evidence.problems(churned), [])
        for path in members(churned):
            for junk in (None, "x", -1, True, [], {}, nan, 10**400):
                damaged = copy.deepcopy(churned)
                holder = damaged
                for key in path[:-1]:
                    holder = holder[key]
                holder[path[-1]] = junk
                # receive.py and package.py have to be able to mark whatever they are given.
                self.assertIsInstance(evidence.problems(damaged), list, (path, junk))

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
            "Server.MeasureSeconds is missing": lambda run: run.pop("Server"),
            "Server.Send.Max is missing": lambda run: run["Server"]["Send"].pop("Max"),
            "Server.Packets is nan": lambda run: run["Server"].update(Packets="nan"),
            "ran with 2 clients, not 1": lambda run: run.update(Clients=2),
            "Totals.Movement.Delivered is not that of its sides":
                lambda run: run["ClientSides"].clear(),
            "a side measured for less than the time its ticks take":
                lambda run: run["Server"].update(MeasureSeconds=0),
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
            self.refused(reports, "4.json: it does not hold 3 repeats of Mixed")
        reports = sessions()
        for report in reports:
            report["Runs"].pop()
        self.refused(reports, "0.json: it does not hold 3 repeats of Mixed")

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
        for name, rate in evidence.WORKLOADS["Mixed"].items():
            for sent in (0, rate * 15 - 1):
                reports = sessions()
                for report in reports:
                    for run in report["Runs"]:
                        change_message(run, name, Offered=sent, Delivered=sent)
                        # As many latencies as there are messages.
                        if name in run["Latency"]:
                            run["Latency"][name] = latency(sent)
                            run["LatencyAll"] = latency(
                                sum(each["Count"] for each in run["Latency"].values()))
                self.refused(reports, f"{sent} {name} were offered in all, not {rate * 15}")

    def test_the_numbers_are_the_harness_s(self):
        workloads = (SHARED / "Workloads.luau").read_text(encoding="utf-8")
        profiles = re.findall(r"(\w+) = \{ WarmupSeconds = \d+, MeasureSeconds = (\d+), "
                              r"DrainSeconds = \d+, Repeats = (\d+) \}", workloads)
        found = {name: (int(seconds), int(repeats)) for name, seconds, repeats in profiles}
        self.assertEqual(found, evidence.PROFILES)
        listed = workloads[workloads.index("local LIST"):workloads.index("local PROFILES")]
        mixed = workloads[workloads.index("local MIXED"):workloads.index("local LIST")]
        rates, bursts = {}, {}
        for entry in re.split(r"^\t\{", listed, flags=re.MULTILINE)[1:]:
            name = re.search(r'Name = "([^"]+)"', entry)[1]
            # What is sent in the warmup only is not counted.
            sent = re.sub(r"SeedStreams = \w+", "", entry)
            sent = mixed if "Streams = MIXED" in sent else sent
            rates[name] = {}
            for entities, times_a_second in re.findall(r"movement\((\d+), (\d+)\)", sent):
                rates[name]["Movement"] = int(entities) * int(times_a_second)
            for message, rate, burst in re.findall(
                r'Message = "(\w+)", PerSecond = (\d+)(?:, Burst = (\d+))?', sent
            ):
                if burst:
                    bursts[name] = {message: int(burst)}
                else:
                    rates[name][message] = int(rate)
        self.assertEqual(list(rates.items()), list(evidence.WORKLOADS.items()))
        self.assertEqual(bursts, evidence.BURSTS)
        messages = re.findall(r'\{ Name = "(\w+)", From = "(\w+)", Reliable = (\w+) \}',
                              (SHARED / "Messages.luau").read_text(encoding="utf-8"))
        self.assertEqual({name: (origin, reliable == "true")
                          for name, origin, reliable in messages}, summarize.BUDGET_MESSAGES)

    def test_the_fields_are_the_harness_s(self):
        runner = (SHARED.parent / "server/Runner.luau").read_text(encoding="utf-8")
        report = session("Frit")
        run = report["Runs"][0]

        def fields(start, end="\n\t}\n"):
            block = runner[runner.index(start):]
            return set(re.findall(r"^\t\t(\w+) = ", block[:block.index(end)], re.MULTILINE))

        self.assertEqual(set(run["Server"]), fields("local function summaryOf"))
        self.assertEqual(set(run) | {"Churn"}, fields("\treturn {\n\t\tWorkload = workload.Name"))
        main = (SHARED.parent / "server/Main.server.luau").read_text(encoding="utf-8")
        block = main[main.index("\t\tSubject = subject.Name"):]
        written = re.findall(r"^\t\t(\w+) = ", block[:block.index("\n\t}\n")], re.MULTILINE)
        self.assertEqual(set(report), set(written))

    def test_reports_that_cannot_be_used_have_no_verdict(self):
        incomplete = sessions()
        del incomplete[0]["Provenance"]["Build"]
        self.refused(incomplete, "Provenance.Build is missing")
        incomplete[0]["Provenance"] = None
        self.refused(incomplete, "a report does not record its build")
        profiles = sessions()
        profiles[0]["Profile"] = "Smoke"
        del profiles[0]["Runs"][1:]
        self.refused(profiles, "more than one profile")

    def test_a_subject_whose_handler_was_not_timed_is_not_judged(self):
        reports = sessions()
        for report in reports[:3]:
            for run in report["Runs"]:
                for measured in (run["Server"], *run["ClientSides"]):
                    measured["HandlerOrder"] = "Unknown"
        self.refused(reports, "HandlerOrder is not that of Frit")

    def test_tables_leave_out_what_the_verdict_does(self):
        reports = sessions()
        reports[0]["Runs"][0]["Clients"] = 2
        # After clients come and go, a repeat can start with fewer.
        churned = copy.deepcopy(session("Frit", 1, workload="JoinLeave"))
        churned["Runs"][1]["Clients"] = 7
        churned["Runs"][1]["Churn"]["ClientsAtEnd"] = 7
        churned["Runs"][2]["ClientSides"][0]["MeasureSeconds"] = 0
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            summarize.main(self.paths(reports + [churned]))
        self.assertIn("Mixed, Frit, 1 client, repeat 1: invalid measurements: ran with 2 clients",
                      output.getvalue())
        self.assertNotIn("JoinLeave, Frit, 1 client, repeat", output.getvalue())


if __name__ == "__main__":
    unittest.main()
