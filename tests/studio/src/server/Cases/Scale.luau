--!strict
-- The scale fixture: a namespace of a thousand events, generated in parts, with more types
-- than a Luau scope has room for as locals, a struct at the field limit, and message IDs
-- past one byte. Its network is the one that starts before any player has joined and the
-- one a player leaves.

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local ServerScriptService = game:GetService("ServerScriptService")

local Tests = ReplicatedStorage.Tests
local shared = ReplicatedStorage.ScaleShared.network

local Check = require(Tests.Check)
local Codec = require(shared.Codecs.Scale)
local Harness = require(script.Parent.Parent.Harness)
local Network = require(ServerScriptService.ScaleServer.network)
local Samples = require(Tests.Samples)
local ScaleModule = require(ServerScriptService.ScaleServer.network.Scale)
local Wire = require(shared.Runtime.Wire)

local Scale = Network.Scale

local SCRATCH = buffer.create(65539)
local EVENTS_SENT = 502
local EVENTS_RECEIVED = 501

local function codecs()
	local wideEnd = Codec.WriteWide(SCRATCH, 0, Samples.Wide())
	Wire.ResetCost(math.huge)
	local wide, readEnd = Codec.ReadWide(SCRATCH, 0, wideEnd)
	Check.Equal(readEnd, wideEnd, "where reading the struct ended")
	Check.Same(wide, Samples.Wide(), "wide")

	local manyEnd = Codec.WriteMany(SCRATCH, 0, Samples.Many())
	Wire.ResetCost(math.huge)
	local many, manyReadEnd = Codec.ReadMany(SCRATCH, 0, manyEnd)
	Check.Equal(manyReadEnd, manyEnd, "where reading the union ended")
	Check.Same(many, Samples.Many(), "many")

	-- One byte short at the end is caught by the last field's check.
	Wire.ResetCost(math.huge)
	local ok, problem = pcall(Codec.ReadWide :: any, SCRATCH, 0, wideEnd - 1)
	Check.Equal(ok, false, "reading a struct cut short")
	Check.Equal(problem, Wire.Malformed, "the failure")

	local bad = Samples.Wide() :: any
	bad.f118 = "text"
	Check.Throws("Scale.Wide.f118", Codec.WriteWide, SCRATCH, 0, bad)
end

local function modules()
	local sending, receiving = 0, 0
	for _, event in (Scale :: any) :: { [string]: any } do
		if event.Fire then
			sending += 1
		end
		if event.On then
			receiving += 1
		end
	end
	Check.Equal(sending, EVENTS_SENT, "events the server sends")
	Check.Equal(receiving, EVENTS_RECEIVED, "events the server receives")
	Check.Equal(table.isfrozen(Scale.Down499), true, "an event's table is frozen")
end

local function transport(context: Harness.Context)
	local player = context.MainPlayer
	local values: { number } = {}
	local wides: { { any } } = {}
	Scale.Up000.On(function(_who: Player, value: number)
		table.insert(values, value)
	end)
	Scale.Up499.On(function(_who: Player, value: number)
		table.insert(values, value)
	end)
	Scale.UpWide.On(function(_who: Player, wide, many)
		table.insert(wides, Check.List(wide, many))
	end)
	local limited = 0
	Scale.Up001.On(function()
		limited += 1
	end)

	local started, reason = context.Main("start", "Scale")
	Check.Equal(started, true, `StartAsync ({reason})`)
	Harness.WaitFor("the server to see Ready", function()
		return Network.IsReady(player)
	end)

	Check.Equal(Scale.Down000.Fire(player, 1), true, "Fire Down000")
	Check.Equal(Scale.Down499.Fire(player, 65535), true, "Fire Down499")
	Check.Equal(Scale.DownWide.Fire(player, Samples.Wide(), Samples.Many()), true, "Fire DownWide")
	Harness.WaitFor("the client to get all three", function()
		return context.Main("count", "DownWide") == 1
	end)
	Check.Same(context.Main("take", "Down000"), { { 1 } }, "Down000")
	Check.Same(context.Main("take", "Down499"), { { 65535 } }, "Down499")
	context.Main("checkWide", 1)

	Check.Equal(context.Main("fire", "Scale.Scale.Up499", 499), true, "the client's Fire Up499")
	Check.Equal(context.Main("fire", "Scale.Scale.Up000", 7), true, "the client's Fire Up000")
	Check.Equal(context.Main("fireWide"), true, "the client's Fire UpWide")
	Harness.WaitFor("the server to get all three", function()
		return #wides == 1
	end)
	Check.Same(values, { 499, 7 }, "values in the order they were sent")
	Check.Same(wides[1], Check.List(Samples.Wide(), Samples.Many()), "the wide arguments")

	-- The project sets `budgets.event_rate` to 4, and the seven leave in one packet.
	Check.Equal(context.Main("fireMany", "Scale.Scale.Up001", 7, 1), 7, "calls the client accepted")
	Check.Equal(context.Main("fire", "Scale.Scale.Up000", 8), true, "an event sent after them")
	Harness.WaitFor("the server to get the event sent last", function()
		return #values == 3
	end)
	Check.Equal(limited, 4, "events within the configured default rate")

	-- With two clients ready and nobody else in the game, this is one call to the engine.
	local other, otherPlayer = context.Other, context.OtherPlayer
	context.Main("listenTick")
	if other and otherPlayer then
		other("listenTick")
		local otherStarted, otherReason = other("start", "Scale")
		Check.Equal(otherStarted, true, `the other client's StartAsync ({otherReason})`)
		Harness.WaitFor("the server to see the other client Ready", function()
			return Network.IsReady(otherPlayer)
		end)
	end
	Check.Equal(Network.Fast.Tick.FireAll(5), true, "an unreliable FireAll")
	Harness.WaitFor("every ready client to get it", function()
		return context.Main("count", "Tick") == 1 and (not other or other("count", "Tick") == 1)
	end)
	Check.Same(context.Main("take", "Tick"), { { 5 } }, "Tick")

	-- Batched, the three share the one packet that the next flush sends to everyone.
	for value = 1, 3 do
		Check.Equal(Network.Fast.Held.FireAll(value), true, "a batched FireAll")
	end
	Harness.WaitFor("every ready client to get the batch", function()
		return context.Main("count", "Held") == 3 and (not other or other("count", "Held") == 3)
	end)
	Check.Same(context.Main("take", "Held"), { { 1 }, { 2 }, { 3 } }, "Held")
