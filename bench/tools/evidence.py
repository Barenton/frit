"""What a benchmark report has to hold for its measurements to be evaluated.

The harness writes every report the same way, so one that says something it cannot have written
is of a session that went wrong, or was changed or damaged afterwards. Nothing here changes a
report or raises on one: `problems` says what is wrong with it, as lines of text. receive.py
marks a report by it when it arrives, summarize.py leaves out what it names and package.py
records it.
"""

import json
import math
import re

# The ticks a second and, for each profile, the seconds that are measured and the repeats, as in
# src/shared/Workloads.luau.
TICKS_PER_SECOND = 60
PROFILES = {"Smoke": (3, 1), "Short": (15, 3), "Baseline": (60, 5)}
# A client that leaves takes its counters with it, so these workloads' totals do not close, and
# one that joins at the end has measured nothing yet.
CHURN_WORKLOADS = {"JoinLeave"}
# From each client, as in src/shared/Workloads.luau.
MALFORMED_PER_SECOND = 60
MALFORMED_WORKLOADS = {"Malformed/Random", "Malformed/Truncated"}
_MIXED = {
    "SmallCommand": 10, "Movement": 50 * 20, "Input": 60, "Inventory": 1, "ChatToServer": 1,
    "ChatToClient": 1,
}
# Every workload a session runs unless it is asked for some of them, in order, and how many of
# each message a second go to or from each client, as in src/shared/Workloads.luau.
WORKLOADS = {
    "SmallCommand/1": {"SmallCommand": 1},
    "SmallCommand/10": {"SmallCommand": 10},
    "SmallCommand/60": {"SmallCommand": 60},
    "Movement/50x20": {"Movement": 50 * 20},
    "Movement/50x60": {"Movement": 50 * 60},
    "Movement/200x20": {"Movement": 200 * 20},
    "Movement/200x60": {"Movement": 200 * 60},
    "Input/60": {"Input": 60},
    "Inventory/16": {"Inventory": 1},
    "Inventory/128": {"Inventory": 1},
    "Chat/1": {"ChatToServer": 1, "ChatToClient": 1},
    "Mixed": _MIXED,
    "Burst/500": {},
    "Idle": {},
    "Malformed/Random": {},
    "Malformed/Truncated": {},
    "JoinLeave": _MIXED,
}
# Sent once in a run instead, by each client.
BURSTS = {"Burst/500": {"SmallCommand": 500}}
TOOLS = ("Frit", "Zap", "Blink", "BlinkBlox")

COMMIT = re.compile(r"[0-9a-f]{40}([0-9a-f]{24})?")
ENGINE = re.compile(r"\d+(\.\d+)+")
UNKNOWN = "unknown"
# Remotes as the engine has them, without a handler to time or a decoder.
RAW = "Raw"
HANDLER_ORDERS = ("Unknown", "ConnectionOrder", "ReverseOrder")
SUMMARY_FIELDS = ("Count", "Total", "Mean", "Median", "P95", "P99", "Max")
SIDE_FIELDS = ("MeasureSeconds", "SendKbps", "ReceiveKbps", "MemoryStartKb", "MemoryEndKb")
SIDE_COUNTS = (
    "ListenersOutside", "Unmatched", "Packets", "BufferBytes", "MaxPacketBytes",
    "MalformedSent", "ScriptErrors", "MissedTicks",
)
TOTAL_FIELDS = ("Offered", "Delivered", "Digest")
CHURN_FIELDS = (
    "ClientsAtEnd", "Joined", "JoinsRefused", "JoinsRequested", "LeavesRequested", "Left",
)
# How far a total may be from its count times its mean, which is what rounding leaves.
ROUNDING = 1e-6
# A tick never comes early, but the clocks of the first and the last can be a little off.
SHORTEST = 0.95
LISTED = 3


class Unreadable(ValueError):
    """The bytes are not one JSON value that says a single thing."""


def read(data):
    """Reads JSON. A key given twice in one object is refused, since a reader keeps only one."""

    def single(pairs):
        found = dict(pairs)
        if len(found) != len(pairs):
            keys = [key for key, _ in pairs]
            twice = next(key for key in keys if keys.count(key) > 1)
            raise Unreadable(f"{twice} is given twice")
        return found

    try:
        return json.loads(data, object_pairs_hook=single)
    except Unreadable:
        raise
    except (ValueError, RecursionError) as problem:
        raise Unreadable(f"not JSON: {problem}") from None


