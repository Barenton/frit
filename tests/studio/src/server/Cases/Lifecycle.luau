--!strict
-- Players leaving the edge fixture's network at the moments the runtime has to handle: with
-- messages queued for them, with a handler still running for them, and before their handshake
-- has finished. Each case brings in a client of its own, which leaves for good.

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")
local ServerScriptService = game:GetService("ServerScriptService")

local Check = require(ReplicatedStorage.Tests.Check)
local Harness = require(script.Parent.Parent.Harness)
local Network = require(ServerScriptService.EdgeServer.network)

local Calls = Network.Calls
local Edge = Network.Edge

local QUEUED = 20
local SCOPE_PREFIX = "[FritEdge]"
local SUMMARY = "since the last report"

-- What Frit logged since `from`, apart from its periodic counts, which other cases check.
local function warningsSince(context: Harness.Context, from: number): { string }
	local found: { string } = {}
	for index = from + 1, #context.Logs do
		local message = context.Logs[index]
		local fromFrit = string.sub(message, 1, #SCOPE_PREFIX) == SCOPE_PREFIX
		if
			(fromFrit and not string.find(message, SUMMARY, 1, true))
			or string.find(message, "EdgeServer", 1, true)
		then
			table.insert(found, message)
		end
	end
	return found
end

local function joinReady(context: Harness.Context): (Harness.Client, Player)
	local join = context.Join :: () -> (Harness.Client, Player)
	local client, player = join()
	local started, reason = client("start", "Edge")
	Check.Equal(started, true, `the new client's StartAsync ({reason})`)
	Harness.WaitFor("the new player to be ready", function()
		return Network.IsReady(player)
	end)
	return client, player
end

-- Runs `body` with `handler` answering Calls.Find and the network flushing every frame, as
-- replies need, and takes both away again whether or not `body` fails.
local function withFind(handler: (player: Player, id: number) -> any, body: () -> ...any)
	local remove = Calls.Find.Handle(handler)
	local flushing = RunService.Heartbeat:Connect(Network.Flush)
	local ok, problem = pcall(body)
	flushing:Disconnect()
	remove()
	if not ok then
		error(problem, 0)
	end
end

local function kick(player: Player)
	player:Kick("Leaving is part of the test.")
	Harness.WaitFor("the player to leave", function()
		return player.Parent == nil
	end, 15)
end

local function queuedWhenLeaving(context: Harness.Context)
	local _, leaving = joinReady(context)
	local logged = #context.Logs
	context.Main("counted")

	-- The network flushes by hand, so everything below waits in the two queues.
	for index = 1, QUEUED do
		Check.Equal(
			Edge.CountedBack.Fire(leaving, index),
			true,
			`Fire {index} to the player leaving`
		)
		Check.Equal(
			Edge.CountedBack.Fire(context.MainPlayer, index),
			true,
			`Fire {index} to the player staying`
		)
	end
	kick(leaving)

	local ok, reason = Edge.CountedBack.Fire(leaving, QUEUED + 1)
	Check.Equal(ok, false, "Fire to the player who left")
	Check.Equal(reason, "Disconnected", "its reason")
	Check.Equal(Network.IsReady(leaving), false, "IsReady after the player left")
	local allOk, allReason, failed = Edge.CountedBack.FireAll(QUEUED + 1)
	Check.Equal(allOk, true, `FireAll after the player left ({allReason})`)
	Check.Equal(failed, nil, "its failures")

	Network.Flush()
	local arrived: { number } = {}
	Harness.WaitFor("the player who stayed to get the queue", function()
		local batch = context.Main("counted")
		table.move(batch, 1, #batch, #arrived + 1, arrived)
		return #arrived >= QUEUED + 1
	end)
	local expected = table.create(QUEUED + 1) :: { number }
	for index = 1, QUEUED + 1 do
		expected[index] = index
	end
	Check.Same(arrived, expected, "what the player who stayed received, in order")
	Check.Same(warningsSince(context, logged), {}, "what Frit logged")
end

local function handlerOutlivesPlayer(context: Harness.Context)
	local leavingClient, leaving = joinReady(context)
	local logged = #context.Logs
	local started, returned = false, false
	local function handler(player: Player, id: number)
		if player == leaving then
			started = true
			while player.Parent do
				task.wait()
			end
			returned = true
		end
		return { total = id, count = 1 }
	end

	withFind(handler, function()
		leavingClient("callBegin", "Edge.Calls.Find", 1, 7)
		Harness.WaitFor("the handler to start", function()
			return started
		end)
		kick(leaving)
		Harness.WaitFor("the handler to return", function()
			return returned
		end)

		local answer = context.Main("call", "Edge.Calls.Find", 9)
		Check.Equal(answer.Ok, true, `the call of the player who stayed ({answer.Error})`)
		Check.Same(answer.Value, { total = 9, count = 1 }, "its value")
	end)
	Check.Same(warningsSince(context, logged), {}, "what Frit logged")
end

local function leaveDuringHandshake(context: Harness.Context)
	local join = context.Join :: () -> (Harness.Client, Player)
	local client, leaving = join()
	local logged = #context.Logs
	local refused = false
	local stopWatching = Network.OnPlayerRefused(function(player: Player)
		if player == leaving then
			refused = true
		end
	end)

	-- Its Hello may or may not have arrived when the player goes.
	client("startNoWait", "Edge")
	kick(leaving)
	stopWatching()

	Check.Equal(refused, false, "whether the server refused the player")
	Check.Equal(Network.IsReady(leaving), false, "IsReady after the player left")
	local ok, reason = Edge.CountedBack.Fire(leaving, 1)
	Check.Equal(ok, false, "Fire to the player who left")
	Check.Equal(reason, "Disconnected", "its reason")
	withFind(function(_player: Player, id: number)
		return { total = id, count = 1 }
	end, function()
		local answer = context.Main("call", "Edge.Calls.Find", 4)
		Check.Equal(answer.Ok, true, `a call of the player who stayed ({answer.Error})`)
	end)
	Check.Same(warningsSince(context, logged), {}, "what Frit logged")
end

return function(context: Harness.Context)
	if context.Join == nil then
		return
	end
	Harness.Case("messages queued for a player who leaves go with them", function()
		queuedWhenLeaving(context)
	end)
	Harness.Case("a handler can outlive its player without harm to the others", function()
		handlerOutlivesPlayer(context)
	end)
	Harness.Case("a player who leaves during the handshake leaves nothing behind", function()
		leaveDuringHandshake(context)
	end)
end
