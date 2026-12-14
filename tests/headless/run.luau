--!strict
-- Runs the generated server and client against each other in one Luau VM, with the test
-- build's link in place of the engine. `tests/headless.sh` builds the modules this
-- requires and runs it.

local Client = require("./net/client")
local Memory = require("./net/Memory")
local Server = require("./net/server")

local player = Memory.Player

local function expect(actual: any, expected: any, what: string)
	if actual ~= expected then
		error(`{what}: expected {expected}, got {actual}`, 2)
	end
end

-- Nothing is sent before the network starts.
expect(Server.State(), "Created", "the server's state")
expect(Client.State(), "Created", "the client's state")
local early, earlyReason = Client.Shop.Buy.Fire(7, 1)
expect(early, false, "a Fire before StartAsync")
expect(earlyReason, "NotReady", "its reason")

-- A wait for readiness has a bound, and starts nothing.
expect(pcall(Client.WaitUntilReadyAsync :: any), false, "a wait without a time")
local impatient = Memory.Spawn(Client.WaitUntilReadyAsync, 2)
local patient = Memory.Spawn(Client.WaitUntilReadyAsync, 10)
Memory.Step(1)
expect(impatient.n, 0, "a wait before its time is up")
Memory.Step(1)
expect(impatient[1], false, "a wait that ran out")
expect(impatient[2], "Timeout", "its reason")
expect(Client.State(), "Created", "the client's state after a wait")

-- The handshake.
Server.Start()
expect(Server.IsReady(player), false, "IsReady before the handshake")
local started = Memory.Spawn(Client.StartAsync)
expect(started.n, 0, "StartAsync yields until the server answers")
expect(patient.n, 0, "a wait during startup")
Memory.Settle()
expect(started[1], true, "StartAsync")
expect(patient[1], true, "the wait that was still open")
expect(Memory.Spawn(Client.WaitUntilReadyAsync, 1)[1], true, "a wait once ready")
expect(Client.State(), "Ready", "the client's state")
expect(Server.IsReady(player), true, "IsReady")

-- A reliable event to the server, and its validation.
local bought: { { any } } = {}
Server.Shop.Buy.On(function(who: Player, id: number, amount: number)
	table.insert(bought, { who, id, amount } :: { any })
end)
expect(Client.Shop.Buy.Fire(7, 3), true, "Fire")
expect(#bought, 0, "a message waits for the frame")
Memory.Settle()
expect(#bought, 1, "messages the server got")
expect(bought[1][1], player, "who sent it")
-- A test can give the player what a listener reads from one.
local extended = player :: any
extended.GetAttribute = function(_self: Player, name: string): string
	return name
end
expect(bought[1][1]:GetAttribute("Team"), "Team", "a member a test added")
expect(bought[1][2], 7, "its first argument")
expect(bought[1][3], 3, "its second argument")
expect(pcall(Client.Shop.Buy.Fire :: any, 7, 11), false, "a value out of range")

-- The event's rate is two every four seconds, so a token comes back every two.
for _ = 1, 3 do
	Client.Shop.Buy.Fire(1, 1)
end
Memory.Settle()
expect(#bought, 2, "messages within the rate")
Memory.Step(1)
Client.Shop.Buy.Fire(2, 2)
Memory.Settle()
expect(#bought, 2, "messages after one second")
Memory.Step(1)
Client.Shop.Buy.Fire(2, 2)
Memory.Settle()
expect(#bought, 3, "messages after two seconds")

-- A map to the client.
local stocked: { [number]: number }? = nil
Client.Shop.Stocked.On(function(stock: { [number]: number })
	stocked = stock
end)
expect(Server.Shop.Stocked.Fire(player, { [7] = 5, [9] = 0 }), true, "the server's Fire")
Memory.Settle()
assert(stocked, "the client got no stock")
expect(stocked[7], 5, "a map entry")
expect(stocked[9], 0, "another")
expect(Server.Shop.Stocked.FireAll({}), true, "FireAll")
Memory.Settle()
expect(next(stocked :: any), nil, "an empty map")

-- An unreliable event.
local moves = 0
Server.Shop.Moved.On(function(_who: Player, x: number, y: number)
	moves += 1
	expect(x, 0.5, "x")
	expect(y, -2, "y")
end)
Client.Shop.Moved.Fire(0.5, -2)
Memory.Settle()
expect(moves, 1, "unreliable messages")

-- A request, its reply and its timeout.
local missing = Memory.Spawn(Client.Shop.Find.CallAsync, 7)
Memory.Settle()
expect(missing[1].Error, "NoHandler", "a request nothing handles")

local hold = false
local tags: { [string]: true } = { new = true }
local stopHandling = Server.Shop.Find.Handle(function(_who: Player, id: number)
	if hold then
		coroutine.yield()
	end
	return if id == 7 then { id = 7, label = "Lamp", tags = tags } else nil
end)
local found = Memory.Spawn(Client.Shop.Find.CallAsync, 7)
expect(found.n, 0, "CallAsync yields until the reply")
Memory.Settle()
expect(found[1].Ok, true, "the call")
expect(found[1].Value.label, "Lamp", "what it returned")
expect(found[1].Value.tags.new, true, "a set in the reply")
local nothing = Memory.Spawn(Client.Shop.Find.CallAsync, 8)
Memory.Settle()
expect(nothing[1].Ok, true, "a call that returns nil")
expect(nothing[1].Value, nil, "its value")

hold = true
local late = Memory.Spawn(Client.Shop.Find.CallAsync, 7)
Memory.Settle()
expect(late.n, 0, "a call the handler has not answered")
Memory.Step(1.5)
expect(late.n, 0, "the call before its timeout")
Memory.Step(1)
expect(late[1].Error, "Timeout", "the call after two seconds")
stopHandling()

-- The player leaves, and the server stops.
Memory.Leave()
expect(Server.IsReady(player), false, "IsReady after the player left")
local gone, goneReason = Server.Shop.Stocked.Fire(player, {})
expect(gone, false, "a Fire to a player who left")
expect(goneReason, "Disconnected", "its reason")
Server.Destroy()
Memory.Settle()
expect(Server.State(), "Closed", "the server's state")
expect(Client.State(), "Closed", "the client's state once the scope is gone")
expect(Memory.Spawn(Client.WaitUntilReadyAsync, 1)[2], "Closed", "a wait once closed")

print("headless: the generated server and client passed")