def is_whole(value):
    return isinstance(value, int) and not isinstance(value, bool)


def shown(value):
    """A value as a message names it. HttpService writes a number that JSON has no form for as a
    table of its type and its text."""
    if isinstance(value, dict) and value.get("t") == "numeric" and "v" in value:
        value = value["v"]
    text = value if isinstance(value, str) else repr(value)
    return text if len(text) <= 40 else f"{text[:40]}..."


def number_problem(value):
    """Why a value is not a measurement, or None when it is one."""
    if value is None:
        return "is missing"
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return f"is {shown(value)}"
    try:
        finite = math.isfinite(value)
    except OverflowError:
        finite = False
    if not finite:
        return f"is {shown(value)}"
    return "is negative" if value < 0 else None


def part(value, name):
    """A member of an object, or None when either is not there."""
    return value.get(name) if isinstance(value, dict) else None


def members(value):
    return value if isinstance(value, dict) else {}


def count_problem(value):
    problem = number_problem(value)
    return problem or (None if is_whole(value) else f"is {shown(value)}")


def number_problems(value, fields, path, problem_of=number_problem):
    return [
        f"{path}.{field} {problem}"
        for field in fields
        if (problem := problem_of(part(value, field)))
    ]


def ranks_of(count):
    """Which of so many times, from the shortest, are the median, P95 and P99."""
    return [max(1, math.ceil(share * count)) for share in (0.5, 0.95, 0.99)]


def counts_around(summary, time):
    """How many of a summary's times are surely shorter than another, and how many can be as
    short as it."""
    times = dict(zip([*ranks_of(summary["Count"]), summary["Count"]],
                     (summary["Median"], summary["P95"], summary["P99"], summary["Max"])))
    shorter = sum(known < time for known in times.values())
    at_most = sum(known <= time for known in times.values())
    # The rest lie between those, and add up to what the known ones leave of the total.
    between, before, least = [], 0, 0
    for rank, known in times.items():
        between.append((rank - before - 1, least, known))
        before, least = rank, known
    rest = summary["Total"] - sum(times.values())
    spare = summary["Total"] * ROUNDING
    # A total may be a rounding below the least its times add up to.
    over = max(0, rest - sum(count * low for count, low, _ in between) + spare)
    under = sum(count * high for count, _, high in between) - rest + spare
    for count, low, high in between:
        if high < time:
            shorter += count
        elif low < time:
            # Each that is not shorter adds as much to the least they can come to.
            shorter += count - math.floor(min(count, over / (time - low)))
        if high <= time:
            at_most += count
        elif low <= time:
            at_most += math.floor(min(count, under / (high - time)))
    return shorter, at_most


def is_pooled(everything, summaries):
    """Whether the times in a summary can be those of all the others together."""
    summaries = [summary for summary in summaries if summary["Count"]]
    for rank, field in zip(ranks_of(everything["Count"]), ("Median", "P95", "P99")):
        counts = [counts_around(summary, everything[field]) for summary in summaries]
        shorter, at_most = map(sum, zip(*counts))
        if not shorter < rank <= at_most:
            return False
    return True


def summary_problems(summary, path):
    """What is wrong with the summary of a set of times."""
    problems = number_problems(summary, SUMMARY_FIELDS, path)
    if problems:
        return problems
    count, total, mean, median, p95, p99, most = (summary[field] for field in SUMMARY_FIELDS)
    if not is_whole(count):
        return [f"{path}.Count is {shown(count)}"]
    if not math.isclose(total, mean * count, rel_tol=ROUNDING):
        problems.append(f"{path}.Total is not its count times its mean")
    if not median <= p95 <= p99 <= most or mean > most * (1 + ROUNDING):
        problems.append(f"{path} is not in order")
    elif not count:
        if most:
            problems.append(f"{path} has times of nothing")
    else:
        # The harness takes the time at each rank, so as many are at least and at most as long.
        ranks = ranks_of(count)
        at = zip([*ranks, count], (median, p95, p99, most))
        if len(set(at)) != len({*ranks, count}):
            problems.append(f"{path} has two times for one rank")
        steps = [b - a for a, b in zip([0, *ranks], [*ranks, count])]
        times = (0, median, p95, p99, most)
        least = sum(time * step for time, step in zip(times, steps)) + most
        longest = sum(time * step for time, step in zip(times[1:], steps))
        if not least * (1 - ROUNDING) <= total <= longest * (1 + ROUNDING):
            problems.append(f"{path}.Total is not what its times can add up to")
    return problems


