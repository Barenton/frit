# Changelog

What each release changed, newest first.
[Versions and compatibility](docs/versioning.md) says what a release may
change.

## v0.4.0

The generated modules change for every schema, so run `frit build` after
upgrading. Message IDs and fingerprints stay as they are. A project stops
building if it has a namespace named `Counters` or `PlayerCounters`, or a file
or directory that the compiler now refuses.

Generated code:

- `Network.Counters()` returns what a side has sent, received and dropped, by
  reason and by message, what waits in its queues, and how long its flushes
  took. On the server, `Network.PlayerCounters(player)` returns what came from
  one player ([runtime behavior](docs/spec/runtime.md#counters)). A namespace
  can no longer be named `Counters` or `PlayerCounters`.
- The server's log says which budget a packet was over: `PacketBudget`,
  `ByteBudget`, `MessageBudget`, `DecodeBudget` or `InstanceDecodeBudget`, where
  each was `RateLimited`. A reply that finds the queue full is logged with the
  name of its request and no longer as `ReplyDropped`, and a message over its
  `rate` is not logged when its whole packet is dropped.

The compiler:

- A file in an output directory that Rojo would give the name of a generated
  module, such as `Shop.server.luau` or `Shop.json` beside `Shop.luau`, is now
  refused with `E0705`, as `Shop.lua` and a directory `Shop` already were.
  `frit build` and `frit verify` used to pass, and a `require` of the module
  could then find the other file.
- On a disk that ignores letter case, a directory that differs from one of
  Frit's only by case, such as `runtime/` for `Runtime/`, is refused with
  `E0705` unless it holds nothing but Frit's modules. They used to be written
  there, under a name that the generated code does not look for.
- `frit diff --against <manifest>` prints what changed since another build:
  messages added, removed and changed, the types that changed them, and
  limits, apart from what does not change the fingerprint, such as rates and
  budgets ([comparing builds](docs/spec/project.md#comparing-builds)). It reads
  the manifests of every release so far.

## v0.3.2

Fixes to `v0.3.1`. The generated modules change for every schema, so run
`frit build` after upgrading. Message IDs and fingerprints stay as they are.

Generated code:

- Unreliable events sent at once could use up a player's budgets, and the
  server then dropped the player's reliable messages and requests too. Two such
  events a frame were enough to lose most of them. The server now keeps half
  of each of a player's budgets for reliable packets. A burst of unreliable
  messages therefore has half of what it had.
- The client's automatic flush kept to the server's packet budget only. A burst
  of reliable messages over the byte, message or decode budget was sent at once
  and the server dropped part of it. The client now keeps to all four, and what
  is over them waits and arrives in order. By default a burst of more than
  24 KB, or 180 messages, takes longer to arrive than it did.
- Several packets in one flush are each counted against the packet budget,
  where they counted as one.
- A type or a request's `returns` with many fields and an array nested very
  deep, such as 128 fields and 24 levels, generated a decoder with more locals
  or registers than Luau allows, and the module did not compile. Such a field
  is now read in a function of its own. The code of schemas far from those
  limits stays as it is.

## v0.3.1

Fixes to `v0.3.0`. The generated modules change for every schema, so run
`frit build` after upgrading. Message IDs and fingerprints stay as they are.

Generated code:

- When a player's messages used up their own byte allowance for a frame and the
  server's shared one at the same time, the next frame started with that player
  again instead of the first one left out. Players who joined could also be
  served before those who already waited.

Test builds:

- An error in the function given to `Memory.AddPlayer` no longer keeps the
  other packets of the frame from arriving, and a frame refused inside another
  is thrown once instead of by the next frame too.
- A packet keeps the instances it was sent with when the test changes the list
  afterwards.
- A player who left is no longer held by the test build, and `Memory.Step` no
  longer counts packets for one.

## v0.3.0

Faster receiving of messages with more than three arguments, and test builds
that can bring in players without a client. Nothing a project wrote has to
change: schemas, `frit.toml`, the generated API, message IDs, fingerprints and
the wire format stay as they are. The generated modules change for every
schema, so run `frit build` after upgrading.

Generated code:

- A message of more than three arguments is decoded into a list the transport
  reuses, instead of a new table for each message, so receiving one takes less
  time and leaves no table behind. Messages of up to three arguments are
  decoded as before.

Test builds:

- `Memory.AddPlayer(receive)` brings in another player, which has no client:
  the test sends its packets and is given what the server sends it. A test can
  have the server handle many players.
- `Memory.Step` and `Memory.Settle` throw when they are called from inside a
  frame, such as from a listener. The packet being delivered was replaced by
  the next one, so the rest of it was lost and the link then failed.

## v0.2.1

Fixes to `v0.2.0`. The generated modules change for every schema, so run
`frit build` after upgrading. Message IDs and fingerprints stay as they are.

- A client with a high frame rate no longer loses reliable messages. It sent a
  packet in every frame that had a message, so at 144 frames a second it could
  pass the server's packet budget with traffic that is fine at 60. The client
  now holds a flush back when it would go over.
- A namespace can be renamed by letter case alone, such as `Ui` to `UI`, on
  Windows and macOS. `frit build` took its own modules for somebody else's and
  stopped.
- Calls that are waiting for a reply when the client closes return in the
  order they were made.

## v0.2.0

Fixes to `v0.1.0`. The generated modules change for every schema, so run
`frit build` after upgrading. Message IDs stay as they are. The fingerprint
changes only for a schema with `returns: ()`.

Generated code:

- A request and an event named like its reply, such as `Find` and `FindReply`,
  no longer replace each other's codecs.
- `returns: ()` has a fingerprint of its own. It decodes at another cost than
  a request without `returns`, and the handshake could not tell the two apart.
- A namespace of more than 64 messages exports the types of its requests, as a
  smaller one does.
- A side that receives nothing type checks in a schema of more than 512
  messages. So do a tuple in `returns` with an enum in it, a namespace named
  like the local for another one's types, and arguments such as `_limit`.
- What a handler returns for a tuple has to be a table without a metatable.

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
- What a request returns has the limits of an argument: 32 levels, types from
  96 namespaces, and 128 fields in a tuple.
- `E0415` also for an alias with the name of an Instance class.
- Declarations too large to count no longer overflow.
- Float bounds in the manifest are written so that a schema can use them.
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
