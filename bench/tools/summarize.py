#!/usr/bin/env python3
"""Summarize benchmark reports as Markdown tables.

Usage: summarize.py REPORT.json [REPORT.json ...]
       summarize.py --budget SUBJECT REPORT.json [REPORT.json ...]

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

With --budget, it prints instead whether SUBJECT is inside the budgets in the results against
BlinkBlox on the mixed workload, for each client count: its median script time on the
server and on a client no more than 15% above BlinkBlox's, and its p99 latency no more than 20%
above. A difference counts only when the two sets of session medians do not overlap, and each
subject needs at least three sessions. The latency budget is judged on a live server, so in
Studio it is shown and not judged.

A verdict needs reports of one build, committed and with Frit's limits raised, from servers on
one engine version, all in Studio or all on live servers, and on one machine where they name
it. A report with a host check beside it (receive.py --check-host) also needs the check to
have found the machine idle. Otherwise, or when a budget is inconclusive, there is no verdict.
The exit status is 0 inside every budget judged, 1 over a budget, and 2 with no verdict.
"""

import collections
import json
import os
import statistics
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import idle  # noqa: E402

MICROSECONDS = 1e6
MILLISECONDS = 1e3
TICKS_PER_SECOND = 60
# Below this the server was not keeping up with the tick.
SLOW_TICKS_PER_SECOND = 0.95 * TICKS_PER_SECOND
UNRELIABLE_DELIVERY = 0.99
# A client that leaves takes its counters with it, so these workloads' totals do not close.
CHURN_WORKLOADS = {"JoinLeave"}
SUBJECT_ORDER = ["Raw", "Zap", "Blink", "BlinkBlox", "Frit", "FritBatched"]
BUDGET_REFERENCE = "BlinkBlox"
BUDGET_WORKLOAD = "Mixed"
BUDGET_SESSIONS = 3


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


def describe_build(path, report, host=None):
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
    if host is not None:
        parts.append("host idle after it" if host["Idle"] else "host not idle after it")
    return ", ".join(parts)


def engine_versions(report):
    origin = report.get("Provenance")
    if origin is None:
        return None
    return origin["ServerEngine"], tuple(sorted(set(origin["ClientEngines"])))


Reports = collections.namedtuple(
    "Reports",
    "workloads subjects sessions skipped load_times reliable excluded builds origins hosts",
)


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
    # The subject and the provenance of each report, None where the report has none, and the
    # same for the host checks beside them.
    origins = []
    hosts = []

    for path in paths:
        # A host check is read with its report, so a pattern that matches both can be given.
        if path.endswith(idle.HOST_SUFFIX):
            continue
        with open(path, encoding="utf-8") as file:
            report = json.load(file)
        if "Error" in report:
            print(f"{path} failed: {report['Error']}", file=sys.stderr)
            continue
        if "Runs" not in report:
            continue

        profiles.add(report["Profile"])
        host = idle.read_record(path)
        builds.append(describe_build(path, report, host))
        engines.add(engine_versions(report))
        origins.append((report["Subject"], report.get("Provenance")))
        hosts.append((report["Subject"], host))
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
    return Reports(
        workloads,
        subjects,
        sessions,
        skipped,
        load_times,
        reliable,
        excluded,
        builds,
        origins,
        hosts,
    )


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
    reports = load(paths)
    workloads, subjects, sessions = reports.workloads, reports.subjects, reports.sessions
    skipped, load_times, reliable = reports.skipped, reports.load_times, reports.reliable
    excluded, builds = reports.excluded, reports.builds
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


def script_time(run, side):
    """Send and receive time together, µs per tick, on the server or averaged over the clients."""
    if side == "Server":
        server = run["Server"]
        return (server["Send"]["Mean"] + server["Receive"]["Mean"]) * MICROSECONDS
    send, receive = client_time(run, "Send"), client_time(run, "Receive")
    return None if send is None or receive is None else send + receive


# What the budgets bound: a name, how to read it from a run, how far above BlinkBlox it may be,
# and whether it is judged only on a live server.
BUDGETS = [
    ("Server script time, µs per tick", lambda run: script_time(run, "Server"), 0.15, False),
    ("Client script time, µs per tick", lambda run: script_time(run, "Client"), 0.15, False),
    ("Latency over all reliable messages, p99 ms", lambda run: latency(run, "P99"), 0.20, True),
]


def session_medians(group, extract):
    medians = []
    for session in group:
        values = [value for value in map(extract, session) if value is not None]
        if values:
            medians.append(statistics.median(values))
    return medians


def budget_verdict(subject_medians, reference_medians, allowance):
    """Inside, over or inconclusive, by the rule in the results, with the ratio of the medians."""
    if min(len(subject_medians), len(reference_medians)) < BUDGET_SESSIONS:
        return "inconclusive: fewer than three sessions", None
    ratio = statistics.median(subject_medians) / statistics.median(reference_medians)
    if ratio <= 1 + allowance:
        return "inside", ratio
    if min(subject_medians) > max(reference_medians):
        return "over", ratio
    return "inconclusive: the sessions overlap", ratio


