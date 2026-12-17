# Documentation

[Getting started](guide.md) walks through adding Frit to a game. The
specification describes what the compiler and the generated modules do.

## Specification

| Document | Covers |
| --- | --- |
| [Schema language](spec/schema.md) | The `.frit` file format: syntax, types, messages and size rules |
| [Wire format](spec/wire.md) | Packets, frames, control messages and the byte layout of each type |
| [Protocol identity](spec/identity.md) | Message IDs, the lockfile and the protocol fingerprint |
| [Project and output](spec/project.md) | `frit.toml`, the commands, the generated files and the manifest |
| [Runtime behavior](spec/runtime.md) | Startup, handshake, sending, receiving, dispatch, limits and failures |
| [Threat model](spec/threat-model.md) | What Frit defends against and what it leaves to the game |

[Recipes](recipes.md) has short answers to common needs,
[testing without Roblox](testing.md) runs the generated server and client
against each other in one script,
[moving from Zap](migrating-from-zap.md) maps a Zap project onto Frit, and
[versions and compatibility](versioning.md) says what a release may change.

The [diagnostic reference](diagnostics.md) lists the compiler's error and
warning codes. The [performance notes](performance.md) say where the runtime's
time goes, which optimizations were kept or rejected and why, and what is left
to research.

These can change before 1.0. They describe version 1 of the schema language and version 2
of the wire format, and can change until 1.0.

## Open questions

Decisions that depend on measurement or on work that has not started:

- Default limits and rates. The values in
  [runtime behavior](spec/runtime.md#limits) were chosen from what they cost
  the server in Studio. A
  [run with the defaults](../bench/results/2026-12-13/README.md#default-limits)
  delivered every steady workload and refused most of a 500-message burst.
  They have not been tried against a live game's traffic, and the instance's
  decode budget still lets 16 clients acting together hold a frame for about
  45 ms.
- How Frit performs outside Studio. With its busy unreliable events batched
  it is inside its
  [script time budget](../bench/results/2026-12-13/README.md#where-frit-stands)
  in Studio with 1 client and with 8. On a
  [live server](../bench/results/2026-12-13/README.md#on-a-live-server) the
  mixed workload delivered everything, client time and latency were inside
  the budget, and the servers differed from each other by more than the
  tools did. The
  [performance notes](performance.md) list what was tried and what is left.

## Engine behavior

The specification relies on engine behavior that the Roblox documentation does
not spell out. Each point below was checked in Studio, and the
[benchmark notes](../bench/README.md#engine-checks) have the numbers:

- A handler connected to a remote before it is parented receives every call,
  reliable and unreliable.
- An incompressible buffer survives an `UnreliableRemoteEvent` at up to 996
  bytes.
- No handler runs for a remote, reliable or unreliable, after `Destroy` has
  been called on it, and none runs for a player's calls after `PlayerRemoving`
  has fired for that player.
- The [CFrame encoding](spec/wire.md#cframe-rotation) decodes to within a
  millionth of a radian of the original orientation. An encoder built on
  `CFrame:ToAxisAngle()` does not.

These are observations of one Studio version, not guarantees. They have not
been repeated on a live server.
