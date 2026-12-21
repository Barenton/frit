# Benchmarks

Frit's performance targets are set against existing tools on the same
workloads. This directory holds the workloads and the harness that runs them
in Roblox Studio. The [latest results](results/2026-12-20/README.md) say
where Frit stands on the mixed workload as clients are added, and the
[results of 2026-12-13](results/2026-12-13/README.md) cover every workload.

## What is compared

| Subject | Version | Notes |
| --- | --- | --- |
| Raw remotes | | One `RemoteEvent` or `UnreliableRemoteEvent` per message, plain arguments, one call per message |
| Zap | 0.6.29 | [schemas/zap.zap](schemas/zap.zap) |
| Blink | 0.18.9 | [schemas/blink.blink](schemas/blink.blink) |
| BlinkBlox | 1.6.4 | [schemas/blinkblox.blink](schemas/blinkblox.blink) |
| Frit | This repository | [schemas/frit.frit](schemas/frit.frit), configured by [frit.toml](frit.toml) |
| FritBatched | This repository | The same schema with `batch: true` on its unreliable events, which `generate.sh` adds. Configured by [frit-batched.toml](frit-batched.toml) |

The versions of the other tools are pinned in `rokit.toml`. Each tool runs
with its default options, except for these:

- Events are declared `ManyAsync`: several listeners, each in its own thread.
  That is how Frit's listeners behave, and it is not the fastest mode these
  tools offer.
- Automatic flushing is off, and the harness calls the tool's flush function
  itself on every tick. That puts the flush inside the timed region and gives
  every tool the same batching interval.
- Zap is told to generate PascalCase names, so that one adapter shape fits all
  three. Blink and BlinkBlox use that casing by default.
- Frit's rates for the client's events are set above what any workload sends,
  and its limit on frames in a packet to the server is raised from 256 to 512
  so that the burst fits. Its other limits are the defaults.

Zap, Blink and Frit send every unreliable message as its own packet.
BlinkBlox packs the unreliable messages of a tick into a few packets, which is
most of the difference on the movement workloads. `FritBatched` does the
same for the events that ask for it.

The schemas ask each tool for the same checks: the numeric types below, an
inventory of at most 128 items and a chat string of at most 200 bytes with no
encoding check. What each tool does with a value outside those bounds is its
own.

Where a tool can turn validation off, that configuration will be measured and
reported separately, never mixed into the default numbers.

Two runs are only compared, on any metric, if they did the same work. A tool
that refuses or drops part of a workload does less, and that must not read as
being faster, smaller or lower in latency. The summary checks this per
workload: every subject must have been offered the same messages, delivered
every reliable one and at least 99% of the unreliable ones, and the values
that arrived must add up to the same checksum. A subject that fails is shown
as `unequal` in that workload instead of a number. The malformed and the join
and leave workloads are exempt, since their counts mean something else.

