# Project and output

This document specifies the project configuration, the compiler's commands and
the files it writes. It [can change](../versioning.md#between-releases) before
1.0.

## Configuration

A project is a directory that holds `frit.toml`. Every path in the file is
relative to that directory, whatever directory a command is run from.

```toml
entry = "network/main.frit"

[output]
shared = "src/shared/network"
server = "src/server/network"
client = "src/client/network"
shared_instance = "ReplicatedStorage.Shared.network"
```

| Key | Default | Meaning |
| --- | --- | --- |
| `entry` | required | The schema's [entry file](schema.md#namespaces-and-imports). |
| `lockfile` | `frit.lock` beside the entry file | The [lockfile](identity.md#lockfile). |
| `manifest` | `frit.manifest.json` beside the entry file | The [manifest](#manifest). |
| `output.shared` | required | The directory for modules both sides use. |
| `output.server` | required | The directory for server modules. |
| `output.client` | required | The directory for client modules. |
| `output.test` | none | The directory for the [test build](#test-build). Without it there is none. |
| `output.shared_instance` | required | Where `output.shared` is in the place: a service, then the name of each instance below it, separated by dots. |
| `runtime.scope` | `Frit` | The [scope name](runtime.md#network-instances): 1 to 64 letters, digits and underscores. |
| `runtime.flush` | `automatic` | `automatic` or `manual`. See [batching and flushing](runtime.md#batching-and-flushing). |
| `limits.unreliable_packet` | 960 | From 4 to 960. It can be lowered, not raised. |
| `limits.reliable_packet_to_server` | 16,384, or more if the schema needs it | From 4 to 1,048,576. |
| `limits.reliable_packet_to_client` | 65,539 | From 4 to 1,048,576. |
| `limits.frames_to_server` | 256 | From 1 to 65,535. |
| `limits.frames_to_client` | 1,024 | From 1 to 65,535. |
| `limits.decode_cost_to_server` | 32,768 | From 1 to 16,777,216. |
| `limits.decode_cost_to_client` | 262,144 | From 1 to 16,777,216. |
| `budgets.packets_per_second` | 120 | Packets the server takes from one player. From 1 to 10,000. |
| `budgets.bytes_per_second` | 32,768 | Bytes from one player. From 1 to 16,777,216. |
| `budgets.messages_per_second` | 240 | Messages from one player. From 1 to 100,000. |
| `budgets.decode_cost_per_second` | 32,768 | Decode cost spent on one player. From 1 to 16,777,216. |
| `budgets.instance_decode_cost_per_second` | 1,048,576 | Decode cost spent on all players together. From 1 to 1,073,741,824. |
| `budgets.event_rate` | 60 | Times a second a player may send a client event or request that declares no `rate`. From 1 to 10,000. |
| `requests.timeout_ms` | 5,000 | How long a call of a request that declares no `timeout` waits for its reply, in milliseconds. From 1 to 600,000. |
| `requests.pending` | 64 | Calls a client can have waiting for a reply. From 1 to 65,535. |

`limits` holds what both sides compile in, and changing one changes the
[fingerprint](identity.md#fingerprint). `budgets` is the server's policy, and
changing one leaves the fingerprint alone. The four budgets of a player are in
both sides' modules, since they also
[pace the client's flush](runtime.md#batching-and-flushing). Only the server's
hold the other two.
Both are described under [limits](runtime.md#limits). The queue sizes and the
in-flight limits there are not configurable. `requests` is the client's
policy for [requests](runtime.md#requests) and is not in the fingerprint
either.

Server and client modules are in different places in a game, so they cannot
reach the shared modules by a relative path. `output.shared_instance` is the
path they use instead, and it has to agree with the project's Rojo mapping. A
name that is not a Luau identifier is written with brackets, and a name cannot
contain a dot, a double quote, a backslash or a control character. The modules
inside one output directory require each other through `script`, so the
directories themselves can be mapped anywhere.

A path uses `/` as its separator, has no empty, `.` or `..` segment and does
not start with `/`, so it cannot leave the project. An unknown key is an
error, not a warning: a misspelled limit would otherwise be ignored.

The three output directories are reserved for generated files. None of them
may contain another, and the entry file, the lockfile and the manifest must be
outside all three. None of those files may have the path of a directory that
another path needs: `manifest = "src"` is an error with an output in
`src/shared`.

A module in an output directory that starts with the header Frit writes is
Frit's, whether or not a manifest lists it. The build replaces it, or deletes
it when the schema no longer generates it. Any other file there is left alone,
and is an error when it is in the way: at the path of a generated module, or
where Rojo would give it and a module the same name. `Shop.server.luau`,
`Shop.json` and a hand-written file in `Shop/` are in the way of `Shop.luau`.
`Shop.spec.luau`, `Shop.meta.json` and an `init` script beside Frit's modules
are not. These are the names Rojo gives by default: Frit does not read Rojo's
project files, so neither `syncRules` nor the `name` in one counts. In the
[test build](#test-build) only a directory or a `.lua` file with a module's
name is in the way. Where the disk ignores letter case, as Windows and macOS
usually do, so is a directory such as `runtime/`, which the modules of
`Runtime/` would end up in. A directory that a build empties, or an empty one
with the name of a module, is deleted too.

## Commands

| Command | Does |
| --- | --- |
| `frit init` | Writes a `frit.toml` and an example schema in the working directory. It leaves an existing schema alone, and fails without writing anything if `frit.toml` exists or the schema has no place to go. |
| `frit build` | Compiles the schema and brings the generated modules, the lockfile and the manifest up to date. If anything is wrong, it writes nothing. |
| `frit build --locked` | The same, but fails if the lockfile would change. |
| `frit build --resolve ours`, `frit build --resolve theirs` | The same, for a lockfile that a merge left in conflict: [keeps every ID of the named side](identity.md#merge-conflicts). Not with `--locked` or `--watch`. |
| `frit build --watch` | Builds, then builds again whenever the configuration, the lockfile or a schema file changes, until it is interrupted. |
| `frit check` | Compiles the schema in memory and reports diagnostics. It never writes. |
| `frit verify` | Fails if `frit build` would change anything: a generated module that is missing, different or left over, a lockfile that does not match the schema, or a manifest written by another compiler version. It never writes. |
| `frit inspect` | Prints the manifest the schema compiles to on standard output. It never writes. |
| `frit diff --against <manifest>` | Compiles the schema in memory and prints [what changed since another build](#comparing-builds), read from that build's manifest. It never writes. |

Commands other than `init` use the nearest `frit.toml` in the working
directory or above it, or the file named by `--config`.

`--watch` looks at the files a build reads five times a second, and builds
once their contents have stopped changing, so a save that takes several writes
is one build. A file that an import names is watched even while it does not
exist. After each build it prints one line on standard error that says whether
the build succeeded and how many files it is watching. A build that fails
writes nothing, so the modules of the last good build stay in place.

Diagnostics go to standard error. With `--json`, `check` and `verify` print
them on standard output in the
[JSON form](schema.md#diagnostics) instead. `--no-color` turns off color, as
does the `NO_COLOR` environment variable, and color is only used when standard
error is a terminal. A successful command prints nothing else.

| Exit code | Meaning |
| --- | --- |
| 0 | Success. Warnings do not change this. |
| 1 | The schema, the configuration or the output has a problem. |
| 2 | The command line is wrong. |

### Comparing builds

`frit diff` compares the manifest that the schema compiles to with the one
that `--against` names, a path relative to the working directory. It says what
the schema has that the other build did not, and the other way around:

```text
These change the fingerprint:
  added event Shop.Sorted
  removed event Shop.Dropped
  changed event Shop.Equip
    - argument slot: u8
    + argument slot: u16
  changed request Shop.List, through Shop.Item
  changed struct Shop.Item
    + tag: string(0..8)?

These do not change the fingerprint:
  changed event Shop.Equip
    - rate: 5/s
    + rate: 10/s
```

The first part is about what the [fingerprint](identity.md#fingerprint)
covers, so a client of one of the two builds is refused by a server of the
other. It lists messages, the types through which a message changed, the
limits and the wire version. The second part is about what the fingerprint
leaves out: the `rate`, `batch` and `timeout` of a message, and the `runtime`,
`budgets` and `requests` tables.

A line with `-` is the other build's and a line with `+` is the schema's.
Types and settings are written as in the manifest, and the properties of a
message as in a schema file. When arguments, fields or variants that both
builds have come in another order, an `order` line lists them.

- Messages are compared by name, so one with a new name is removed and added.
- A type with a new name and the same fields is no difference. Neither is a
  change to a type that no message uses, to a comment, or to which file
  declares something.
- The `timeout` of a request is the one in effect, as in the manifest. Where it
  is the project's in both builds, a change to it is one line under `requests`.
- Two compiler versions can compute different fingerprints for the same
  schema. When nothing else explains the difference, the two fingerprints are
  shown with the versions they are from.

Nothing is printed when there is no difference, and the exit code is 0 either
way. The text is for people and can change between releases: a tool can read
both manifests instead. A manifest that a shell saved as UTF-16 or with a byte
order mark, as Windows PowerShell does, is read too.

## Generated files

`frit build` writes these, and nothing else:

| File | Contents |
| --- | --- |
| `<shared>/Types/<Namespace>.luau` | The Luau types of one namespace's structs, enums, unions, maps, sets and aliases. Written only for a namespace that declares one. |
| `<shared>/Codecs/<Namespace>.luau` | A reader and a writer for each of those types except aliases. Written only for a namespace that declares one. |
| `<shared>/Messages/<Namespace>.luau` | An encoder and a decoder for each of the namespace's events and requests, and for each request's reply. Written only for a namespace that declares one. |
| `<shared>/Protocol.luau` | The message table, the wire version, the fingerprint, the scope name, the flush mode, the budgets of a player and the compiled limits. |
| `<shared>/Runtime/*.luau` | The parts of the runtime both sides use. They are the same for every schema. |
| `<server>/init.luau`, `<client>/init.luau` | The root module of each side: the lifecycle functions and one field per namespace. |
| `<server>/Transport.luau`, `<client>/Transport.luau` | The side's [network instance](runtime.md#network-instances). |
| `<server>/Link.luau`, `<client>/Link.luau` | Everything the side asks of the engine: its remotes, the players, the frame, timers and the clock. No other generated module touches the engine. |
| `<server>/Routes.luau`, `<client>/Routes.luau` | The decoder for each message the side receives, and on the server each event's rate and the instance's decode budget. |
| `<server>/<Namespace>.luau`, `<client>/<Namespace>.luau` | The namespace's events for that side: `Fire`, `FireAll` and `FireList` for the ones it sends, `On` for the ones it receives. Its requests: `CallAsync` on the client and `Handle` on the server. Written only for a namespace that declares an event or a request. |
| The lockfile | See [protocol identity](identity.md#lockfile). |
| The manifest | See below. |

A game requires the root module of its side:

```luau
local Network = require(ServerScriptService.Server.network)

Network.Inventory.Equip.On(function(player: Player, slot: number)
	Network.Inventory.Dropped.Fire(player, slot, Vector3.zero)
end)
Network.Start()
```

A namespace's module can also be required on its own, as
`ServerScriptService.Server.network.Inventory` here. It is the table the root
module holds under that name, and it shares the root's network instance.
Requiring it starts nothing. The other generated modules are not meant to be
required by a game.

The server and client directories are whole modules, because their root is an
`init.luau`. Map them as directories, and do not put the client directory
where the server one replicates or the other way round. Nothing in the server
directory is needed by a client.

A namespace with more than 64 messages is generated in
[parts](schema.md#namespaces-and-imports). Its three event modules become
directories:

| File | Contents |
| --- | --- |
| `<shared>/Messages/<Namespace>/Part<k>.luau` | The encoders and decoders of the messages in part `k`. |
| `<server>/<Namespace>/Part<k>.luau`, `<client>/<Namespace>/Part<k>.luau` | The events of part `k` for that side. |
| `<server>/<Namespace>/init.luau`, `<client>/<Namespace>/init.luau` | The namespace's public module: one line for each event, and the types of its requests. |

Parts are numbered by ID block, so a namespace's parts need not start at 0 or
be consecutive.

`Protocol.luau` and the two `Routes.luau` hold a few lines for each message of
the whole schema. In a schema with more than 512 messages they become
directories too, split by blocks of 512 IDs:

| File | Contents |
| --- | --- |
| `<shared>/Protocol/Part<k>.luau` | The message table for the IDs of block `k`. |
| `<shared>/Protocol/init.luau` | Everything else `Protocol.luau` holds, and the parts joined into one table. |
| `<server>/Routes/Part<k>.luau`, `<client>/Routes/Part<k>.luau` | The decoders, and on the server the rates, for the IDs of block `k`. Written only for a block with a message that side receives. |
| `<server>/Routes/init.luau`, `<client>/Routes/init.luau` | The parts joined, and on the server its budgets. |

A full part of the message table is about 75,000 characters.

The type module and the codec module of a namespace are not split, because a
type has no ID to place it by. A namespace's types are what bounds them, and a
schema divides them by declaring some in another namespace. `frit build` and
`frit check` warn with `W0701` about any generated module of 200,000
characters or more, which Studio does not take as a script's source.

Generated text is UTF-8 with LF line endings and a final newline. Its bytes
depend only on the schema, the configuration, the lockfile and the compiler
version: not on the machine, the directory the project is in, the time, or
the order files happen to be listed in.

Generated modules are strict Luau that passes Luau's type checker, old solver
and new, and Selene with the `roblox` standard library, without warnings.
They are laid out the way StyLua 2 lays out Luau with tabs, 100 columns and
double quotes, so `stylua --check` accepts them. That is tested for names of
up to 28 characters. Longer ones can make StyLua break a line differently:
the first seen was a field name of 31 characters. A project with such names,
or one that formats or lints with other settings, should leave the output
directories out of both.

StyLua 2.6 has no stable layout for a few function headers: it rewrites each
of two layouts into the other. A function with such a header is generated
under a `-- stylua: ignore` comment.

A types module starts like this:

```luau
--!strict
-- Generated by frit. Do not edit.

local Shared = require(script.Parent.Shared)

export type Item = {
	id: number,
	amount: number,
	kind: Shared.ItemKind,
}
```

Types are written in byte order of their names. A type from another namespace
is reached through a `require` of that namespace's module, which is why the
types of two namespaces
[cannot depend on each other](schema.md#namespaces-and-imports).

### Test build

With `output.test` set, `frit build` writes the modules a second time for a
Luau runtime outside Roblox, where a module is required by the path of its
file and there is no engine. [Testing without Roblox](../testing.md) says how
a test uses it.

| File | Contents |
| --- | --- |
| `<test>/server.luau`, `<test>/client.luau` | The root module of each side. |
| `<test>/server-modules/`, `<test>/client-modules/` | The side's other modules. |
| `<test>/shared/` | The shared modules. |
| `<test>/Memory.luau` | What joins the two sides: the packets in flight, the one player, the clock and its timers. |

Each module has the text of the one it was made from, except that a `require`
names a file and the line that located the shared directory is gone. The two
`Link.luau` are different modules: they return the halves of `Memory` in place
of the engine's remotes. A module that has modules below it, such as a
`Routes` in parts, keeps them in a directory named after it with `-modules`
added, because tools disagree on what a path names when a file and a
directory share it.

`output.test` is an output directory like the other three: it cannot overlap
them or hold a file Frit reads, its files are in the manifest's `outputs`,
and `frit verify` checks them. The test build is not laid out for StyLua: a
`require` of a long path can pass 100 columns.

### Manifest

The manifest records what was generated and from what, as JSON with a fixed
key order and two-space indentation:

```json
{
  "version": 1,
  "compiler": "0.3.2",
  "wire_version": 2,
  "fingerprint": "5f2c9a1e0b7d4c3a8e6f1d2b3c4a5e6f",
  "entry": "network/main.frit",
  "lockfile": "network/frit.lock",
  "sources": ["network/inventory.frit", "network/main.frit"],
  "runtime": { "scope": "Frit", "flush": "automatic" },
  "limits": { "unreliable_packet": 960 },
  "budgets": { "packets_per_second": 120 },
  "requests": { "timeout_ms": 5000, "pending": 64 },
  "types": [
    {
      "name": "Inventory.Item",
      "kind": "struct",
      "source": "network/inventory.frit",
      "fields": [{ "name": "id", "type": "u32" }]
    }
  ],
  "messages": [
    {
      "id": 16,
      "kind": "event",
      "name": "Inventory.Equip",
      "source": "network/inventory.frit",
      "from": "client",
      "delivery": "reliable",
      "batch": false,
      "arguments": [{ "name": "itemId", "type": "u32" }],
      "payload_bytes": { "min": 4, "max": 4 },
      "decode_cost": { "min": 1, "max": 1 },
      "rate": { "count": 5, "per": "second" }
    }
  ],
  "outputs": ["src/shared/network/Types/Inventory.luau"]
}
```

The example is abridged: `limits` holds all seven limits in effect, `budgets`
all six budgets, `requests` the two settings for requests, `types` every
struct, enum, union, map and set, and `outputs` every
generated module. `sources` lists the schema files in byte order.

`types` is in byte order of name. A struct has `fields`, an enum has
`variants` as a list of names, and a union has `variants` that each have a
`name` and `fields`. A map has `key`, `value`, `min` and `max`, and a set has
`element`, `min` and `max`. `messages` is in ascending ID order. A message's `name`
is also where its event is in the generated modules: `Inventory.Equip` is
`Network.Inventory.Equip` on both sides. A type is written as the schema
language writes it, with aliases replaced by their targets, every bound filled
in and declared types by their fully qualified names. `batch` says whether the
event is held for the flush. `rate` is `null` for an event without one. Its `per` is `second`, `minute`, or
another period as a duration, such as `5s` or `1500ms`.

`kind` is `event` or `request`. A request has four more keys after `rate`:

```json
"returns": "Inventory.Item[0..128]",
"timeout_ms": 5000,
"reply_bytes": { "min": 5, "max": 2565 },
"reply_decode_cost": { "min": 2, "max": 643 }
```

`returns` is a type, a list of fields for a tuple, or `null`. `timeout_ms` is
the timeout in effect, the project's when the request declares none. The
smallest reply is one that carries a status and no value. `arguments`,
`payload_bytes` and `decode_cost` describe the request as the schema declares
it and as it is sent, so the sizes include the call number and `arguments`
does not.

`source` is the file a type or a message is declared in. It has no line: a
line would change with any edit above it, and the manifest would then be out
of date after a change to a comment.

`outputs` lists the generated modules in byte order, without the lockfile and
the manifest itself. With this, a tool can read the whole contract from the
manifest and does not have to read a schema file or a generated module.

Keys may be added in later compiler versions without changing `version`. A
change to the meaning of an existing key changes it.

### Ownership

Frit overwrites and deletes only files it wrote. A file is Frit's own when
the manifest on disk lists it in `outputs` and it lies inside one of the
output directories. A module in one of them that begins with the two lines
every generated module begins with is also Frit's to overwrite, so that a
project which does not keep the manifest can still build after its schema
changes. Anything else in those directories belongs to the project and is
left alone. A manifest that a merge left in conflict counts as both of its
sides: it is replaced, and a file either side lists is Frit's own.

- A generated module whose path is taken by a file that is not Frit's own,
  with different contents, is an error. Nothing is written.
- A file that is Frit's own and that the schema no longer generates is
  deleted.
- A file whose contents are already right is not rewritten.
- A path that passes through a symbolic link, or whose directory is taken by a
  file, is an error. That holds for a file to delete and for the lockfile and
  the manifest as much as for a module.
- The lockfile and the manifest cannot share a path with each other, with the
  configuration or with a schema file. A file at the manifest's path that is
  not a manifest is an error.

A build cannot replace several files in one step. It replaces each file by
writing a temporary file beside it and renaming that over it, and it works in
this order: the lockfile, deletions, generated modules, the manifest. If a
build is interrupted, the manifest on disk no longer matches, and
`frit verify` reports it. Running `frit build` again finishes the job, a
first build included, because the lockfile is already there.

When there is no lockfile but the manifest or a generated module exists,
every command that works out IDs stops, as described under
[protocol identity](identity.md#errors).
