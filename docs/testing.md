# Testing without Roblox

A game's tests for its networking usually need Studio, because remotes and
players only exist there. Frit can also write a test build: the same generated
modules, laid out for a Luau runtime outside Roblox, with the server and the
client joined in memory. A test then drives the real transports, codecs,
limits and handshake of both sides in one script.

Ask for it in `frit.toml`:

```toml
[output]
shared = "src/shared/network"
server = "src/server/network"
client = "src/client/network"
test = "tests/network"
shared_instance = "ReplicatedStorage.Shared.network"
```

`frit build` then also fills `tests/network`. Keep that directory out of the
Rojo project: nothing in it belongs in the place.

## A test

```luau
local Client = require("./network/client")
local Memory = require("./network/Memory")
local Server = require("./network/server")

Server.Start()
local started = Memory.Spawn(Client.StartAsync)
Memory.Settle()
assert(started[1] == true, "the client did not start")

local got: number? = nil
Server.Shop.Buy.On(function(player: Player, id: number, amount: number)
	assert(player == Memory.Player)
	got = id * amount
end)

Client.Shop.Buy.Fire(7, 3)
assert(got == nil, "a message waits for the frame")
Memory.Settle()
assert(got == 21)

local reply = Memory.Spawn(Client.Shop.Find.CallAsync, 7)
Memory.Settle()
assert(reply[1].Error == "NoHandler")
```

`server` and `client` are the root modules a game requires, with the same
functions. Code under test that takes the network as an argument can be given
these in its place.

## Memory

`Memory` stands where the engine would be. Nothing moves until a test says so.

| Member | Does |
| --- | --- |
| `Memory.Player` | The one player. The server sees it as already in the game. It is a table with `Name` and `UserId`, and a test can add what its code reads from a player, such as a `GetAttribute` function. |
| `Memory.Step(seconds: number?): number` | Runs one frame: moves the clock on by `seconds`, runs the timers that came due, lets both sides flush, and delivers the packets that were waiting. Returns how many packets it delivered, without those whose sender or recipient had left the game. What listeners send in answer waits for the next frame. A frame cannot run inside another: called from a listener, a callback or a timer, `Step` throws, and so does the frame it was called in, once it is over. |
| `Memory.Settle()` | Runs frames without moving the clock until one passes with nothing to deliver. |
| `Memory.Spawn(callback, ...): Results` | Calls a function that may yield, such as `StartAsync` or `CallAsync`. The table it returns holds what the function returned once it has, and `n` is 0 until then. An error it throws after it has waited is thrown by the `Step` or `Settle` it happened in, once the frame is over. |
| `Memory.Leave()` | Takes the player out of the game, as the server sees a disconnect. |
| `Memory.AddPlayer(receive): Joined` | Brings in another player, which has no client: the test speaks for it. `receive(packet, reliable, references)` is called with each packet the server sends it, in the frame it arrives. An error it throws is thrown by that `Step` or `Settle`, once the frame is over, and if it yields, so does the frame. `Joined.Player` is the player, `Joined.Send(packet, references?)` and `Joined.SendUnreliable(packet)` send raw packets that arrive in the next frame, and `Joined.Leave()` takes it out of the game. Its handshake and everything else it sends are the test's to write, in the [wire format](spec/wire.md). |
| `Memory.Clock(): number` | The clock, in seconds. It starts at 0. |

Time is the test's: a request's timeout, the client's startup deadline and
the server's rates and budgets all read the clock that `Step` moves, so a
test of a timeout takes no real time. A test whose client sends a lot, or in
many frames, has to move the clock too, or the client holds its messages back
to stay inside
[what the server takes](spec/runtime.md#batching-and-flushing).

[`Counters`](spec/runtime.md#counters) works on both sides, so a test can check
that nothing it sent was dropped. A flush takes no time there, since the clock
stands still during a frame.

## What it is not

- One server and one client. Players added with `Memory.AddPlayer` have no
  client, so what they are sent arrives as bytes, and a test of `FireList` or
  `Network.Except` that reads the values needs Studio.
- An unreliable packet always arrives, and in order.
- The two sides share one copy of the shared modules, where a game has one on
  each machine. What both sides report with `warn` therefore comes out
  together.
- The runtime has to provide `warn`, which Lune does. Roblox's datatypes are
  not defined outside Roblox, so a side cannot read a message that carries a
  `Vector3`, a `CFrame`, a `Color3` or another of them. Events without them in
  the same schema work.
- An [Instance reference](spec/schema.md#instance-references) needs an
  instance that passes its class check. Lune's `@lune/roblox` library makes
  ones that do, such as `Instance.new("Part")`. They always arrive, where in
  a game one that the other side does not have arrives as nil.
- Engine behavior is not reproduced: packet size limits enforced by the
  engine, replication order and throttling are Studio's to show.

The files of the test build are listed under
[project and output](spec/project.md#test-build).
