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

	Network.Destroy()
end

return function(context: Harness.Context)
	Harness.Case("twenty namespaces of 50 events load", modules)
	Harness.Case("events of several namespaces cross both ways", function()
		transport(context)
	end)
end
