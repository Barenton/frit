# Results, 2026-12-20

BlinkBlox 1.6.4 and batched Frit on the mixed workload, with 1, 2, 4 and 8
clients, in Roblox Studio 0.751 on the Windows 11 machine with an AMD Ryzen 7
9800X3D that the [earlier results](../2026-12-13/README.md) name. Frit's
compiler and runtime are those of `v0.2.1`, built from commit `cbad211` with
no uncommitted changes, its limits raised as the
[benchmark notes](../../README.md) describe.

Each subject ran three sessions for each client count on the `Short`
profile. The sessions ran in turn: three rounds of 1, 2, 4 and 8 clients,
with BlinkBlox first in the first and third rounds and Frit first in the
second. Every report records its build and engine, every message was
delivered, and no run was left out. The reports are not kept in the
repository.

A cell is the median of the three session medians, with the lowest and
highest. Script time is send and receive time together.

## Mixed workload

| Clients | | BlinkBlox | Frit, batched |
| --- | --- | --- | --- |
| 1 | Server script time, µs per tick | 26.6 (26.5 to 26.6) | 25.5 (24.5 to 26.1) |
| | Client script time, µs per tick | 30.3 (30.1 to 31.4) | 25.5 (24.2 to 26.0) |
| | Latency, p99 ms | 8.6 (8.1 to 9.9) | 8.6 (7.3 to 8.8) |
| 2 | Server script time, µs per tick | 32.1 (32.0 to 33.5) | 34.2 (31.6 to 35.1) |
| | Client script time, µs per tick | 28.3 (28.1 to 28.4) | 24.1 (24.0 to 24.2) |
| | Latency, p99 ms | 9.2 (8.4 to 9.7) | 8.4 (8.3 to 8.8) |
| 4 | Server script time, µs per tick | 51.6 (47.8 to 52.2) | 49.8 (48.5 to 52.3) |
| | Client script time, µs per tick | 30.0 (29.7 to 30.3) | 26.6 (26.4 to 26.8) |
| | Latency, p99 ms | 9.4 (9.2 to 9.5) | 8.2 (8.2 to 9.1) |
| 8 | Server script time, µs per tick | 75.1 (73.9 to 76.8) | 79.6 (77.8 to 80.7) |
| | Client script time, µs per tick | 35.9 (35.3 to 36.5) | 32.1 (31.9 to 32.4) |
| | Latency, p99 ms | 8.7 (8.5 to 9.1) | 8.8 (8.8 to 9.2) |

`tools/summarize.py --budget FritBatched` finds Frit inside the
[budgets](../2026-12-13/README.md#budgets) at every client count. Latency is
not judged, since these sessions ran in Studio.

- A client costs 11% to 16% less with Frit at every count.
- The server is level at 1 and 4 clients. At 2 clients Frit's median is 7%
  above, with sessions that overlap. At 8 it is 6% above, and the sessions
  do not overlap. On 2026-12-13 the same comparison gave 8% above, with
  Studio 0.750.

## The server with more clients

| Clients | | BlinkBlox | Frit, batched |
| --- | --- | --- | --- |
| 1 | Server send, µs per tick | 15.5 (15.5 to 15.6) | 14.5 (13.7 to 14.6) |
| | Server receive | 11.1 (11.0 to 11.2) | 11.1 (10.8 to 11.5) |
| 2 | Server send | 15.5 (14.9 to 15.6) | 14.0 (13.9 to 14.5) |
| | Server receive | 17.1 (16.1 to 18.0) | 20.4 (17.1 to 21.0) |
| 4 | Server send | 16.4 (16.0 to 16.6) | 14.1 (14.0 to 15.7) |
| | Server receive | 35.5 (31.3 to 36.0) | 35.9 (33.0 to 38.1) |
| 8 | Server send | 18.9 (18.9 to 19.5) | 17.4 (17.3 to 18.0) |
| | Server receive | 56.2 (54.4 to 57.9) | 62.1 (58.8 to 63.5) |

Frit's server sends for less at every count. What it gives back is in
receiving: with 8 clients the server takes 560 packets a second, 9.3 a tick,
and Frit spends 5.9 µs a tick more on them than BlinkBlox, about 0.6 µs a
packet. That is close to the 0.5 µs a packet the
[earlier results](../2026-12-13/README.md#where-frit-stands) put down to the
rate limits and the decode budget Frit checks, but it has not been profiled,
and at 4 clients the two receive about equally.
