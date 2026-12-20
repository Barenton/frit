# Results, 2026-12-13

Zap 0.6.29, Blink 0.18.9, BlinkBlox 1.6.4 and Frit on the workloads in the
[benchmark notes](../../README.md), run in Roblox Studio 0.750 on Windows 11
with an AMD Ryzen 7 9800X3D. Server and clients are separate Studio processes
on one machine. "Frit, batched" is Frit with `batch: true` on its two busy
unreliable events and nothing else changed.

The session reports are not kept in the repository. `tools/summarize.py`
makes these tables from them.

Keep in mind:

- There is no network between the processes. Latency here is scheduling and
  frame timing, and unreliable messages are never lost.
- Only the mixed workload ran [on a live server](#on-a-live-server), with one
  client. Nothing ran with more than 8 clients.
- Subjects are compared only from sessions run in turn on an idle machine.
  Every subject delivered every message it was offered, apart from the
  workloads where that is the point.

## Mixed workload

Ten small commands, 60 inputs, an inventory of 16 and a chat message per
client per second, and 50 entities of movement at 20 per second to every
client. One session per subject on the `Baseline` profile: the median of five
repeats of 60 seconds, with the lowest and highest. Script time is send and
receive time together.

With 1 client:

| | Zap | Blink | BlinkBlox | Frit | Frit, batched |
| --- | --- | --- | --- | --- | --- |
| Server script time, µs per tick | 67.9 (50.5 to 72.5) | 56.8 (54.9 to 58.0) | 31.7 (28.1 to 35.3) | 54.4 (49.7 to 58.6) | 32.7 (31.7 to 36.2) |
| Client script time, µs per tick | 52.2 (45.9 to 67.4) | 55.3 (54.0 to 59.6) | 33.8 (29.8 to 35.4) | 53.2 (49.0 to 55.6) | 32.0 (31.3 to 34.8) |
| Latency, p99 ms | 7.3 (6.4 to 8.7) | 9.0 (8.7 to 9.3) | 8.5 (8.1 to 9.0) | 8.5 (8.4 to 8.9) | 7.9 (7.5 to 8.1) |

With 8 clients:

| | Zap | Blink | BlinkBlox | Frit | Frit, batched |
| --- | --- | --- | --- | --- | --- |
| Server script time, µs per tick | 134.2 (120.6 to 139.0) | 108.6 (96.8 to 118.6) | 83.9 (75.5 to 102.1) | 114.5 (113.2 to 116.5) | 88.6 (88.3 to 91.5) |
| Client script time, µs per tick | 86.3 (80.3 to 89.9) | 72.2 (60.5 to 77.1) | 39.6 (35.5 to 53.7) | 57.9 (57.1 to 60.4) | 38.1 (37.6 to 38.9) |
| Latency, p99 ms | 44.6 (30.3 to 50.3) | 8.8 (8.6 to 23.7) | 8.9 (8.7 to 22.6) | 8.8 (8.4 to 9.2) | 8.4 (8.2 to 8.5) |

Unbatched, Frit costs about what Zap and Blink do. All three send the 1,000
movement messages a second as 1,001 packets, where BlinkBlox and batched Frit
send 61. The engine reported 32.6 to 34.6 KB a second leaving the server for
the first three and 20.5 to 22.6 for the other two.

## Batched unreliable events

An event with `batch: true` is
[held until the flush](../../../docs/spec/runtime.md#unreliable-batches) and
shares a packet with others. Three sessions each of Frit, batched Frit and
BlinkBlox in turn, on the `Short` profile, in µs per tick:

| Workload | | Frit | Frit, batched | BlinkBlox |
| --- | --- | --- | --- | --- |
| Movement, 200 entities at 60 Hz, 1 client | Server send | 237.4 | 85.3 | 50.7 |
| | Client receive | 297.6 | 105.1 | 95.4 |
| Movement, 200 entities at 60 Hz, 8 clients | Server send | 322.0 | 97.0 | 58.4 |
| | Client receive | 333.7 | 125.7 | 116.9 |
| Mixed, 8 clients | Server send | 48.1 | 22.1 | 19.7 |
| | Server receive | 68.6 | 65.6 | 53.6 |
| Input, 60 a second, 1 client | Server receive | 11.8 | 11.3 | 10.4 |

- Batching removes most of the send and receive time wherever a tick carries
  several messages, and a third to two fifths of the data sent.
- One message a tick is one packet a tick either way, so batching such an
  event gains nothing.
- Frit fills a packet to 960 bytes, which is 43 movement messages of 22
  bytes: 18 of payload and a 4-byte frame header. BlinkBlox fits 51 of its
  19-byte messages.
- Holding a message until the flush does not delay it. The engine sends a
  frame's calls together, as the
  [send timing check](../../README.md#engine-checks) shows.

## Malformed input

Each client sent 60 buffers a second that no encoder produced: random bytes,
or packets the subject itself had produced, cut short.

| | Zap | Blink | BlinkBlox | Frit |
| --- | --- | --- | --- | --- |
| Listener calls from 2,700 random buffers, 1 client | 420 | 2,613 | 0 | 0 |
| Script errors from 900 random buffers, 1 client | 900 | 338 | 0 | 0 |
| Script errors from 900 truncated packets, 1 client | 900 | 900 | 0 | 0 |
| Server receive, random, 8 clients, µs per tick | 612.6 | 534.6 | 36.4 | 35.4 |
| Server receive, truncated, 8 clients, µs per tick | 600.5 | 744.8 | 35.1 | 33.7 |
| Server ticks per second, random, 8 clients | 29.6 | 55.5 | 60.1 | 60.0 |
| Server ticks per second, truncated, 8 clients | 29.4 | 24.0 | 60.0 | 60.0 |

Zap and Blink called listeners with values no client had sent, and a buffer
they could not decode ended in a script error. BlinkBlox and Frit discarded
every buffer without either.

## Size and startup

From the six-event benchmark schema, measured by `tools/generation.py`:

| | Zap | Blink | BlinkBlox | Frit |
| --- | --- | --- | --- | --- |
| Time to generate, ms | 5 | 15 | 20 | 4 |
| Generated for the server, lines | 649 | 563 | 2,114 | 1,987 |
| Generated for a client, lines | 349 | 429 | 1,289 | 1,510 |
| Time to require on the server, ms | 1.2 to 1.4 | 1.0 to 1.1 | 3.2 to 3.8 | 3.2 to 3.5 |
| Time to require on a client, ms | 0.7 to 2.1 | 0.8 to 1.8 | 1.9 to 11.8 | 2.6 to 7.9 |

The other tools generate one module for each side. Frit generates 13, and
both of its counts include the 9 shared ones, which hold 873 lines.

## Default limits

The sessions above ran with the client's event rates raised. With the rates
taken out of the schema and no limits configured
(`FRIT_LIMITS=default sh generate.sh`), everything was delivered in full
except the burst: of 500 small commands fired in one tick, 60 arrived from
each client, which is the default rate of an event. A game that needs such a
burst raises that event's `rate`, and with it the two limits the burst meets
next: `frames_to_server`, since a packet holds 256 frames by default, and
`messages_per_second`, whose default allows a burst of 480.

## Budgets

Frit is compared with BlinkBlox on the mixed workload, with equal messages
delivered. A release needs a written justification if either holds:

- median script time on the server or on the client is more than 15% above
  BlinkBlox's
- p99 latency is more than 20% above BlinkBlox's

Session medians of one subject differed by up to 13% between sessions. The
comparison therefore uses at least three sessions per subject, run in turn,
and a difference counts only if the two sets of session medians do not
overlap. The latency threshold is judged on a live server, not in Studio.
`tools/summarize.py --budget FritBatched` applies these rules to a set of
reports, and tells an inconclusive result apart from one inside the budget.

### Where Frit stands

Three sessions each of BlinkBlox and batched Frit in turn on the `Short`
profile, the median of the session medians. These ran after the
[send and receive paths were shortened](../../../docs/performance.md#less-work-for-each-message),
and the tables above did not.

| | BlinkBlox, 1 client | Frit, batched | BlinkBlox, 8 clients | Frit, batched |
| --- | --- | --- | --- | --- |
| Server script time, µs per tick | 27.5 (27.1 to 28.8) | 26.1 (25.8 to 26.2) | 78.4 (78.4 to 78.5) | 82.0 (78.1 to 82.3) |
| Client script time, µs per tick | 30.0 (29.6 to 31.3) | 26.1 (26.0 to 26.3) | 37.7 (37.6 to 38.6) | 33.5 (32.7 to 33.8) |
| Latency, p99 ms | 8.2 (8.1 to 9.5) | 8.7 (7.6 to 9.2) | 8.9 (8.9 to 8.9) | 8.6 (8.5 to 8.9) |

Batched, Frit is 5% below BlinkBlox on the server with 1 client and 13% below
on the client, and the session medians do not overlap. With 8 clients its
client is 11% below and its server 5% above, with sessions that overlap. What
is left on the server is in receiving: each of the 560 packets a second costs
Frit about 0.5 µs more, for the rate limit and decode budget it checks. The
engine reported 22.6 KB a second leaving Frit's server and 20.5 leaving
BlinkBlox's.

Before those changes batched Frit was 10% above BlinkBlox on the server with
1 client, 30.4 µs against 27.6, and 17% above with 8, 87.6 against 74.8.

The sessions above ran on wire version 1. Version 2 lets a frame hold a
[run](../../../docs/spec/wire.md#packets-and-frames) of one message, and the
same comparison was repeated with it the next day:

| | BlinkBlox, 1 client | Frit, batched | BlinkBlox, 8 clients | Frit, batched |
| --- | --- | --- | --- | --- |
| Server script time, µs per tick | 27.2 (27.1 to 27.7) | 26.5 (25.5 to 27.0) | 80.7 (75.3 to 82.0) | 87.0 (84.6 to 89.3) |
| Client script time, µs per tick | 29.6 (29.1 to 30.0) | 25.1 (25.0 to 26.0) | 39.6 (39.2 to 40.4) | 35.5 (35.2 to 35.6) |
| Leaving the server, KB a second | 20.4 | 19.6 | 20.5 | 19.6 |

Runs took 13% off the data Frit's server sends, from 22.6 KB a second to
19.6, and left script time where it was: three sessions of the version 1
build with 8 clients on the second day gave 84.9 µs (82.6 to 89.3) on the
server, which overlaps. With 8 clients Frit's server is 8% above BlinkBlox
here, inside the budget.

Without batching Frit took 48.4 µs on the server and 46.3 on the client with
1 client, measured before the changes. That is the price of one packet for
each unreliable message, and it is the default deliberately: losing a packet
then loses one message, not a tick's worth. On this workload it costs about
20 µs of a 16,667 µs frame on each side.

## On a live server

The mixed workload on Roblox's servers, with one client joining from the
Roblox client: three sessions per subject on the `Short` profile, each on a
new server, the subjects in turn. The median of the session medians, with
the lowest and highest:

| | BlinkBlox | Frit, batched |
| --- | --- | --- |
| Server script time, µs per tick | 50.7 (47.0 to 76.8) | 63.5 (62.3 to 65.7) |
| Client script time, µs per tick | 30.0 (29.8 to 30.1) | 32.4 (31.3 to 32.7) |
| Latency, p99 ms | 26.6 (23.8 to 27.2) | 27.3 (26.0 to 28.7) |

These sessions ran before the
[send and receive paths were shortened](../../../docs/performance.md#less-work-for-each-message)
and on wire version 1, so they measure an older build than the tables under
[Where Frit stands](#where-frit-stands). They have not been repeated since.
In Studio that older build was 10% above BlinkBlox on the server with 1
client, where the later one is 5% below.

Every message was delivered in all six sessions, the 15,000 unreliable ones
of each repeat included, and the servers held 60 ticks a second.

On the server Frit's median is 25% above BlinkBlox's, but the sets overlap:
one BlinkBlox session ran at 76.8 µs, above every Frit session, and a
server's hardware differs from one session to the next by more than the
tools do. By the rule above the difference does not count, and it is not
evidence that Frit is inside its 15% either. The client was the same machine
throughout and took 8% longer with Frit, inside the budget. The p99 latency
is 3% above, inside its 20%, and the sessions overlap.
