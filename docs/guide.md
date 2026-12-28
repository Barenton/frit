# Getting started

This walks through adding Frit to a Rojo project: installing the compiler,
writing a schema, building it and using the generated modules on the server
and the client. The [specification](README.md#specification) has the details
that are left out here.

## Install

With [Rokit](https://github.com/rojo-rbx/rokit), add Frit to the project's
tools, which also pins its version for everyone who works on the game:

```sh
rokit add Barenton/frit@0.4.0
```

Without it, download the archive for your system from the repository's
[releases](https://github.com/Barenton/frit/releases), check it against
`SHA256SUMS` and put the `frit` binary on your path. Each archive is named
for its system, such as `frit-0.4.0-windows-x86_64.zip`, and holds the one
binary.

Or build the compiler from source: with a Rust toolchain installed, run this
in a clone of the repository:

```sh
cargo install --path .
```

That puts a `frit` binary in Cargo's bin directory.

## Set up a project

Run this in the root of the game's repository:

```sh
frit init
```

It writes two files. `frit.toml` says where the schema is and where the
generated modules go:

```toml
entry = "network/main.frit"

[output]
shared = "src/shared/network"
server = "src/server/network"
client = "src/client/network"
# Where Rojo puts the shared directory in the place.
shared_instance = "ReplicatedStorage.Shared.network"
```

`network/main.frit` is an example schema:

```text
// The entry file. Declare messages here, or in files imported from here.
namespace Game

event Ping {
    from: client,
    data: (sentAt: f64),
    rate: 2/s,
}

event Pong {
    from: server,
    data: (sentAt: f64),
}
```

Change the three output paths to match the project. Each one is a directory
kept for generated modules. Frit replaces and deletes only the files it wrote
there.

The Rojo project has to put the shared directory where `shared_instance` says
it is, because the server and client modules find it by that path. The server
and client directories can be mapped anywhere on their own side:

```json
{
	"name": "game",
	"tree": {
		"$className": "DataModel",
		"ReplicatedStorage": {
			"Shared": { "$path": "src/shared" }
		},
		"ServerScriptService": {
			"Server": { "$path": "src/server" }
		},
		"StarterPlayer": {
			"StarterPlayerScripts": {
				"Client": { "$path": "src/client" }
			}
		}
	}
}
```

## Build

```sh
frit build
```

This writes the modules, a lockfile beside the schema (`network/frit.lock`)
and a manifest (`network/frit.manifest.json`). Commit the lockfile. It
records the ID of every message, so that adding or removing a message does not
renumber the others. Whether to commit the generated modules is up to the
project.

`frit build --watch` keeps running and rebuilds when a schema file changes.
A build with an error writes nothing, so the last good modules stay in place.

In CI, `frit verify` fails when the committed output does not match the
schema, and `frit build --locked` builds but fails if the lockfile would
change. `frit verify` compares against the manifest, so a project that uses
it commits the manifest along with the modules.

## Use it on the server

Each side requires its root module. Connect listeners, then start:

```luau
local ServerScriptService = game:GetService("ServerScriptService")

local Network = require(ServerScriptService.Server.network)

Network.Game.Ping.On(function(player: Player, sentAt: number)
	Network.Game.Pong.Fire(player, sentAt)
end)

Network.Start()
```

`Start` creates the remotes. It does not yield, and it throws if it cannot
start.

A listener receives values that already passed the checks the schema
describes: the types, the ranges, the lengths and the rate. A packet that
fails them is dropped before any listener runs. A message over its own
event's rate is dropped by itself, and the rest of its packet is delivered. Whether the player is allowed
to do what the message asks is still the game's check to make.

`On` returns a function that disconnects the listener. A listener may yield,
and the listeners after it do not wait for it.

An event sent by the server has three ways to send it:

```luau
Network.Game.Pong.Fire(player, sentAt)
Network.Game.Pong.FireAll(sentAt)
Network.Game.Pong.FireList({ playerA, playerB }, sentAt)
```

A player can be sent to once their client has finished starting. To act at
that moment, register a callback before `Start`:

```luau
Network.OnPlayerReady(function(player: Player)
	Network.Game.Pong.Fire(player, os.clock())
end)
```

## Use it on the client

```luau
local Players = game:GetService("Players")

local Network = require(Players.LocalPlayer.PlayerScripts.Client.network)

Network.Game.Pong.On(function(sentAt: number)
	print(`round trip took {os.clock() - sentAt} seconds`)
end)

local started, reason = Network.StartAsync()
if not started then
	warn(`the network did not start: {reason}`)
	return
end

Network.Game.Ping.Fire(os.clock())
```

`StartAsync` yields until the server has accepted the client, and returns
`false` with a reason if it did not. `ProtocolMismatch` means the client and
the server were built from different schemas. [Startup](spec/runtime.md#client)
lists the other reasons.

## When a send is refused

`Fire` does not throw for things that happen in a running game. It returns
`true` when the message was accepted for sending, or `false` and a reason:

```luau
local sent, reason = Network.Game.Pong.Fire(player, sentAt)
if not sent and reason == "QueueFull" then
	-- This player is not keeping up with what they are being sent.
end
```

The reasons are `NotReady`, `Closed`, `Disconnected`, `QueueFull` and
`TooLarge`. Each is also in `Network.Error`, so the test above can be written
`reason == Network.Error.QueueFull`. [Results](spec/runtime.md#results) says what each one means, and
what `FireAll` and `FireList` return when only some players could be sent to.

A value the schema does not allow, such as a number out of a field's range, is
a bug in the calling code. `Fire` throws for those.

## Reliable and unreliable events

An event is reliable unless it says otherwise:

```text
event Moved {
    from: server,
    delivery: unreliable,
    data: (id: u16, position: Vector3),
}
```

Reliable events sent in the same frame travel together and arrive in the order
they were sent. Unreliable events are sent at once, each on its own, and can be
lost or arrive out of order.

An unreliable event that is fired many times a frame, one message for each
moving entity for example, is cheaper to send together:

```text
event Moved {
    from: server,
    delivery: unreliable,
    batch: true,
    data: (id: u16, position: Vector3),
}
```

A batched event waits for the end of the frame and shares a packet with the
others. In the [benchmarks](../bench/results/2026-12-13/README.md#batched-unreliable-events)
that took about half of the time off sending and receiving 1,000 such
messages a second. The price is that a lost packet loses everything in it.
Leave `batch` off for an event fired once a frame, where there is nothing to
share a packet with.

Reliable and batched events go out once per frame. To decide the moment
yourself, set `flush = "manual"` under `[runtime]` in `frit.toml` and call
`Network.Flush()`.

## What Frit checks, and what it leaves to you

Before a listener on the server runs, Frit has checked that the packet is
well formed, that every value fits the schema, and that the player is within
the limits on how much they may send. A packet that fails is dropped whole,
and no listener sees any of it. The one exception is an event's own `rate`,
which drops that event's messages and nothing else.

Frit cannot tell whether a message should have been sent. A well-formed
`Equip` for an item the player does not own passes every check. Ownership,
cooldowns, distances and anything else about the game's rules are still the
listener's job, as they are with a plain `RemoteEvent`. The
[threat model](spec/threat-model.md) has the full list.

A client event with no `rate` may arrive 60 times a second from each player.
Messages over the rate are dropped. Give an event its own rate in the schema:

```text
event Equip {
    from: client,
    rate: 5/s,
    data: (itemId: u32),
}
```

The count is also how many can arrive at once. `rate: 30/3s` allows the same
10 a second on average as `rate: 10/s`, but takes 30 together where the other
takes 10. Give an event that is fired in bursts a longer period.

A `Fire` in every frame runs at the player's frame rate, which can be 144 or
240 a second. Send at a fixed interval instead. Besides its own rate, such an
event uses up what the player's other messages share.

A player also has budgets for everything they send, in packets, bytes and
messages. Half of each is kept for reliable messages, so unreliable events
sent too often lose some of their own messages and none of the reliable ones.
Reliable messages over a budget wait on the client and arrive later, in order:
by default a client sends 24 KB at once and then 32 KB a second. If you call
`Network.Flush()` yourself, everything goes at once, and what is over a budget
is lost.

A message that waits holds up every reliable one fired after it, small events
and requests too, and a request's timeout runs meanwhile. What waited then
arrives together and can be over a `rate` it was fired within: ten messages a
second that waited for two seconds are 20 at once. `rate: 10/s` drops half of
them, although `Fire` returned `true` for each, and `rate: 30/3s` takes them
all. To avoid the wait, send something large
[in parts](recipes.md#send-a-lot-without-holding-up-the-rest).

The default rate and what the server takes from one player in a second, in
packets, bytes and messages, are set under `[budgets]` in `frit.toml`. The
[configuration reference](spec/project.md#configuration) lists them.

## See what is sent and what is lost

Both sides count what they send, receive and drop, and `Network.Counters()`
returns the counts so far. On the server:

```luau
local counters = Network.Counters()
print(counters.SentBytes, "bytes sent")
print(counters.DroppedMessages.RateLimited["Inventory.Equip"] or 0, "over the rate")
```

`Network.PlayerCounters(player)` has what came from one player. On the client,
`QueuedBytes` is what waits to be sent. The counts never start over, so for a
minute of play subtract what they were when it began. The
[reference](spec/runtime.md#counters) lists them all.

## When something does not work

- `StartAsync` returns `Timeout`. The server did not call `Network.Start()`
  within 10 seconds of the client's call.
- `StartAsync` returns `ProtocolMismatch`. The server and the client were
  built from different schemas. Run `frit build` and sync both sides.
- `Fire` returns `NotReady`. On the client, `StartAsync` has not returned yet.
  On the server, that player's client has not finished starting. Use
  `OnPlayerReady`.
- A listener on the server is not called. The client is over a limit, or what
  it sent does not fit the schema. Frit logs a summary of what it rejected,
  prefixed with the scope name, at most once every 10 seconds, and
  `Network.Counters()` has the reasons.
- `frit build --locked` or `frit verify` fails in CI. The committed lockfile
  or generated modules do not match the schema. Run `frit build` and commit
  the result.

## Next

- [Moving from Zap](migrating-from-zap.md), for a game that uses Zap today.
- [Recipes](recipes.md): requests, sending to some players, many moving
  things, one namespace for each system, CI and tests.
- [Schema language](spec/schema.md): structs, enums, unions, arrays, optional
  values, imports and the size rules.
- [Project and output](spec/project.md): every `frit.toml` key and what each
  generated file holds.
- [Runtime behavior](spec/runtime.md): the limits on what a client can send
  and how to change them.
- [Diagnostics](diagnostics.md): the compiler's error codes.
