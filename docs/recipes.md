# Recipes

Short answers to things a game usually needs. The first introduces requests,
and the rest use only what the [guide](guide.md) introduces.

## Answer a client's message

A request is a message from the client that the server answers. It declares
what comes back:

```text
namespace Shop

request Buy {
    from: client,
    data: (itemId: u32),
    returns: bool,
    rate: 5/s,
}

event Stock {
    from: server,
    data: (itemIds: u32[0..64]),
}
```

On the server, the handler's return value is the answer:

```luau
Network.Shop.Buy.Handle(function(player: Player, itemId: number): boolean
	return purchase(player, itemId)
end)
```

On the client, `CallAsync` waits for it:

```luau
local function buyAsync(itemId: number): boolean
	local result = Network.Shop.Buy.CallAsync(itemId)
	if not result.Ok then
		warn(`Buy was not answered: {result.Error}`)
		return false
	end
	return result.Value
end
```

A call can end without an answer: the server may refuse the request for its
rate, the handler may fail, or the player's connection may be slow enough for
the call to reach its timeout, which is 5 seconds unless the request sets a
`timeout`. `Timeout` does not say whether the purchase happened, because the
handler may have run and its reply come late. Send the state that matters as
an event too, as the next recipe does, so the client ends up right either
way. [Requests](spec/runtime.md#requests) lists every error.

## Send a player everything when they arrive

A player can be sent to once their client has finished starting, which is
later than `PlayerAdded`. Register the callback before `Start`:

```luau
Network.OnPlayerReady(function(player: Player)
	Network.Shop.Stock.Fire(player, itemsInStock())
end)
```

Send the full state there and the changes as they happen afterwards. Reliable
events arrive in the order they were sent, so a change fired after the
snapshot is applied after it.

## Send to some of the players

`FireList` takes the players and sends the message once to each:

```luau
local sent, reason, failed = Network.Shop.Stock.FireList(team:GetPlayers(), itemsInStock())
if not sent and failed then
	for player, why in failed do
		warn(`{player.Name} was not sent the stock: {why}`)
	end
elseif not sent then
	warn(`nobody was sent the stock: {reason}`)
end
```

A player in the list who is not ready is in `failed`, and the others are
still sent to. [Results](spec/runtime.md#results) has the details.

The players can also be the keys of a table, which is how a game often keeps
who is in a round. To reach everyone but one player, such as the one whose
action the others are being told about, pass `Network.Except(player)`.

## Move many things every frame

Two shapes work for positions that change all the time. One message for each
entity, batched so that they share packets:

```text
event Moved {
    from: server,
    delivery: unreliable,
    batch: true,
    data: (id: u16, position: Vector3),
}
```

Or one message that holds several:

```text
struct Entity {
    id: u16,
    position: Vector3,
}

event Snapshot {
    from: server,
    delivery: unreliable,
    data: (entities: Entity[0..60]),
}
```

An unreliable message has to fit one packet of 960 bytes, and the compiler
rejects a schema whose largest message does not. Sixty of these entities is
845 bytes with the message's header. With the first shape there is nothing to size: Frit fills each
packet and starts another. With the second, the game decides which entities
go together, which matters when a client should apply them as one step.

## Send a lot without holding up the rest

What a client sends reliably leaves in order and within the player's byte
budget: by default 24 KB at once, then 32 KB a second. Something larger, such as
the layout of a shop the player has built, holds up everything fired after it.
Send it in parts, each with a request, and the next part once the last one was
answered:

```text
struct Placed {
    item: u16,
    position: Vector3,
}

request SaveLayout {
    from: client,
    data: (first: u16, items: Placed[1..200]),
}
```

```luau
local PART = 200

local function saveLayoutAsync(placed: { { item: number, position: Vector3 } }): boolean
	for first = 1, #placed, PART do
		local last = math.min(first + PART - 1, #placed)
		local part = table.move(placed, first, last, 1, {})
		local result = Network.Shop.SaveLayout.CallAsync(first, part)
		if not result.Ok then
			return false
		end
	end
	return true
end
```

Only one part is in the queue at a time, so what is fired meanwhile waits for
less than a tenth of a second: 200 of these items are 2.8 KB. Larger parts take
fewer round trips and hold up the rest for longer. On the server the handler
puts each part in its place, and it still has to decide how many items a player
may save.

## Give each system its own namespace

A module that deals with one part of the game can require that namespace's
module instead of the root:

```luau
local Shop = require(ServerScriptService.Server.network.Shop)

Shop.Buy.Handle(function(player: Player, itemId: number): boolean
	return purchase(player, itemId)
end)
```

It is the same table the root module holds as `Network.Shop`, and it uses the
same remotes. Something still has to require the root module and call `Start`
once, after the systems have connected their listeners and handlers.

## Check the build in CI

Commit the lockfile. For `frit verify`, commit the generated modules and the
manifest as well: it compares the modules with the manifest. Then one of
these in CI:

```sh
frit verify            # the committed modules and lockfile match the schema
frit build --locked    # build, but fail if the lockfile would change
```

`frit check --json` prints the schema's problems in a form a tool can read.

## See what a change does to the protocol

A field added to one struct changes every message that uses it. `frit diff`
[lists what changed](spec/project.md#comparing-builds) since another build,
given that build's manifest:

```sh
git show main:network/frit.manifest.json > before.json
frit diff --against before.json
```

It prints nothing when both sides still agree on everything and no rate or
budget changed, which is what to expect after moving declarations to another
file or renaming a type. In a project that does not commit its manifest, run
`frit inspect > before.json` before making the change.

## Test code that uses Frit

Keep the rules in functions and let the listener only call them. `purchase`
above takes a player and an item and can be tested with no network at all.

Code that fires an event can run in a test without a started network. `Fire`
then returns `false` and `NotReady`. It does not throw, and it does not look
at its arguments.

For what only a running game shows, such as two clients and what each
receives, Studio can start a server and several clients from a script with
`StudioTestService:ExecuteMultiplayerTestAsync`. Frit's own
[Studio tests](../tests/README.md#studio-tests) work this way.