def unauthoritative(origins, hosts=()):
    """Why these reports cannot give a release verdict. Empty when they can. `hosts` holds the
    host checks beside the reports, None where a report has none."""
    reasons = []
    checked = [host for host in hosts if host is not None]
    if any(host["Idle"] is False for host in checked):
        reasons.append("a host check found the machine busy or a test process still running")
    if any(host["Idle"] is None for host in checked):
        reasons.append("a host check could not be made")
    if any(origin is None for origin in origins):
        return ["a report does not record its build"]
    builds = {json.dumps(origin["Build"], sort_keys=True) for origin in origins}
    engines = {
        version
        for origin in origins
        for version in (origin["ServerEngine"], *origin["ClientEngines"])
    }
    machines = {origin.get("Machine") for origin in origins} - {None}
    if len(builds) > 1:
        reasons.append("the reports come from more than one build")
    if any(origin["Build"]["Changed"] for origin in origins):
        reasons.append("a build had uncommitted changes")
    if any(origin["Build"]["Limits"] != "raised" for origin in origins):
        reasons.append("Frit's limits were not raised, so the work is not the same")
    if "unknown" in engines:
        reasons.append("an engine version is unknown")
    if len({origin["ServerEngine"] for origin in origins}) > 1:
        reasons.append("the servers ran more than one engine version")
    if len({origin["Studio"] for origin in origins}) > 1:
        reasons.append("some sessions ran in Studio and some on a live server")
    if len(machines) > 1:
        reasons.append("the sessions ran on more than one machine")
    return reasons


def check_budget(subject, paths):
    """Prints the verdict on each budget. Returns 0 when every budget that applies was judged
    and is met, 1 when one is exceeded, and 2 when there is no verdict to give."""
    reports = load(paths)
    unequal = unequal_work(reports.workloads, reports.subjects, reports.sessions, reports.reliable)
    groups = collections.defaultdict(dict)
    for (workload, name), group in reports.sessions.items():
        if workload == BUDGET_WORKLOAD:
            tool, clients = name.split(", ")
            groups[clients][tool] = (name, group)

    origins = [
        origin for name, origin in reports.origins if name in (subject, BUDGET_REFERENCE)
    ]
    studio = any(origin is None or origin["Studio"] for origin in origins)
    over = False
    undecided = False
    checked = 0
    for clients, tools in sorted(groups.items(), key=lambda item: int(item[0].split()[0])):
        if subject not in tools or BUDGET_REFERENCE not in tools:
            continue
        checked += 1
        print(f"### {subject} against {BUDGET_REFERENCE}, {BUDGET_WORKLOAD}, {clients}\n")
        problems = []
        for tool in (subject, BUDGET_REFERENCE):
            name, group = tools[tool]
            if (BUDGET_WORKLOAD, name) in unequal:
                problems.append(f"{tool} did not do the same work")
            if any(receive_problem(run) for run in all_runs(group)):
                problems.append(f"{tool} has invalid receive times")
        if problems:
            print("Not compared: " + "; ".join(problems) + ".\n")
            undecided = True
            continue

        for title, extract, allowance, live_only in BUDGETS:
            mine = session_medians(tools[subject][1], extract)
            theirs = session_medians(tools[BUDGET_REFERENCE][1], extract)
            if not mine or not theirs:
                print(f"- {title}: not measured")
                undecided = True
                continue
            verdict, ratio = budget_verdict(mine, theirs, allowance)
            if live_only and studio:
                verdict = "not judged, since not every session ran on a live server"
            elif verdict == "over":
                over = True
            elif verdict != "inside":
                undecided = True
            difference = "" if ratio is None else f", {(ratio - 1) * 100:+.0f}%"
            print(
                f"- {title}: {spread(mine)} against {spread(theirs)}{difference}, "
                f"allowed +{allowance * 100:.0f}%: {verdict}"
            )
        print()

    if not checked:
        print(
            f"No {BUDGET_WORKLOAD} sessions of both {subject} and {BUDGET_REFERENCE} were given",
            file=sys.stderr,
        )
        return 2

    hosts = [host for name, host in reports.hosts if name in (subject, BUDGET_REFERENCE)]
    reasons = unauthoritative(origins, hosts)
    if reasons:
        print("No release verdict: " + "; ".join(reasons) + ".")
        return 2
    if over:
        print("Verdict: over budget.")
        return 1
    if undecided:
        print("No release verdict: a budget is inconclusive.")
        return 2
    print("Verdict: inside every budget judged here.")
    return 0


if __name__ == "__main__":
    if len(sys.argv) >= 4 and sys.argv[1] == "--budget":
        sys.exit(check_budget(sys.argv[2], sys.argv[3:]))
    if len(sys.argv) < 2 or sys.argv[1].startswith("--"):
        sys.exit(__doc__)
    main(sys.argv[1:])
