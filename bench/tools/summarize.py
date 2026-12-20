#!/usr/bin/env python3
"""Summarize benchmark reports as Markdown tables.

Usage: summarize.py REPORT.json [REPORT.json ...]

Each report is the JSON one session of the harness produces, for one subject and one client
count. All of them must use the same profile.

The output has one table per metric, with a row per workload and a column per subject. Where a
subject has one session for a workload, a cell is the median of its repeats, followed by the
lowest and highest repeat. Where it has several, a cell is the median of the session medians,
followed by the lowest and highest session median and the number of sessions.

Runs are checked before they are used:

- A run the harness reported a problem with is left out.
- A subject is compared in a workload only if it was offered the same messages as the others
  and delivered them: every reliable message, and at least 99% of the unreliable ones, with
  the same checksum over what arrived. Otherwise its cells read "unequal".
- Receive times read "invalid" where the timed handler did not bracket the subject's own.

What was left out, and why, is listed after the tables, followed by the build and the engine
each session ran. Reports from different engine versions are not comparable, and a warning says
so.
"""

import collections
import json
import statistics
import sys

MICROSECONDS = 1e6
MILLISECONDS = 1e3
TICKS_PER_SECOND = 60
# Below this the server was not keeping up with the tick.
SLOW_TICKS_PER_SECOND = 0.95 * TICKS_PER_SECOND
UNRELIABLE_DELIVERY = 0.99
# A client that leaves takes its counters with it, so these workloads' totals do not close.
CHURN_WORKLOADS = {"JoinLeave"}
SUBJECT_ORDER = ["Raw", "Zap", "Blink", "BlinkBlox", "Frit", "FritBatched"]


def spread(values, digits=1, note=""):
    if not values:
        return "-"
    middle = statistics.median(values)
    if min(values) == max(values) and not note:
        return f"{middle:.{digits}f}"
    return f"{middle:.{digits}f} ({min(values):.{digits}f} to {max(values):.{digits}f}{note})"


def sides(run):
    return [run["Server"], *run["ClientSides"]]


def all_runs(sessions):
    return [run for session in sessions for run in session]


def receive_problem(run):
    """Why the receive time of a run cannot be trusted, or None."""
    if any(side["ListenersOutside"] for side in sides(run)):
        return "listeners ran outside the timed handler"
    if any(side["Unmatched"] for side in sides(run)):
        return "timing edges did not pair up"
    return None


def ticks_per_second(side):
    seconds = side["MeasureSeconds"]
    return side["Send"]["Count"] / seconds if seconds else None


def client_time(run, key):
    """Mean time per tick over every tick the clients recorded."""
    ticks = sum(client[key]["Count"] for client in run["ClientSides"])
    if not ticks:
        return None
    return sum(client[key]["Total"] for client in run["ClientSides"]) / ticks * MICROSECONDS


def per_second(run, amount):
    seconds = run["Server"]["MeasureSeconds"]
    return amount / seconds if seconds else None


def client_packets_per_second(run):
    clients = run["ClientSides"]
    if not clients:
        return None
    return per_second(run, sum(client["Packets"] for client in clients) / len(clients))


def latency(run, field):
    summary = run["LatencyAll"]
    return summary[field] * MILLISECONDS if summary["Count"] else None


def delivery(sessions, _):
    """Delivered and offered message counts over every repeat, as one cell."""
    runs = all_runs(sessions)
    if any(run["Workload"] in CHURN_WORKLOADS for run in runs):
        return "not counted"
    offered = sum(total["Offered"] for run in runs for total in run["Totals"].values())
    delivered = sum(total["Delivered"] for run in runs for total in run["Totals"].values())
    buffers = sum(client["MalformedSent"] for run in runs for client in run["ClientSides"])
    if buffers:
        return f"{delivered} from {buffers} malformed buffers"
    if offered == 0 and delivered == 0:
        return "-"
    if offered == delivered:
        return f"all {offered}"
    return f"{delivered} of {offered}"


