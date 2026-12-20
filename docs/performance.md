# Performance notes

Where Frit's script time goes, what was changed because of it, and what was
tried and left out. The comparison with other tools is in the
[benchmark results](../bench/results/2026-12-13/README.md). This page is about
Frit's own code.

Everything here was measured in Roblox Studio 0.750 on the machine the
results name. Studio compiles scripts at optimization level 1 and live
servers at level 2, and native code runs on servers and in Studio play tests
but not on desktop or iOS clients. None of these numbers come from a live
server.

## How it was measured

Three ways, from the outside in:

- The [harness](../bench/README.md), for what a game would see. Subjects run
  in turn, three sessions each, and a difference counts only when the session
  medians do not overlap.
- A timer around each side's remote handlers, for the receive path on real
  packets.
- `os.clock` around one stage at a time in a play test: encoding alone, the
  queue alone, a listener call alone.

The stage timings were taken twice, in a tight loop and once per frame. The
two disagree, and the per-frame number is the one that matters. Sending 17
movement messages and flushing took 8.0 µs in a loop and 22 µs when done once
per `Heartbeat`, because between frames the engine runs and the code and data
have left the cache. A change was kept only if it showed at frame pace.

## Where the time went

For one 18-byte movement message, in a tight loop:

| Stage | Time |
| --- | --- |
| Encoding with validation | 91 ns, of which the buffer writes are 26 |
| State check and cost reset before encoding | 33 ns |
| Copy into the queue, and its share of taking the packet out | 96 ns |
| Decoding | 51 ns |
| Charging the decode cost and keeping the values | 95 ns |
| Starting one listener | 266 ns |
| Walking the frame headers | 16 ns |

Per frame, handing the engine one 374-byte buffer cost 8.1 µs, more than
everything Frit does to fill it.

## Changes kept

