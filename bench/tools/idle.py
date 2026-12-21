#!/usr/bin/env python3
"""Check that the machine is idle enough for a benchmark session.

Usage: idle.py [--seconds N] [--wait N] [--json]

Studio runs each multiplayer test in processes of its own, a server and one per client, and
does not always end them: one that is left behind keeps using part of a core with no sign of it
in Studio, and slows every later session. This lists the test processes that are running and
measures how busy the machine is over N seconds, 10 by default. With --wait it first waits up
to N seconds for test processes to end, as they do a few seconds after a session finishes.

Exits with 0 when no test process is running, Studio's editors use less than one core between
them and everything else less than half of one; 1 when one of those is not so; and 2 when it
cannot check. It never ends a process: that is for whoever runs the benchmark to decide.

It checks Roblox Studio on Windows. It has been run from WSL; run on Windows itself, it calls
PowerShell the same way, which is untested.
"""

import json
import os
import platform
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import evidence  # noqa: E402

STUDIO = "RobloxStudioBeta"
EDITOR_CORES = 1.0
OTHER_CORES = 0.5
DEFAULT_SECONDS = 10
WAIT_STEP_SECONDS = 2
# Where receive.py leaves the check made after a session, beside its report.
HOST_SUFFIX = ".host.json"

# One snapshot of every process: its processor time so far and, for Studio, what it was
# started to do. The command line holds local paths, so only the test task and the place's
# name are kept from it.
SNAPSHOT = r"""
$studio = @{}
Get-CimInstance Win32_Process -Filter "Name='RobloxStudioBeta.exe'" | ForEach-Object {
  $studio[[int]$_.ProcessId] = $_
}
$processes = Get-Process | ForEach-Object {
  $s = $studio[$_.Id]
  [pscustomobject]@{
    Id = $_.Id
    Name = $_.Name
    Cpu = $_.CPU
    Parent = if ($s) { [int]$s.ParentProcessId } else { $null }
    Created = if ($s) { $s.CreationDate.ToUniversalTime().ToString('o') } else { $null }
    Command = if ($s) { $s.CommandLine } else { $null }
  }
}
@{ Seconds = [DateTime]::UtcNow.Ticks / 1e7; Processes = @($processes) } |
  ConvertTo-Json -Depth 3 -Compress
"""


class Unchecked(Exception):
    pass


def powershell():
    if sys.platform == "win32":
        return "powershell"
    if sys.platform.startswith("linux") and "microsoft" in platform.uname().release.lower():
        return "powershell.exe"
    raise Unchecked("this checks Roblox Studio on Windows, from WSL or Windows itself")


def snapshot():
    """Every process now, as {"Seconds": clock, "Processes": [...]}, with each test process's
    task and place read from its command line and the command line dropped."""
    try:
        done = subprocess.run(
            [powershell(), "-NoProfile", "-NonInteractive", "-Command", SNAPSHOT],
            capture_output=True,
            text=True,
            timeout=60,
        )
    except (OSError, subprocess.TimeoutExpired) as problem:
        raise Unchecked(f"PowerShell did not run: {problem}") from None
    if done.returncode != 0:
        raise Unchecked(f"PowerShell failed: {done.stderr.strip()}")
    taken = json.loads(done.stdout)
    for process in taken["Processes"]:
        process["Task"], process["Place"] = read_command(process.pop("Command", None) or "")
    return taken


def read_command(command):
    """The test task a Studio process was started for and the name of its place, without the
    folders the place is in."""
    task = re.search(r"-task (\w+)", command)
    place = re.search(r"-localProjectFile (?:.*?[\\/])?([^\\/]+?\.rbxlx?)(?= |$)", command)
    return (task.group(1) if task else None, place.group(1) if place else None)


def test_processes(taken):
    return [
        process
        for process in taken["Processes"]
        if process["Name"] == STUDIO and (process["Task"] or "").startswith("Start")
    ]


def assess(first, second):
    """What the machine did between two snapshots."""
    seconds = second["Seconds"] - first["Seconds"]
    if seconds <= 0:
        raise Unchecked("the snapshots are out of order")
    before = {process["Id"]: process for process in first["Processes"]}
    editor = 0.0
    other = 0.0
    busiest = []
    for process in second["Processes"]:
        earlier = before.get(process["Id"])
        # A process that started or ended in between, such as PowerShell itself, has no
        # processor time to compare.
        if earlier is None or earlier["Name"] != process["Name"]:
            continue
        if process["Cpu"] is None or earlier["Cpu"] is None:
            continue
        cores = max(0.0, (process["Cpu"] - earlier["Cpu"]) / seconds)
        if process["Name"] == STUDIO and not process["Task"]:
            editor += cores
        else:
            other += cores
        busiest.append((cores, process["Name"]))
    busiest.sort(reverse=True)
    left = [
        {key: process[key] for key in ("Id", "Parent", "Created", "Task", "Place")}
        for process in test_processes(second)
    ]
    problems = []
    if left:
        problems.append(f"{len(left)} Studio test processes are running")
    if editor >= EDITOR_CORES:
        problems.append(f"Studio's editors use {editor:.2f} cores")
    if other >= OTHER_CORES:
        problems.append(f"other processes use {other:.2f} cores")
    return {
        "Idle": not problems,
        "Problems": problems,
        "Seconds": round(seconds, 1),
        "EditorCores": round(editor, 2),
        "OtherCores": round(other, 2),
        "TestProcesses": left,
        "Busiest": [{"Name": name, "Cores": round(cores, 2)} for cores, name in busiest[:5]],
    }


