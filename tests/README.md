# Tests

`cargo test` runs the compiler's tests: the unit tests beside each stage, the
commands against an in-memory file system (`commands.rs`, and `diff.rs` for
`frit diff`), the fixture projects (`fixture.rs`), the specification's identity
example (`identity.rs`), the schema examples in the README, the guide and the
recipes (`docs.rs`), a few thousand builds of fixtures with one file damaged
(`mutation.rs`) and two hundred schemas of generated shapes (`shapes.rs`).
None of them run Luau.

`mutation.rs` damages each of two fixtures 4,000 times from fixed seeds, in
memory, which is most of the time `cargo test` takes. It also compares each
build that succeeds with the undamaged one, and `frit diff` has to find a
change in the protocol exactly when the fingerprint changed. `FRIT_MUTATION_CASES`
runs the first so many seeds instead. CI sets it to 500 on Windows, where the
cases take longest, and runs all of them on Linux and macOS.

## CI

`.github/workflows/ci.yml` runs the tests on Linux, macOS and Windows,
`rustfmt` and Clippy once, a build with the oldest supported toolchain, and
the Luau checks below. A newer push to a pull request cancels the run of the
one before. A run records the tree it checked and whether it passed as a
status named `ci/tree` on the commit. A push to `main` that brings exactly
that tree, a fast-forward of an up-to-date pull request, skips the checks
when the newest record is a pass less than a week old. Any other push to
`main` runs them all. A change to nothing but Markdown skips them too, unless
it touches a page whose examples the tests build: the README, the guide, the
recipes, the page on moving from Zap or the diagnostic reference. `passed`
is the job to require: it fails unless every job passed or the gate found
nothing to check.

## Fixtures

Each directory under `fixtures/` is a Frit project.

| Fixture | What it is for |
| --- | --- |
| `game` | An ordinary schema with a few namespaces. Its output is committed. |
| `edge` | Every type, names that collide with the generator's own, names long enough to need every line-breaking rule, and namespaces whose events all go one way, carry no data or only pass declared types on, and requests of every shape. Its output is committed. |
| `scale` | A namespace of 1,005 messages, which is generated in parts and has requests among them, enough messages for the protocol index and the routes to be split too, more types than a Luau scope can hold as locals, and a struct at the field limit. Its output is large and is not committed. |
| `domains` | A thousand events of mixed shapes in twenty namespaces, one to a file, the way a large game divides its schema, with a packet budget below a client's frame rate. Its output is not committed. |

`fixture.rs` fails when committed output is out of date. After a deliberate
change to the generator, run `frit build` in `fixtures/game` and
`fixtures/edge` and commit the result. StyLua, Selene and Luau's type checker
under both solvers should accept the output unchanged:

```sh
stylua --check tests/fixtures runtime
selene tests/fixtures runtime
sh tests/typecheck.sh
```

`shapes.rs` leaves what it builds in `target/tmp/shapes`: its random schemas,
and one written by hand with names of the greatest length the layout is
tested for. Run it and then the two linters on that directory to check the
generator's layout rules on names and signatures the fixtures do not have:

```sh
cargo test --test shapes
stylua --check target/tmp/shapes
selene target/tmp/shapes
```

`typecheck.sh` runs Luau's type checker, under both solvers, on the four
fixtures' output, on the Studio test project and on the project the
[guide](../docs/guide.md) builds, with the guide's Luau examples as its
scripts. The [recipes](../docs/recipes.md) are checked the same way, and so
is the [benchmark harness](../bench/README.md) with every subject generated,
which needs Zap, Blink and BlinkBlox from `rokit.toml`. Errors in what those
three generate are not counted. It downloads a Roblox definitions file unless
`ROBLOX_DEFINITIONS` names one.

## Headless test