**Batching for unreliable events.** One packet for a frame's messages instead
of one each. It is opt-in, and its results have
[their own section](../bench/results/2026-12-13/README.md#batched-unreliable-events).

**Resuming the listener thread.** Each listener runs in a pooled thread so
that it can yield. Starting it with `task.spawn` took 266 ns, and resuming the
same thread with `coroutine.resume` takes 105. Its error is still caught and
reported where it runs, and a listener that yields is resumed by the
scheduler as before. A client took
26.5 µs to receive a packet of 17 messages before and 16.7 after, and a server
11.1 µs for a packet of one before and 8.9 after.

**Taking a whole queue as a packet.** A queue kept the decode cost of each
frame and walked the frames to find where a packet had to end. It now keeps
the total as well, and when everything fits one packet, which is the usual
case, it copies the queue out without the walk.

**A shorter path for a batched `FireAll`.** That send went through five
functions between the encoder and the queue. It now seals the frame and adds
it to the shared batch in one. With the queue change, a server sending 17
messages a frame went from 22.4 µs to 19.4.

Together, on the mixed workload with 1 client:

| | Before | After | BlinkBlox |
| --- | --- | --- | --- |
| Server send, batched, µs per tick | 20.7 | 18.5 | 16.3 |
| Server receive | 13.1 | 12.0 | 11.5 |
| Client receive, batched | 22.4 | 17.8 | 16.4 |
| Client receive, not batched | 41.0 | 36.0 | 16.4 |

The before and after columns come from different sets of sessions on the same
day. BlinkBlox ran in both, and its numbers were 0.6 to 1.3 µs higher in the
later set.

### Less work for each message

At frame pace an operation costs three to five times what it does in a loop:
clearing 17 small tables took 0.3 µs in a loop and 1.0 µs once per frame. So
the count of calls and tables a message touches matters more than what any of
them costs in isolation, and these changes each remove some.

**Encoding into the batch.** A batched event whose largest frame fits a
packet is encoded behind the frames its batch already holds, and the
generated function counts it in without calling the runtime. The batch's
buffer is two packets long, so the frame always has room, and when it does
not fit the packet the frames before it are sent and it is moved to the
front. A value that fails validation leaves bytes behind the batch's end,
where nothing reads them.

**A decode cost known at compile time.** Generated code passes the cost to
the transport as a number when the schema fixes it, and only a message with
an optional, a union or an array asks the encoder to add it up.

**One charge for a packet's smallest cost.** The header walk already knows
each frame's message, so it adds up the least the frames can cost and the
receiver charges that once before decoding. A refused packet is charged the
same as before or less, never more.

**Decoded values without a table for each frame.** Up to three arguments are
kept in three lists indexed by frame. A message with more is decoded into one
list the transport reuses for every packet.

**One thread for a packet's listeners.** The listeners of a packet are called
one after another from one pooled thread. A listener that yields keeps the
thread, and the rest of the packet continues in another, so the order and the
limits on waiting listeners are unchanged.

**Budgets refilled together.** A player's four budgets were four tables that
each read the clock through a call. They are numbers on the session, refilled
once for each packet.

In a play test that runs the old and new code side by side, once per frame:

| | Before | After |
| --- | --- | --- |
| Server sends 17 batched messages and flushes, µs | 14.9 | 10.2 |
| Client receives that packet | 16.8 | 12.5 |
| Client sends one batched and one reliable message and flushes | 12.7 | 11.7 |

Of the server's 10.2 µs, 6.1 is the engine taking the buffer. On the mixed
workload this moved batched Frit from 10% above BlinkBlox to 5% below on the
server with 1 client, and from 17% above to 5% above with 8. The
[results](../bench/results/2026-12-13/README.md#where-frit-stands) have the
sessions.

### Runs

A batch of movement messages repeated a 4-byte header before every 18-byte
payload. Since wire version 2 a frame of a message with one payload size can
hold several payloads, and a batched event joins the frame before it when
that is of the same message: the payload is written alone and the frame's
length grows. On the mixed workload this took 13% off the data leaving the
server, which is now less than BlinkBlox sends, and did not change script
time in either direction. A single message is the same bytes as before, and
a receiver still checks a packet's structure from its headers.

## Tried and left out

**`--!optimize 2` and `--!native` on every generated module.** The send path
took 7.98 µs for 17 messages as generated, 7.90 at level 2 and 8.28 with
native code. Encoding alone took 91, 96 and 90 ns. The time is in calls
between modules and into the engine, which neither changes. Native code would
also be absent on most clients, and generated code should not claim a share
of a game's native code budget for nothing.

**Compressing packets with `EncodingService`.** Zstd took 4.8 µs to compress a
374-byte packet of movement messages and 7.3 µs to decompress it, and saved
13 bytes. On 946 bytes it saved 11% for 6.7 and 10.1 µs. That is about what
the rest of the send path costs for the same packet, and the engine already
compresses large buffers itself.

**`buffer.writebits` for packed flags.** Writing eight flags with it took
200 ns. Packing them with `bit32` and writing one byte took 80, the same as
writing a byte for each. Bit-packing can save bytes without costing time, but
only done that way, and it changes the wire format. See the backlog.

**`buffer.writevectorf32x3`.** Documented as two to three times faster than
three float writes, but not present in Studio 0.750.

**`type(value) == "vector"` in place of `typeof(value) == "Vector3"`.** 4 ns
against 11. Not worth a check that reads as wrong to anyone who does not know
how Luau stores a `Vector3`.

**A table constructor in place of `table.pack` for decoded values.** 97 ns
against 112. Keeping the values in lists indexed by frame, which needs no
table at all, replaced both.

**Encoding reliable events in place.** A reliable frame goes to a queue that
is drained by a byte allowance and can be refused as full, so the checks that
a batch avoids would remain.

**Inlining small encoders into the functions that call them.** Worth about
0.4 µs for 17 sends, for a second copy of every encoder in the output.

## What the rest buys

With its busy events batched, Frit is level with or ahead of the fastest
tool compared on the
[mixed workload](../bench/results/2026-12-13/README.md#where-frit-stands),
except for a server receiving from 8 clients. It still does these things that
tool does not:

- Every value is checked against the schema before it is sent. For a movement
  message the checks and the call to the encoder are 65 ns of the 91.
- A frame carries its length, so a receiver checks a whole packet's structure
  before it decodes any of it.
- Every frame is decoded before the first listener runs, so a packet with one
  bad frame reaches no listener. That is why the decoded values are kept.
- Decoding is charged against a budget for each player and for the server.
- A listener's error is caught, reported once with its traceback and counted
  after that, and the number of listeners waiting on a yield is bounded.
- The generated code is one module per namespace beside a shared runtime, not
  one file, so a call from one to the other cannot be inlined.

## Backlog

Research that has not been done. None of it is planned work until a
measurement says it should be.

### Delta compression

Sending what changed since a state the receiver is known to have, instead of
whole values. It would be opt-in and separate from events: an event stays a
self-contained message that needs nothing but its own frame to decode.

To study:

- Field-level change detection: a mask of the fields that changed, and what
  comparing every field for every recipient costs each tick.
- Numerical deltas and quantization: small differences in fewer bits, and what
  precision a schema would have to declare for that.
- Acknowledged baselines: the sender encodes against the last state a
  receiver confirmed, so a lost packet makes the next delta larger and nothing
  has to be sent again.
- Snapshot compression as shipped games do it, including how they bound the
  history a sender keeps for each receiver.

To weigh: bytes saved against the time to compare and encode, the memory of a
baseline for each recipient, how recovery from loss behaves on an unreliable
remote, and how much machinery it adds for a game that does not use it.

What the current design already allows:

- A delta stream can travel as frames with message IDs of its own, inside the
  packets Frit already sends. The frame and packet layout would not change.
- Its declaration would enter the [fingerprint](spec/identity.md#fingerprint)
  like any other, so mismatched builds would refuse each other as they do now.
- Sequence numbers and acknowledgements would live in those frames. Packets
  have neither today and would not need them.

What it would add:

- State on both sides. Nothing in the runtime keeps a value after it is sent
  or dispatched today, and the memory would have to be bounded by the schema
  the way queues are.
- A decode cost for a frame whose size depends on what changed.
- A declaration that is not an event, with its own lifecycle for an entity
  that appears and disappears.

Two things should be true first: the events foundation is stable, and a
workload that represents replicated state shows savings the engine's own
compression does not already give. On random movement data zstd saved 3% to
22% depending on packet size, which is the number to beat.

One published measurement to compare with:
[NetRay Compile](https://github.com/AstaWasTaken/NetRay-Compile/blob/main/docs/runtime-model.md)
compares each message with the last one that had the same first value. After
the engine's compression it reports 27.8 bytes a message down to 11.5 when
three of four entities are idle, no saving when all of them move, and about a
third more server time to send. It keeps baselines for reliable events only.

### Other

- Floats stored as scaled integers, with the range and the storage size in
  the schema: a health of 0 to 100 in one byte, an angle in two. A game can do
  this by hand today with an integer field.
- Packing booleans and optional markers into shared bytes, with `bit32`. No
  message in the benchmark has either, so there is nothing to measure it on
  yet, and it changes the wire format.
- The length field of unreliable frames. A frame on the unreliable remote
  that travels alone does not need it, since the packet's length says the
  same, and it is 2 of the 22 bytes of a movement message. The wire format
  keeps it. The receiver checks a packet's
  [structure](spec/runtime.md#receiving) and charges the message budgets from
  the frame headers alone, before it decodes anything, and both remotes share
  that path. Dropping the field means a second path for unreliable packets
  that finds each frame's end by decoding it. That is worth building only if
  the bytes saved survive the engine's compression and the second path is not
  slower, neither of which has been measured, and it would be a new wire
  version.
- Profiler labels. `debug.profilebegin` around each message's listeners would
  show a game's handlers by message name in the MicroProfiler. It is a call
  for every message on the paths that were shortened above, so it would be an
  option that is off unless a project turns it on, and what it costs when on
  has not been measured.
- A way to read the counters the runtime already keeps, which is part of the
  observability work planned for 1.0.
- The vector buffer functions, once they are live.
- More sessions on live servers. Three for each tool were too few: servers
  running the same tool were up to 63% apart. A comparison needs enough sessions for the
  servers' differences to average out, or one server that runs both tools.