def side_problems(side, path, messages):
    problems = number_problems(side, SIDE_FIELDS, path)
    problems += number_problems(side, SIDE_COUNTS, path, count_problem)
    for field in TOTAL_FIELDS:
        problems += [
            f"{path}.{field}.{name} is of no declared message"
            for name in members(part(side, field)) if name not in messages
        ]
        problems += number_problems(part(side, field), messages, f"{path}.{field}", count_problem)
    order = part(side, "HandlerOrder")
    if order not in HANDLER_ORDERS:
        problems.append(f"{path}.HandlerOrder is {'missing' if order is None else shown(order)}")
    for timed in ("Send", "Receive"):
        problems += summary_problems(part(side, timed), f"{path}.{timed}")
    if not problems:
        largest = side["MaxPacketBytes"]
        if not largest <= side["BufferBytes"] <= largest * side["Packets"] or (
            side["Packets"] and not largest
        ):
            problems.append(f"{path}.Packets do not hold its BufferBytes")
    return problems


def total_problems(run, messages):
    """Where a run's totals are not those of its sides."""
    server, clients = [run["Server"]], run["ClientSides"]
    problems = []
    for name, message in messages.items():
        senders, receivers = server, clients
        if message["From"] == "Client":
            senders, receivers = clients, server
        for field, counted in zip(TOTAL_FIELDS, (senders, receivers, receivers)):
            if run["Totals"][name][field] != sum(side[field][name] for side in counted):
                problems.append(f"Totals.{name}.{field} is not that of its sides")
            others = clients if counted is server else server
            if any(side[field][name] for side in others):
                problems.append(f"{field}.{name} is of the side that does not have it")
    return problems


def work_problems(run, messages, seconds):
    """Where the messages a run was given to send are not those of its workload."""
    burst = BURSTS.get(run["Workload"], {})
    problems = []
    for name, message in messages.items():
        each = WORKLOADS[run["Workload"]].get(name, 0) * seconds + burst.get(name, 0)
        if message["From"] == "Client":
            wrong = any(client["Offered"][name] != each for client in run["ClientSides"])
        else:
            wrong = run["Server"]["Offered"][name] != each * run["Clients"]
        if wrong:
            offered = run["Totals"][name]["Offered"]
            problems.append(
                f"{offered} {name} were offered in all, not {each} for each client"
            )
        elif any(client["Delivered"][name] > each for client in run["ClientSides"]):
            problems.append(f"a client got more {name} than the {each} it was sent")
        # A decoder can take a malformed buffer for messages.
        elif run["Workload"] not in MALFORMED_WORKLOADS and (
            run["Server"]["Delivered"][name] > each * run["Clients"]
        ):
            problems.append(f"the server got more {name} than it was sent")
    malformed = MALFORMED_PER_SECOND * seconds if run["Workload"] in MALFORMED_WORKLOADS else 0
    if run["Server"]["MalformedSent"] or any(
        client["MalformedSent"] != malformed for client in run["ClientSides"]
    ):
        problems.append(f"each client did not send {malformed} malformed buffers")
    return problems


def handler_problems(run, subject):
    """Where what a subject's handlers took is not there, or cannot be."""
    problems = []
    for side in (run["Server"], *run["ClientSides"]):
        has_handler = side["HandlerOrder"] != "Unknown"
        if has_handler == (subject == RAW):
            problems.append(f"HandlerOrder is not that of {subject}")
        elif not has_handler and (side["Packets"] or side["Receive"]["Total"]):
            problems.append(f"{subject} has no handler to count or time packets with")
        elif has_handler and any(side["Delivered"].values()):
            if not side["Packets"]:
                problems.append("a side got messages in no packets")
            # One that comes and goes can get some outside the ticks it measures.
            if not side["Receive"]["Total"] and run["Workload"] not in CHURN_WORKLOADS:
                problems.append("a side got messages in no time")
    return list(dict.fromkeys(problems))