def check(seconds=DEFAULT_SECONDS, wait=0, take=snapshot, sleep=time.sleep):
    """Waits up to `wait` seconds for test processes to end, then measures for `seconds`."""
    waited = 0
    while waited < wait and test_processes(take()):
        sleep(WAIT_STEP_SECONDS)
        waited += WAIT_STEP_SECONDS
    first = take()
    sleep(seconds)
    return assess(first, take())


def record(result):
    """The part of a check kept beside a report, which may be published: no process names,
    ids or paths."""
    return {
        "Idle": result["Idle"],
        "Problems": result["Problems"],
        "Seconds": result["Seconds"],
        "EditorCores": result["EditorCores"],
        "OtherCores": result["OtherCores"],
        "TestProcesses": [
            {key: process[key] for key in ("Task", "Place", "Created")}
            for process in result["TestProcesses"]
        ],
    }


def unchecked_record():
    """What is kept when the check could not be made. Why goes to the console only, since
    PowerShell's errors can name local paths."""
    return {"Idle": None, "Problems": ["the host could not be checked"]}


def pending_record():
    """What is kept until the check has been made."""
    return {"Idle": None, "Problems": ["the check of the host did not finish"]}


def host_path(report_path):
    return os.path.splitext(report_path)[0] + HOST_SUFFIX


def is_below(cores, limit):
    # The load is kept rounded, so one just below the limit can be written as the limit.
    return evidence.number_problem(cores) is None and cores <= limit


def parse_record(data):
    """Reads what was kept of a check. Raises ValueError when it is not one."""
    kept = evidence.read(data)
    if not isinstance(kept, dict) or not isinstance(kept.get("Idle", 0), (bool, type(None))):
        raise ValueError("it does not say whether the host was idle")
    problems = kept.get("Problems")
    if not isinstance(problems, list) or not all(isinstance(line, str) for line in problems):
        raise ValueError("it does not list the problems")
    if kept["Idle"] is not (not problems) and kept["Idle"] is not None:
        raise ValueError("its problems are not those of what it says of the host")
    if kept["Idle"] and not (
        kept.get("TestProcesses") == []
        and evidence.number_problem(kept.get("Seconds")) is None
        and kept["Seconds"] > 0
        and is_below(kept.get("EditorCores"), EDITOR_CORES)
        and is_below(kept.get("OtherCores"), OTHER_CORES)
    ):
        raise ValueError("what it measured is not that of an idle host")
    return kept


def read_record(report_path):
    """The check kept beside a report, or None when there is none. One that cannot be read counts
    as one that could not be made."""
    try:
        with open(host_path(report_path), "rb") as file:
            return parse_record(file.read())
    except FileNotFoundError:
        return None
    except (OSError, ValueError, RecursionError):
        return unchecked_record()


def describe(result):
    lines = [
        f"{'idle' if result['Idle'] else 'not idle'} over {result['Seconds']} s: "
        f"Studio's editors {result['EditorCores']} cores, everything else "
        f"{result['OtherCores']}"
    ]
    lines += [f"  {problem}" for problem in result["Problems"]]
    for process in result["TestProcesses"]:
        lines.append(
            f"  test process {process['Id']}, {process['Task']} of {process['Place']}, "
            f"started {process['Created']} by {process['Parent']}"
        )
    lines += [f"  {entry['Name']}: {entry['Cores']} cores" for entry in result["Busiest"]]
    return "\n".join(lines)


def main(arguments):
    options = {"--seconds": DEFAULT_SECONDS, "--wait": 0}
    as_json = False
    while arguments:
        option = arguments.pop(0)
        if option == "--json":
            as_json = True
        elif option in options and arguments and arguments[0].isdigit():
            options[option] = int(arguments.pop(0))
        else:
            print(__doc__, file=sys.stderr)
            sys.exit(2)
    try:
        result = check(options["--seconds"], options["--wait"])
    except Unchecked as problem:
        print(f"idle.py: {problem}", file=sys.stderr)
        sys.exit(2)
    print(json.dumps(result, indent=2) if as_json else describe(result))
    sys.exit(0 if result["Idle"] else 1)


if __name__ == "__main__":
    main(sys.argv[1:])
