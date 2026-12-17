# Changelog

What each release changed, newest first.
[Versions and compatibility](docs/versioning.md) says what a release may
change.

## Unreleased

Fixes to `v0.1.0`. The generated modules change for every schema, so run
`frit build` after upgrading. Message IDs and fingerprints stay as they are.

The runtime:

- A reliable queue that never drains no longer keeps every Instance reference
  it has sent, and the last one sent goes with its frame.
- `FireList` refuses a list with a metatable before reading it.
- A wait for readiness whose thread was closed no longer stops the others.
- A message sent exactly one period after the last is inside its `rate`.

The compiler:

- A schema that shrinks under 65 or 513 messages no longer leaves empty
  directories, which Rojo turned into folders with the names of modules.
  `frit verify` reports the ones an earlier build left.
- Modules of an earlier build are found without the manifest, so that they are
  deleted, and IDs are not given out again when the lockfile is missing.
- `E0703` for a lockfile or manifest at the path of a directory another path
  needs, which failed halfway through a build.
- `frit init` writes nothing when the schema has no place to go.

The test build:

- An error thrown after a call or a wait returns is thrown by `Memory.Step` or
  `Memory.Settle`. It was lost, and the reply was counted as late.
- Listener slots are reclaimed by the test's clock.

## v0.1.0

The first release. Schema language version 1, wire format version 2.

- The `init`, `build`, `check`, `verify` and `inspect` commands. `build`
  takes `--locked`, `--watch`, and `--resolve ours` or `--resolve theirs` for
  a lockfile that a merge left in conflict.
- Reliable and unreliable events, with `batch: true` to hold an unreliable
  event for the flush. `Fire`, `FireAll` and `FireList`, which also takes a
  set, and `Network.Except`.
- Client-to-server requests: `CallAsync` on the client, `Handle` on the
  server, a timeout and a typed result.
- Structs, enums, tagged unions, optionals, bounded arrays, strings and
  bytes, declared maps and sets, the Roblox datatypes `Vector2`, `Vector3`,
  `Color3`, `CFrame`, `BrickColor` and `DateTime`, and Instance references.
- The handshake, which refuses a client built from another schema, and
  `WaitUntilReadyAsync` for client code that does not start the network.
- The server's limits on what a client can send: a rate for each event over
  any period from a second to an hour, budgets for each player and bounds on
  decode cost. `Network.Error` names the reasons a send or a call is refused.
- A lockfile that keeps message IDs, a manifest, and output that is the same
  for the same input.
- A test build that runs the generated server and client against each other
  outside Roblox.