def churn_problems(run):
    """What cannot be of the clients that came and went."""
    churn = run["Churn"]
    problems = []
    if churn["ClientsAtEnd"] != run["Clients"] + churn["Joined"] - churn["Left"]:
        problems.append("Churn.ClientsAtEnd is not who was there, joined and left")
    if churn["JoinsRefused"] > churn["JoinsRequested"]:
        problems.append("Churn.JoinsRefused is more than were requested")
    if churn["LeavesRequested"] > churn["JoinsRequested"]:
        problems.append("Churn.LeavesRequested is more than JoinsRequested")
    if len(run["ClientSides"]) > churn["ClientsAtEnd"]:
        problems.append("more clients reported than were there at the end")
    if any(side["MalformedSent"] for side in (run["Server"], *run["ClientSides"])):
        problems.append("malformed buffers were sent")
    if any(client["Send"]["Count"] != client["Receive"]["Count"] or
           client["Send"]["Count"] > run["Ticks"] for client in run["ClientSides"]):
        problems.append("a client timed other ticks than it ran")
    return problems


def latency_problems(run, messages, churning):
    """What is wrong with the latency of each message, or how it differs from that of all."""
    by_message = run.get("Latency")
    # HttpService writes an empty table as a list.
    if by_message == []:
        by_message = {}
    if not isinstance(by_message, dict):
        return ["Latency is missing"]
    problems = []
    for name, summary in by_message.items():
        if name not in messages:
            problems.append(f"Latency.{name} is of no declared message")
        problems += summary_problems(summary, f"Latency.{name}")
    if problems:
        return problems
    everything = run["LatencyAll"]
    summaries = by_message.values()
    total = sum(summary["Total"] for summary in summaries)
    if everything["Count"] != sum(summary["Count"] for summary in summaries) or (
        everything["Max"] != max((summary["Max"] for summary in summaries), default=0)
        or not math.isclose(everything["Total"], total, rel_tol=ROUNDING)
        or everything["Count"] and not is_pooled(everything, summaries)
    ):
        problems.append("LatencyAll is not that of its messages")
    # Only reliable messages are timed, and none while clients come and go or when what
    # arrives was not sent as a message.
    timed = not churning and run["Workload"] not in MALFORMED_WORKLOADS
    for name, message in messages.items():
        count = by_message[name]["Count"] if name in by_message else 0
        arrived = run["Totals"][name]["Delivered"] if timed and message["Reliable"] else 0
        if count != arrived:
            problems.append(f"Latency.{name} is of {count} messages, not {arrived}")
    return problems


