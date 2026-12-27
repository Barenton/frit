--!strict
-- The domains fixture: a thousand events of mixed shapes in twenty namespaces, none of
-- them large enough to be generated in parts.

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local ServerScriptService = game:GetService("ServerScriptService")

local AdminTypes = require(ReplicatedStorage.DomainsShared.network.Types.Admin)
local Check = require(ReplicatedStorage.Tests.Check)
local Harness = require(script.Parent.Parent.Harness)
local Network = require(ServerScriptService.DomainsServer.network)

local NAMESPACES = {
	"Admin",
	"Audio",
	"Camera",
	"Chat",
	"Combat",
	"Crafting",
	"Farming",
	"Fishing",
	"Guild",
	"Housing",
	"Inventory",
	"Mail",
	"Movement",
	"Party",
	"Pets",
	"Quests",
	"Shop",
	"Trade",
	"Vehicles",
	"Weather",
}
local EVENTS_EACH_WAY = 500
-- Three seconds of sends, with each of four events under its rate of 20.
local PACED = 180
local PACED_PER_SECOND = 60

local function modules()
	local sending, receiving = 0, 0
	for _, namespace in NAMESPACES do
		for _, event in (Network :: any)[namespace] :: { [string]: any } do
			if event.Fire then
				sending += 1
			end
			if event.On then
				receiving += 1
			end
		end
	end
	Check.Equal(sending, EVENTS_EACH_WAY, "events the server sends")
	Check.Equal(receiving, EVENTS_EACH_WAY, "events the server receives")
end

local function transport(context: Harness.Context)
	local player = context.MainPlayer
	local received: { { any } } = {}
	Network.Admin.Select0.On(function(who: Player, id: number)
		table.insert(received, Check.List("Select", who, id))
	end)
	Network.Weather.Picked4.On(function(who: Player, pick, count: number, at: Vector2)
		table.insert(received, Check.List("Picked", who, pick, count, at))
	end)
	Network.Trade.Poked2.On(function(who: Player)
		table.insert(received, Check.List("Poked", who))
	end)
	Network.Start()

	context.Main("listenAt", "Domains.Admin.Listed0", "Listed")
	context.Main("listenAt", "Domains.Weather.Changed4", "Changed")
	context.Main("listenAt", "Domains.Mail.Scored2", "Scored")
	context.Main("listenAt", "Domains.Pets.Placed3", "Placed")
	local started, reason = context.Main("start", "Domains")
	Check.Equal(started, true, `StartAsync ({reason})`)
	Harness.WaitFor("the server to see Ready", function()
		return Network.IsReady(player)
	end)

	local entries: { AdminTypes.Entry } =
		{ { id = 1, amount = 5, note = "first" }, { id = 2, amount = 999 } }
	local change = { kind = "Removed" :: "Removed", id = 9 }
	local who = { id = 7, name = "Ann" }
	Check.Equal(Network.Admin.Listed0.Fire(player, entries), true, "Fire Listed0")
	Check.Equal(Network.Weather.Changed4.Fire(player, "Locked", change), true, "Fire Changed4")
	Check.Equal(Network.Mail.Scored2.Fire(player, who, { 0, 0.25, 0.5, 1 }), true, "Fire Scored2")
	Check.Equal(Network.Pets.Placed3.FireAll(3, CFrame.new(1, 2, 3)), true, "a batched FireAll")
	Harness.WaitFor("the client to get all four", function()
		return context.Main("count", "Scored") == 1 and context.Main("count", "Placed") == 1
	end)
	Check.Same(context.Main("take", "Listed"), { { entries } }, "Listed0")
	Check.Same(context.Main("take", "Changed"), { Check.List("Locked", change) }, "Changed4")
	Check.Same(context.Main("take", "Scored"), { Check.List(who, { 0, 0.25, 0.5, 1 }) }, "Scored2")
	Check.Same(context.Main("take", "Placed"), { Check.List(3, CFrame.new(1, 2, 3)) }, "Placed3")

	Check.Equal(context.Main("fire", "Domains.Admin.Select0", 77), true, "the client's Select0")
	Check.Equal(
		context.Main("fire", "Domains.Weather.Picked4", "Done", 3, Vector2.new(1, 2)),
		true,
		"the client's Picked4"
	)
	Check.Equal(context.Main("fire", "Domains.Trade.Poked2"), true, "the client's Poked2")
	Harness.WaitFor("the server to get all three", function()
		return #received == 3
	end)
	Check.Same(received, {
		Check.List("Select", player, 77),
		Check.List("Picked", player, "Done", 3, Vector2.new(1, 2)),
		Check.List("Poked", player),
	}, "what the server received, in the order it was sent")
