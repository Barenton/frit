# Protocol identity

This document specifies how messages get their IDs, how those IDs stay stable
in the lockfile, and how the protocol fingerprint is computed. It
[can change](../versioning.md#between-releases) before 1.0.

Two things are kept apart on purpose. A stable ID means a message keeps its
number while unrelated messages come and go. It does not mean two different
versions of a schema can talk to each other. Version 1 has no compatibility
between versions at all: both sides must have the same fingerprint.

## Lockfile

The lockfile records the ID of every message the schema has ever had. It lives
at the path set by `lockfile` in `frit.toml`, is written by `frit build`, and
belongs in source control whether or not generated code is committed.

```toml
# Written by frit. Commit this file.
version = 1
next = 20

[messages]
16 = "Inventory.Equip"
17 = "Inventory.Updated"
19 = "Combat.Hit"

[retired]
18 = "Inventory.Dropped"
```

The format is a subset of TOML with a fixed shape: the comment line, `version`
and `next`, then the `[messages]` and `[retired]` tables, each sorted by ID in
ascending numeric order, with one blank line between sections, LF line endings
and a final newline. A file that differs from this only by CRLF line endings
is treated as this, and is left as it is: Git writes those on Windows unless
`.gitattributes` says otherwise. The compiler writes exactly this and nothing else, so the
file's bytes depend only on its contents.

`[messages]` maps each ID to the fully qualified name of a message in the
schema. `[retired]` lists IDs that belonged to messages since removed. `next`
is the ID the next new message will get, a whole number from 16 to 65,536.
Every ID from 16 up to but not including `next` appears exactly once, in one
table or the other. After `version`, the compiler checks `next` before it
looks at anything else in the file.

When reading, the compiler accepts any TOML file with these keys and tables,
whatever its ordering, comments or line endings. A table that is left out is
read as empty. IDs are written in decimal without leading zeros, and names are
fully qualified message names. Anything else in the file is an error. A file that is valid but not in the canonical
form above counts as a pending change: `frit build` rewrites it,
`frit build --locked` and `frit verify` fail, and `frit check` reports a
warning.

### Allocation

On each build the compiler compares the schema's messages with `[messages]`:

- A message that is already listed keeps its ID.
- A message that is not listed gets the ID in `next`, which then increases by
  one. A new lockfile starts with `next = 16`. When a build adds several
  messages, they are numbered in ascending byte order of their fully qualified
  names.
- A listed message that is no longer in the schema moves to `[retired]`.

An ID is never reused. A message that is removed and later added back gets a
new ID, and its old entry stays retired. A name can therefore appear several
times in `[retired]`, and in `[retired]` and `[messages]` at once.

Renaming a message is a removal and an addition: the old ID is retired and the
new name gets a fresh one. Since version 1 requires both sides to match
exactly, nothing is lost by this, and it keeps a rename visible in review as a
change to the lockfile.

IDs run out after 65,520 allocations, when `next` reaches 65,536. A lockfile
in that state is valid. Adding another message to the schema is an error, and
the compiler does not wrap around.

### When the lockfile can change

`frit build` updates the lockfile when the schema's messages changed.
`frit build --locked` and `frit verify` never write it. They fail if it
would change, which is what CI should run.

`frit check` reads the lockfile and reports problems but never writes. With
no lockfile and no previous output, it checks the schema as a first build
would see it.

### Errors

| Situation | Result |
| --- | --- |
| No lockfile and no previous output | `frit build` creates it. |
| No lockfile, but the manifest or a generated module exists | Error from every command, `check` and `inspect` included. The IDs in that output cannot be recovered by guessing. Restore the lockfile from source control. |
| The file does not parse, or `version` is unknown | Error. |
| `next` missing, not a whole number, or outside 16 to 65,536 | Error. |
| An ID below 16, at or above `next`, or listed twice across both tables | Error naming the entries. |
| An ID between 16 and `next` that is in neither table | Error naming the missing IDs. An entry was deleted, and allocating around the gap would renumber a message or reuse a retired ID. Restore the entry from source control. |
| The same name twice in `[messages]` | Error naming the entries. |
| A name that is not a fully qualified message name, or an ID with leading zeros | Error. |

### Merge conflicts

Two branches that each allocate an ID will usually pick the same one, and Git
reports a conflict in the lockfile. Every command then fails with `E0608`,
because the file does not say which branch's IDs are in use: a server that is
already running was built from one of them.

`frit build --resolve ours` and `frit build --resolve theirs` settle it, with
Git's meaning of the two words. In a merge, `ours` is the branch that was
checked out and `theirs` the one merged in. In a rebase, `ours` is the branch
rebased onto and `theirs` the commit being replayed. Name the side that has
been released, or either one if neither has.

- Every entry of the named side stays where it is, active or retired.
- An entry of the other side at an ID the named side never reached stays too.
  If the named side already lists its message, the entry is kept as retired.
- An entry of the other side at an ID the named side uses is left out. Its
  message, if the schema has it, gets a new ID as any new message does.
- `next` is the larger of the two.

The build then goes on as usual and writes the lockfile, the modules and the
manifest. Both sides have to be valid lockfiles, and `--resolve` for a
lockfile without a conflict is an error. Schema files in conflict are the
project's to merge first.

A manifest in conflict needs nothing: it is build output, and `frit build`
replaces it.

A merge can also succeed and leave one ID listed twice, which is an
[error](#errors) with no sides to choose from. Resolve that by hand:

1. Set `next` to the larger of the two branches' values.
2. Keep both entries. Leave one at the contested ID, give the other the ID in
   `next`, and add one to `next`.
3. Run `frit build`, which regenerates the code that uses the moved ID.

When one of the two entries is retired, move that one, since nothing refers to
a retired ID. When both are active, move the one that has not been released.

## Fingerprint

The fingerprint identifies the contract that generated code was built from,
down to the names that code uses. Renaming an event argument changes no bytes
on the wire, but it changes the generated signatures on both sides, and it
changes the fingerprint. That is intended: a match means both sides came from
the same schema, not merely from compatible ones.

The client sends it in the handshake, and the server refuses a client whose
fingerprint differs. It is compatibility metadata, not a secret and not
authentication: it ships in client code, and anyone can send it.

It covers everything that determines which bytes are valid, what they decode
to and how generated code names it:

- the wire version
- the size limits both sides must agree on
- each message's ID, fully qualified name, sender, delivery mode and payload
- the full structure of every type used, including bounds, ranges, and the
  names of fields, variants and arguments

It leaves out everything else: comments, formatting, file layout, import
structure, the names of structs, enums, unions and aliases, rates, `batch` and
timeouts.
Changing any of those leaves the fingerprint as it was.

### Computing it

The fingerprint is the first 16 bytes of the SHA-256 digest of a canonical
description of the protocol. Tools print it as 32 lowercase hex digits.

The description is UTF-8 text. Every line ends with LF, including the last.

```text
frit-wire 2
limits 960 16384 65539 256 1024 32768 262144
type 0 {id:u32,amount:u16}
message 16 Inventory.Equip client reliable (itemId:u32)
message 17 Inventory.Updated server reliable (items:#0[0..128])
message 19 Combat.Hit client unreliable (target:u16,at:Vector3)
```

The first line is `frit-wire` and the wire version. The second is `limits`
followed by seven decimal numbers: the unreliable packet limit in bytes, then
the reliable packet limit in bytes, the frames-per-packet limit and the
per-packet decode cost limit, each given first for packets to the server and
then for packets to the client. These are the effective values, after any
limit that depends on the schema has been worked out. A sender splits its
batches by these numbers and a receiver enforces them, so the two sides must
hold the same values. `type` lines follow, then `message` lines
in ascending ID order.

Structs, enums and unions are written once as numbered `type` lines and
referred to as `#n` afterwards. A type is identified by its written form, not
by its declaration: two structs with the same fields in the same order are the
same type here and share one line. Numbers start at 0 and are assigned by
walking the messages in ascending ID order, and each message's arguments in
order, depth first. Inside a type the walk follows declaration order: a
struct's fields, a union's variants and each variant's fields, going through
arrays and optionals to what they contain. A type gets the next number when
the walk finishes it for the first time, so a type line only refers to lower
numbers. `type` lines are written in
number order. Aliases are replaced by their targets and never appear.

Integers are written in decimal with no leading zeros and no plus sign, and
zero is always `0`.

The walk, like the size and decode cost calculations, works on the resolved
type graph and computes each declared type once. Expanding every use of a type
in place can take exponential time on nested unions and is not a valid way to
implement it.

Type expressions are written without spaces:

| Type | Written as |
| --- | --- |
| Scalar | `bool`, `u8`, `f32` and so on |
| Scalar with a range | `u8(0..35)`. Both ends are always written, filling in the type's own limit where the schema left one out. A range equal to the type's full range is not written. |
| Float range ends | 16 lowercase hex digits of the value's IEEE 754 double bit pattern, as in `f32(0000000000000000..3ff0000000000000)`. For `f32` the value is the end after rounding to single precision. Negative zero is written as positive zero. |
| String, bytes | `string(0..255)`, `bytes(0..1024)`, always with both bounds |
| Array | `T[4]`, `T[0..128]`, always with both bounds for a bounded array. `T[4]` and `T[4..4]` stay distinct. |
| Optional | `T?` |
| Struct | `{name:T,name:T}` |
| Enum | `enum(A,B,C)` |
| Union | `union(A{name:T},B)` |
| Map, set | `map<K,V>(0..64)`, `set<K>(1..32)`, always with both bounds |
| Roblox types | `Vector2`, `Vector3`, `Color3`, `CFrame`, `BrickColor`, `DateTime` |
| Instance reference | `Instance<BasePart>`, or `Instance` for any class |

A message line is `message`, the ID, the fully qualified name, the sender, the
delivery mode and the argument tuple, separated by single spaces. A request's
line goes on with `returns` and what the request returns: a type, a tuple
written as the arguments are, `{}` for a tuple with no fields, or `()` for
nothing. Its timeout is not in the line.

Two schemas with the same description always have the same fingerprint, on any
platform and compiler build, because the description contains no paths, no
timestamps and nothing derived from iteration order.