def run_problems(run, report):
    """Why a run's measurements cannot be evaluated. The report's own fields have to be sound."""
    server, clients, messages = run.get("Server"), run.get("ClientSides"), report["Messages"]
    churning = run["Workload"] in CHURN_WORKLOADS
    problems = side_problems(server, "Server", messages)
    if isinstance(clients, list):
        for index, client in enumerate(clients):
            problems += side_problems(client, f"ClientSides.{index}", messages)
    else:
        problems.append("ClientSides is missing")
    # Without a timed message there is nothing to summarize, and every field is zero.
    problems += summary_problems(run.get("LatencyAll"), "LatencyAll")
    totals = run.get("Totals")
    for name in messages:
        problems += number_problems(
            part(totals, name), TOTAL_FIELDS, f"Totals.{name}", count_problem
        )
    problems += [
        f"Totals.{name} is of no declared message"
        for name in members(totals) if name not in messages
    ]
    if churning:
        problems += number_problems(run.get("Churn"), CHURN_FIELDS, "Churn", count_problem)
    elif "Churn" in run:
        problems.append("Churn is of another workload")
    if problems:
        return problems
    problems = total_problems(run, messages) + latency_problems(run, messages, churning)
    seconds = PROFILES[report["Profile"]][0]
    ticks = seconds * TICKS_PER_SECOND
    if run.get("Ticks") != ticks:
        problems.append(f"{shown(run.get('Ticks'))} ticks were measured, not {ticks}")
    # Clients that come and go measure some of the ticks.
    sides = [server] if churning else [server, *clients]
    if any(side[timed]["Count"] != ticks for side in sides for timed in ("Send", "Receive")):
        problems.append("a side did not time every tick")
    if any(side["MeasureSeconds"] < seconds * SHORTEST for side in sides):
        problems.append("a side measured for less than the time its ticks take")
    if any(
        side["Send"]["Total"] + side["Receive"]["Total"] > side["MeasureSeconds"] * (1 + ROUNDING)
        for side in sides
    ):
        problems.append("a side was busy for longer than it measured")
    if run["Clients"] < 1:
        problems.append("it ran without clients")
    everyone = [server, *clients]
    if any(side["ListenersOutside"] for side in everyone):
        problems.append("listeners ran outside the timed handler")
    if any(side["Unmatched"] for side in everyone):
        problems.append("timing edges did not pair up")
    # A decoder that throws at a malformed buffer is what those workloads look for.
    if run["Workload"] not in MALFORMED_WORKLOADS and any(
        side["ScriptErrors"] for side in everyone
    ):
        problems.append("a script had an error")
    problems += handler_problems(run, report["Subject"])
    if churning:
        return problems or churn_problems(run)
    if run["Clients"] != report["Clients"]:
        problems.append(f"ran with {run['Clients']} clients, not {report['Clients']}")
    if len(clients) != report["Clients"]:
        problems.append(f"{len(clients)} of {report['Clients']} clients reported")
    return problems or work_problems(run, messages, seconds)


def origin_problems(origin, clients):
    """What is wrong with the record of the build and the engine a report was made with."""
    build = part(origin, "Build")
    if not isinstance(build, dict):
        return ["Provenance.Build is missing"]
    problems = []
    commit = build.get("Commit")
    if not isinstance(commit, str) or not (commit == UNKNOWN or COMMIT.fullmatch(commit)):
        problems.append(f"Provenance.Build.Commit is {shown(commit)}")
    if not isinstance(build.get("Changed"), bool):
        problems.append(f"Provenance.Build.Changed is {shown(build.get('Changed'))}")
    if build.get("Limits") not in ("raised", "default"):
        problems.append(f"Provenance.Build.Limits is {shown(build.get('Limits'))}")
    problems += [
        f"Provenance.Build.{tool} is {shown(version)}"
        for tool, version in build.items()
        if tool != "Changed" and not (isinstance(version, str) and version)
    ]
    problems += [
        f"Provenance.Build.{tool} is missing" for tool in TOOLS if tool not in build
    ]
    engines = origin.get("ClientEngines")
    if not isinstance(engines, list) or len(engines) != clients:
        problems.append("Provenance.ClientEngines is not one for each client")
        engines = []
    for engine in [origin.get("ServerEngine"), *engines]:
        if not isinstance(engine, str) or not (engine == UNKNOWN or ENGINE.fullmatch(engine)):
            problems.append(f"an engine version is {shown(engine)}")
    if not isinstance(origin.get("Studio"), bool):
        problems.append(f"Provenance.Studio is {shown(origin.get('Studio'))}")
    if not isinstance(origin.get("Machine"), (str, type(None))):
        problems.append(f"Provenance.Machine is {shown(origin.get('Machine'))}")
    return problems


def message_problems(messages):
    if not isinstance(messages, dict) or not messages:
        return ["Messages is missing"]
    return [
        f"Messages.{name} is not a declaration"
        for name, message in messages.items()
        if not isinstance(message, dict)
        or message.get("Name") != name
        or message.get("From") not in ("Client", "Server")
        or not isinstance(message.get("Reliable"), bool)
    ]


def is_skip(run):
    return "Skipped" in run