def metric(extract, digits=1, bracketed=False):
    """A cell function: the spread of one number per run, or a dash when it is unavailable."""

    def cell(sessions, has_brackets):
        if bracketed and not has_brackets:
            return "n/a"
        if bracketed and any(receive_problem(run) for run in all_runs(sessions)):
            return "invalid"
        per_session = [
            [value for value in map(extract, session) if value is not None] for session in sessions
        ]
        per_session = [values for values in per_session if values]
        if len(per_session) <= 1:
            return spread(per_session[0] if per_session else [], digits)
        medians = [statistics.median(values) for values in per_session]
        return spread(medians, digits, f", {len(medians)} sessions")

    return cell


UNCOMPARED = [
    ("Messages delivered", delivery),
    ("Server ticks per second", metric(lambda run: ticks_per_second(run["Server"]))),
]

# The metrics a subject is only shown in when it did the same work as the others.
COMPARED = [
    (
        "Server send time, µs per tick",
        metric(lambda run: run["Server"]["Send"]["Mean"] * MICROSECONDS),
    ),
    (
        "Server send time, p99 µs per tick",
        metric(lambda run: run["Server"]["Send"]["P99"] * MICROSECONDS),
    ),
    (
        "Server receive time, µs per tick",
        metric(lambda run: run["Server"]["Receive"]["Mean"] * MICROSECONDS, bracketed=True),
    ),
    (
        "Server receive time, p99 µs per tick",
        metric(lambda run: run["Server"]["Receive"]["P99"] * MICROSECONDS, bracketed=True),
    ),
    ("Client send time, µs per tick", metric(lambda run: client_time(run, "Send"))),
    (
        "Client receive time, µs per tick",
        metric(lambda run: client_time(run, "Receive"), bracketed=True),
    ),
    (
        "Buffer bytes per second",
        metric(
            lambda run: per_second(run, sum(side["BufferBytes"] for side in sides(run))),
            digits=0,
            bracketed=True,
        ),
    ),
    (
        "Packets per second to the server",
        metric(lambda run: per_second(run, run["Server"]["Packets"]), digits=0, bracketed=True),
    ),
    (
        "Packets per second to each client",
        metric(client_packets_per_second, digits=0, bracketed=True),
    ),
    (
        "Largest packet, bytes",
        metric(
            lambda run: max(side["MaxPacketBytes"] for side in sides(run)),
            digits=0,
            bracketed=True,
        ),
    ),
    (
        "Server outbound, KB per second as the engine reports it",
        metric(lambda run: run["Server"]["SendKbps"]),
    ),
    (
        "Server inbound, KB per second as the engine reports it",
        metric(lambda run: run["Server"]["ReceiveKbps"]),
    ),
    ("Latency over all reliable messages, median ms", metric(lambda run: latency(run, "Median"))),
    ("Latency over all reliable messages, p99 ms", metric(lambda run: latency(run, "P99"))),
    (
        "Server memory growth over the measured ticks, KB",
        metric(lambda run: run["Server"]["MemoryEndKb"] - run["Server"]["MemoryStartKb"], 0),
    ),
    ("Script errors on the server", metric(lambda run: run["Server"]["ScriptErrors"], 0)),
]


def describe_build(path, report):
    """One line on what a report measured and where."""
    count = report["Clients"]
    head = f"{path}: {report['Subject']}, {count} {'client' if count == 1 else 'clients'}"
    origin = report.get("Provenance")
    if origin is None:
        return f"{head}, build not recorded"
    build = origin["Build"]
    commit = build["Commit"][:7] + (" with uncommitted changes" if build["Changed"] else "")
    engines = sorted({origin["ServerEngine"], *origin["ClientEngines"]})
    parts = [head, f"commit {commit}"]
    tool = "Frit" if report["Subject"].startswith("Frit") else report["Subject"]
    if tool == "Frit":
        parts.append(f"Frit {build['Frit']} with {build['Limits']} limits")
    elif tool in build:
        parts.append(f"{tool} {build[tool]}")
    parts.append(f"engine {' and '.join(engines)}")
    parts.append("in Studio" if origin["Studio"] else "on a live server")
    if origin.get("Machine"):
        parts.append(f"on {origin['Machine']}")
    return ", ".join(parts)


