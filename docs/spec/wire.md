# Wire format

This document specifies wire format version 1: what Frit puts in a remote
call and how each [schema type](schema.md) is laid out in bytes. It is a draft
until the first compiler release.

The format favors fixed-width fields and explicit lengths over compactness.
Every read can be bounds-checked before it happens, and a receiver can walk a
packet's structure without decoding any payload.

## Remotes

A network uses one `RemoteEvent` for reliable messages and one
`UnreliableRemoteEvent` for unreliable ones. The unreliable remote exists only
if the schema declares an unreliable event.

Every call passes exactly one argument, a `buffer` holding one packet. A call
with any other argument shape is malformed.

## Conventions

All multi-byte values are little-endian. Integers are two's complement. Floats
are IEEE 754. There is no padding or alignment between fields.

Sizes below are in bytes. "Malformed" means the receiver rejects the whole
packet as described in [runtime behavior](runtime.md#receiving).

## Packets and frames

A packet is one or more frames, back to back, filling the buffer exactly. It
has no header of its own. An empty buffer is malformed.

```text
packet = frame { frame }
frame  = id:u16  length:u16  payload:length bytes
```

A reliable call can carry a second argument beside the packet: an array of the
instances its frames [refer to](#instance-references). A call whose frames
refer to none has no second argument.

`id` is a message ID. `length` is the size of the payload that follows, from 0
to 65,535. A frame's payload must be consumed exactly by its decoder. Bytes
left over, or a decoder that needs more than `length`, make the packet
malformed.

A frame of a message whose payload has one possible size, greater than zero,
can be a run: the payloads of several of that message back to back behind
one header.

```text
run = id:u16  length:u16  payload { payload }
```

`length` is then a multiple of the payload size, and the frame holds that
many messages in the order they were sent. A length that is not a multiple,
or a frame longer than its message allows for any other message, is
malformed. A message with no payload is never in a run.

A run stands for one frame for each message in it. The frame limit, the
budgets, an event's rate, decoding and dispatch all treat it as that many
frames, and what this specification says of a frame holds for each of them.
A sender may join a frame to the one before it whenever both are of the same
such message, and is never required to. Frit joins batched unreliable events
whose decode cost is fixed too, and sends every other message in a frame of
its own.

A packet on the reliable remote holds as many frames as the sender batched,
up to the receiver's frame limit. A packet on the unreliable remote holds one
frame, or the frames of several [batched](schema.md#events) events, within
the unreliable packet limit. A control message is always alone in its packet.

The wire version is not repeated in each packet. Both sides agree on it once,
in the handshake.

## Message IDs

| Range | Use |
| --- | --- |
| 0 to 15 | Control messages |
| 16 to 65,535 | Schema messages, assigned by the [lockfile](identity.md#lockfile) |

A receiver treats a frame as malformed when its ID is unknown, belongs to a
message the peer is not allowed to send, or belongs to a message of the other
delivery mode than the remote it arrived on.

## Control messages

Control messages travel on the reliable remote only.

| ID | Name | Sender | Payload |
| --- | --- | --- | --- |
| 0 | Hello | client | `wire_version:u8  fingerprint:16 bytes` |
| 1 | Welcome | server | empty |
| 2 | Refuse | server | `reason:u8` |
| 3 | Ready | client | empty |
| 4 | Bye | client | empty |
| 5 to 15 | reserved | | |

Refuse reasons:

| Value | Reason |
| --- | --- |
| 1 | `ProtocolMismatch`: the wire version or fingerprint differs from the server's |

Other values are reserved. A client that receives one treats it as
`ProtocolMismatch`.

The frame header, the first byte of Hello and the whole of Refuse keep this
layout in every future wire version, and in every version a Hello payload is
between 1 and 255 bytes. A peer on a different version can therefore always be
recognized and refused.

A server reads Hello in two steps, and this replaces the usual check of a
frame's length against its message's size. It first requires a packet that is
a single frame with ID 0 and a payload of 1 to 255 bytes, and compares the
version byte. Only when the version matches does it require the payload to be
exactly this version's 17 bytes. A Hello with another version is answered with
Refuse.

Hello is the first packet a client sends. Ready tells the server that the
client has connected all of its receive handlers and can be sent to. Bye tells
the server that the client has closed its side. A frame with a reserved ID is
malformed. Which control messages are accepted in which state is in
[runtime behavior](runtime.md#handshake).

## Message payloads

An event's payload is its `data` arguments encoded in declared order, with
nothing between them. An event with no arguments has an empty payload.

### Requests

A request uses its message ID in both directions. The client's frame carries
`call:u32` followed by the `data` arguments. The server answers on the
reliable remote with a frame of the same ID, whose payload is
`call:u32  status:u8` followed, when the status is 0, by the value: the
encoding of the `returns` type, or the fields of a `returns` tuple in declared
order. A request without `returns` has no value, and an empty tuple takes no
bytes. A reply with any other
status ends after the status.

| Status | Meaning |
| --- | --- |
| 0 | The handler returned the value that follows. |
| 1 | The request has no handler. |
| 2 | The handler threw, or returned a value its type does not allow. |
| 3 | The request was over its rate. |
| 4 | The server had no room to run the handler. |

A reply with a status above 4 is malformed. The call number is the client's
choice and the server copies it into the reply. A client counts up from 0 and
starts again after 4,294,967,295, passing over any number that is still
waiting for its reply.

The call number costs 1 to decode, as a `u32` argument does. A reply costs 2
and what its value costs.

Requests were added without a new wire version. No layout that existed
changed, and a schema with a request has a fingerprint that no earlier
compiler produced.

## Type encodings

| Type | Size | Encoding |
| --- | --- | --- |
| `bool` | 1 | `0` for false, `1` for true. Any other value is malformed. |
| `u8`, `i8` | 1 | |
| `u16`, `i16` | 2 | |
| `u32`, `i32` | 4 | |
| `f32` | 4 | Non-finite values are malformed. |
| `f64` | 8 | Non-finite values are malformed. |
| `string` | prefix + n | Length prefix, then `n` bytes of UTF-8. |
| `bytes` | prefix + n | Length prefix, then `n` raw bytes. |
| `T[n]` | n × T | Elements in order, no prefix. |
| `T[a..b]` | prefix + n × T | Count prefix, then elements in order. |
| `T?` | 1 or 1 + T | `0` for nil. `1` followed by the value. Any other first byte is malformed. |
| struct | sum of fields | Fields in declared order. |
| enum | 1 | Variant index as `u8`, counted from 0 in declared order. |
| union | 1 + variant | Variant index as `u8`, counted from 0 in declared order, then that variant's fields in declared order. |
| `Vector2` | 8 | `x:f32  y:f32` |
| `Vector3` | 12 | `x:f32  y:f32  z:f32` |
| `Color3` | 3 | `r:u8  g:u8  b:u8`, each `floor(component × 255 + 0.5)`. A channel decodes as its byte divided by 255. |
| `CFrame` | 24 | Position as `x:f32 y:f32 z:f32`, then rotation as an axis-angle vector `rx:f32 ry:f32 rz:f32` |
| `BrickColor` | 2 | `BrickColor.Number` as `u16`. A number that names no color is malformed. |
| `DateTime` | 8 | `DateTime.UnixTimestampMillis` as `f64`. A value that is not a whole number from -17,987,443,200,000 to 253,402,300,799,999, the years 1400 to 9999, is malformed. |
| `Instance<Class>` | 0 | Nothing in the payload. The instance is the next entry of the array beside the packet. |

An alias is encoded as its target.

A length or count prefix is a `u8` when the type's upper bound is 255 or less,
and a `u16` otherwise. The prefix holds the length itself, not an offset from
the lower bound. A value outside the declared bounds is malformed.

A numeric value outside its type's declared range is malformed. For `f32`,
the range ends are the declared ends rounded to single precision, and the
encoder checks the value after rounding it, so both sides compare the same
single-precision numbers. An enum or union index at or past the number of
variants is malformed.

Negative zero and subnormal floats are written and read as they are.

A `string` whose bytes are not valid UTF-8 is malformed.

### CFrame rotation

The rotation is the unit rotation axis multiplied by the rotation angle in
radians.

To encode, the CFrame is orthonormalized and its nine rotation components are
read with `CFrame:GetComponents()`. Below, `mRC` is the component in row `R`
and column `C`, in the order that function returns them. The components are
turned into a unit quaternion in double precision. The branches are chosen so
that no step divides by a number near zero:

```text
trace = m00 + m11 + m22

if trace > 0:
    s = 2 * sqrt(trace + 1)
    w = s / 4           x = (m21 - m12) / s   y = (m02 - m20) / s   z = (m10 - m01) / s
else if m00 > m11 and m00 > m22:
    s = 2 * sqrt(1 + m00 - m11 - m22)
    w = (m21 - m12) / s   x = s / 4           y = (m01 + m10) / s   z = (m02 + m20) / s
else if m11 > m22:
    s = 2 * sqrt(1 + m11 - m00 - m22)
    w = (m02 - m20) / s   x = (m01 + m10) / s   y = s / 4           z = (m12 + m21) / s
else:
    s = 2 * sqrt(1 + m22 - m00 - m11)
    w = (m10 - m01) / s   x = (m02 + m20) / s   y = (m12 + m21) / s   z = s / 4
```

If `w` is negative, all four are negated, which keeps the angle between 0 and
π. With `length = sqrt(x*x + y*y + z*z)`, a length of zero is stored as three
positive zeros. Otherwise the angle is `2 * atan2(length, w)` and each stored
component is the quaternion component multiplied by `angle / length`, rounded
to `f32`.

If a stored component is not finite, the value is invalid and `Fire` throws.

`CFrame:ToAxisAngle()` is not used. Measured in Studio, the axis it returns
for some rotations close to a half turn is wrong by more than a radian, and it
can be long enough to push the stored vector past the decoder's bound. The
conversion above decoded to within a millionth of a radian of the original
orientation over the same rotations.
The measurements are in the [benchmark notes](../../bench/README.md#engine-checks).

To decode, the vector's length is computed in double precision from the three
components. All six floats must be finite, and a length greater than 3.1416 is
malformed. That bound is π with room for the rounding of the stored
components. The longest vector the encoder produced in testing was 3.1415927.
A length of zero is the identity rotation. Otherwise the angle is
the length, and each axis component is the stored component divided by the
length, again in double precision and before any vector is built. If a
component of the result is not finite, the value is malformed.

The stored vector is not unique. A half turn can be written with the axis
pointing either way, and both decode to the same orientation. Nothing in the
protocol compares payload bytes, so encoders need not agree on which one they
produce.

### Maps and sets

A map or set is its count, then that many entries. The count is a `u8` when
the declared maximum is 255 or less and a `u16` otherwise, as an array's is.
An entry is the key, followed in a map by the value. A set's values are not on
the wire.

Entries are in no particular order. A decoder treats a count outside the
declared bounds and a key it has already read as malformed.

### Instance references

An instance cannot be written into a buffer, so it travels in an array that is
the remote call's second argument. A reference is always inside an optional,
whose byte says whether the sender set it. When it did, the instance is
appended to the array. The array therefore holds the instances of every frame
in the packet, in the order the frames and their fields were written, and
nothing in a payload points into it. A decoder takes the next entry each time
it reads a reference that is set. Every frame of a packet is decoded, in
order, before any listener runs, which keeps the two in step.

The engine replaces an instance the receiver does not have with `nil`, which
leaves a hole in the array and the other entries where they were. That entry
decodes as `nil`. So does an entry past the end of the array, and every
reference of a packet that came without an array. An entry that is not an
instance, or is an instance of another class than the reference names, is
malformed.

A call with a second argument that is not a table is malformed, and so is any
second argument on the unreliable remote, or in a direction in which the
schema has no message that carries a reference.

This did not change the wire version. A schema without references encodes
exactly as before, and a reference changes the fingerprint of a schema that
has one.

What the engine does with the array was checked in Studio 0.750, with a
buffer as the first argument, in both directions:

- An instance the receiver does not have arrives as `nil` and leaves a hole.
  The other entries keep their indexes, and `#` of the array cannot be
  trusted.
- An instance created just before the call can lose the race with its own
  replication and arrive as `nil`.
- An `InstanceHandle` always arrives. Its `Get` returns `nil` where the plain
  instance would have been `nil`, and starts returning the instance once it
  replicates. A handle to an instance that exists only on the sending client
  stays empty on the server.

### Minimum sizes

Every type occupies at least one byte, since structs have at least one field
and every other type has a fixed part. An array's count therefore cannot exceed
the bytes available for it, and a decoder checks the count against the
remaining payload before allocating.

The same check applies to every table, not only arrays. Before creating a
struct or a union variant, the decoder checks that the remaining payload holds
at least the smallest encoding of its fields.

### Decode cost

Bytes alone do not bound the work of decoding. A struct nested inside a struct
adds a table without adding a byte. Every value therefore has a decode cost,
and the compiler, the sender and the receiver all compute it with the same
rule:

| Value | Cost |
| --- | --- |
| Any scalar, enum, `string`, `bytes` or Roblox type | 1 |
| Optional | 1, plus the cost of the value when present |
| Struct | 1, plus the cost of each field |
| Union | 1, plus the cost of each field of the variant in use |
| Array | 1, plus the cost of each element |
| Map | 1, plus the cost of each key and each value |
| Set | 1, plus the cost of each element |

A message's cost is the sum of its arguments' costs, and a packet's cost is the
sum of its frames'. The cost counts values, not bytes: a long string costs 1,
because its length is already bounded by the byte limits.

The compiler computes each message's largest possible cost from its bounds. An
encoder adds up the actual cost of each frame as it writes it, so that a batch
can be split before it exceeds the receiver's per-packet limit. A receiver
charges cost before it creates the value: the smallest cost of every frame
in a packet before it decodes the first, and for an array, the count
multiplied by the smallest cost of the element type before reading the first
element, and whatever the elements add beyond that as it decodes them. A map
and a set are charged the way an array is, with an entry as the element.

The limits that use this cost are in [runtime behavior](runtime.md#limits).

## Planned extensions

This is an outline, recorded so that the format leaves room for it. It is not
part of the format yet and can change before it ships.

**References that wait.** A reference decodes to `nil` when its instance has
not reached the receiver yet. An `InstanceHandle` crosses in that case and
gives the instance once it replicates, so a second reference type could hand
the receiver a handle to wait on. An unreliable call carried 32 handles beside
a buffer of 800 bytes in Studio 0.750, so that type might also lift the rule
that references are reliable only.

**Unreliable events that arrive in order.** The engine delivers unreliable
calls in any order. An event that only ever wants the newest value, such as a
position, could carry a sequence number that the receiver compares with the
last one it took, dropping what is older. That costs two bytes a message and a
number for each event and player.