def session_problems(report):
    """Where a report's runs are not every repeat of the workloads its session was asked for."""
    only = report.get("Only")
    if not isinstance(only, (str, type(None))):
        return [f"Only is {shown(only)}"]
    asked = WORKLOADS if only is None else only.split(",")
    unknown = [name for name in asked if name not in WORKLOADS]
    if unknown:
        return [f"there is no workload {shown(unknown[0])}"]
    repeats = PROFILES[report["Profile"]][1]
    found = {}
    for run in report["Runs"]:
        if is_skip(run) and run["Workload"] not in CHURN_WORKLOADS | MALFORMED_WORKLOADS:
            return [f"{shown(run['Workload'])} is not a workload that can be skipped"]
        if is_skip(run) and run["Workload"] in MALFORMED_WORKLOADS and report["Subject"] != RAW:
            return [f"{report['Subject']} has a decoder and skipped {run['Workload']}"]
        found.setdefault(run["Workload"], []).append(None if is_skip(run) else run["Repeat"])
    problems = [f"it holds {name}, which it was not asked for" for name in found
                if name not in asked]
    problems += [
        f"it does not hold {'one repeat' if repeats == 1 else f'{repeats} repeats'} of {name}"
        for name in dict.fromkeys(asked)
        if found.get(name) not in ([None], list(range(1, repeats + 1)))
    ]
    return problems


def outline_problems(report):
    """What is wrong with a report around its runs, which leaves all of it without use."""
    if not isinstance(report, dict):
        return ["it is not a report"]
    problems = []
    subject, clients, profile = (report.get(name) for name in ("Subject", "Clients", "Profile"))
    if not isinstance(subject, str) or not subject or "," in subject:
        problems.append(f"Subject is {shown(subject)}")
    if not is_whole(clients) or clients < 1:
        problems.append(f"Clients is {shown(clients)}")
    if not isinstance(profile, str) or profile not in PROFILES:
        problems.append(f"Profile is {shown(profile)}")
    problems += message_problems(report.get("Messages"))
    if report.get("Provenance") is not None:
        problems += origin_problems(report["Provenance"], clients)
    problem = number_problem(report.get("ServerLoadSeconds"))
    if problem:
        problems.append(f"ServerLoadSeconds {problem}")
    loads = report.get("ClientLoadSeconds")
    if not isinstance(loads, list) or len(loads) != clients:
        problems.append("ClientLoadSeconds is not one for each client")
    else:
        problems += [
            f"ClientLoadSeconds.{index} {problem}"
            for index, seconds in enumerate(loads)
            if (problem := number_problem(seconds))
        ]

    runs = report.get("Runs")
    if not isinstance(runs, list) or not runs:
        return problems + ["it holds no runs"]
    for index, run in enumerate(runs):
        if not isinstance(run, dict) or not isinstance(run.get("Workload"), str):
            problems.append(f"Runs.{index} is not a run")
        elif is_skip(run):
            if not isinstance(run["Skipped"], str):
                problems.append(f"Runs.{index}.Skipped is {shown(run['Skipped'])}")
            if set(run) != {"Workload", "Skipped"}:
                problems.append(f"Runs.{index} was skipped and holds measurements")
        elif not is_whole(run.get("Repeat")) or not is_whole(run.get("Clients")):
            problems.append(f"Runs.{index} does not say its repeat and clients")
        elif not isinstance(run.get("Problems"), list) or not all(
            isinstance(line, str) for line in run["Problems"]
        ):
            problems.append(f"Runs.{index}.Problems is not a list of them")
    problem = number_problem(report.get("FinishedAt"))
    if problem:
        problems.append(f"FinishedAt {problem}")
    return problems or session_problems(report)


def shortened(problems):
    if len(problems) <= LISTED:
        return "; ".join(problems)
    return "; ".join(problems[:LISTED] + [f"{len(problems) - LISTED} more like it"])


def reasons(run, report):
    """Why a run cannot be evaluated: what the harness said of it and what is wrong with it."""
    found = run_problems(run, report)
    return run["Problems"] + ([f"invalid measurements: {shortened(found)}"] if found else [])


def problems(report):
    """What cannot be evaluated in a report, a line each. Those of a run name the run."""
    outline = outline_problems(report)
    if outline:
        return [shortened(outline)]
    return [
        f"{run['Workload']}, repeat {run['Repeat']}: {reason}"
        for run in report["Runs"]
        if not is_skip(run)
        for reason in reasons(run, report)
    ]
