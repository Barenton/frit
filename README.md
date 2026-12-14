# Frit

Frit is a networking compiler for Roblox. You describe your events in a small
schema language, and Frit generates typed Luau modules that send and receive
them through one shared pair of remotes, serialized with `buffer`.

It is meant to stay small. Frit handles the transport boundary: encoding,
validation, batching and lifecycle. It is not a replication framework and does
not make decisions about your game's architecture.

## Status

Frit is in development. `v0.1.0` is the first release, and what is described
here that came after it is on `main` until the next one. The compiler has the
`init`, `build`, `check`, `verify` and `inspect` commands. It generates reliable and unreliable events,
client-to-server requests, the protocol handshake and the server's limits on
what a client can send. The
[guide](docs/guide.md) walks through a first project, the
[recipes](docs/recipes.md) answer what a game usually needs next, and
[versions and compatibility](docs/versioning.md) says what a release may
change. A project can also ask for a
[test build](docs/testing.md), which runs the generated server and client
against each other outside Roblox.

The generated modules pass their [tests](tests/README.md) in Roblox Studio and
have been type checked under both of Luau's solvers, including a schema of a
thousand events in twenty namespaces. They have been measured against
existing tools on the [benchmarks](bench/README.md). Frit costs about what
Zap and Blink do. Where many unreliable messages are sent and those events
are marked `batch: true`, its server script time was 5% below BlinkBlox's
with one client and 5 to 8% above with eight, its client time was 11 to 13%
below, and it sent slightly less data. Without batching it takes over one
and a half times as long. On a live server the same workload delivered every
message, with latency and client time inside the budget and server time too
variable between servers to judge. The [specification](docs/README.md) is a draft, so the schema
language and the wire format can still change.

## Design goals

- Generated output is byte-for-byte reproducible, so rebuilding an unchanged
  schema produces no diff.
- Output is split by namespace instead of one large module per side, with a
  single transport shared between them.
- Message IDs are kept in a lockfile and stay put when unrelated messages are
  added or removed.
- Decoding is bounded. Malformed or oversized packets are rejected before any
  handler runs.
- Generated code is self-contained strict Luau with no runtime package to
  install.

## Example schema

A schema looks like this. The [schema language](docs/spec/schema.md) has the
details.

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

## Roadmap

1. Specification and baseline: grammar, wire format, failure semantics and
   benchmark fixtures. Done.
2. Compiler foundation: parser, semantic checks, lockfile and deterministic
   generation. Done.
3. First playable transport: reliable and unreliable events running in Studio.
   Done.
4. Public beta: protocol handshake, `verify` and `watch`, docs and release
   binaries. Done: `v0.1.0` is the first release, with binaries for
   Linux, macOS and Windows.
5. 1.0: client-to-server requests, Instance references and migration guides.
   Requests and references are done, and there is a guide for
   [moving from Zap](docs/migrating-from-zap.md).

## License

[MIT](LICENSE)
