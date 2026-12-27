# Runtime behavior

This document specifies what the generated runtime does: startup, the
handshake, sending, receiving, dispatch, limits and failure. It
[can change](../versioning.md#between-releases) before 1.0.

The byte layout these rules operate on is in the [wire format](wire.md).

## Network instances

A network instance is one side's transport state: its remotes, its queues, its
listeners and its sessions. The generated root module owns exactly one, and
every namespace module shares it. Requiring a generated module creates no
remotes, connects nothing and starts no loop.

Each instance has a scope name, `Frit` unless configured otherwise. The server
keeps its remotes in a `Folder` with that name directly under
`ReplicatedStorage`, holding a `RemoteEvent` named `Reliable` and, if the
schema has unreliable events, an `UnreliableRemoteEvent` named `Unreliable`.
The folder is not `Archivable`, so a place saved from a running server does
not keep it. Two instances in one place need different scopes.

## Lifecycle

```text
Created -> Starting -> Ready -> Closing -> Closed
```

An instance is `Created` when its module is first required. Listeners can be
registered in any state before `Closed`, and should be registered before
starting, because a message that arrives with no listener is discarded.

`Network.State()` returns the current state as a string.

### Server

`Network.Start()` does the following, in this order, without yielding:

1. Creates the folder and remotes, unparented, and connects the receive
   handlers.
2. Connects `Players.PlayerAdded` and `Players.PlayerRemoving`, then creates a
   session for every player already in the game. Creating a session for a
   player who has one does nothing, so a player seen twice keeps their session.
3. Parents the folder under `ReplicatedStorage`.
4. Checks that the instance was not destroyed by code that ran in response to
   step 3, then starts the flush loop and becomes `Ready`.

If the scope folder already exists, or anything else in `Start` fails, `Start`
throws, the instance becomes `Closed`, and nothing it created is left behind.
If the instance was destroyed during step 3, `Start` returns without throwing
and the instance stays `Closed`.

### Client

`Network.StartAsync()` yields until the client is ready or startup has failed.
It has one deadline, measured from the call, that covers every wait below.

1. Wait for the scope folder and the `Reliable` remote, and connect its
   receive handler.
2. Send Hello and wait for the server's answer. See the [handshake](#handshake).
3. If the schema has unreliable events, wait for the `Unreliable` remote and
   connect its receive handler. A server that accepted the handshake has the
   same schema, so the remote exists.
4. Send Ready. The instance is now `Ready`.

It returns `true` after step 4. On failure it returns `false` and a reason, and
the instance is `Closed`:

| Reason | Meaning |
| --- | --- |
| `Timeout` | The deadline passed. |
| `RemoteInvalid` | An instance with an expected name has the wrong class, or the folder or a remote found earlier was removed before startup finished. |
| `ProtocolMismatch` | The server refused the client's wire version or fingerprint. |
| `Closed` | `Destroy` was called while starting. |

Startup holds on to the exact folder and remotes it found. It does not adopt
replacements that appear under the same names.

Startup ends exactly once. Success, refusal, timeout, a removed remote and
`Destroy` all go through the same completion step, and whichever happens first
decides the result, resumes the caller and releases everything startup was
holding. A Welcome that arrives after a timeout changes nothing.

A failed startup cleans up as `Destroy` does. If Hello had been sent, the
client sends Bye, once, so that the server stops waiting for it.

If the server's remotes are destroyed while a client is `Ready`, the client
instance closes.

`Network.WaitUntilReadyAsync(timeoutSeconds)` is for code that uses the
network and does not own it. It yields until the instance is `Ready` and
returns `true`, or returns `false` and a reason:

| Reason | Meaning |
| --- | --- |
| `Timeout` | `timeoutSeconds` passed first. The instance may still become ready, and the call can be made again. |
| `Closed` | Startup failed, or `Destroy` was called. |

It returns at once when the instance is already `Ready` or closed. The time is
required, a positive number of seconds, and anything else throws: a wait
without a bound would outlive a server that never answers. It starts nothing
and repeats nothing. `StartAsync` is still called once, by one owner, and a
call that is waiting in `Created` waits for that. Calls that are waiting
return in the order they were made, before `StartAsync` does.

### Both sides

`Network.Destroy()` closes the instance and can be called any number of times,
in any state. A closed instance stays closed. Calling `Start` or `StartAsync` a
second time, or after `Destroy`, throws.

## Handshake

The server keeps a session for each player in the game:

```text
AwaitingHello -> Accepted -> Ready -> Closed
              -> Refused
```

1. The client sends Hello with its wire version and fingerprint.
2. If both match the server's, the session becomes `Accepted` and the server
   sends Welcome. If either differs, the session becomes `Refused`, the server
   sends Refuse and calls the `OnPlayerRefused` callbacks with the player and
   `"ProtocolMismatch"`.
3. The client finishes connecting its receive handlers and sends Ready.
4. The session becomes `Ready`, and the server calls the `OnPlayerReady`
   callbacks with the player.

The server sends schema messages only to `Ready` sessions, and a session is
`Ready` only after the client has said that all its handlers are connected. So
a message sent from `OnPlayerReady`, reliable or unreliable, finds a client
that can receive it.

Control messages do not go through the reliable queue. Each is fired at once,
alone in its packet, whatever the flush mode and however full the queues are.

Frit never kicks a player. A game that wants to remove refused players does so
from `OnPlayerRefused`.

A session becomes `Closed` when the client sends Bye. Its queue is discarded
and its budgets are released, and only the fact that it is closed is kept.
`Refused` and `Closed` sessions stay that way until the player leaves, and
every later packet from them is dropped unread. A client that has closed
cannot start a new session without rejoining.

Only a `Ready` session can be sent to. For `AwaitingHello`, `Accepted` and
`Refused` a send returns `NotReady`, for `Closed` it returns `Disconnected`,
and `FireAll` skips all of them.

`Ready` on the server means the client reported that it was listening. A
client that closes later says so with Bye. A client that cannot send Bye, for
example because it crashed, stays `Ready` on the server until it leaves.

### Control messages by state

| Receiver and state | Accepted | Effect |
| --- | --- | --- |
| Server, session `AwaitingHello` | Hello | To `Accepted` or `Refused` |
| Server, session `Accepted` | Ready, Bye | To `Ready` or `Closed` |
| Server, session `Ready` | Bye | To `Closed` |
| Client, waiting for the server's answer | Welcome, Refuse | Startup continues or fails |
| Client, any other state | none | |

Any other control message is malformed, as is a control message that shares
its packet with another frame, and a reliable schema message from a session
that is not `Ready`. A state changes only after the whole packet has passed
validation.

Hello is validated in two steps, described in the
[wire format](wire.md#control-messages), so that a client on another wire
version is refused instead of being treated as malformed.

One case is not an error. Unreliable packets are not ordered against reliable
ones, so a client's first unreliable message can overtake its own Ready. The
server discards unreliable packets from an `Accepted` session and counts them
as `EarlyUnreliable`, apart from malformed packets.

### Callbacks

`Network.OnPlayerReady(callback)` and `Network.OnPlayerRefused(callback)`
return a function that removes the callback. `Network.IsReady(player)` reports
whether a player's session is `Ready`.

Callbacks start in registration order, each in its own thread, and an error in
one does not stop the others. Before starting each one, Frit checks that the
instance is open and that the player's session is still the same session in
the state the callback is about: `Ready` for `OnPlayerReady`, `Refused` for
`OnPlayerRefused`.

Callbacks that yield hold a slot until they finish, from a limit of their own
that is separate from the one for event listeners. When that limit is reached,
further callbacks are skipped and counted as `Overloaded`. A callback that
waits on something external should give that wait a timeout.

A callback is not called for players who became ready before it was
registered. Register it before `Start`.

## Sending

Events are sent with the functions generated for the sending side:

```luau
-- client
local ok, reason = Inventory.Equip.Fire(itemId)

-- server
local ok, reason = Inventory.Updated.Fire(player, items)
local ok, reason, failed = Inventory.Updated.FireAll(items)
local ok, reason, failed = Inventory.Updated.FireList(players, items)
```

A send never yields and never runs code supplied by the caller. It runs these
steps in order and stops at the first that fails:

1. Check the instance state and, on the server, the target session.
2. Encode the arguments, validating every value against the schema and adding
   up the frame's [decode cost](wire.md#decode-cost). The frame is written to
   a scratch buffer. A batched event whose largest frame fits a packet is
   written where it will leave from instead, behind the frames its batch
   holds, and as part of a [run](wire.md#packets-and-frames) when the frame
   before it allows that.
3. Check the encoded size against the limit for the delivery mode.
4. For a reliable event, check that the recipient's queue and the total across
   all queues have room, in bytes and in messages.
5. Commit: copy the frame into the recipient's queue, or for an unreliable
   event, fire the remote. A batched unreliable event is added to the
   recipient's batch instead, by a copy or by counting the frame that was
   written behind the others.

Nothing is part of a queue or a batch before step 5, so a failed send leaves
no partial bytes behind.

The order matters for one case. Step 1 comes before validation, so a call with
invalid arguments on an instance that is not ready returns `NotReady` and does
not throw.

### Results

`Fire` returns `true` when the message was accepted locally. Acceptance means
it was queued, added to a batch or handed to the engine. It says nothing about
arrival.

Otherwise it returns `false` and one of:

| Reason | Meaning |
| --- | --- |
| `NotReady` | The instance has not finished starting, or the target player has not completed the handshake. |
| `Closed` | The instance is closing or closed. |
| `Disconnected` | The target player has left, or their client has closed its side. |
| `QueueFull` | The recipient's reliable queue, or the total across all queues, is at its limit. |
| `TooLarge` | The encoded message exceeds the size limit in effect. |

Each reason is a string. The root module also has them by name in `Error`,
so `reason == Network.Error.QueueFull` is the same test as
`reason == "QueueFull"`. A misspelled name is then a type error under either
of Luau's type solvers, where a misspelled string is one only under the older.
The server's table holds these and `Partial`, the client's these and the
reasons a [request](#requests) can fail with.

A reliable message that was accepted is never dropped to make room. If a queue
cannot take a message, the send is refused and the caller is told. Accepted
messages are discarded in three cases: the recipient leaves, the recipient's
client closes its side, or the instance is destroyed.

`TooLarge` is a guard. The compiler rejects any schema whose messages could
exceed the limits it was built with, so a correctly generated network never
returns it. The size check still runs on every send.

### Invalid arguments

A value that does not fit the schema is a bug in the calling code, not a
transport condition. `Fire` throws for:

- a value of the wrong type
- a number that is not finite, or is out of range
- a number sent as an integer type that is not whole
- a string or array outside its bounds
- a table used as an array whose positive numeric keys are not exactly 1 to
  its length
- a table that has a metatable
- text that is not valid UTF-8
- an unknown enum or variant name
- a missing required field
- something that is not an instance, or is an instance of another class,
  where a reference goes

The line between the two kinds of failure: if the value is wrong, `Fire`
throws. If the value is fine but the transport cannot take it now, `Fire`
returns `false`.

### Sending to several players

`FireAll` targets every player whose session is `Ready` at the time of the
call, in the order they became ready. `FireList` targets the players in the
array it is given, in array order. A player listed more than once is sent the
message once. It also takes a set, a table with players as its keys, and then
targets each key in no particular order, whatever the values are. A table
whose first element is `nil` and which is not empty is read as a set.

`Network.Except(player)` returns the players whose sessions are `Ready`
without the one given, as a new array. With `FireList` it passes on what one
client did to the others:

```luau
Combat.Swung.FireList(Network.Except(attacker), attacker.UserId)
```

Each event has no `FireExcept` or `FireSet` of its own. A type checker reads
every member of every event, and Luau's older solver gives up on a server
module of about a thousand events that each have one member more.

A multi-recipient send runs in this order:

1. Check the instance state. A failure returns `false, reason, nil`.
2. For `FireList`, validate the whole list. An array follows the rules for
   arrays above, and an entry or a key that is not a `Player` throws. So does
   a list with a metatable, before anything in it is read.
3. Encode and validate the arguments, once. This happens even when there are
   no targets, so invalid arguments always throw.
4. Check the encoded size.
5. Offer the frame to each target in order.

Nothing is sent before step 5, so a call that throws has sent to no one. Each
target accepts or refuses independently. One target's full queue does not stop
delivery to the others. If the total queue limit is reached partway, the
remaining targets are refused.

| Returns | Meaning |
| --- | --- |
| `true, nil, nil` | Every target accepted the message. This includes a call with no targets. |
| `false, reason, nil` | Nothing was sent, for a reason that applies to the whole call: `NotReady`, `Closed` or `TooLarge`. |
| `false, "Partial", failed` | At least one target refused. `failed` maps each of those players to its reason. Any target not in `failed` accepted. |

An unreliable `FireAll` is one `FireAllClients` call when there are at least
two players and every one of them has a `Ready` session, and one `FireClient`
call for each target otherwise. The one call also reaches a client that
connected so recently that `PlayerAdded` has not fired for it. Nothing on that
client is listening yet, so the engine drops the packet there.

A batched `FireAll` is held in one batch for all players and sent the same
way. It goes to the players whose sessions are `Ready` when the batch is sent,
not when `FireAll` was called. A batched `FireList` copies the frame into each
target's own batch.

In `FireList`, a listed player who has left or has not completed the handshake
is a refusal and appears in `failed`. `Partial` is returned even when every
target refused, so that the per-player reasons are not lost. The `failed`
table is only allocated when there is something to put in it.

## Batching and flushing

Reliable messages are queued per recipient and sent in batches. An unreliable
message is fired as its own packet during `Fire`, unless its event has
`batch: true`. Those are [held until the flush](#unreliable-batches).

By default every queue is flushed once per frame, on `RunService.Heartbeat`.
With manual flushing configured, nothing is sent until the game calls
`Network.Flush()`. `Flush` can also be called in automatic mode to send what
is queued without waiting for the frame. `Flush` does nothing unless the
instance is `Ready`.

What the server refuses is lost, so the client's automatic flush sends a
reliable message only once the server is sure to take it. The server
[keeps part](#what-is-kept-for-reliable-packets) of each of the player's four
budgets for reliable packets, and the client has a token bucket for each that
stays inside that part. A packet of the reliable queue is charged for itself,
its bytes, its messages and their decode cost. The next packet is built to fit
what the buckets still hold, and what does not fit waits for a later frame, in
order. The batch of unreliable messages takes a token for its packet and
nothing else. When the batch and the queue both have something to send, they go
together once there are tokens for both, or once the bucket is full if it only
holds one.

The client's buckets refill at the budgets' rates and hold less than the
server keeps: a quarter less, rounded up, but no more than half a second of the
rate less. The network can bring packets closer together than they were sent,
and the difference is what lets them be held back for a quarter of a second on
the way without one being refused. By default a client can send 24,576 bytes and 180
messages at once, and flush on every frame up to 60 frames a second. A client
with nothing unreliable to send can use the whole of the server's buckets, and
these are 49,152 bytes and 360 messages.

A call to `Flush` sends what is queued at once, whether or not the server will
take it. The packets are charged to the client's buckets, and the automatic
flushes after it wait until those have made up for it. A batch that fills up and
an unreliable event without `batch` also send at once, and are not charged.

An event's own `rate` is not part of this. Messages that waited can arrive
closer together than they were fired, and the server drops those over the rate.

A flush sends each recipient's queued messages in the order they were
accepted, as one or more packets. A packet is closed and the next one started
before it would exceed any of the three per-packet limits that the receiving
side enforces: bytes, frames and decode cost. Both sides are generated with
the same limits, so a sender never builds a packet that its receiver would
reject for what it contains.

How much a flush sends is limited per frame, where a frame runs from one
`Heartbeat` to the next. Each recipient has a byte allowance per frame, and
the server has one for all recipients together. Every flush in the same frame,
automatic or manual, draws from the same allowances. What does not fit stays
queued, in order. When the shared allowance runs out before every recipient
has been served, the next frame starts with the recipients that were left out.
If the first of them has left the game by then, it starts with the next. A
player who becomes ready waits behind the players who were ready before.

`Flush` hands packets to the engine. It does not wait for them to arrive, and
flushing right before `Destroy` does not guarantee that clients receive them.
A game that depends on a final message arriving needs its own acknowledgement.

Frit does not call game code during a flush. A `Flush` call made while a
flush is already running does nothing.

### Unreliable batches

An event with `batch: true` is added to a batch instead of being fired.
The client has one batch. The server has one for each player and one for
`FireAll`, which goes to the players that are ready when it is sent. A flush sends every batch before the reliable queues, each as one
packet on the unreliable remote.

A batch never holds more than one packet. When a frame would take it past the
unreliable packet limit, or past the frame or decode cost limit of a packet,
what it holds is sent at once and the frame starts
the next batch, so batching does not delay a burst and holds at most 960 bytes
for each recipient. The client also closes a batch before it holds more
messages or decode cost than an unreliable packet can take from the server's
full [buckets](#what-is-kept-for-reliable-packets). Batches are not counted against the queue limits or the
per-frame allowances, and a batched send is never refused as `QueueFull`. A
batch is discarded when its recipient leaves or the instance is destroyed.

A receiver treats the packet like any other: one packet against the packet
budget, and every frame against the message budget, the event's rate and the
decode cost limit. A lost packet loses every message in it, and a packet with
one bad frame is dropped whole.

Batching does not add latency for a message fired before the frame's flush.
The engine sends a frame's remote calls together, whenever in the frame they
were made, so a message held until `Heartbeat` arrives with one fired earlier
in that frame. A message fired after the flush, from a later `Heartbeat`
connection for example, waits for the next one. The
[send timing probe](../../bench/README.md#engine-checks) measures this.

Batch an event that is fired many times a frame, such as one message per
moving entity. An event fired once a frame is one packet either way.

Reliable order holds for messages from one sender to one recipient. There is
no ordering between reliable and unreliable messages, between different
players, or between unreliable messages.

## Receiving

Each incoming remote call goes through these steps. A failure at any step
drops the whole packet, and no listener runs for any part of it.

1. **Session.** On the server, the player must have a session that is
   `AwaitingHello`, `Accepted` or `Ready`. Otherwise the call is dropped
   unread.
2. **Shape.** The call must carry one argument, a `buffer` of at least 4
   bytes. On the reliable remote it may carry a second, a table of the
   instances the packet [refers to](wire.md#instance-references), if the
   schema has a message in this direction that carries a reference.
3. **Control.** If the first frame's ID is a control ID, the packet is handled
   by the [handshake](#handshake) rules and goes no further. A valid control
   packet is not charged against any budget, so traffic limits cannot stop a
   client from saying Bye. An invalid one is charged against the packet
   budget.
4. **Packet budget.** On the server, the call is charged against the player's
   packet budget. A call over budget is dropped as `PacketBudget`. In this and
   the player's other budgets, an unreliable packet cannot use what is
   [kept for reliable ones](#what-is-kept-for-reliable-packets).
5. **Size.** The buffer's length must not exceed the packet limit for this
   remote and direction. On the server it is then charged against the player's
   byte budget, and a packet over budget is dropped as `ByteBudget`.
6. **Structure.** The receiver walks the frame headers without reading
   payloads. Every frame must be complete, carry an ID that this peer may send
   on this remote in the current state, and have a length within that
   message's smallest and largest possible size, or be a
   [run](wire.md#packets-and-frames) of whole payloads. The frame count,
   with a run counted as the messages it holds, must not exceed its limit, and the last frame must end exactly at the end of the
   buffer.
7. **Message budgets.** On the server, the frames are charged against the
   player's message budget. A packet over that budget is dropped as
   `MessageBudget`. Each frame is then charged against the player's rate for
   that event, and a frame over its rate is marked not to be dispatched.
8. **Decode.** Every frame is decoded, including those marked in step 7. Each
   read is checked against the frame's end first, and each value against its
   bounds. A decoder must consume its frame exactly. The packet's
   [decode cost](wire.md#decode-cost) is charged before the values are
   created: the least its frames can cost, which their headers give, before
   the first frame is decoded, and the rest as it accumulates. A packet whose
   cost exceeds the per-packet limit is malformed. On the server the cost is also charged against the player's
   decode budget and the instance's, and a packet over either is dropped as
   `DecodeBudget` or `InstanceDecodeBudget`.
9. **Dispatch.** Only when every frame has decoded are the unmarked messages
   handed to listeners, in frame order.

A failure that is not a budget is `MalformedPacket`.

Frames over their rate are still decoded so that the guarantee holds without
exception: no listener runs for a packet that contains anything invalid. The
rate protects handlers. The byte and decode budgets are what bound the cost of
decoding.

Budgets are token buckets. A bucket starts full, refills continuously at its
rate up to its burst, and is read from a monotonic clock. A charge that is
refused takes nothing from that bucket, but everything charged before it stays
charged, including when the packet is rejected later. A message sent exactly
when an event's `rate` gives a token back is accepted: the bucket allows for
the rounding of its own arithmetic, a millionth of a token.

The client applies the same steps to packets from the server, with the
per-packet limits but without the budgets. The server is trusted, but the
checks are cheap and catch a mismatched build.

Frit does not kick, ban or throttle a player beyond dropping what exceeds the
limits. It counts rejections per player and reason, and reports them through
sampled diagnostics that never include payload contents: a summary of the
counts at most once every 10 seconds, and once more when the instance closes.
Every line Frit logs starts with the instance's scope name in brackets.
A game reads the same counts with [`Network.Counters`](#counters).

## Dispatch

`On` registers a listener and returns a function that removes it. Calling that
function more than once is harmless. An event can have several listeners, up
to a limit. Registering one more than the limit throws.

```luau
local disconnect = Inventory.Equip.On(function(player: Player, itemId: number)
	...
end)
```

On the server a listener receives the sending `Player`, as reported by the
engine, followed by the event's arguments. On the client it receives the
arguments.

Listeners are called in this order:

- Messages from one packet are dispatched in frame order, and packets from one
  sender in arrival order.
- For each message, listeners start in the order they were registered.

A listener may yield. The listeners of a packet are called one after another
in a thread that belongs to Frit, and a listener that yields keeps that
thread while the rest are called in another. The next listener starts as
soon as the current one returns or yields, so the order above is the order in
which listeners start. It is not the order in which yielding listeners
finish.

A side receives one packet at a time. The engine calls a remote's handlers
from its scheduler and not from inside a script's call, so every listener of
a packet has started before the next packet is decoded, and the transport
relies on that without checking it. The test build's `Memory` refuses to run
a frame inside another for the same reason.

Decoding is finished before the first listener starts. Each message is decoded
once, and every listener for it receives the same values, so a listener that
changes a table it was given changes what later listeners see.

The set of listeners for a message is fixed when its dispatch begins. A
listener added during dispatch does not receive the message being dispatched.
A listener removed before its turn is not called.

Before starting each listener, Frit checks that the instance is still open
and, on the server, that the sender's session is still the same session and
still `Ready`. If a listener destroys the instance, or the session ends,
nothing further is started: not the remaining listeners, and not the remaining
messages of that packet. Listeners that already started run to completion.

An error in a listener does not stop other listeners, other messages or the
transport. The first error from a listener is reported with its traceback.
Repeats from the same listener are counted and reported in summary, not one
traceback each.

A message for an event with no listeners is discarded and counted, and reported
through sampled diagnostics that name the event. It is not kept for a listener
registered later.

### Overload

A listener that has yielded and not yet finished is in flight and holds a
slot. There is a limit on slots per player on the server, and a limit for the
instance as a whole.

A listener is started only while both counts are under their limits. When
either limit is reached, the listener is skipped and counted as `Overloaded`.
This is decided listener by listener, so an event with several listeners can
be delivered to some of them and not the rest. Neither count ever exceeds its
limit.

A slot is released when its listener's thread ends, however it ends, and not
before. A thread ended from outside, with `task.cancel` for example, gives its
slot back the next time a full limit is checked, which happens at most once a
second. It stays held if the player who sent the message leaves. A listener
that never finishes holds its instance slot until the server shuts down, so
handlers that wait on something external should give that wait a timeout.

A request's handler holds its slots in the same way. When there is none for
it, the caller gets `Overloaded`.

Listeners that do not yield never hold a slot. Their cost is bounded by two
limits together: the per-player message budget, which caps how many messages
one player can have dispatched per second across all events, and the limit on
listeners per event.

## Requests

A request is a client's call that the server answers. On the client,
`CallAsync` takes the request's arguments, yields, and returns a result:

```luau
local result = Network.Inventory.GetItems.CallAsync()
if result.Ok then
	show(result.Value)
else
	warn(`GetItems was not answered: {result.Error}`)
end
```

On the server, `Handle` gives the request its handler, which takes the player
and the arguments and returns the value:

```luau
local remove = Network.Inventory.GetItems.Handle(function(player: Player)
	return itemsOf(player)
end)
```

A request has one handler at a time. `Handle` throws while there is one, and
returns a function that removes the handler it added. For a request whose
`returns` is a tuple, the handler returns a table with those fields and the
caller gets the same table as `Value`. It has to be a table without a
metatable, as a struct has. Without `returns` the result of a call
that was handled is `{ Ok = true }`.

The request and its reply are reliable messages. Each waits for a
[flush](#batching-and-flushing), takes room in a reliable queue and arrives in
order with the events around it. With manual flushing, both sides have to
flush for a call to return. A request goes through every step of
[receiving](#receiving), and its handler is started as a listener is: it can
yield, it holds an in-flight slot until it returns, and its errors are logged
the way a listener's are.

`CallAsync` throws for an invalid argument, as `Fire` does. Otherwise it
returns, with one of these as `Error` when there is no value:

| Error | Meaning |
| --- | --- |
| `NotReady`, `Closed`, `QueueFull`, `TooLarge` | The request was not sent, for the reason a [send](#results) gives. `Closed` is also what every waiting call gets when the instance closes. |
| `TooManyPending` | The request was not sent, because the client already has as many calls waiting as [`requests.pending`](project.md#configuration) allows. |
| `Timeout` | No reply came within the request's timeout, which is counted from the call. |
| `NoHandler` | The server has no handler for the request. |
| `HandlerError` | The handler threw, or returned a value the `returns` type does not allow. The server logs which, and the caller is not told. |
| `RateLimited` | The request was over its `rate`. The handler did not run. |
| `Overloaded` | The server had no [slot](#overload) for the handler. It did not run. |

The last four are the server's answer. The server does not answer a request
it never saw as one: a packet refused whole, for a budget or for its shape,
takes its requests with it. It also sends no reply once the player has left
or the instance has closed, and a reply that finds the player's queue full is
dropped and counted as `QueueFull`. Each of these ends at the caller as
`Timeout`.

`Timeout` therefore does not say whether the handler ran. A handler that is
still running when its caller gives up finishes, and its reply is dropped by
the client and counted as `LateReply`. A request that changes something
should be safe to make again, or carry what the server needs to recognize a
repeat.

If the thread that called `CallAsync` is cancelled while it waits, the call
keeps its place among the waiting calls until its reply or its timeout.

## Limits

Every queue, budget and count in the runtime is finite. The unreliable packet
limit comes from a measurement of the engine. The other values are choices
made for the beta from what they let a client cost the server in Studio, and
they can change before 1.0.

The [benchmarks](../../bench/README.md) give a first measure of what they
allow. In Studio, a packet with one small message cost the server about 11 µs
to receive, and a packet it rejected about 4 µs. A player sending at the
packet budget of 120 a second can therefore cost the server about 22 µs a
tick, out of 16,667. The benchmarks ran with the event rates raised. With
[the defaults as they stand](../../bench/results/2026-12-13/README.md#default-limits),
every workload was delivered in full except a burst of 500 messages in one
tick, of which 60 arrived.

Decode cost is the budget that bounds the most work. The values that take
longest to decode for their cost are structs nested in structs. A packet of
them at the per-packet limit of 32,768 took the server 1.4 ms to receive (1.2
to 1.8 over 15 packets sent a second apart), which is about 43 ns a unit, and
decoded into about 2.2 MB of tables. An array of numbers took a third of that
time per unit and short strings about the same as the structs. A player
spending its whole decode budget therefore costs the server about 1.4 ms a
second, and about 3 ms in one frame if it spends a full burst at once. The
instance budget allows 32 such players: about 45 ms a second, which is 0.75 ms
a tick, or the same 45 ms in a single frame when 16 of them spend their bursts
together.

| Limit | Value | Applies to |
| --- | --- | --- |
| Frame payload | 65,535 bytes | Every message. Fixed by the wire format. |
| Unreliable packet | 960 bytes | Sending and receiving, both sides, and the compile-time check. Set from a measurement, see below. Can be lowered, not raised. |
| Reliable packet to the server | 16,384 bytes, or the largest client frame with its header if greater | Client batching, and step 5 on the server |
| Reliable packet to the client | 65,539 bytes | Server batching, and step 5 on the client |
| Frames per packet | 256 to the server, 1,024 to the client | Batching on both remotes, and step 6 |
| Decode cost per packet | 32,768 to the server, 262,144 to the client | Batching, step 8, and the compile-time check |
| Packets per player | 120 per second, burst two seconds' worth | Server, step 4 |
| Bytes per player | 32,768 per second, burst two seconds' worth or twice the packet limit if greater | Server, step 5 |
| Messages per player | 240 per second, burst two seconds' worth or the frames-per-packet limit if greater | Server, step 7 |
| Default event rate | 60 per second | Client events with no `rate` |
| Decode budget per player | 32,768 per second, burst two seconds' worth or the per-packet decode cost limit if greater | Server, step 8 |
| Decode budget for the instance | 1,048,576 per second, burst one second's worth or the per-packet decode cost limit if greater | Server, step 8 |
| Listeners per event | 32 | Both sides |
| Reliable queue per recipient | 1 MiB and 8,192 messages | Both sides |
| Reliable queues in total | 64 MiB and 262,144 messages | Server |
| Reliable bytes per recipient per frame | 131,072 | Both sides |
| Reliable bytes per frame in total | 4 MiB | Server |
| In-flight listeners per player | 64 | Server |
| In-flight listeners per instance | 4,096 on the server, 256 on the client | Both sides |
| In-flight handshake callbacks | 1,024 | Server |
| Start deadline | 10 seconds | Client |
| Calls waiting for a reply | 64 | Client |
| Request timeout | 5 seconds | Client, for a request with no `timeout` |

The compiler checks that the limits are consistent with each other and with
the schema, and rejects a configuration that is not:

- Each packet limit holds the largest frame that can be sent in its direction,
  header included.
- Each per-packet decode cost limit covers the most expensive message in its
  direction.

The six rates from packets per player to the instance's decode budget are the
server's [budgets](project.md#configuration), and a project can set each. A
burst follows from its rate and is not set separately. The last two rows are
[`requests`](project.md#configuration) in the configuration. The queue limits, the
per-frame allowances and the in-flight limits are not configurable, and each
queue holds the largest frame the wire format allows. The server's bursts are
sized from the per-packet limits instead of being checked against them: the
byte burst holds two full packets of the larger kind, the message burst covers the
frames-per-packet limit, and both decode bursts cover the per-packet decode
cost. A packet that the client is allowed to build can therefore always pass a
full set of buckets.

### What is kept for reliable packets

A client can send unreliable packets faster than the server takes them, and
losing some of those is expected. They must not cost it reliable ones. So the
server drops an unreliable packet, as over that budget, when it would leave less
than half of what one of the player's buckets can hold: packets, bytes,
messages or decode cost. Only reliable packets can use that half. The budgets
themselves are no larger for it, and what reliable packets do not use still
goes to unreliable ones, since a bucket that is above half gives them
everything it is refilled with.

The line moves away from half when a budget is set low, so that every message
the client can send still fits. The server keeps at least one packet, one
message, and the bytes and the decode cost of the client's largest reliable
messages, and beside each the part that the
[client's own bucket](#batching-and-flushing) does without. It leaves at least
one packet, one message, a full unreliable packet's bytes and the decode cost of
the most expensive unreliable message. A bucket that is too small for all of
this first gives up the part for packets the network holds back, as it does at
one packet a second. One that cannot hold the most expensive message of each
kind at once leaves room for the unreliable one, and a reliable one can then be
lost to it. That takes a decode cost limit and two seconds of the decode budget
that are both below what the two cost together.

The instance's decode budget has no such part. All players share it, no client
can tell what is left of it, and a reliable packet that finds it empty is
dropped.

The per-packet limits are compiled into both sides and are part of the
[fingerprint](identity.md#fingerprint), because a sender splits its batches by
the numbers its receiver enforces. The other limits are local to one side.

The engine drops unreliable payloads over 1,000 bytes and measures them after
its own encoding, which compresses buffers. Frit's unreliable limit is
measured with `buffer.len` on the buffer it hands to or receives from the
engine, so it has to hold for a buffer the engine cannot compress at all. In
Studio a single buffer of random bytes arrived at every length tried up to 996
and at none from 997 up, in both directions. The lengths tried were every 16
bytes below 880, every length from 880 to 1,010, and six more up to 16,000.
Buffers that compress well arrived at 16,000 bytes. The limit of 960 is a
choice, not a measurement: it leaves 36 bytes for the engine's framing to grow
before a legal Frit packet would be dropped for its size.

Structural checks cannot be turned off. Configuration changes the numbers
above, within the rules stated, but cannot skip steps of
[receiving](#receiving).

## Failures

Failures fall into four kinds, and each is reported in one way.

| Kind | Examples | Reported by |
| --- | --- | --- |
| Programming error | Invalid argument, `Start` called twice | Throwing, with a traceback |
| Refusal | `NotReady`, `QueueFull`, `Timeout` | A returned `false` and reason |
| Peer error | `MalformedPacket`, `ByteBudget`, `Overloaded`, `ProtocolMismatch` | [Counters](#counters) and sampled diagnostics. `OnPlayerRefused` for the handshake. |
| Game refusal | "Not enough coins" | The game's own data. Frit has no part in it. |

Peer errors never throw and never change another player's session.

After `Destroy`, sends return `Closed` and `On` returns a function that does
nothing. Neither throws, because shutdown ordering between systems is not a
bug.

## Counters

`Network.Counters()` returns what a side has counted since its root module was
required. It can be called in any state, and a closed instance keeps its
counts. Every call returns a new table of numbers. No call resets them: for what
happened in a stretch of time, subtract what was read at its start.

```luau
local before = Network.Counters()
task.wait(60)
local after = Network.Counters()
print((after.SentBytes - before.SentBytes) / 60, "bytes a second")
```

| Field | What it holds |
| --- | --- |
| `SentPackets`, `SentBytes`, `SentMessages` | What was handed to the engine. A packet for several players counts once for each of them. |
| `ReceivedPackets`, `ReceivedBytes`, `ReceivedMessages` | The packets that passed every step of [receiving](#receiving) up to dispatch, and what they held. |
| `DroppedPackets` | The packets that failed one, by reason: `MalformedPacket`, and on the server `EarlyUnreliable`, `PacketBudget`, `ByteBudget`, `MessageBudget`, `DecodeBudget` and `InstanceDecodeBudget`. |
| `DroppedMessages` | The messages that were lost by themselves, by reason and then by name. |
| `FailedListeners` | The errors of listeners and handlers, by the name of the message. |
| `QueuedBytes`, `QueuedMessages` | What waits in the reliable queues. The server adds up those of all players. |
| `PeakQueuedBytes`, `PeakQueuedMessages` | The most that has waited there at once. |
| `WaitingListeners`, `PeakWaitingListeners` | The listeners and handlers [in flight](#overload), and the most there have been at once. One that calls `Counters` is among them. |
| `WaitingCalls`, `PeakWaitingCalls` | On the client, the calls that wait for a reply, and the most there have been at once. |
| `Flushes`, `FlushSeconds`, `PeakFlushSeconds` | The flushes that sent something, the time they took in all, and the longest one. |

The reasons in `DroppedMessages` are:

| Reason | Counts |
| --- | --- |
| `RateLimited` | On the server, a message over its `rate`. |
| `NoListener` | An event that had no listener, or a request that had no handler. |
| `Overloaded` | A listener or handler that was skipped for want of a slot, each time. |
| `QueueFull` | A message that a full queue refused, once for each player it was for. The server also counts its replies here, under the name of the request. |
| `LateReply` | On the client, a reply to a call that had already ended. |

When a listener ends the session or the instance, the rest of its packet is
[not dispatched](#dispatch). Those messages are not counted as dropped, apart
from the ones over their `rate`.

A name appears in one of these tables with its first count, so a lookup needs a
default: `counters.DroppedMessages.RateLimited["Shop.Buy"] or 0`. A callback of
`OnPlayerReady` or `OnPlayerRefused` that is skipped or fails is counted under
the name of that function.

The reasons are typed fields, so the type checker finds one that is misspelled
or that the side does not have. It does not go through fields in a loop without
a cast:

```luau
for reason, names in counters.DroppedMessages :: { [string]: { [string]: number } } do
	for name, count in names do
		print(reason, name, count)
	end
end
```

Bytes are the lengths of Frit's packets as `buffer.len` gives them. What crosses
the network is another number, because the engine compresses a packet and adds
its own framing. Frit's own packets, such as those of the
[handshake](#handshake), are counted only when they are dropped. An instance
that a message refers to is not in the bytes.

On the server, `Network.PlayerCounters(player)` returns what came from one
player: `ReceivedPackets`, `ReceivedBytes`, `ReceivedMessages`, `DroppedPackets`
and, in `DroppedMessages`, `RateLimited` and `Overloaded`. It also has
`QueuedBytes` and `QueuedMessages` for what waits for the player, and
`WaitingListeners` for those the player's messages started. It returns nil for
a player who has no session. When a player leaves, their counts stay in
`Network.Counters()`.

No counter holds anything from a payload.

## Cleanup

A player's session is retired when Frit's `Players.PlayerRemoving` handler
runs, before that handler does anything else. Other code connected to the same
event can run first. A send made from there may be accepted and then
discarded.

Retiring a session discards its reliable queue and anything in it, and its
packet, byte, message, rate and decode budgets. Listeners already running for
that player's messages keep running and keep their slots, because Frit does
not cancel game code. Frit itself holds no further reference to the player. A
listener that is still running holds the `Player` it was given for as long as
it runs.

`Destroy` disconnects every engine connection, stops the flush loop, discards
all queues without sending them, removes all listeners and callbacks, and on
the server destroys the scope folder. On the client it sends Bye first if
Hello was sent and Bye was not, and every call that is waiting for a reply
returns `Closed`, in the order the calls were made.

After any wait inside the runtime, and after any point where game code may
have run, Frit rechecks that the instance is still open and the session still
exists before touching either.

## Typing

Generated modules are strict Luau, and the state and reason types are unions
of string literals:

```luau
export type State = "Created" | "Starting" | "Ready" | "Closing" | "Closed"
export type StartError = "Timeout" | "RemoteInvalid" | "ProtocolMismatch" | "Closed"
export type SendError = "NotReady" | "Closed" | "Disconnected" | "QueueFull" | "TooLarge"
export type MultiSendError = SendError | "Partial"
export type SendFailures = { [Player]: SendError }
```

`StartAsync` returns `(boolean, StartError?)`. `Fire` returns
`(boolean, SendError?)`. `FireAll` and `FireList` return
`(boolean, MultiSendError?, SendFailures?)`.

Luau cannot express that a later return value is non-nil exactly when the
first is `false`, so checking `ok` does not narrow the others. Checking the
value itself does:

```luau
local ok, reason = Inventory.Equip.Fire(itemId)
if reason then
	warn(`Equip refused: {reason}`)
end

local _, _, failed = Inventory.Updated.FireList(players, items)
if failed then
	for player, why in failed do
		warn(`Update not sent to {player.Name}: {why}`)
	end
end
```

The two-value form was checked with luau-lsp 1.70.1 under both type solvers.
Under the old solver, an unannotated local that receives a `SendError?` is
widened to `string?`. Comparing it with a literal still works. Passing it to a
function that expects `SendError` requires annotating the local.

A request returns a tagged table, because that narrows under both solvers and
a pair of optionals does not:

```luau
export type RequestError =
	SendError
	| "Timeout"
	| "TooManyPending"
	| "NoHandler"
	| "HandlerError"
	| "RateLimited"
	| "Overloaded"
export type Failure = { Ok: false, Error: RequestError }
export type Result<T> = { Ok: true, Value: T } | Failure
export type Done = { Ok: true } | Failure
```

`CallAsync` returns `Result` of the `returns` type, or `Done` for a request
without one. Testing `Ok` narrows the result to its value or its error. The
root module exports `RequestError`. A namespace's server module exports the
type of each handler, `GetItemsHandler` for `GetItems`, and both sides export
the table of a `returns` tuple as `GetItemsValue`.
