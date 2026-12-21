#!/usr/bin/env python3
"""Tests for idle.py. Run with `python3 bench/tools/test_idle.py`."""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import idle  # noqa: E402

SERVER = (
    r'"C:\Users\someone\AppData\Local\Roblox\Versions\version-1\RobloxStudioBeta.exe" '
    r"-creatorId 0 -task StartServer -localProjectFile "
    r"C:\Users\someone\Downloads\bench\frit-bench-v0.3.0.rbxl -placeId 0 -port 0"
)
EDITOR = (
    r'"C:\Users\someone\AppData\Local\Roblox\Versions\version-1\RobloxStudioBeta.exe" '
    r'"C:\Users\someone\Downloads\bench\frit-bench.rbxl"'
)


def process(id, cpu, name=idle.STUDIO, task=None, place=None, parent=None):
    return {
        "Id": id,
        "Name": name,
        "Cpu": cpu,
        "Parent": parent,
        "Created": "2026-12-21T05:00:00Z",
        "Task": task,
        "Place": place,
    }


def snapshot(seconds, *processes):
    return {"Seconds": seconds, "Processes": list(processes)}


class ReadCommand(unittest.TestCase):
    def test_keeps_the_task_and_the_place_without_its_folders(self):
        self.assertEqual(idle.read_command(SERVER), ("StartServer", "frit-bench-v0.3.0.rbxl"))

    def test_an_editor_has_no_task(self):
        self.assertEqual(idle.read_command(EDITOR), (None, None))
        self.assertEqual(idle.read_command(""), (None, None))


class Assess(unittest.TestCase):
    def test_an_editor_and_a_little_else_is_idle(self):
        result = idle.assess(
            snapshot(100, process(1, 10.0), process(2, 5.0, name="Code")),
            snapshot(110, process(1, 16.0), process(2, 6.0, name="Code")),
        )
        self.assertTrue(result["Idle"])
        self.assertEqual((result["EditorCores"], result["OtherCores"]), (0.6, 0.1))
        self.assertEqual(result["Problems"], [])

    def test_a_test_process_left_running_is_not_idle(self):
        server = process(7, 100.0, task="StartServer", place="bench.rbxl", parent=1)
        moved = dict(server, Cpu=104.0)
        result = idle.assess(
            snapshot(0, process(1, 0.0), server),
            snapshot(10, process(1, 5.0), moved),
        )
        self.assertFalse(result["Idle"])
        self.assertEqual(result["Problems"], ["1 Studio test processes are running"])
        self.assertEqual(result["OtherCores"], 0.4)
        self.assertEqual(
            result["TestProcesses"],
            [
                {
                    "Id": 7,
                    "Parent": 1,
                    "Created": "2026-12-21T05:00:00Z",
                    "Task": "StartServer",
                    "Place": "bench.rbxl",
                }
            ],
        )

    def test_a_busy_editor_or_a_busy_machine_is_not_idle(self):
        editor = idle.assess(snapshot(0, process(1, 0.0)), snapshot(10, process(1, 12.0)))
        self.assertEqual(editor["Problems"], ["Studio's editors use 1.20 cores"])
        other = idle.assess(
            snapshot(0, process(2, 0.0, name="game")),
            snapshot(10, process(2, 5.0, name="game")),
        )
        self.assertEqual(other["Problems"], ["other processes use 0.50 cores"])

    def test_processes_that_started_or_ended_in_between_are_not_counted(self):
        result = idle.assess(
            snapshot(0, process(1, 0.0), process(3, 50.0, name="powershell")),
            snapshot(10, process(1, 1.0), process(4, 80.0, name="powershell")),
        )
        self.assertEqual((result["EditorCores"], result["OtherCores"]), (0.1, 0.0))

    def test_a_reused_id_is_not_compared(self):
        result = idle.assess(
            snapshot(0, process(5, 0.0, name="old")),
            snapshot(10, process(5, 90.0, name="new")),
        )
        self.assertEqual(result["OtherCores"], 0.0)

    def test_refuses_snapshots_out_of_order(self):
        with self.assertRaises(idle.Unchecked):
            idle.assess(snapshot(10), snapshot(10))


class Check(unittest.TestCase):
    def run_check(self, snapshots, seconds, wait):
        taken = iter(snapshots)
        slept = []
        result = idle.check(seconds, wait, take=lambda: next(taken), sleep=slept.append)
        return result, slept

    def test_waits_for_test_processes_to_end(self):
        server = process(7, 0.0, task="StartServer")
        result, slept = self.run_check(
            [snapshot(0, server), snapshot(2), snapshot(4), snapshot(14)], seconds=10, wait=30
        )
        self.assertTrue(result["Idle"])
        self.assertEqual(slept, [idle.WAIT_STEP_SECONDS, 10])

    def test_stops_waiting_and_reports_them(self):
        server = process(7, 0.0, task="StartServer")
        snapshots = [snapshot(seconds, server) for seconds in range(0, 20, 2)]
        result, slept = self.run_check(snapshots, seconds=3, wait=4)
        self.assertFalse(result["Idle"])
        self.assertEqual(slept, [idle.WAIT_STEP_SECONDS, idle.WAIT_STEP_SECONDS, 3])


if __name__ == "__main__":
    unittest.main()
