# Threat model

This document states what Frit defends against, what it leaves to the game,
and which risks remain. The mechanisms it refers to are specified in
[runtime behavior](runtime.md).

## Trust

The server is trusted. Clients are not.

Everything Frit generates for the client, and everything in shared modules,
is replicated to every player and should be treated as public: message names,
IDs, layouts, bounds, limits and the fingerprint. Frit puts nothing secret
there and nothing in the design depends on a client not knowing it.

The only thing the server trusts about an incoming call is the `Player` the
engine attaches to it. Frit never reads a sender's identity from a payload.

## What a client can do

A modified client can:

- fire Frit's remotes with any arguments, at any time and at any rate the
  engine allows
- send well-formed packets with any values the schema permits
- send malformed, truncated or oversized packets
- send messages it is not supposed to send, including control messages and
  server-to-client messages
- skip the handshake, repeat it, stop halfway or claim any fingerprint
- send traffic meant to make handlers slow, yield or fail
- disconnect at any point, including in the middle of a handler

Game code can also misbehave without malice. A listener can throw, yield
forever or hold on to what it was given.

## What Frit defends

| Threat | Defense |
| --- | --- |
| Arguments that are not a single buffer | Rejected before anything is read. The one exception is a table beside a reliable packet, for a schema in which clients send Instance references. |
| Something that is not an instance, or an instance of another class, where a reference goes | Each entry is checked as its reference is decoded. Any failure drops the whole packet. Entries no frame refers to are never read. |
| Truncated or malformed frames, unknown IDs, trailing bytes | The packet's structure is verified in full before any payload is decoded. Any failure drops the whole packet. |
| Messages sent in the wrong direction, on the wrong remote or before the handshake | Each frame's ID is checked against what this peer may send, on this remote, in this session state. |
| Values outside the schema: out-of-range numbers, NaN, bad tags, overlong strings, invalid UTF-8 | Each value is checked as it is decoded. Any failure drops the whole packet. |
| A handler running on partly valid input | Listeners run only after every frame in the packet has decoded, including frames that will not be dispatched because they are over their rate. |
| Small packets that expand into large structures | Counts and table sizes are checked against the bytes remaining before allocation. Every value has a decode cost, charged before the value is created against a per-packet limit on both sides and against per-player and instance budgets on the server. The compiler rejects a message that could not fit. |
| Deeply nested data | Types cannot be recursive and nest at most 32 levels, so decoding depth is fixed at compile time. |
| Flooding | Per-player budgets for packets, bytes, messages and decoded values, a rate per event, and a frame limit per packet. A call over its packet budget is dropped after a constant-time look at its first frame header. |
| Events aimed at handlers that yield | A limit on in-flight listeners per player and per instance, checked before each listener starts. |
| Many cheap events spread across message types | The per-player message budget counts every message, whichever event it belongs to, and an event has a bounded number of listeners. |
| Code that runs during a send | Tables with metatables are rejected, so encoding never calls into the caller. |
| A listener that throws | The error is contained to that listener. Its first traceback is reported and repeats are summarized. |
| State that grows with hostile input | Every queue and budget is finite, and a session's state is discarded when its player leaves. |
| Log flooding | Rejections are counted and reported by sampling. Frit's own diagnostics carry no payload contents. What a game's listener puts in its error messages is up to the game. |
| One player's traffic affecting another | Budgets, queues and counters are per session. A peer error never throws into shared code. Two limits are shared and listed under remaining risks. |

Structural validation cannot be disabled. Configuration changes the size of
the limits, not whether they exist.

## What Frit does not defend

Frit validates the shape of a message. It cannot know whether the message
should have been sent. A well-formed `Equip(itemId)` from a player who does not
own the item passes every check above.

The game remains responsible for:

- authorization: ownership, permissions, roles
- plausibility: distance, cooldowns, line of sight, target validity
- economy and progression rules
- filtering user-written text before showing it to others
- deciding what to do about a player who sends bad traffic

Frit takes no action against players. It does not kick or ban, and it has no
notion of a strike count. It reports what it rejected, in its log and for each
player with [`Network.PlayerCounters`](runtime.md#counters), and the game
decides.

## Remaining risks

**Engine cost comes first.** The engine receives, decompresses and
deserializes a call before Frit sees it. A client can spend server time there
that Frit cannot bound. Roblox documents a throttle of roughly 500 calls per
second per client, shared by all remotes of one type. That figure is
approximate and is not a ceiling to plan capacity around.

**The handshake is not authentication.** The fingerprint tells an honest
client that it was built from a different schema. An attacker can send the
correct fingerprint, and it gains them nothing they did not already have.

**Limits are a trade.** Defaults tight enough to stop abuse can refuse a
legitimate burst, and loose ones admit more waste. The defaults will be set
from measured traffic, and a game with unusual traffic has to tune them.

**Overload skips listeners.** When in-flight listeners reach a limit, further
listeners are skipped, for reliable events too, and an event with several
listeners can reach only some of them. A client can cause this for its own
session by flooding an event whose handler yields.

**Some limits are shared between players.** The instance-wide limits on
in-flight listeners and handshake callbacks, the instance decode budget, and
the total size of the server's reliable queues are not per player. Handlers
that never finish keep their instance slots after the player who triggered
them has left, so enough abandoned handlers can starve everyone. Many players
decoding expensive messages at once can exhaust the instance decode budget.
The total queue fills when the game queues more than its flushes send, which
depends on how much it sends, how often it flushes and the per-frame
allowance. It does not measure how fast clients receive. Give waits in
handlers a timeout, and size the totals for the game.

**Ready can go stale.** The server marks a player ready when the client
reports that it is listening, and unmarks it when the client says Bye. A client
that stops listening without managing to say so, for example by crashing its
scripts, stays ready on the server, and messages to it are wasted until it
leaves.

**Listeners share decoded values.** All listeners for a message receive the
same tables. A listener that mutates its arguments affects the listeners after
it.

**Handlers that never finish hold their slot.** Frit does not cancel game
code. A listener that yields forever occupies an in-flight slot until the
server shuts down, and keeps hold of the `Player` it was given.

**The unreliable limit depends on the engine.** The engine's 1,000-byte limit
applies after its own encoding. Frit's limit was set from a measurement of
how large an incompressible buffer can be and still arrive. If the engine's
encoding grows by more than the margin Frit leaves, packets near Frit's
limit will be dropped until the limit is lowered.