Frit is therefore compared with its limits raised until nothing is refused.
`FRIT_LIMITS=default sh generate.sh` builds it without the rates and with
[frit-defaults.toml](frit-defaults.toml), which sets no limits. What the
defaults refused is in the
[results](results/2026-12-13/README.md#default-limits).

## Workloads

Each workload is defined once, in
[src/shared/Workloads.luau](src/shared/Workloads.luau), and every subject
sends the same values, taken from pools filled from a fixed seed.

| Workload | Message | Traffic |
| --- | --- | --- |
| Small command | `(id: u32)`, client to server, reliable | 1, 10 and 60 per second per client |
| Movement | `(entity: u16, position: Vector3, yaw: f32)`, server to every client, unreliable | 20 and 60 per second for 50 and 200 entities |
| Input | `(throttle: f32, steer: f32, buttons: u8)`, client to server, unreliable | 60 per second per client |
| Inventory | Array of up to 128 `{id: u32, amount: u16, slot: u8}`, server to client, reliable | Once per second per client, at 16 and 128 items |
| Chat | `(text: string(200))` holding 64 characters, both directions, reliable | 1 per second per client, and 1 per second to every client |
| Mixed | Small command at 10, movement of 50 entities at 20, input at 60, inventory of 16 at 1, chat at 1 | All together |
| Burst | Small command | 500 in one tick per client, then idle |
| Idle | None | Clients connected, nothing sent |
| Malformed, random | Buffers of random bytes, half of them starting with a few small numbers, client to server | 60 per second per client |
| Malformed, truncated | Packets the subject itself produced, cut short at every length, client to server | 60 per second per client |
| Join and leave | Mixed | One client leaves and one joins every 5 seconds |

Movement and server chat use the tool's `FireAll`. Inventory uses `Fire`, once
per client.

The truncated packets come from the subject under test. During the warmup the
clients send chat messages slowly enough that each packet holds one, the
server keeps the packets, and the clients then send every proper prefix of
them. Raw remotes cannot run either malformed workload, since they have no
decoder to send bad input to. Join and leave needs at least two clients.

The `Baseline` profile measures for 60 seconds and repeats each workload five
times. `Short` measures for 15 seconds and repeats three times. `Smoke` is for
checking that the harness works.

## What is measured

- Messages offered and delivered, per message, and a sum over the delivered
  values that is the same for any two subjects that delivered the same
  messages.
- Send time per tick on each side: the time spent building the arguments, in
  the tool's `Fire` calls and in its flush.
- Receive time per tick on each side: the time spent in the tool's own remote
  handler, which covers decoding and calling the listeners.
- Latency of reliable messages, from the start of the sending tick to the
  arrival of the packet, over all reliable messages of the workload together.
- Packets and buffer bytes handed to the engine, counted on arrival, and the
  largest packet.
- Data rate in each direction as the engine reports it in `Stats.DataSendKbps`
  and `Stats.DataReceiveKbps`, which includes the engine's own replication
  traffic. Despite the names, the values are kilobytes per second: they match
  the buffer bytes plus a per-packet overhead, and are eight times too large
  to be kilobits. The engine compresses buffers, so this differs from the
  buffer bytes, and it is the one players pay for.
- Luau heap size at the first and the last measured tick.
- Errors that reached `ScriptContext.Error` during the measured ticks.
- Time to load the subject on each side: requiring the generated module and
  connecting the harness to it.
- Ticks the server completed per second, and ticks it fell behind by.

Not measured yet: allocations per message, garbage collection time and latency
of unreliable messages.

## Method

A tick is a sixtieth of a second. Studio runs `Heartbeat` at the display's
rate, which on the machine used here is four times a live server's, so each
side runs its own 60 Hz tick from it and reports time per tick. A side that
falls more than a tick behind does not catch up. It skips the ticks it missed
and counts them.

Traffic is defined per tick, not per second: a stream of `n` messages a second
has sent `floor(t * n / 60)` of them after `t` ticks. A run measures a fixed
number of ticks on each side, so every subject is offered exactly the same
messages however long its ticks took.

A run has five steps:

1. Warmup. Traffic flows and nothing is recorded.
2. Settle. Sending stops, and what is in flight arrives.
3. The counters are cleared.
4. The measured ticks. The server and every client send for the same number
   of ticks and then stop.
5. Drain. What is in flight arrives, and then the counts are collected.

Offered and delivered therefore cover the same messages. A run is left out of
the tables, and listed below them, if a client did not answer one of the steps
or if the set of clients changed during it.

**Receive time** is measured from outside the tool. All three compilers reuse
a remote that already exists under the name they expect, so the harness
creates the remotes first and connects one handler before the tool connects
its own and one after. The engine runs the three in order, and the time
between the harness's two is the time the tool spent. Which of the two runs
first depends on the engine, so the harness finds out with a signal of its
own before it connects. Frit's server creates its own remotes and does not
start if they exist. For it the harness makes the remotes without a parent,
connects its first handler, and hands them over when Frit asks for a new
instance of that class. `generate.sh` adds the one line to the generated
server transport that makes it ask [Handover](src/shared/Handover.luau)
instead of `Instance`. Nothing else in Frit's output is changed. Every listener checks that it was called between the
two, and every first handler checks that the last one closed the bracket
before. A run where either check fails is left out. In this Studio
version the engine runs the most recently connected handler first.

Raw remotes have no handler of their own to time. Their decoding happens
inside the engine, so their receive time is reported as not applicable and
their script time is not comparable with the buffer tools'.

**Latency** needs no change to the messages. Each side logs a time and a count
once per tick or per packet, from `Workspace:GetServerTimeNow()`, and the two
logs are joined afterwards using the fact that reliable messages arrive in
order. A client's estimate of the server clock limits how accurate this is.

One subject runs per session, in its own server and client processes, started
with `StudioTestService`. A session never loads another subject's module.

Limits of this setup, which the results should be read with:

- Studio simulates at most 8 clients, and they share one machine with the
  server.
- Client and server run on the same host, so there is no real network.
  Unreliable loss and reordering do not show up.
- Whether native code generation applies follows each tool's own directives
  and Studio's settings. It is not controlled.
- Only the mixed workload has run on a live server, with one client.

## Running it

```sh
rokit install
bench/generate.sh
rojo build bench/default.project.json -o frit-bench.rbxl
```

`generate.sh` builds Frit from this repository, so it needs a Rust toolchain.
It compiles it again each time, in a directory of its own, and replaces
`bench/generated`: a kept or shared one can hold the compiler of another commit.

Open the place in Studio. A session is started from the command bar or a
plugin:

```lua
game:GetService("StudioTestService"):ExecuteMultiplayerTestAsync(1, {
	Subject = "BlinkBlox", -- Raw, Zap, Blink, BlinkBlox, Frit, FritBatched or Probes
	Profile = "Short",
	Clients = 1,
	ResultsUrl = "http://localhost:8765/blinkblox", -- optional
	Machine = "desk", -- optional, a name for this machine
})
```

The server returns its report as JSON from the call above and posts it to
`ResultsUrl` if one was given. A report under 200,000 characters is also written
to `ServerStorage.BenchResults`. `Only` takes workload names separated by
commas.

`tools/receive.py` keeps what sessions post. It writes each report to the
directory it is given, named after the URL's path, and refuses a name it
already has:

```sh
python3 bench/tools/receive.py reports
```

Studio reaches it at `localhost` from Windows when it runs under WSL too.

Studio runs each multiplayer test in processes of its own and does not always
end them. One that is left behind keeps using part of a core with no sign of
it in Studio, and slows every session after it: eleven of them once made both
subjects 35 to 63% slower. `tools/idle.py` lists the test processes that are
running and measures how busy the machine is. Run it before the first session
and after each one, with `--wait` so that the session's own processes have
time to end:

```sh
python3 bench/tools/idle.py --wait 60
```

It exits with 1, and says why, when a test process is still running, when
Studio's editors use a core or more between them, or when everything else uses
half of one. It ends nothing: stop a leftover process yourself once you know
which session it came from. It checks Studio on Windows and has been run
from WSL. Run on Windows itself, it calls PowerShell the same way, untested.

`receive.py --check-host` makes the same check after every report it keeps,
once the session's processes have ended, and leaves the result beside the
report as `NAME.host.json`: whether the machine was idle, the load, and the
task, place and start time of any test process still running. Start the next
session when it has printed the result, or the check sees that session's
processes.

```sh
python3 bench/tools/receive.py --check-host reports
```

Sessions that are compared have to run in turn, and a script can start them
one after another, from the command bar or from any tool that runs Luau in
Studio's edit mode. The first argument is the number of clients again. This
runs three rounds, alternating which subject goes first:

```lua
local orders = { { "BlinkBlox", "FritBatched" }, { "FritBatched", "BlinkBlox" } }
for round = 1, 3 do
	for _, clients in { 1, 2, 4, 8 } do
		for _, subject in orders[(round - 1) % 2 + 1] do
			game:GetService("StudioTestService"):ExecuteMultiplayerTestAsync(clients, {
				Subject = subject,
				Profile = "Short",
				Clients = clients,
				Only = "Mixed",
				ResultsUrl = `http://localhost:8765/short-{clients}-{subject}-{round}`,
			})
		end
	end