def engine_versions(report):
    origin = report.get("Provenance")
    if origin is None:
        return None
    return origin["ServerEngine"], tuple(sorted(set(origin["ClientEngines"])))


def load(paths):
    """Reads the reports into sessions keyed by (workload, subject).

    Returns the workload order, the subject order, the sessions, the skips, the load times per
    subject, which messages are reliable, the runs that were left out and a line on the build of
    each report.
    """
    workloads, subjects = [], []
    sessions, skipped, excluded = {}, {}, []
    load_times = collections.defaultdict(lambda: {"Server": [], "Client": []})
    reliable = {}
    profiles = set()
    builds = []
    engines = set()

    for path in paths:
        with open(path, encoding="utf-8") as file:
            report = json.load(file)
        if "Error" in report:
            print(f"{path} failed: {report['Error']}", file=sys.stderr)
            continue
        if "Runs" not in report:
            continue

        profiles.add(report["Profile"])
        builds.append(describe_build(path, report))
        engines.add(engine_versions(report))
        for name, message in report["Messages"].items():
            reliable[name] = message["Reliable"]

        count = report["Clients"]
        subject = f"{report['Subject']}, {count} {'client' if count == 1 else 'clients'}"
        if subject not in subjects:
            subjects.append(subject)
        load_times[subject]["Server"].append(report["ServerLoadSeconds"])
        load_times[subject]["Client"].extend(report["ClientLoadSeconds"])

        by_workload = {}
        for run in report["Runs"]:
            name = run["Workload"]
            if name not in workloads:
                workloads.append(name)
            if "Skipped" in run:
                skipped[name, subject] = run["Skipped"]
            elif run["Problems"]:
                for problem in run["Problems"]:
                    excluded.append(f"{name}, {subject}, repeat {run['Repeat']}: {problem}")
            else:
                by_workload.setdefault(name, []).append(run)
        for name, runs in by_workload.items():
            sessions.setdefault((name, subject), []).append(runs)

    if len(profiles) > 1:
        sys.exit(f"The reports use more than one profile: {', '.join(sorted(profiles))}")
    if len(engines - {None}) > 1:
        print("Warning: the reports come from more than one engine version", file=sys.stderr)

    def rank(subject):
        name, clients = subject.split(", ")
        position = SUBJECT_ORDER.index(name) if name in SUBJECT_ORDER else len(SUBJECT_ORDER)
        return int(clients.split()[0]), position

    subjects.sort(key=rank)
    return workloads, subjects, sessions, skipped, load_times, reliable, excluded, builds


def most_common(values):
    return collections.Counter(values).most_common(1)[0][0]


def unequal_work(workloads, subjects, sessions, reliable):
    """Why each (workload, subject) cannot be compared with the others, where it cannot."""
    reasons = {}
    for workload in workloads:
        if workload in CHURN_WORKLOADS:
            continue
        by_clients = collections.defaultdict(list)
        for subject in subjects:
            if (workload, subject) in sessions:
                by_clients[subject.split(", ")[1]].append(subject)

        for group in by_clients.values():
            runs = [
                (subject, run) for subject in group for run in all_runs(sessions[workload, subject])
            ]
            for name in sorted(reliable):
                offered = most_common(run["Totals"][name]["Offered"] for _, run in runs)
                complete = [
                    run["Totals"][name]["Digest"]
                    for _, run in runs
                    if run["Totals"][name]["Delivered"] == offered
                ]
                digest = most_common(complete) if complete else None

                for subject, run in runs:
                    total = run["Totals"][name]
                    least = offered if reliable[name] else UNRELIABLE_DELIVERY * offered
                    if total["Offered"] != offered:
                        reason = f"offered {total['Offered']} {name}, the others {offered}"
                    elif offered == 0:
                        # Nothing was sent. What a decoder made of malformed input is a
                        # result, not unequal work.
                        continue
                    elif total["Delivered"] < least or total["Delivered"] > offered:
                        reason = f"delivered {total['Delivered']} of {offered} {name}"
                    elif total["Delivered"] == offered and total["Digest"] != digest:
                        reason = f"{name} arrived with different values"
                    else:
                        continue
                    reasons.setdefault((workload, subject), set()).add(reason)
    return reasons


