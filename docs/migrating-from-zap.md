# Moving from Zap

This page maps a Zap 0.6 project onto Frit: the schema, the generated API,
what behaves differently and what has no equivalent. It assumes you have read
the [guide](guide.md).

Frit does not read `.zap` files and has no compatibility mode. The two
protocols are different on the wire, so a game moves all of its messages at
once.

## Project files

| Zap | Frit |
| --- | --- |
| `opt` lines at the top of the schema | [`frit.toml`](spec/project.md#configuration) |
| `opt server_output`, `opt client_output`: one file a side | `output.server`, `output.client` and `output.shared`: a directory of modules each |
| `opt remote_scope` | `runtime.scope` |
| `opt manual_event_loop` and `SendEvents()` | `runtime.flush = "manual"` and `Network.Flush()` |
| `opt types_output` | The types are always in `<shared>/Types/<Namespace>.luau` |
| One schema file, or several joined by a script | An entry file that [imports](spec/schema.md#namespaces-and-imports) the others |
| No lockfile. IDs follow declaration order. | [`frit.lock`](spec/identity.md#lockfile), committed. A message keeps its ID. |

The shared directory has to be mapped where `output.shared_instance` says it
is, in every Rojo project that uses the network.

Zap's output can be used as soon as it is required. Frit's has to be started:
`Network.Start()` on the server and `Network.StartAsync()` on the client, once,
from the script that starts the game. Register listeners first.

## Schema

```zap
type Item = struct { id: u32, label: string.utf8(..32) }

event Equip = {
    from: Client,
    type: Reliable,
    call: SingleAsync,
    data: (slot: u8),
}

funct GetItems = {
    call: Async,
    rets: Item[..64],
}
```

```text
namespace Inventory

struct Item { id: u32, label: string(32) }

event Equip { from: client, data: (slot: u8), rate: 5/s }

request GetItems { from: client, returns: Item[..64] }
```

| Zap | Frit |
| --- | --- |
| `type T = struct { ... }` | `struct T { ... }` |
| `type T = enum { A, B }` | `enum T { A, B }` |
| `type T = enum "kind" { A { ... }, B }` | `union T { A { ... }, B }`. The tag field is always `kind`. |
| `type T = u32` | `type T = u32` |
| `type T = map { [K]: V }` | `type T = map<K, V>(..n)` |
| `type T = set { K }` | `type T = set<K>(..n)` |
| `boolean` | `bool` |
| `string`, `string.utf8` | `string`, which is UTF-8 and at most 255 bytes unless a bound says otherwise |
| `string.binary`, `buffer` | `bytes(n)` |
| `T[]`, `T[..n]`, `T[n]` | `T[..n]`, `T[n]`. A bound is required. |
| `T?` | `T?` |
| `u8(..10)`, `f32(0..1)` | The same |
| `Vector2`, `Vector3`, `Color3`, `CFrame`, `BrickColor` | The same |
| `DateTimeMillis` | `DateTime` |
| `Instance`, `Instance.Player` | `Instance?`, `Instance<Player>?`. Always optional, and on reliable messages only. |
| `type: Reliable`, `type: Unreliable` | `delivery: reliable` (the default), `delivery: unreliable` |
| `funct` with `args` and `rets` | `request` with `data` and `returns` |
| Namespaces | Every file names one |

Every string, byte string, array, map and set has an upper bound in Frit. An
unbounded Zap field needs one chosen for it: the largest value the game means
to send, not the largest that would fit. The compiler uses the bounds to
refuse a message that could not fit in a packet, and the server uses them to
refuse a client that sends more.

An Instance reference is always optional in Frit. The receiver gets `nil`
for an instance it does not have, where Zap's generated code throws for a
field that is not optional.

A map or a set is declared with a name and used by it. Its keys are whole
numbers, strings or enums.

Frit has no `call` property. An event can have any number of listeners, and
each runs in its own thread, so a listener may yield. That covers what Zap's
`SingleSync`, `SingleAsync`, `ManySync` and `ManyAsync` choose between.

## Generated API

| Zap | Frit |
| --- | --- |
| `Net.Equip.Fire(slot)` on the client | `Network.Inventory.Equip.Fire(slot)` |
| `Net.Updated.Fire(player, items)` | `Network.Inventory.Updated.Fire(player, items)` |
| `FireAll(items)` | `FireAll(items)` |
| `FireList(players, items)` | `FireList(players, items)` |
| `FireSet(set, items)` | `FireList(set, items)`: a table with players as its keys is read as a set |
| `FireExcept(player, items)` | `FireList(Network.Except(player), items)` |
| `SetCallback(fn)`, `On(fn)` | `On(fn)`. It returns a function that removes the listener. |
| `GetItems.SetCallback(fn)` on the server | `GetItems.Handle(fn)`. One handler at a time. |
| `GetItems.Call()` on the client | `GetItems.CallAsync()` |

`Fire` and its relatives return `true`, or `false` and a
[reason](spec/runtime.md#results). Nothing is thrown for a condition a running
game can meet.

`CallAsync` does not return the value alone. It returns
`{ Ok = true, Value = ... }` or `{ Ok = false, Error = reason }`:

```luau
local result = Network.Inventory.GetItems.CallAsync()
if result.Ok then
	show(result.Value)
end
```

A call fails when the server has no handler, the handler throws, the client
is over its rate, or no reply comes within the timeout, which is five seconds
unless the request or `frit.toml` says otherwise. Zap's `Call` waits without
limit.

## What behaves differently

- A message sent before the handshake is refused with `NotReady`. On the
  server that means a player who has just joined: send their first state from
  `Network.OnPlayerReady`. On the client it means anything sent before
  `StartAsync` returns. Client code that does not start the network can wait
  with `Network.WaitUntilReadyAsync(seconds)`, which gives up after the time
  it is given.
- The network starts once. `Start` and `StartAsync` throw when called again
  or after `Destroy`, and nothing retries a startup that failed. Tests that
  need a fresh network each time use the [test build](testing.md), or run in
  a new server.
- A message that arrives with no listener is dropped. It is not kept for a
  listener registered later.
- The server limits every client message. One without a `rate` may arrive 60
  times a second from one player, and each player has budgets for packets,
  bytes and decode work. A message over its rate reaches no listener.
  [Limits](spec/runtime.md#limits) has the numbers, and `[budgets]` in
  `frit.toml` changes them.
- A rate limiter written around a Zap callback can usually become a `rate` on
  the message. A rate is a count for a period of 1 second to 1 hour, such as
  `rate: 6/5s`.
- A client built from a different schema is refused at the handshake with
  `ProtocolMismatch`. Under Zap it would misread packets.
- A value that does not fit the schema makes `Fire` throw on the sending side.
  Zap can be told to skip those checks. Frit cannot.

## What has no equivalent

| Zap | In Frit |
| --- | --- |
| `unknown` | Left out on purpose. A value of any type cannot be bounded or checked. See [replacing `unknown`](#replacing-unknown). |
| Unions without a tag, `(A \| B)` | Left out on purpose. Use a `union`. |
| Server-to-client `funct` | Not implemented. Send an event each way. |
| `call: Polling` and `Iter()` | Not implemented. Collect what a listener receives and read it in the loop. |
| `AlignedCFrame`, `vector`, `DateTime` in whole seconds | Not implemented. Use `CFrame`, `Vector3` and `DateTime`. |
| Unbounded strings and arrays | Left out on purpose. |
| `opt write_checks = false` | Left out on purpose. |
| `opt casing` | Not implemented. The API is PascalCase. |
| `opt yield_type = "promise"` or `"future"`, `opt async_lib` | Left out on purpose. `CallAsync` yields and returns a result, with no library to install. |
| `opt typescript` | Not implemented. |
| `opt tooling`, the packet inspector output | Not implemented. |
| `opt disable_fire_all` | Not implemented. |

"Left out on purpose" means the feature conflicts with something Frit
promises: bounded messages, checked values, or generated code with no
dependencies.

## Replacing `unknown`

A Zap field of type `unknown` goes through the engine's own serialization
beside the packet, and the receiver gets whatever was sent. Frit has no such
field, because the server could neither bound its size nor check it before a
listener sees it. What replaces it depends on what the field carried:

| The field carried | Use |
| --- | --- |
| One of a few known shapes | A `union` with a variant for each shape. |
| A table whose keys are not known ahead | A declared `map` with a bound, such as `map<string(32), f64>(..64)`. |
| An argument that is sometimes absent | An optional, `T?`. |
| An Instance of any class | `Instance?`. |
| Data only the game's own code reads, such as a saved blob | `bytes(n)`, written and read with the `buffer` library or a serializer the game already has. The bound still applies. |
| Arguments forwarded for another system, such as an analytics event with any fields | A `union` of the events that exist. If the set is open, a map of names to a `union` of the value types that are allowed. |

```text
namespace Analytics

union Value {
    Number { value: f64 },
    Text { value: string(64) },
    Flag { value: bool },
}

type Fields = map<string(32), Value>(..16)

event Report { from: client, data: (name: string(32), fields: Fields), rate: 10/s }
```

The work this asks for is naming what is sent. In return, a client cannot
send the server a table of a million entries or a value of a type the
listener does not expect.

A field that cannot be given a shape can stay on a `RemoteEvent` of the
game's own beside Frit. Nothing in Frit stops a game from having other
remotes, and nothing in Frit protects them.
