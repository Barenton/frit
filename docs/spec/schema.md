# Schema language

This document specifies the `.frit` schema language, version 1. It
[can change](../versioning.md#between-releases) before 1.0. The byte layout of
each type is defined in the [wire format](wire.md).

A schema is declarative. It contains no expressions, no conditionals and no
code, and the compiler never reads anything it was not pointed at through an
`import`.

## Source files

Schema files are UTF-8 text with the extension `.frit`. A byte order mark is
an error. Lines end with LF or CRLF. Tabs and spaces are whitespace and have no
meaning beyond separating tokens.

A comment starts with `//` and runs to the end of the line. There are no block
comments.

## Tokens

| Token | Form |
| --- | --- |
| Identifier | `[A-Za-z_][A-Za-z0-9_]*` |
| Integer | an optional `-`, then `0` or a nonzero digit followed by any digits, as in `-12` |
| Decimal | an integer, `.`, and one or more digits, as in `-0.25` |
| Duration | an unsigned integer followed directly by `ms` or `s`, as in `250ms` |
| String | `"..."` with the escapes `\"` and `\\`, used only for import paths |
| Punctuation | `{ } ( ) [ ] , : . .. ? = /` |

The lexer takes the longest token that matches. `//` starts a comment anywhere
outside a string.
A `.` is part of a decimal only when a digit follows it, so `1..10` is an
integer, `..` and an integer. A number cannot be followed directly by a
letter, digit or underscore, apart from the unit of a duration: `5ms` is a
duration, `5msx` and `5x` are errors, and `5/s` is an integer, `/` and an
identifier. Numbers have no leading zeros, and an integer that does not fit in
64 bits is an error.

`import`, `namespace`, `struct`, `enum`, `union`, `type`, `event` and `request`
are reserved and cannot be used as names. The built-in type names, from `bool`
to `DateTime`, and `map`, `set` and `Instance` cannot be given to a
declaration. Property names such as `from` and `data`, and the
words `client`, `server`, `reliable` and `unreliable`, have their meaning only
inside a message body and are otherwise ordinary identifiers.

## Grammar

```ebnf
file        = { import } [ namespace { declaration } ] ;
import      = "import" string ;
namespace   = "namespace" identifier ;
declaration = struct | enum | union | alias | collection | event | request ;

struct      = "struct" identifier "{" fields "}" ;
enum        = "enum" identifier "{" identifier { "," identifier } [ "," ] "}" ;
union       = "union" identifier "{" variant { "," variant } [ "," ] "}" ;
variant     = identifier [ "{" fields "}" ] ;
alias       = "type" identifier "=" type ;
collection  = "type" identifier "=" ( map | set ) ;
map         = "map" "<" type "," type ">" "(" constraint ")" ;
set         = "set" "<" type ">" "(" constraint ")" ;
fields      = field { "," field } [ "," ] ;
field       = identifier ":" type ;

event       = "event" identifier "{" properties "}" ;
request     = "request" identifier "{" properties "}" ;
properties  = property { "," property } [ "," ] ;
property    = "from" ":" ( "client" | "server" )
            | "delivery" ":" ( "reliable" | "unreliable" )
            | "batch" ":" ( "true" | "false" )
            | "data" ":" tuple
            | "returns" ":" ( tuple | type )
            | "rate" ":" integer "/" ( "s" | "min" | duration )
            | "timeout" ":" duration ;
tuple       = "(" [ fields ] ")" ;

type        = base { "?" | "[" length "]" } ;
base        = builtin [ "(" constraint ")" ] | identifier [ "." identifier ]
            | "Instance" [ "<" identifier ">" ] ;
builtin     = "bool" | "u8" | "u16" | "u32" | "i8" | "i16" | "i32" | "f32" | "f64"
            | "string" | "bytes" | "Vector2" | "Vector3" | "Color3" | "CFrame"
            | "BrickColor" | "DateTime" ;
constraint  = number | [ number ] ".." [ number ] ;
length      = integer | [ integer ] ".." integer ;
number      = integer | decimal ;
```

A constraint is only written on a built-in type, and only the numeric types,
`string` and `bytes` take one. `bool(0..1)` and `Vector3(0..1)` are errors. A
reference to a declared type takes no constraint, so an alias cannot be
narrowed where it is used.

A name in a type position must resolve to a struct, enum, union or alias. An
event or request is not a type.

An event accepts only the properties listed under [events](#events), and a
request only those under [requests](#requests). `returns` on an event is an
error.

A file that declares anything must name its namespace first. A file with only
imports, such as an entry file, needs no namespace.

## Namespaces and imports

A namespace groups declarations and becomes one public module per side. A
namespace's name has nothing to do with the file's path.

A namespace with more than 64 messages is generated in parts, so that the
modules holding its events do not grow with the whole namespace. Messages are
assigned to parts by ID: part `k` holds the namespace's messages whose IDs
fall in block `k` of 64 IDs, where block 0 starts at ID 16. A message's ID
never changes, so it never moves between parts, and adding a message touches
one part. The public module then holds one line per message that refers to its
part, and a game uses the namespace the same way either way. The
[generated files](project.md#generated-files) are listed with the project
layout.

The size of a part follows from a limit in Studio, which refuses to assign
200,000 characters or more to a script's `Source`. A part of 64 events that
each carry one number and are sent by the server is about 66,000 characters on
that side.

Several files may declare the same namespace, and their declarations are
merged.

```text
// main.frit
import "./inventory.frit"
import "./combat.frit"
```

An import path is relative to the importing file, starts with `./` or `../`,
uses `/` as its separator, has no empty segments and ends in `.frit`. The path must match the name on
disk exactly, including case, and must stay inside the project root. The
project root is the directory that holds `frit.toml`.

The schema is the entry file plus every file reachable from it through imports.
Import cycles are an error. A file is identified by its path relative to the
project root after `.` and `..` are resolved, so two import paths that lead to
the same file name the same file. Symbolic links are not followed.

Name lookup is file-scoped:

- An unqualified name refers to a declaration in the same namespace, either in
  this file or in a directly imported file.
- A qualified name, `Combat.Hit`, refers to a declaration in namespace `Combat`
  in a directly imported file.

A declaration can be used before it appears in the file. Importing a file does
not re-export what that file imports. An import that contributes no referenced
declaration and no messages of its own is reported as a warning, unless the
imported file holds nothing but imports.

The types of two namespaces cannot depend on each other. If a struct, union or
alias in `Inventory` uses a type from `Combat`, nothing in `Combat` may use a
type from `Inventory`, directly or through other namespaces. Each namespace's
types are generated as one Luau module that requires the modules it uses, and
Luau modules cannot require each other. Types that two namespaces share belong
in a third. Message arguments are not restricted this way.

## Names

All declarations in a namespace share one scope, so a struct and an event
cannot have the same name. A fully qualified name, such as `Inventory.Equip`,
is unique across the schema.

Names are also unique within a declaration: the fields of a struct or variant,
the variants of an enum or union, and the arguments of a tuple.

Namespaces, and declarations within a namespace, must differ by more than
letter case. Generated files are named after them, and `Inventory` and
`inventory` would collide on a case-insensitive filesystem.

Names are emitted into generated Luau unchanged, which leads to these rules:

- Namespace and declaration names start with an uppercase letter.
- Field, argument and variant names cannot be Luau reserved words: `and`,
  `break`, `do`, `else`, `elseif`, `end`, `false`, `for`, `function`, `if`,
  `in`, `local`, `nil`, `not`, `or`, `repeat`, `return`, `then`, `true`,
  `until` and `while`.
- A namespace cannot be named after a member of the generated root module:
  `Start`, `StartAsync`, `WaitUntilReadyAsync`, `Destroy`, `Flush`, `State`,
  `OnPlayerReady`, `OnPlayerRefused`, `IsReady`, `Except`, `Error`, `Counters`
  or `PlayerCounters`.
- A namespace can name types from at most 96 other namespaces. Each one is a
  local or two in the modules generated for it, and a Luau scope holds 200.
- A namespace cannot be named after a member of a Roblox instance, such as
  `Parent`, `Name` or `WaitForChild`. Generated code reaches a namespace's
  module as a child of its folder, and a member of that name comes first.
- A namespace cannot be named `Init`, `Link`, `Routes` or `Transport` in any
  letter case. Each side's directory holds a generated file of that name beside the
  namespace modules.
- A message cannot be named after a member of a generated event: `Fire`,
  `FireAll`, `FireList`, `On` or `CallAsync`.
- A union variant cannot declare a field named `kind`.

Argument names appear unchanged in generated signatures. Generated code picks
names for its own parameters and locals, such as the target player, that do not
collide with any name in the schema, so an argument can be called `player`.

A schema with no messages is valid and produces a warning.

## Types

### Scalars

| Type | Luau type | Values |
| --- | --- | --- |
| `bool` | `boolean` | `true`, `false` |
| `u8`, `u16`, `u32` | `number` | integers from 0 to 2^n - 1 |
| `i8`, `i16`, `i32` | `number` | integers from -2^(n-1) to 2^(n-1) - 1 |
| `f32` | `number` | finite values representable in single precision |
| `f64` | `number` | finite values |

NaN and the infinities are never valid. A number sent as an integer type must
be a whole number in range. Nothing is truncated, rounded or wrapped. An `f32`
is rounded to the nearest single-precision value, and a number too large to
round to a finite one is invalid. Negative zero and subnormal values are
preserved.

A numeric type can carry a range, which narrows what is valid without changing
its size:

```text
slot: u8(0..35),
charge: f32(0..1),
offset: i16(-500..),
```

Both ends are inclusive. Either end may be left out, in which case the type's
own limit applies. A numeric constraint is always a range: `u8(35)` is an
error. Integer types take integer ends, which must lie within the type's own
range, so `u8(-1..35)` is an error. The lower end must not exceed the upper.

A float end is read as the double-precision number nearest to the written
decimal, with ties going to the even neighbor. For `f64` that is the end. For
`f32` it is then rounded once more, the same way, to the nearest
single-precision value. An end that is not finite after this is an error, and
the ends are compared after conversion. The same converted values are used in
generated code and in the fingerprint.

A value sent as `f32` is checked against the ends after it has been rounded to
single precision.
With `f32(0..0.1)`, sending `0.1` is valid: the value and the upper end round
to the same single-precision number. Rounding never reorders two numbers, so a
value inside the written range is always inside the rounded one. A range end
of `-0.0` is treated as `0.0`.

### Strings and bytes

`string` is UTF-8 text, a Luau `string`. Its length is measured in bytes.
`string(64)` allows up to 64 bytes and `string(1..64)` also sets a minimum.
A bare `string` means `string(0..255)`. Text that is not valid UTF-8 is
rejected on both encode and decode.

`bytes(n)` and `bytes(a..b)` are raw binary data, a Luau `buffer`. `bytes(n)`
allows up to `n` bytes, like `string(n)`. The bound is required. There is no
default.

Length bounds are written as integers, with `0 <= a <= b <= 65535` and `b` at
least 1. `string(4.0)` is an error. The upper bound is always written, so
`string(4..)` is an error. The lower bound may be left out and is then 0:
`string(..64)` is `string(0..64)`.

### Arrays

`T[n]` is an array of exactly `n` elements, with `n` at least 1. `T[a..b]`
holds between `a` and `b` elements, and `T[..b]` is short for `T[0..b]`. There
is no unbounded array. Array bounds follow the same rules as length bounds
above. `T[4]` and `T[4..4]` accept the same values but are different types: the
second carries a count on the wire.

Arrays are Luau arrays indexed from 1. A table passed as an array must have
exactly the positive numeric keys 1 to `n`, where `n` is its length. A table
with a hole, or with a numeric key past its length, is invalid, whatever `#`
happens to return for it. Keys that are not numbers are ignored.

A table with a metatable is invalid wherever the schema expects a table: as an
array, a struct or a union. Encoding therefore never runs code from the
caller.

Array suffixes read left to right: `u8[4][0..16]` is up to 16 arrays of four
`u8`.

An array element cannot be optional. `u8?[4]` would produce an array with
holes, which Luau cannot represent reliably. This and every other rule about
optionals and nesting applies after aliases are expanded, so hiding the `?`
behind an alias does not get around it.

### Optionals

`T?` is either a value of `T` or `nil`. `T??` is an error, because the two
levels cannot be told apart in Luau.

### Structs

```text
struct Item {
    id: u32,
    amount: u16,
    label: string(32)?,
}
```

A struct is a Luau table with the declared field names. Fields are encoded in
declaration order, so reordering them changes the wire layout. A struct has
between 1 and 128 fields, and so does a union variant that has any. A decoded struct contains only its declared fields. On encode,
extra keys in the table are ignored, for structs and for union variants alike.

### Enums

```text
enum Slot { Head, Body, Feet }
```

An enum is a set of names with no data, typed in Luau as a union of string
literals: `"Head" | "Body" | "Feet"`. An enum has between 1 and 256 variants.
Variants are numbered from 0 in declaration order.

### Unions

```text
union Effect {
    Heal { amount: u16 },
    Damage { amount: u16, critical: bool },
    Clear,
}
```

A union is a set of variants, each with its own fields or none. In Luau it is
a table whose `kind` field holds the variant name:

```luau
type Effect =
	{ kind: "Heal", amount: number }
	| { kind: "Damage", amount: number, critical: boolean }
	| { kind: "Clear" }
```

A union has between 1 and 256 variants, numbered from 0 in declaration order.

### Aliases

`type ItemId = u32` gives a type another name. An alias is transparent: it adds
nothing to the wire and can be used wherever its target can.

### Maps and sets

```text
type Stock = map<u16, u32>(..64)
type Unlocked = set<string(24)>(1..32)
```

A map is a Luau table from keys to values, `{ [number]: number }` here. A set
is a table whose keys are its elements and whose values are all `true`. The
bound in parentheses is the number of entries and follows the rules of a
string's length bound: `(64)` and `(..64)` both mean at most 64. It is
required.

A map or a set is always declared with a name, and the name is used wherever
the type is. Writing `map<u16, u32>(..64)` as the type of a field or an
argument is an error. The name becomes a Luau type in the generated modules,
as a struct's does, and one reader and one writer serve every use. A `type`
declaration whose target is a map or a set is therefore a type of its own, and
a plain alias of it, `type Shelf = Stock`, is still transparent.

A key or an element is a whole number type, a `string` or an enum. These are
the values Luau compares by what they hold and that have exactly one encoding,
so two keys are the same key on both sides or on neither. A float, a `bool`, a
struct and a Roblox type are refused. A map's value is any type but an
optional, since a table cannot hold `nil`. A value that is another map or set
names its declaration.

An encoder refuses a table with a metatable, a key or a value that does not
fit its type, a set value other than `true`, and a table with fewer or more
entries than the bound allows. Entries are written in the order Luau iterates
the table, which is not specified, so the same map can encode to different
bytes. A decoder refuses a key that appears twice.

### Roblox types

| Type | Luau type | Notes |
| --- | --- | --- |
| `Vector2` | `Vector2` | components stored as `f32` |
| `Vector3` | `Vector3` | components stored as `f32` |
| `Color3` | `Color3` | 8 bits per channel, each component must be within 0 to 1 |
| `CFrame` | `CFrame` | position and rotation stored as six `f32` |
| `BrickColor` | `BrickColor` | stored as its number |
| `DateTime` | `DateTime` | stored as milliseconds since the Unix epoch |
| `Instance<Class>?` | `Class?` | travels beside the packet, see [Instance references](#instance-references) |

`Color3` is lossy. Each channel is rounded to the nearest of 256 steps, so a
decoded channel can differ from the original by about 0.002.

`CFrame` rotation is stored as an axis-angle vector. A CFrame is
orthonormalized before it is encoded, and the decoded orientation is within
0.00001 radians of the orthonormalized original. The largest error measured in
Studio was under a tenth of that.

All other types round-trip exactly, given that `f32` values were single
precision to begin with.

### Instance references

`Instance<Class>?` is a reference to an instance of that Roblox class or of a
class that inherits from it, and `Instance?` to an instance of any class. The
Luau type is the class, so `Instance<BasePart>?` is `BasePart?`.

```text
event Hit { from: client, data: (target: Instance<BasePart>?, at: Vector3) }

struct Seat { index: u8, occupant: Instance<Player>? }
```

A reference is always optional, and leaving out the `?` is an error. The
receiver gets `nil` for an instance it does not have: one that has not
replicated to it yet, was destroyed on the way, is not replicated to clients
at all, or exists only on the client that sent it. The sender cannot rule that
out, so the receiving code has to handle `nil` every time. When the receiver
needs to know which thing was meant even without the instance, send an ID
beside the reference.

A consequence is that a reference cannot be an array element, a map value or
a key, since none of those can be optional. Put it in a struct to send
several.

The class is a name the compiler takes as written. A name that is not a Roblox
class is reported by the Luau type checker in the generated code, and every
send of the field fails. A class cannot have the name of a type declared in
the same namespace, since the generated types for a namespace are one module
in which that name means the declared type.

An encoder refuses a value that is not an instance, or not one of the class.
A decoder refuses an instance of another class, which only a modified sender
can produce.

Only reliable messages carry references. A reference in an unreliable event
is an error.

### Recursion and nesting

A type cannot contain itself, directly or through other types. Types can nest
at most 32 levels deep, counting each struct, union, map, set, array and
optional as one level.

## Messages

### Events

```text
event Equip {
    from: client,
    data: (itemId: u32),
    rate: 5/s,
}

event Moved {
    from: server,
    delivery: unreliable,
    data: (entity: u16, position: Vector3),
}
```

| Property | Required | Meaning |
| --- | --- | --- |
| `from` | yes | The side that sends the event. The other side receives it. |
| `delivery` | no | `reliable` (the default) or `unreliable`. |
| `batch` | no | `true` to hold the event until the next flush, so that it shares a packet with others. Only with `delivery: unreliable`. `false` is the default. |
| `data` | no | The payload, as named arguments in order. Defaults to `()`. |
| `rate` | no | How often one player may send this event. Only with `from: client`. |

Each property may appear once. The arguments in `data` become the positional
parameters of `Fire` and of listeners, under the names given. An event has at
most 16 arguments. Group more than that into a struct.

An argument that is left out is `nil`, so trailing optional arguments can be
omitted and an optional argument in the middle is passed as `nil`. A listener
is always called with the full declared number of arguments.

The number in a `rate` is a whole number from 1 to 10,000. Its period is `s`,
`min`, or a duration from 1 second to 1 hour, as in `rate: 6/5s` or
`rate: 1/1500ms`.

`rate` is enforced on the server with a token bucket that holds one period's
worth of tokens and takes one period to fill: `rate: 5/s` allows bursts of 5
and refills at 5 per second, `rate: 30/min` allows bursts of 30, and
`rate: 6/5s` allows bursts of 6 and refills one token every 5/6 of a second. An event without a `rate` gets the
project's default rate, [`budgets.event_rate`](project.md#configuration). Rates are policy. They are not part of the wire
contract, and changing one does not change the protocol fingerprint.

`batch` is the sender's choice in the same way, and is not in the fingerprint
either. [Batching and flushing](runtime.md#batching-and-flushing) says when a
batched event leaves and what it shares a packet with.

### Requests

```text
request GetItems {
    from: client,
    returns: Item[0..128],
    timeout: 5s,
}
```

A request is sent by the client and answered by the server: the caller gets
what the server's handler returned, or the reason there is no answer.
[Requests](runtime.md#requests) in the runtime behavior says how. `from` must
be `client` and `delivery` must be `reliable`. `data` and `rate` mean what
they do for an event, and `batch` is not accepted.

`returns` is a type or a tuple. With a type, the handler returns one value of
it. With a tuple, it returns a table with a field for each name, as a struct
would be, and the tuple can have as many fields as a struct. `returns: ()` is
an empty table. Without `returns` the handler returns nothing, and the caller
learns only that it ran.

`timeout` is how long the caller waits for a reply and defaults to the
project's [`requests.timeout_ms`](project.md#configuration). It is between
1 millisecond and 10 minutes. Like a rate it is policy: `returns` is part of
the protocol fingerprint and `timeout` is not.

The reply is a message of its own for the [size rules](#size-rules). Its
payload is five bytes and the value, and it has to fit the limits on what the
server sends a client.

## Size rules

The compiler computes the smallest and largest encoded size of every type and
message. Sizes are exact because every length is bounded. Nested arrays can
describe sizes far beyond any integer width, so the computation must not
overflow. A size past the limit only needs to be reported as exceeding it.

- A message's payload can be at most 65,535 bytes. If the largest possible
  payload is bigger, the message is rejected with the sizes of its largest
  parts.
- An unreliable event must fit in one unreliable packet. Its largest possible
  payload plus the 4-byte frame header must not exceed the unreliable limit.
  That limit is 960 bytes. A project can lower it but not raise it.
- A message's largest possible [decode cost](wire.md#decode-cost) must not
  exceed the per-packet decode cost limit for its direction.

The reliable packet limit toward the server grows to fit the largest client
message: it is the configured value or that message's largest frame, payload
plus 4 bytes, whichever is greater. Configuring any limit below what the
schema needs is an error.

All of these calculations work on the resolved types and compute each declared
type once, however many times it is used.

These limits are checked against the declared maximum, not typical traffic. An
event that carries `string(1024)` cannot be unreliable even if most strings
would be short.

## Diagnostics

Every diagnostic has a stable code, a severity, a file path relative to the
project root, a line and column span, a message, and where possible a suggested
fix. Lines and columns count from 1, and a column counts characters, not
bytes. Codes do not change meaning between releases, and a retired code is
never reused.

The same diagnostics are available as JSON, in a form that only grows:

```json
{
  "version": 1,
  "diagnostics": [
    {
      "code": "E0307",
      "severity": "error",
      "file": "network/inventory.frit",
      "start": { "line": 4, "column": 12 },
      "end": { "line": 4, "column": 16 },
      "message": "no type named `Item` in namespace `Inventory`",
      "help": null
    }
  ]
}
```

`end` is the position just past the last character. `file`, `start` and `end`
are `null` for a diagnostic that is not about a place in a file.

Codes are grouped by the stage that reports them:

| Range | Stage |
| --- | --- |
| `E01xx` | Lexing: invalid characters, unterminated strings, malformed numbers |
| `E02xx` | Parsing: unexpected tokens, missing properties, misplaced declarations |
| `E03xx` | Imports and names: missing files, cycles, path case, duplicates, unresolved or ambiguous references, reserved names |
| `E04xx` | Types: invalid bounds and ranges, recursion, nesting depth, optional misuse, empty declarations |
| `E05xx` | Messages: invalid property combinations, oversized payloads, unreliable budget |
| `E06xx` | Protocol identity: lockfile errors, see [protocol identity](identity.md) |
| `E07xx` | [Configuration and output](project.md) |
| `W0xxx` | Warnings, numbered to match the error range of the same stage |

Individual codes are assigned as the compiler implements each check and are
listed in the [diagnostic reference](../diagnostics.md).
