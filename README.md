# Frit

Frit is a networking compiler for Roblox. You describe your events and
requests in a small schema language, and Frit generates typed, strict Luau
modules that send and receive them through one shared pair of remotes,
serialized with `buffer`.

It is meant to stay small. Frit handles the transport boundary: encoding,
validation, batching and lifecycle. It is not a replication framework and does
not make decisions about your game's architecture.

## Install

With [Rokit](https://github.com/rojo-rbx/rokit):

```sh
rokit add Barenton/frit@0.4.0
```

Or download the archive for your system from the
[releases](https://github.com/Barenton/frit/releases), or build from source
with `cargo install --path .`. The [guide](docs/guide.md#install) has the
details.

## A first look

A schema names what the two sides can say to each other. The
[schema language](docs/spec/schema.md) has the details.

```text
namespace Inventory

struct Item {
    id: u32,
    amount: u16,
}

event Equip {
    from: client,
    data: (itemId: u32),
}

event Updated {
    from: server,
    data: (items: Item[0..128]),
}
```

`frit init` writes a starting `frit.toml` and schema, and `frit build`
generates a module for the server and one for the client. The server then
reads:

```luau
local Network = require(ServerScriptService.Server.network)

Network.Inventory.Equip.On(function(player: Player, itemId: number)
	-- itemId is already known to be a u32, and the player to be within the event's rate.
end)

Network.Start()
```

The [guide](docs/guide.md) walks through a whole project, and the
[recipes](docs/recipes.md) answer what a game usually needs next.

## What it does

- Reliable and unreliable events in both directions, with `FireAll`,
  `FireList` and `Network.Except` on the server. An unreliable event can set
  `batch: true` to share a packet with others sent in the same frame.
- Client-to-server requests: `CallAsync` on the client, `Handle` on the
  server, with a timeout and a typed result.
- Structs, enums, unions, optionals, bounded arrays, strings and
  bytes, declared maps and sets, Roblox datatypes and Instance references.
- A handshake that refuses a client built from another schema.
- Limits on what a client can send: a rate for each event, budgets for each
  player and bounded decoding. A malformed or oversized packet is rejected
  before any listener runs.
- [Counters](docs/guide.md#see-what-is-sent-and-what-is-lost) on both sides of
  what was sent, received, queued and dropped, and why.
- A lockfile that keeps message IDs where they are when unrelated messages
  are added or removed.
- Output that is byte-for-byte reproducible, split by namespace, and
  self-contained: there is no runtime package to install. It passes StyLua
  and Selene and type checks under both of Luau's solvers.
- A [test build](docs/testing.md) that runs the generated server and client
  against each other outside Roblox.
- The `init`, `build` (with `--locked` and `--watch`), `check`, `verify`,
  `inspect` and `diff` commands.

Coming from Zap, read [moving from Zap](docs/migrating-from-zap.md), which
maps one onto the other and lists what Frit leaves out on purpose.

## Performance

The [benchmarks](bench/README.md) compare Frit with Zap, Blink and BlinkBlox.
Blink and BlinkBlox are separate tools, and the figures below name the one
they were measured against.

Zap and Blink send every unreliable message as its own packet, which is also
Frit's default. Sent that way, Frit costs about what Zap and Blink do.

BlinkBlox puts unreliable messages in a shared packet, and a Frit event does
the same with `batch: true`. On a workload of mixed traffic with its busy
unreliable events batched, Frit's server script time was 5% below BlinkBlox's
with one client and 5 to 8% above BlinkBlox's with eight. Its client time was
11 to 13% below BlinkBlox's, and it sent slightly less data than BlinkBlox.
Without batching, Frit takes over one and a half times as long on that
workload.

The [performance notes](docs/performance.md) say where the time goes.

## Status

`v0.4.0` is the latest release, and the [changelog](CHANGELOG.md) lists what
each one changed. Frit is not at 1.0: the schema language and the wire format can
still change between releases, and
[versions and compatibility](docs/versioning.md) says how. The generated
modules pass their [tests](tests/README.md) in Roblox Studio.

## Documentation

| Page | Covers |
| --- | --- |
| [Guide](docs/guide.md) | Installing Frit and adding it to a game |
| [Recipes](docs/recipes.md) | Short answers to common needs |
| [Testing without Roblox](docs/testing.md) | The test build |
| [Moving from Zap](docs/migrating-from-zap.md) | What maps onto what, and what does not |
| [Diagnostics](docs/diagnostics.md) | The compiler's error and warning codes |
| [Specification](docs/README.md) | The schema language, wire format, runtime and threat model |

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) says how to build, test and send a change.
To report a vulnerability, see [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE)