end

-- Two events that the client sends at once in every frame, each packet its own, are several
-- times the packet budget of this fixture. The reliable messages beside them still arrive.
local function crowded(context: Harness.Context)
	local paths: { string } = {}
	local stops: { () -> () } = {}
	local numbers: { number } = {}
	for index = 1, 4 do
		table.insert(paths, `Domains.Audio.Select{index}`)
		local stop = (Network.Audio :: any)[`Select{index}`].On(function(_: Player, number: number)
			table.insert(numbers, number)
		end)
		table.insert(stops, stop)
	end
	local aims = 0
	for _, event in { Network.Audio.Aim0, Network.Audio.Aim1 } do
		local stop = event.On(function()
			aims += 1
		end)
		table.insert(stops, stop)
	end

	local streams = { "Domains.Audio.Aim0", "Domains.Audio.Aim1" }
	local accepted, frames = context.Main("firePaced", paths, PACED, PACED_PER_SECOND, nil, streams)
	Check.Equal(accepted, PACED, "messages accepted")
	Harness.WaitFor("every message", function()
		return #numbers >= PACED
	end)
	task.wait(0.5)
	for _, stop in stops do
		stop()
	end
	local expected: { number } = {}
	for number = 1, PACED do
		table.insert(expected, number)
	end
	Check.Same(numbers, expected, "the numbers that arrived")
	print(`[FritTest] {PACED} messages beside {aims} of {2 * frames} unreliable ones`)
end

-- The client sends in more frames than the packet budget of this fixture allows packets,
-- and then goes away while it holds messages back.
local function pacing(context: Harness.Context)
	local player = context.MainPlayer
	local last = 0
	local function arrive(who: Player, number: number)
		Check.Equal(who, player, "the sender")
		if number ~= last + 1 then
			error(`number {number} arrived after {last}`, 0)
		end
		last = number
	end
	local problems = #context.Logs
	local paths: { string } = {}
	for index = 1, 4 do
		table.insert(paths, `Domains.Admin.Select{index}`);
		(Network.Admin :: any)[`Select{index}`].On(arrive)
	end
	local packets = 0
	local remote = (ReplicatedStorage :: any).FritDomains.Reliable :: RemoteEvent
	local connection = remote.OnServerEvent:Connect(function()
		packets += 1
	end)

	local accepted, frames = context.Main("firePaced", paths, PACED, PACED_PER_SECOND)
	Check.Equal(accepted, PACED, "messages accepted")
	Harness.WaitFor("every message", function()
		return last == PACED
	end)
	Check.Equal(packets < PACED, true, `that {packets} packets is less than one each`)
	print(`[FritTest] {PACED} messages in {packets} packets over {frames} client frames`)

	last = 0
	accepted = context.Main("firePaced", paths, PACED, PACED_PER_SECOND, "Domains")
	Check.Equal(accepted, PACED, "messages accepted before the client closed")
	Harness.WaitFor("the server to hear that the client closed", function()
		return not Network.IsReady(player)
	end)
	local arrived = last
	Check.Equal(arrived < PACED, true, "that the last message was still held")
	task.wait(1)
	Check.Equal(last, arrived, "messages after the client closed")
	Check.Equal(Network.State(), "Ready", "the server's state")
	connection:Disconnect()

	Network.Destroy()
	for index = problems + 1, #context.Logs do
		if string.find(context.Logs[index], "A listener for Admin.Select", 1, true) then
			error(context.Logs[index], 0)
		end
	end
end

return function(context: Harness.Context)
	Harness.Case("twenty namespaces of 50 events load", modules)
	Harness.Case("events of several namespaces cross both ways", function()
		transport(context)
	end)
	Harness.Case("unreliable events leave the budget for reliable ones", function()
		crowded(context)
	end)
	Harness.Case("a client over the packet budget holds messages back in order", function()
		pacing(context)
	end)
end