`headless/` is a small project with a [test build](../docs/testing.md), and
`headless/run.luau` runs its server and client against each other: the
handshake, events both ways, a rate, a request with its timeout, threads
that are closed or fail while they wait, and the player leaving.
`headless/frames.luau` has a client send steadily for a minute at 60, 144 and
240 frames a second. It checks that every reliable message arrives in order,
that few are held back, that a full queue stops at its limit, and that nothing
arrives once either side has gone. `headless/pacing/` is a project of its own,
built once for each of nine sets of budgets, some so low that they are always
used up, and two without unreliable events. Its client sends unreliable streams far over every budget, bursts,
flushes by hand and random traffic, over a network that holds reliable packets
back and delivers them together, and every reliable message has to arrive in
order. `headless/allowance.luau` queues more for
forty players without clients than a frame's shared byte allowance can send,
has players leave around the one the next frame has to start with, and checks
who each frame serves, in what order, that everyone still gets their turn when messages use
up a player's allowance and the shared one to the byte, frame after frame and
with players leaving, and that a player who left gives their queue back to the
server's total. `headless/fairness.luau` runs random messages, joins,
departures and flushes against allowances of a few messages, 1,500 frames for
each of eight fixed seeds, and checks that players take turns: nobody has a
second one before a player who was left out, and who joins later has none. A
failure names its seed, which repeats it. `headless/wide.luau` covers messages of more
than three arguments, which each side decodes into one list it reuses: values
of every kind, an instance among them, nil in any position, packets either
side of the list's limits of 64 and 1,024 values, listeners that yield, fail,
send or connect while a packet is delivered, and refused, rate-limited and
unheard frames. Weak tables check that no packet's values stay held after it,
and a packet of 16-argument messages must allocate no more than one of
one-argument messages. Those decoders end with a call to the message's encoder
in a branch that never runs, for the type checker, and `headless/dead.luau`
checks that the compiler drops it: every message module compiles to the same
bytecode without those branches at `-O1` and `-O2`. `headless/deep.luau` checks
that tables with many fields and an array nested nearly as deep as the compiler
allows compile at every optimization level, and that two of them arrive whole.
`headless/reentry.luau` checks that a listener cannot run a frame of its own
while its packet has frames left, and `headless/link.luau` what the link does
for players without clients: packets keep the instances they were sent with, an
error in what receives one does not stop the others, and a player who left is
let go. `headless/counters.luau` holds `Network.Counters` against what the
script counts itself: random traffic, every reason a packet or a message is
dropped for, and what is left once players and both sides are gone.
`headless/client.luau` plays the server, and sends the client each kind of
packet it has to refuse. All twelve run under
[Lune](https://github.com/lune-org/lune), which `rokit.toml` pins:

```sh
sh tests/headless.sh
```

`typecheck.sh` type checks the same test build. A pass says the generated
modules agree with each other. It says nothing about the engine. It then
damages copies of a wide decoder so that one value has the wrong type, may be
nil or lacks a field, and both solvers must refuse each in the branch that
calls the encoder.

## Studio tests

The generated modules and the runtime are tested in Roblox Studio, because
remotes, players and the engine's limits only exist there. `studio/` is a Rojo
project that maps the four fixtures into one place with the test scripts.

```sh
cargo build
(cd tests/fixtures/scale && ../../../target/debug/frit build)
(cd tests/fixtures/domains && ../../../target/debug/frit build)
rojo build tests/studio/default.project.json -o frit-tests.rbxl
```

Open the place in Studio and run this from the command bar, which starts a
server and two clients and returns the results as JSON:

```luau
print(game:GetService("StudioTestService"):ExecuteMultiplayerTestAsync(2, { Clients = 2 }))
```

Playing the place by hand runs the same cases with one client, apart from the
ones that need a second and the lifecycle cases, which bring in clients of
their own with `StudioTestService:AddPlayers` and have them leave. Either way
each case prints a `[FritTest]` line, and the last line counts passes and
failures. A run takes about a minute.

The lifecycle cases cannot reach every race. The server's flush stops early
for the frame only when its shared byte allowance runs out, which takes more
recipients than Studio can run, so a player leaving in the middle of one is
tested headless instead, in `headless/allowance.luau`.

The server script runs the cases in `studio/src/server/Cases`. A client does
nothing on its own: it answers the steps the server asks for, which are in
`studio/src/client/Steps.luau`.

A pass here is evidence about one Studio version. It says nothing about a live
server.