end

-- A namespace in parts has the types of its requests where one module would have them, and
-- a reply is kept apart from the event with its name.
local function requests(context: Harness.Context)
	local function fetch(_player: Player, id: number): ScaleModule.FetchValue
		return { pace = "Fast", other = if id == 0 then nil else "Slow" }
	end
	local handler: ScaleModule.FetchHandler = fetch
	local removers: { () -> () } = {
		Scale.Fetch.Handle(handler),
		Scale.FetchWide.Handle(Samples.Wide),
	}
	Check.Same(
		context.Main("fetch", 1),
		{ Ok = true, Value = { pace = "Fast", other = "Slow" } },
		"Fetch"
	)
	Check.Same(context.Main("fetch", 0), { Ok = true, Value = { pace = "Fast" } }, "a nil field")
	context.Main("checkFetchWide")
	Check.Equal(Scale.FetchReply.Fire(context.MainPlayer, 77), true, "Fire FetchReply")
	Harness.WaitFor("the event named like a reply", function()
		return context.Main("count", "FetchReply") == 1
	end)
	Check.Same(context.Main("take", "FetchReply"), { { 77 } }, "FetchReply")
	for _, remove in removers do
		remove()
	end
end

-- The second client leaves for good, so this runs after every case that needs it.
local function leaving(context: Harness.Context)
	local other, otherPlayer = context.Other :: Harness.Client, context.OtherPlayer :: Player
	Check.Equal(Network.IsReady(otherPlayer), true, "IsReady before the player leaves")

	-- A listener that is still running when its player leaves.
	local running = false
	local outcome: { any }? = nil
	local disconnect = Scale.Up002.On(function(who: Player)
		running = true
		while who.Parent do
			task.wait()
		end
		outcome = table.pack(Scale.Down000.Fire(who, 1))
	end)
	Check.Equal(other("fire", "Scale.Scale.Up002", 1), true, "the other client's Fire")
	Harness.WaitFor("the listener to start", function()
		return running
	end)
	otherPlayer:Kick("Leaving is part of the test.")
	Harness.WaitFor("the listener to see the player gone", function()
		return outcome ~= nil
	end)
	disconnect()
	local sent = outcome :: { any }
	Check.Equal(sent[1], false, "Fire to a player who left")
	Check.Equal(sent[2], "Disconnected", "its reason")
	Check.Equal(Network.IsReady(otherPlayer), false, "IsReady after the player left")

	-- The player who stayed is still served.
	context.Main("clear", "Tick")
	local ok, reason, failed = Network.Fast.Tick.FireAll(6)
	Check.Equal(ok, true, `FireAll ({reason})`)
	Check.Equal(failed, nil, "its failures")
	Harness.WaitFor("the player who stayed to get it", function()
		return context.Main("count", "Tick") == 1
	end)
	Check.Equal(Scale.Down000.Fire(context.MainPlayer, 2), true, "Fire to the player who stayed")
end

local function destroyInListener(context: Harness.Context)
	local logged = #context.Logs
	local destroyed = false
	Scale.Up003.On(function()
		Network.Destroy()
		destroyed = true
	end)
	Check.Equal(context.Main("fire", "Scale.Scale.Up003", 1), true, "the client's Fire")
	Harness.WaitFor("the listener to destroy the network", function()
		return destroyed
	end)
	Check.Equal(Network.State(), "Closed", "the server's state")
	Harness.WaitFor("the client to close", function()
		return context.Main("state", "Scale") == "Closed"
	end)
	for index = logged + 1, #context.Logs do
		if string.find(context.Logs[index], "A listener for Scale.Up003 failed", 1, true) then
			error(`Destroy raised inside a listener: {context.Logs[index]}`, 0)
		end
	end
end

return table.freeze({
	-- Runs before the test clients are waited for.
	Early = function()
		Harness.Case("a network started before anyone joined", function()
			Network.Start()
			Check.Equal(Network.State(), "Ready", "the server's state")
		end)
	end,
	Cases = function(context: Harness.Context)
		Harness.Case("a 128-field struct and a 40-field variant round trip", codecs)
		Harness.Case("a namespace of 1,005 messages loads", modules)
		Harness.Case("events with IDs past 255 cross both ways", function()
			transport(context)
		end)
		Harness.Case("requests of a namespace in parts", function()
			requests(context)
		end)
		if context.Other then
			Harness.Case("a player who leaves is forgotten and the others are not", function()
				leaving(context)
			end)
		end
		Harness.Case("Destroy can be called from inside a listener", function()
			destroyInListener(context)
		end)
	end,
})