end
```

Every report says what it measured: the commit `generate.sh` ran at and
whether the working tree had changes, the version of each tool, whether Frit's
limits were raised, the engine version of the server and of each client,
whether it ran in Studio, and the machine's name if one was given. That comes
from `generated/Build.luau`, which `generate.sh` writes, so rebuild the place
after generating. The engine version is what `version()` returns. Roblox has
deprecated it and offers nothing in its place. If it is removed, reports give
the version as `unknown`, and the budget check below gives no verdict on
them.

Played by hand or on a live server, the place reads the same settings from
attributes on `Workspace` instead: `BenchSubject`, `BenchProfile`,
`BenchClients`, `BenchOnly`, `BenchResultsUrl` and `BenchMachine`. Without
`BenchSubject` it does nothing. A session with more clients than it was asked
for fails, since each one adds to the server's work. On a live server, set `BenchResultsStore` to
the name of a data store and the report is written there, under a key the
server prints.
`BenchSubject` can then list several subjects separated by commas. Each new
server takes the next one, and sends its players out when it has finished, so
joining again runs the subjects in turn.

`tools/summarize.py` turns reports of one profile into the tables used in the
results, and applies the checks described above. Given several sessions of the
same subject and client count, it reports the median of the session medians.
It lists each session's build last, and warns when the reports come from more
than one engine version. With `--budget SUBJECT` it checks that subject
against the [budgets](results/2026-12-13/README.md#budgets) instead of
printing tables. It gives a verdict only on reports of one committed build
with Frit's limits raised, with one engine version on the servers and one on
the clients, all from Studio or all from live servers, and from one machine
where they name it, and none where a host check beside a report found the
machine busy or was not made. Every report given has to hold a complete
session, also those of other subjects and workloads. Both subjects need
sessions at every client count either was measured at, of the `Short` or
`Baseline` profile, with no repeat missing or left out, and every message has
to arrive whole in at least one repeat of each, or its checksum was never
compared. It exits with 0 when
every budget is met, 1 when one is exceeded, and 2 when there is no verdict,
which includes a budget whose sessions overlap at any client count, even when
another budget is exceeded.

A report is never changed, whatever is wrong with it. One with measurements
that are missing, negative, infinite, not a number or at odds with each other
or with the workload, or with a script error outside the malformed workloads,
is kept to find out why, and marked as not to be evaluated: `receive.py` says
so when it arrives, `summarize.py` lists what it leaves out and gives no
verdict, and `package.py` lists it under `Invalid` in the manifest. The rules
are in `tools/evidence.py`. When the harness changes what it writes, change
them with it: the tests compare the profiles and the mixed workload's messages
with the harness's own.

```sh
python3 bench/tools/summarize.py reports/short-1-*.json
```

The tools' tests are beside them, `tests/session.luau` runs the server script
with other numbers of clients than it was asked for, and `wide/test.sh` checks
the rows of the wide-message benchmark. CI runs them all:

```sh
for test in bench/tools/test_*.py; do python3 "$test"; done
lune run bench/tests/session.luau
sh bench/wide/test.sh
```

`tools/generation.py` times each compiler on the benchmark schema and counts
what it generates.

## Wide messages

None of the workloads sends a message of more than three arguments, which
Frit decodes on a path of its own. `wide/` measures that path under Lune, on
a test build, for messages of 1 to 16 `u16` arguments in each direction:

```sh
sh bench/wide/run.sh 1000
```

The argument is the number of steps a case, 300 by default. Each row is a
step that delivers one reliable message, 32 reliable messages or 32 batched
ones, and gives how many packets that was, the median time of the step, per
message, and the bytes the most common step allocated. Everything shares one
packet except 32 batched messages of 16 arguments, which take two. The time includes the test link's own
work, which is the same for every width. A step allocates 192 bytes however
narrow its messages, which is the floor to compare against.

The numbers are Lune's and this machine's, not the engine's. Compare two
revisions by running each in turn on an idle machine, three times or more,
and count only differences whose ranges do not overlap.

`wide/studio/` runs the same schema in Studio, over real remotes, and compares
two builds of it in one session: Base, compiled by Frit at a revision, and
Head, compiled by the working tree. Only Frit takes part.

```sh
sh bench/wide/studio.sh main frit-wide.rbxl
```

```lua
game:GetService("StudioTestService"):ExecuteMultiplayerTestAsync(1, {
	WideBench = true,
	Rounds = 5, -- the default
	Frames = 60, -- measured frames a case, the default
	ResultsUrl = "http://localhost:8765/wide", -- optional
})
```

Each round runs every case on both builds, Base first in odd rounds and Head
first in even ones, so that a round is a pair measured under the same
conditions. A case is sent for 10 frames to warm up and then for `Frames`
frames, one packet a frame (two for 32 batched messages of 16 arguments).
Receive time is taken the way the harness takes it, with handlers connected
before and after the build's own, and each frame gives one sample per message.
The report has every round's median for each case and build, and for each
case the medians over rounds and the change in each round. Messages of up to
three arguments and packets of one message are there as controls.

## Engine checks

`Subject = "Probes"` runs checks of engine behavior that the specification
depends on, instead of a benchmark. It needs exactly one client. These results
are from Studio 0.750.

| Question | Result |
| --- | --- |
| Does a handler connected before its remote is parented miss calls? | No. A client fired 20 calls at each of 10 fresh remotes the moment they replicated, and all 20 arrived every time, reliable and unreliable. |
| And a handler connected half a second after parenting? | The reliable calls were queued and all arrived. Every unreliable call was lost. |
| How large can an unreliable buffer be? | Random bytes arrived at every size tried up to 996 and at none from 997 up, in both directions, five times out of five. Zeros and a repeating pattern arrived at every size tried. The sizes were every 16 bytes below 880, every size from 880 to 1,010, and six more up to 16,000. The engine's limit applies after it compresses. |
| Does a handler run after `Destroy`? | No. With a client firing a reliable and an unreliable remote twice a frame each, 480 calls were handled on each before `Destroy` was called on it from `Heartbeat`, and 0 after. |
| Does a handler run for a player after `PlayerRemoving`? | No. 522 calls from the leaving player were handled on each kind of remote before the event fired, and 0 after. During the event the player was already outside `Players`. `FireClient` to that player afterwards did not throw. |
| How accurate is a CFrame after the axis-angle round trip? | It depends on the encoder. See below. |
| Does a remote call made early in a frame leave before one made at the end of it? | No. For 300 frames, one call was made in `PreSimulation` and one 4 ms later in `Heartbeat`. Both arrived in the same frame of the receiver in at least 294 of them, 0.1 ms apart at most on average, on reliable and unreliable remotes and in both directions. The early call's latency was 4 ms higher. A call made from a deferred thread right after `Heartbeat` still left with that frame, 300 times of 300. |

CFrame rotations were encoded to three `f32` and decoded again, for 100,000
random rotations and 3,280 placed at and near no rotation and a half turn. The
error is the angle between the decoded orientation and the original:

| Encoder | Largest error, radians | Mean error | Longest stored vector |
| --- | --- | --- | --- |
| `CFrame:ToAxisAngle()` | 1.198 | 0.000073 | 3.1417648 |
| The same, with the axis rescaled to unit length | 1.198 | 0.000073 | 3.1415929 |
| Rotation matrix to quaternion to axis-angle | 0.00000032 | 0.00000005 | 3.1415927 |

`ToAxisAngle` returns an unusable axis for some rotations close to a half
turn. The wire format therefore specifies the quaternion conversion, and the
last row is that conversion as the
[specification](../docs/spec/wire.md#cframe-rotation) writes it.

## Budgets

Frit does not need to win each workload. It needs to stay close to BlinkBlox
on the ones that represent real games, and any cost it adds must buy something:
validation, bounded work or modular output.

The thresholds are in the
[results](results/2026-12-13/README.md#budgets).

Sessions of one build vary. On the mixed workload with 8 clients, ten Studio
sessions of FritBatched built from `main` had a server time a packet with a
standard deviation of 1.9% of its mean, and ten of the wide-message change
3.9%. Between two sessions run one after the other, the difference varied by
4.9 points. Three sessions a side, which the budget check needs at least,
settle a difference of about 10% at 8 clients and not one of a few percent.
To compare two builds of Frit that close, run about ten pairs of sessions,
taking turns to go first, count each session as one sample, and give a
confidence interval for the paired differences: with ten pairs, the 95%
interval was about 3.5 points either side.

## Release evidence

The reports behind a release are attached to it, so that its numbers can be
checked later against what was measured. They come from sessions run at the
commit the release is tagged at, with a clean tree, and `tools/package.py`
puts them in one archive:

```sh
python3 bench/tools/package.py v0.3.0 "$(git rev-parse HEAD)" out reports/*.json
```

It refuses a report that does not record its build, was built at another
commit, had uncommitted changes or holds no runs, as the probes' does. A build
made with a `frit` binary given to `generate.sh` in `FRIT` counts as one with
uncommitted changes. The archive, `frit-bench-v0.3.0.tar.gz`,
holds the reports as the harness wrote them with their host checks, a
`MANIFEST.json` with each one's checksum, subject, clients, build, engine,
machine and host check, the tables `summarize.py` prints, and the budget
verdict for each Frit subject. A set of reports that gives no verdict is
packaged as it is, and the manifest says `none`. The same reports give the
same archive, byte for byte. `package.py` prints the archive's line for
`SHA256SUMS`.
