# Diagnostics

Every diagnostic the compiler reports has one of these codes. A code keeps its
meaning between releases, and a retired code is not reused. The
[schema language](spec/schema.md#diagnostics) describes the text and JSON forms.

## Lexical

| Code | Reported for |
| --- | --- |
| `E0101` | A character that cannot start a token. |
| `E0102` | A string with no closing quote on its line. |
| `E0103` | An escape other than `\"` and `\\` in a string. |
| `E0104` | A number with leading zeros, an unknown suffix, or too many digits. |
| `E0105` | A file that starts with a byte order mark. |
| `E0106` | A file that is not valid UTF-8. |

## Syntax

| Code | Reported for |
| --- | --- |
| `E0201` | A token the grammar does not allow at that point. |
| `E0202` | A declaration in a file that has not named its namespace. |
| `E0203` | An import after the namespace or a declaration. |
| `E0204` | A message property that does not exist. |
| `E0205` | A message property written twice. |
| `E0206` | A message without its `from` property. |
| `E0207` | A reserved word used as a name. |
| `E0208` | A second `namespace` line in one file. |

## Imports and names

| Code | Reported for |
| --- | --- |
| `E0301` | An imported file that does not exist or cannot be read. |
| `E0302` | Files that import each other in a cycle. |
| `E0303` | An import path that breaks the path rules or leaves the project root. |
| `E0304` | An import path that differs from the name on disk by letter case. |
| `E0305` | Two declarations with the same name in one namespace. |
| `E0306` | Two fields, variants or arguments with the same name. |
| `E0307` | A type name that refers to nothing visible from the file. |
| `E0308` | An event or request used as a type. |
| `E0309` | A name that generated code needs for itself. |
| `E0310` | A namespace or declaration name that does not start with an uppercase letter. |
| `E0311` | Two names that differ only by letter case. |
| `E0312` | An import path that goes through a symbolic link. |
| `E0313` | Namespaces whose types depend on each other in a cycle. |

## Types and constraints

| Code | Reported for |
| --- | --- |
| `E0401` | A constraint on a type that takes none. |
| `E0402` | A numeric range that is not valid for its type. |
| `E0403` | A length or count bound that is not valid. |
| `E0404` | A type that contains itself. |
| `E0405` | A type nested more than 32 levels deep. |
| `E0406` | An optional of an optional, an optional array element or an optional map value. |
| `E0407` | A struct, enum, union or variant body with nothing in it. |
| `E0408` | An enum or union with more than 256 variants. |
| `E0409` | A struct, a variant or a tuple in `returns` with more than 128 fields. |
| `E0410` | A namespace that names types from more than 96 others. |
| `E0411` | Type arguments on a type that takes none, or the wrong number of them. |
| `E0412` | A map key or set element that is not a whole number, a string or an enum. |
| `E0413` | A map or set written where a type is used, instead of declared with `type`. |
| `E0414` | An Instance reference that is not optional. |
| `E0415` | An Instance class with the name of a type or an alias declared in the same namespace. |

## Messages and size limits

| Code | Reported for |
| --- | --- |
| `E0501` | A property that this kind of message does not accept. |
| `E0502` | A rate outside 1 to 10,000, a period outside 1 second to 1 hour, or a rate on an event the server sends. |
| `E0503` | An event with more than 16 arguments. |
| `E0504` | A message whose largest payload exceeds 65,535 bytes. |
| `E0505` | An unreliable event that cannot fit in one unreliable packet. |
| `E0506` | A message whose largest decode cost exceeds the per-packet limit. |
| `E0507` | A request the server sends, an unreliable one, or a timeout outside 1 ms to 10 minutes. |
| `E0508` | An unreliable event that carries an Instance reference. |

## Lockfile and protocol identity

| Code | Reported for |
| --- | --- |
| `E0601` | A lockfile that does not parse or has an unknown version. |
| `E0602` | A lockfile whose `next` is missing or out of range. |
| `E0603` | A lockfile ID that is out of range, malformed, missing or listed twice. |
| `E0604` | A lockfile name that is not a message name, or is listed twice as active. |
| `E0605` | No lockfile, although generated output exists. |
| `E0606` | A lockfile that a locked build or verify would have to change. |
| `E0607` | No message IDs left to allocate. |
| `E0608` | A lockfile with a merge conflict and no side named, or a side named for a lockfile without one. |

## Configuration and output

| Code | Reported for |
| --- | --- |
| `E0701` | No `frit.toml` in the working directory or above it. |
| `E0702` | A `frit.toml` that does not parse. |
| `E0703` | A configuration key that is unknown, missing or has an invalid value. |
| `E0704` | A configured limit the schema does not fit in, or one raised past its maximum. |
| `E0705` | Generated output that would overwrite a file Frit does not manage, or share its name in the place with one. |
| `E0706` | Generated output that is missing, changed or left over. |
| `E0707` | An output path that leaves the project root or goes through a symbolic link. |
| `E0708` | A file that could not be read or written. |
| `E0709` | A file to compare with that is not a manifest this compiler can read. |

## Warnings

| Code | Reported for |
| --- | --- |
| `W0301` | An import nothing is used from. |
| `W0501` | A schema that declares no messages. |
| `W0601` | A lockfile that is valid but not in the form Frit writes. |
| `W0701` | A generated module too large for Studio to take as a script's source. |