def print_table(title, workloads, subjects, cell_for):
    print(f"### {title}\n")
    print("| Workload | " + " | ".join(subjects) + " |")
    print("| --- |" + " --- |" * len(subjects))
    for name in workloads:
        print(f"| {name} | " + " | ".join(cell_for(name, subject) for subject in subjects) + " |")
    print()


def print_load_times(subjects, load_times):
    print("### Time to load the subject, ms\n")
    print("| Side | " + " | ".join(subjects) + " |")
    print("| --- |" + " --- |" * len(subjects))
    for side in ("Server", "Client"):
        cells = []
        for subject in subjects:
            values = [seconds * MILLISECONDS for seconds in load_times[subject][side]]
            cells.append(f"{min(values):.2f} to {max(values):.2f}" if values else "-")
        print(f"| {side} | " + " | ".join(cells) + " |")
    print()


def print_churn(subjects, sessions):
    rows = []
    for (workload, subject), group in sessions.items():
        runs = [run for run in all_runs(group) if run.get("Churn")]
        if not runs:
            continue
        churn = [run["Churn"] for run in runs]
        left = f"{sum(c['Left'] for c in churn)} of {sum(c['LeavesRequested'] for c in churn)}"
        joined = f"{sum(c['Joined'] for c in churn)} of {sum(c['JoinsRequested'] for c in churn)}"
        at_start = ", ".join(str(run["Clients"]) for run in runs)
        at_end = ", ".join(str(c["ClientsAtEnd"]) for c in churn)
        rows.append(
            (
                subjects.index(subject),
                f"| {workload} | {subject} | {left} | {joined} | {at_start} | {at_end} |",
            )
        )
    if not rows:
        return
    print("### Clients replaced\n")
    print(
        "| Workload | Subject | Left, of asked | Joined, of requested "
        "| Clients at the start of each repeat | At the end |"
    )
    print("| --- | --- | --- | --- | --- | --- |")
    for _, row in sorted(rows):
        print(row)
    print()


def print_list(heading, lines):
    if lines:
        print(f"### {heading}\n")
        for line in lines:
            print(f"- {line}")
        print()


def main(paths):
    workloads, subjects, sessions, skipped, load_times, reliable, excluded, builds = load(paths)
    unequal = unequal_work(workloads, subjects, sessions, reliable)

    def cell_for(cell, compared):
        def render(name, subject):
            group = sessions.get((name, subject))
            if group is None:
                return "skipped" if (name, subject) in skipped else "-"
            if compared and (name, subject) in unequal:
                return "unequal"
            # Raw remotes have no handler of their own to time.
            has_brackets = any(
                side["HandlerOrder"] != "Unknown" for run in all_runs(group) for side in sides(run)
            )
            return cell(group, has_brackets)

        return render

    for title, cell in UNCOMPARED:
        print_table(title, workloads, subjects, cell_for(cell, False))
    for title, cell in COMPARED:
        print_table(title, workloads, subjects, cell_for(cell, True))
    print_load_times(subjects, load_times)
    print_churn(subjects, sessions)

    invalid = sorted(
        {
            f"{name}, {subject}: {problem}"
            for (name, subject), group in sessions.items()
            for run in all_runs(group)
            if (problem := receive_problem(run))
        }
    )
    slow = sorted(
        f"{name}, {subject}, repeat {run['Repeat']}: {rate:.1f} server ticks per second"
        for (name, subject), group in sessions.items()
        for run in all_runs(group)
        if (rate := ticks_per_second(run["Server"])) is not None and rate < SLOW_TICKS_PER_SECOND
    )
    print_list(
        "Unequal work",
        sorted(
            f"{name}, {subject}: {reason}"
            for (name, subject), reasons in unequal.items()
            for reason in reasons
        ),
    )
    print_list("Invalid receive times", invalid)
    print_list("Left out", sorted(excluded))
    print_list("Server below 57 ticks per second", slow)
    print_list(
        "Skipped",
        sorted(f"{name}, {subject}: {why}" for (name, subject), why in skipped.items()),
    )
    print_list("Sessions", builds)


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    main(sys.argv[1:])
