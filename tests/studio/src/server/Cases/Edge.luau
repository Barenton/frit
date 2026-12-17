--!strict
-- The edge fixture's network between a server and a client: manual flushing, every type
-- in both directions, validation, listeners, rates and the bounds on the queue.

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")
local ServerStorage = game:GetService("ServerStorage")
local ServerScriptService = game:GetService("ServerScriptService")

local Tests = ReplicatedStorage.Tests

local Check = require(Tests.Check)
local Harness = require(script.Parent.Parent.Harness)
local Network = require(ServerScriptService.EdgeServer.network)
local Protocol = require(ReplicatedStorage["Edge Shared"].network.Protocol)
local Samples = require(Tests.Samples)
local Wire = require(ReplicatedStorage["Edge Shared"].network.Runtime.Wire)

local Edge = Network.Edge

local BIG_BYTES = 60000
local BIG_SEED = 3
-- A megabyte of queue holds 17 frames of 60,006 bytes.
local BIG_FRAMES_QUEUED = 17
local LISTENER_LIMIT = 32
local IN_FLIGHT_PER_PLAYER = 64
-- Long enough for a packet that had been sent to arrive.
local HELD_SECONDS = 0.25
-- More than one packet to the client holds, and more than one to the server.
local POINTED_RUN = 1100
local POINTED_RUN_TO_SERVER = 300

local function counter(event: any): (() -> number, () -> ())
	local calls = 0
	local disconnect = event.On(function()
		calls += 1
	end)
	return function()
		return calls
	end, disconnect
end

local function beforeStart(context: Harness.Context)
	local player = context.MainPlayer
	Check.Equal(Network.State(), "Created", "the server's state")
	Check.Equal(Network.IsReady(player), false, "IsReady")

	local ok, reason = Edge.CountedBack.Fire(player, 1)
	Check.Equal(ok, false, "Fire")
	Check.Equal(reason, "NotReady", "its reason")
	Check.Equal(reason == Network.Error.NotReady, true, "the reason by name")
	Check.Equal(Network.Error.Partial, "Partial", "a reason only the server has")
	local allOk, allReason, failed = Edge.CountedBack.FireAll(1)
	Check.Equal(allOk, false, "FireAll")
	Check.Equal(allReason, "NotReady", "its reason")
	Check.Equal(failed, nil, "its failures")
	local listOk, listReason = Edge.CountedBack.FireList({ player }, 1)
	Check.Equal(listOk, false, "FireList")
	Check.Equal(listReason, "NotReady", "its reason")

	-- An instance that is not ready refuses before it validates.
	local badOk, badReason = (Edge.CountedBack.Fire :: any)(player, "not a number")
	Check.Equal(badOk, false, "Fire with a bad value")
	Check.Equal(badReason, "NotReady", "its reason")

	Check.Equal(context.Main("state", "Edge"), "Created", "the client's state")
	local clientOk, clientReason = context.Main("fire", "Edge.Edge.Counted", 1)
	Check.Equal(clientOk, false, "the client's Fire")
	Check.Equal(clientReason, "NotReady", "its reason")
	local result = context.Main("call", "Edge.Calls.Ping")
	Check.Equal(result.Ok, false, "the client's call")
	Check.Equal(result.Error, "NotReady", "its error")
end

local function handshake(context: Harness.Context)
	local player = context.MainPlayer
	local ready: { Player } = {}
	local disconnect = Network.OnPlayerReady(function(who: Player)
		table.insert(ready, who)
	end)

	Network.Start()
	Check.Equal(Network.State(), "Ready", "the server's state")
	local scope = ReplicatedStorage:FindFirstChild(Protocol.Scope)
	Check.Equal(scope ~= nil, true, "the scope folder exists")
	Check.Equal((scope :: Instance):FindFirstChild("Reliable") ~= nil, true, "the reliable remote")
	Check.Equal((scope :: Instance).Archivable, false, "whether a saved place keeps the folder")
	Check.Equal((scope :: Instance):FindFirstChild("Unreliable") ~= nil, true, "the other remote")
	Check.Throws("Start can be called once", Network.Start)

	local notYet, reason = Edge.CountedBack.Fire(player, 1)
	Check.Equal(notYet, false, "Fire before the handshake")
	Check.Equal(reason, "NotReady", "its reason")

	context.Main("listen")
	local ok, startReason, state = context.Main("start", "Edge")
	Check.Equal(ok, true, `StartAsync ({startReason})`)
	Check.Equal(state, "Ready", "the client's state")
	Harness.WaitFor("the server to see Ready", function()
		return Network.IsReady(player)
	end)
	Check.Equal(#ready, 1, "OnPlayerReady calls")
	Check.Equal(ready[1], player, "the player it was called with")
	disconnect()

	local problem = context.Main("startThrows", "Edge")
	Check.Equal(
		string.find(problem, "StartAsync can be called once", 1, true) ~= nil,
		true,
		problem
	)
end

local function refusal(context: Harness.Context)
	local other, player = context.Other, context.OtherPlayer
	if not other or not player then
		print("[FritTest] skipped: no second client")
		return
	end
	local refused: { { any } } = {}
	local disconnect = Network.OnPlayerRefused(function(who: Player, reason: string)
		table.insert(refused, Check.List(who, reason))
	end)

	local hello = buffer.create(21)
	buffer.writeu16(hello, 2, 17)
	buffer.writeu8(hello, 4, Protocol.WireVersion)
	other("watchPackets", "Edge")
	other("raw", "Edge", "Reliable", { hello })
	Harness.WaitFor("OnPlayerRefused", function()
		return #refused == 1
	end)
	Check.Equal(refused[1][1], player, "the refused player")
	Check.Equal(refused[1][2], "ProtocolMismatch", "the reason")
	Check.Equal(Network.IsReady(player), false, "IsReady")
	disconnect()

	local frames: { { number } } = {}
	Harness.WaitFor("the Refuse frame", function()
		local _, _, seen = other("packets")
		table.move(seen, 1, #seen, #frames + 1, frames)
		return #frames > 0
	end)
	Check.Same(frames, { { 2, 1, 1 } }, "control frames the client saw")
end

local function manualFlush(context: Harness.Context)
	local player = context.MainPlayer
	context.Main("watchPackets", "Edge")
	local ok = Edge.CountedBack.Fire(player, 1)
	Check.Equal(ok, true, "Fire")
	task.wait(0.3)
	Check.Equal(context.Main("count", "CountedBack"), 0, "messages before Flush")
	Network.Flush()
	Harness.WaitFor("the message", function()
		return context.Main("count", "CountedBack") == 1
	end)
	context.Main("clear", "CountedBack")

	local got: { { any } } = {}
	local disconnect = Edge.Counted.On(function(who: Player, index: number)
		table.insert(got, Check.List(who, index))
	end)
	Check.Equal(context.Main("fire", "Edge.Edge.Counted", 5), true, "the client's Fire")
	task.wait(0.3)
	Check.Equal(#got, 0, "messages before the client's Flush")
	context.Main("flush", "Edge")
	Harness.WaitFor("the client's message", function()
		return #got == 1
	end)
	Check.Equal(got[1][1], player, "the sender")
	Check.Equal(got[1][2], 5, "the value")
	disconnect()
end

local function everyType(context: Harness.Context)
	local player = context.MainPlayer
	local got: { { any } } = {}
	local disconnect = Edge.Send.On(function(who: Player, everything: any)
		table.insert(got, Check.List(who, everything))
	end)
	Check.Equal(context.Main("fireSend", "Full"), true, "the client's Fire")
	Check.Equal(context.Main("fireSend", "Minimal"), true, "the client's second Fire")
	context.Main("flush", "Edge")
	Harness.WaitFor("both values", function()
		return #got == 2
	end)
	disconnect()
	Check.Equal(got[1][1], player, "the sender")
	Check.Same(got[1][2], Samples.Full(), "Full")
	Check.Same(got[2][2], Samples.Minimal(), "Minimal")

	Check.Equal(Edge.Echo.Fire(player, Samples.Full()), true, "Fire")
	Check.Equal(Edge.Echo.Fire(player, Samples.Minimal()), true, "the second Fire")
	Network.Flush()
	Harness.WaitFor("both values on the client", function()
		return context.Main("count", "Echo") == 2
	end)
	context.Main("checkEcho", 1, "Full")
	context.Main("checkEcho", 2, "Minimal")
	context.Main("clear", "Echo")
end

local function awkwardNames(context: Harness.Context)
	local got: { { any } } = {}
	local disconnect = Edge.Names.On(function(_who: Player, ...: any)
		table.insert(got, { ... })
	end)
	context.Main("fire", "Edge.Edge.Names", 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14)
	context.Main("flush", "Edge")
	Harness.WaitFor("the message", function()
		return #got == 1
	end)
	disconnect()
	Check.Same(got[1], { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14 }, "arguments")

	Edge.NamesBack.Fire(context.MainPlayer, 1, 2, "why", 4, "On", 6, 7, 8)
	Network.Flush()
	Harness.WaitFor("the message on the client", function()
		return context.Main("count", "NamesBack") == 1
	end)
	Check.Same(
		context.Main("take", "NamesBack"),
		{ Check.List(1, 2, "why", 4, "On", 6, 7, 8) },
		"arguments"
	)
end

local function unreliable(context: Harness.Context)
	local player = context.MainPlayer
	local got: { any } = {}
	local disconnect = Edge.Sparse.On(function(_who: Player, first: number, middle: any, last: any)
		table.insert(got, { first = first, middle = middle, last = last })
	end)
	-- Unreliable events are not queued, so nothing is flushed here.
	Check.Equal(context.Main("fireSparse", 7, true, nil), true, "the client's Fire")
	Harness.WaitFor("the first message", function()
		return #got == 1
	end)
	Check.Equal(context.Main("fireSparse", 8, false, "hi"), true, "the client's second Fire")
	Harness.WaitFor("the second message", function()
		return #got == 2
	end)
	disconnect()
	Check.Same(got[1], { first = 7, middle = Samples.Inner() }, "the first message")
	Check.Same(got[2], { first = 8, last = "hi" }, "the second message")

	Check.Equal(Edge.SparseBack.Fire(player, 9, Samples.Inner(), "x"), true, "Fire")
	Check.Equal(Edge.SparseBack.Fire(player, 10, nil, nil), true, "the second Fire")
	Check.Equal(Edge.NothingBack.Fire(player), true, "Fire without arguments")
	Harness.WaitFor("the messages on the client", function()
		return context.Main("count", "SparseBack") == 2
			and context.Main("count", "NothingBack") == 1
	end)
	context.Main("checkSparseBack", 9, true, "x")
	context.Main("checkSparseBack", 10, false, nil)
end

local function batched(context: Harness.Context)
	local player = context.MainPlayer
	local Batched = Network.Batched
	context.Main("packets")

	-- The player's own batch and the one for everyone are a packet each.
	Check.Equal(Batched.Down.Fire(player, 1), true, "Fire")
	Check.Equal(Batched.Down.Fire(player, 2), true, "the second Fire")
	Check.Equal(Batched.Down.FireList({ player }, 3), true, "FireList")
	Check.Equal(Batched.Down.FireAll(4), true, "FireAll")
	task.wait(HELD_SECONDS)
	Check.Equal(context.Main("count", "Down"), 0, "messages before Flush")
	Network.Flush()
	Harness.WaitFor("the batches", function()
		return context.Main("count", "Down") == 4
	end)
	local values: { number } = {}
	for _, call in context.Main("take", "Down") do
		table.insert(values, call[1])
	end
	table.sort(values)
	Check.Same(values, { 1, 2, 3, 4 }, "the values")
	local _, downPackets = context.Main("packets")
	Check.Equal(downPackets, 2, "packets for four messages")

	-- A batch holds one packet, so the third message sends the first two on its way in.
	local text = string.rep("w", 400)
	for _ = 1, 3 do
		Check.Equal(Batched.Wide.Fire(player, text), true, "Fire Wide")
	end
	Harness.WaitFor("the packet that was full", function()
		return context.Main("count", "Wide") == 2
	end)
	Network.Flush()
	Harness.WaitFor("the rest", function()
		return context.Main("count", "Wide") == 3
	end)
	Check.Same(context.Main("take", "Wide")[3], { text }, "the text")
	local _, widePackets = context.Main("packets")
	Check.Equal(widePackets, 2, "packets for three wide messages")

	Check.Equal(Batched.Named.Fire(player, 7, { 1, 2 }, { 3, 4 }), true, "Fire Named")
	Check.Equal(Batched.Named.FireAll(8, {}, { 5, 6 }), true, "FireAll Named")
	Network.Flush()
	Harness.WaitFor("the messages with awkward names", function()
		return context.Main("count", "Named") == 2
	end)
	local named: { { any } } = context.Main("take", "Named")
	table.sort(named, function(a: { any }, b: { any })
		return (a[1] :: number) < (b[1] :: number)
	end)
	local expected: { { any } } = { { 7, { 1, 2 }, { 3, 4 } }, { 8, {}, { 5, 6 } } }
	Check.Same(named, expected, "their values")

	local got: { number } = {}
	local disconnect = Batched.Up.On(function(_who: Player, value: number)
		table.insert(got, value)
	end)
	local packets = 0
	local packetBytes = 0
	local scope = ReplicatedStorage:FindFirstChild(Protocol.Scope) :: Instance
	local remote = scope:FindFirstChild("Unreliable") :: UnreliableRemoteEvent
	local connection = remote.OnServerEvent:Connect(function(_who: Player, packet: buffer)
		packets += 1
		packetBytes += buffer.len(packet)
	end)
	Check.Equal(context.Main("fireMany", "Edge.Batched.Up", 50, 9), 50, "accepted on the client")
	task.wait(HELD_SECONDS)
	Check.Equal(#got, 0, "messages before the client's Flush")
	context.Main("flush", "Edge")
	Harness.WaitFor("50 messages", function()
		return #got == 50
	end)
	connection:Disconnect()
	disconnect()
	Check.Equal(packets, 1, "packets from the client")
	Check.Equal(packetBytes, 4 + 50 * 2, "one header for the run of 50")
	Check.Equal(got[50], 9, "the value")
end

local function orderAndBatching(context: Harness.Context)
	local player = context.MainPlayer
	local got: { number } = {}
	local disconnect = Edge.Counted.On(function(_who: Player, index: number)
		table.insert(got, index)
	end)
	local packets = 0
	local scope = ReplicatedStorage:FindFirstChild(Protocol.Scope) :: Instance
	local remote = scope:FindFirstChild("Reliable") :: RemoteEvent
	local connection = remote.OnServerEvent:Connect(function()
		packets += 1
	end)

	Check.Equal(context.Main("fireCounted", 1, 300), 300, "accepted on the client")
	context.Main("flush", "Edge")
	Harness.WaitFor("300 messages", function()
		return #got == 300
	end)
	connection:Disconnect()
	disconnect()
	for index, value in got do
		Check.Equal(value, index, `message {index}`)
	end
	-- 300 frames against a limit of 256 frames in a packet to the server.
	Check.Equal(packets, 2, "packets from the client")

	context.Main("packets")
	for index = 1, 2000 do
		if not Edge.CountedBack.Fire(player, index) then
			error(`message {index} was refused`, 0)
		end
	end
	Network.Flush()
	Harness.WaitFor("2000 messages on the client", function()
		return context.Main("count", "CountedBack") == 2000
	end, 10)
	for index, value in context.Main("counted") do
		Check.Equal(value, index, `message {index} on the client`)
	end
	-- 2000 frames against a limit of 1,024 frames in a packet to the client.
	Check.Equal((context.Main("packets")), 2, "packets to the client")
end

local function rollback(context: Harness.Context)
	local player = context.MainPlayer
	local bad = Samples.Full() :: any
	bad.small = 200

	Edge.CountedBack.Fire(player, 1)
	Check.Throws("Edge.Everything.small", Edge.Echo.Fire, player, bad)
	Check.Throws("Edge.Everything.small", Edge.Echo.FireAll, bad)
	Check.Throws("Edge.Everything.small", Edge.Echo.FireList, { player }, bad)
	Check.Throws(
		"FireList player 2",
		Edge.CountedBack.FireList :: any,
		Check.List(player, "someone"),
		9
	)
	Check.Throws("FireList", Edge.CountedBack.FireList :: any, nil, 9)
	local probed = false
	local guarded = setmetatable({ [player] = true }, {
		__iter = function()
			probed = true
			return next, {}
		end,
	})
	Check.Throws("FireList", Edge.CountedBack.FireList :: any, guarded, 9)
	Check.Equal(probed, false, "whether a list's metatable ran")
	Edge.CountedBack.Fire(player, 2)
	Network.Flush()
	Harness.WaitFor("the two good messages", function()
		return context.Main("count", "CountedBack") == 2
	end)
	task.wait(0.2)
	Check.Same(context.Main("counted"), { 1, 2 }, "what the client received")
	Check.Equal(context.Main("count", "Echo"), 0, "values that were refused")

	local got: { number } = {}
	local sends, disconnectSend = counter(Edge.Send)
	local disconnect = Edge.Counted.On(function(_who: Player, index: number)
		table.insert(got, index)
	end)
	local problem = context.Main("fireAroundBadValue", 3, 4)
	Check.Equal(string.find(problem, "Edge.Everything.small", 1, true) ~= nil, true, problem)
	Harness.WaitFor("the client's two good messages", function()
		return #got == 2
	end)
	task.wait(0.2)
	disconnect()
	disconnectSend()
	Check.Same(got, { 3, 4 }, "what the server received")
	Check.Equal(sends(), 0, "values the client refused")
end

local function listeners(context: Harness.Context)
	local seen: { string } = {}
	local logged = #context.Logs
	local first = Edge.Counted.On(function(_who: Player, index: number)
		table.insert(seen, `a{index}`)
	end)
	local second = Edge.Counted.On(function()
		error("expected by the test")
	end)
	local third = Edge.Counted.On(function(_who: Player, index: number)
		task.wait(0.5)
		table.insert(seen, `c{index}`)
	end)
	local fourth = Edge.Counted.On(function(_who: Player, index: number)
		table.insert(seen, `d{index}`)
	end)

	context.Main("fireCounted", 1, 2)
	context.Main("flush", "Edge")
	Harness.WaitFor("the listeners that do not wait", function()
		return #seen == 4
	end)
	-- A listener that throws or waits holds up neither the others nor the next message.
	Check.Same(seen, { "a1", "d1", "a2", "d2" }, "calls in order")
	Harness.WaitFor("the listener that waits", function()
		return #seen == 6
	end)

	local warnings = 0
	for index = logged + 1, #context.Logs do
		if string.find(context.Logs[index], "A listener for Edge.Counted failed", 1, true) then
			warnings += 1
		end
	end
	Check.Equal(warnings, 1, "tracebacks for a listener that failed twice")

	first()
	first()
	second()
	third()
	table.clear(seen)
	context.Main("fireCounted", 3, 3)
	context.Main("flush", "Edge")
	Harness.WaitFor("the listener that is left", function()
		return #seen == 1
	end)
	task.wait(0.2)
	Check.Same(seen, { "d3" }, "calls after disconnecting")
	fourth()

	local disconnects = {}
	for _ = 1, LISTENER_LIMIT do
		table.insert(disconnects, Edge.Counted.On(function() end))
	end
	Check.Throws(`already has {LISTENER_LIMIT} listeners`, Edge.Counted.On, function() end)
	for _, disconnect in disconnects do
		disconnect()
	end

	-- With no listener the message is counted and dropped. The summary is checked later.
	context.Main("fireCounted", 4, 4)
	context.Main("flush", "Edge")
	task.wait(0.3)
end

local function overload(context: Harness.Context)
	local sent = IN_FLIGHT_PER_PLAYER + 6
	local started, finished = 0, 0
	local release = false
	local disconnect = Edge.Counted.On(function()
		started += 1
		while not release do
			task.wait()
		end
		finished += 1
	end)

	Check.Equal(context.Main("fireCounted", 1, sent), sent, "accepted on the client")
	context.Main("flush", "Edge")
	Harness.WaitFor("as many listeners as one player may have running", function()
		return started >= IN_FLIGHT_PER_PLAYER
	end)
	task.wait(0.3)
	-- The rest were skipped and counted. The summary is checked later.
	Check.Equal(started, IN_FLIGHT_PER_PLAYER, "listeners started for one player")

	release = true
	Harness.WaitFor("the listeners to return", function()
		return finished == IN_FLIGHT_PER_PLAYER
	end)
	context.Main("fireCounted", 1, 1)
	context.Main("flush", "Edge")
	Harness.WaitFor("a listener once there is room again", function()
		return finished == IN_FLIGHT_PER_PLAYER + 1
	end)
	disconnect()
end

local function rate(context: Harness.Context)
	local calls, disconnect = counter(Edge.Nothing)
	Check.Equal(context.Main("fireMany", "Edge.Edge.Nothing", 40), 40, "accepted on the client")
	context.Main("flush", "Edge")
	Harness.WaitFor("the messages within the rate", function()
		return calls() >= 30
	end)
	task.wait(0.5)
	disconnect()
	Check.Equal(calls(), 30, "calls for an event limited to 30 a minute")
end

local function recipients(context: Harness.Context)
	local player = context.MainPlayer
	local ok, reason, failed = Edge.CountedBack.FireAll(7)
	Check.Equal(ok, true, `FireAll ({reason})`)
	Check.Equal(failed, nil, "its failures")
	ok, reason = Edge.CountedBack.FireList({ player, player }, 8)
	Check.Equal(ok, true, `FireList with a player twice ({reason})`)
	ok, reason = Edge.CountedBack.FireList({}, 9)
	Check.Equal(ok, true, `FireList with nobody ({reason})`)

	ok, reason = Edge.CountedBack.FireList(Network.Except(player), 11)
	Check.Equal(ok, true, `FireList to everyone but the only player ({reason})`)
	ok, reason = Edge.CountedBack.FireList({ [player] = true }, 12)
	Check.Equal(ok, true, `FireList with a set ({reason})`)
	Check.Throws("Except", Network.Except :: any, nil)
	Check.Throws(
		"FireList key",
		Edge.CountedBack.FireList :: any,
		{ [player] = true, extra = true },
		14
	)

	local expected = { 7, 8, 12 }
	local other = context.OtherPlayer
	if other then
		Check.Same(Network.Except(other), { player }, "the ready players without another")
		ok, reason, failed = Edge.CountedBack.FireList({ [other] = true, [player] = true }, 16)
		Check.Equal(ok, false, "FireList with a set that holds a player who is not ready")
		Check.Equal(reason, "Partial", "its reason")
		Check.Same(failed, { [other] = "NotReady" }, "its failures")
		table.insert(expected, 16)
		-- The other client was refused, so it is listed as a failure and skipped by FireAll.
		ok, reason, failed = Edge.CountedBack.FireList({ other, player }, 10)
		Check.Equal(ok, false, "FireList with a player who is not ready")
		Check.Equal(reason, "Partial", "its reason")
		Check.Same(failed, { [other] = "NotReady" }, "its failures")
		table.insert(expected, 10)
	end
	Network.Flush()
	Harness.WaitFor("the messages on the client", function()
		return context.Main("count", "CountedBack") == #expected
	end)
	task.wait(0.2)
	Check.Same(context.Main("counted"), expected, "what the client received")
end

local function queueBounds(context: Harness.Context)
	local player = context.MainPlayer
	local payload = Samples.Pattern(BIG_BYTES, BIG_SEED)
	context.Main("clear", "BigBack")

	local accepted = 0
	local reason: string? = nil
	for _ = 1, BIG_FRAMES_QUEUED + 3 do
		local ok, why = Edge.BigBack.Fire(player, payload)
		if not ok then
			reason = why
			break
		end
		accepted += 1
	end
	Check.Equal(accepted, BIG_FRAMES_QUEUED, "frames the queue took")
	Check.Equal(reason, "QueueFull", "why it stopped")

	-- One frame's allowance for one recipient is 131,072 bytes, which is two of these.
	RunService.Heartbeat:Wait()
	Network.Flush()
	Network.Flush()
	task.wait(0.5)
	Check.Equal(context.Main("count", "BigBack"), 2, "frames sent by one frame's flushes")

	local connection = RunService.Heartbeat:Connect(Network.Flush)
	Harness.WaitFor("the rest of the queue", function()
		return context.Main("count", "BigBack") == BIG_FRAMES_QUEUED
	end, 15)
	connection:Disconnect()
	Check.Equal(
		context.Main("checkBig", BIG_SEED),
		BIG_FRAMES_QUEUED,
		"payloads that arrived whole"
	)
	Check.Equal(Edge.BigBack.Fire(player, payload), true, "Fire once the queue has drained")
	Network.Flush()
end

local function messageId(name: string): number
	for id, message in Protocol.Messages do
		if message.Name == name then
			return id
		end
	end
	error(`no message named {name}`)
end

local function part(name: string, parent: Instance): Part
	local created = Instance.new("Part")
	created.Name = name
	created.Anchored = true
	created.Parent = parent
	return created
end

local function referencesToClient(context: Harness.Context, seen: Part, folder: Folder)
	local player = context.MainPlayer
	local hidden = part("FritHidden", ServerStorage)
	context.Main("listenAt", "Edge.Edge.PointedBack", "PointedBack")

	local markers: { any } = { { id = 1, part = seen }, { id = 2 }, { id = 3, part = hidden } }
	Check.Equal(Edge.PointedBack.Fire(player, seen, folder, markers), true, "Fire")
	Edge.CountedBack.Fire(player, 1)
	Edge.PointedBack.Fire(player, hidden, player, {})
	local ok, problem = pcall(Edge.PointedBack.Fire :: any, player, folder, nil, {})
	Check.Equal(ok, false, "an instance of another class")
	Check.Equal(
		string.find(tostring(problem), "expected an instance of class BasePart", 1, true) ~= nil,
		true,
		`what it throws: {problem}`
	)
	-- The part is written before the text is refused, and must not stay for the next frame.
	Check.Equal(
		pcall(Edge.PointedBack.Fire :: any, player, seen, "text", {}),
		false,
		"something that is not an instance"
	)
	Edge.PointedBack.FireAll(nil, folder, {})
	Network.Flush()
	Harness.WaitFor("the events", function()
		return context.Main("count", "PointedBack") == 3
	end)
	Check.Same(context.Main("pointed"), {
		"FritSeen FritFolder 1=FritSeen,2=nil,3=nil",
		"nil Player ",
		"nil FritFolder ",
	}, "what the client got")

	context.Main("clear", "PointedBack")
	local expected = table.create(POINTED_RUN)
	for index = 1, POINTED_RUN do
		local anything = if index % 2 == 0 then seen else folder
		Edge.PointedBack.Fire(player, nil, anything, { { id = index % 256, part = seen } })
		expected[index] = `nil {anything.Name} {index % 256}=FritSeen`
	end
	Network.Flush()
	Harness.WaitFor("the run", function()
		return context.Main("count", "PointedBack") == POINTED_RUN
	end)
	Check.Same(context.Main("pointed"), expected, "instances stay with their frames")
	-- The encoder's list goes with the frame, after a message that was refused too.
	pcall(Edge.PointedBack.Fire :: any, player, seen, "text", {})
	Check.Equal(#Wire.References, 1, "instances a refused message leaves")
	RunService.Heartbeat:Wait()
	RunService.Heartbeat:Wait()
	Check.Equal(#Wire.References, 0, "instances kept after the frame")
	hidden:Destroy()
end

local function referencesToServer(context: Harness.Context, seen: Part, folder: Folder)
	local player = context.MainPlayer
	local got: { { any } } = {}
	local disconnect = Edge.Pointed.On(function(_player: Player, target, anything, markers)
		table.insert(got, { target, anything, markers } :: { any })
	end)

	-- The client fires one of these between the others, as a frame that refers to nothing.
	local _, stopCounting = counter(Edge.Counted)
	local thrown = context.Main("firePointed")
	Check.Equal(
		string.find(thrown, "expected an instance, got a string", 1, true) ~= nil,
		true,
		`what a refused value throws: {thrown}`
	)
	Harness.WaitFor("the events", function()
		return #got == 3
	end)
	Check.Equal(got[1][1], seen, "the target")
	Check.Equal(got[1][2], folder, "an instance of any class")
	Check.Equal(got[1][3][1].part, seen, "a reference in a struct")
	Check.Equal(got[1][3][2].part, nil, "one that was not set")
	Check.Equal(got[1][3][3].part, nil, "an instance only the client has")
	Check.Equal(got[2][1], nil, "a target only the client has")
	Check.Equal(got[2][2], player, "the player")
	Check.Equal(got[3][1], nil, "no target")
	Check.Equal(got[3][2], folder, "the frame after a refused value")
	stopCounting()

	-- A frame that says it has a target, without its instance and with it.
	local packet = buffer.create(7)
	buffer.writeu16(packet, 0, messageId("Edge.Pointed"))
	buffer.writeu16(packet, 2, 3)
	buffer.writeu8(packet, 4, 1)
	context.Main("rawBeside", "Edge", packet, {})
	context.Main("rawBeside", "Edge", packet, { seen })
	Harness.WaitFor("the valid packets", function()
		return #got == 5
	end)
	Check.Equal(got[4][1], nil, "a reference with no instance")
	Check.Equal(got[5][1], seen, "a reference with its instance")

	-- Frames over the rate are dropped, and their instances with them.
	table.clear(got)
	context.Main("firePointedRun", POINTED_RUN_TO_SERVER)
	Harness.WaitFor("some of the run", function()
		return #got > 0
	end)
	task.wait(HELD_SECONDS)
	Check.Equal(#got < POINTED_RUN_TO_SERVER, true, "the rate drops part of the run")
	for index, arguments in got do
		local marker = arguments[3][1]
		local wanted: Instance = if marker.id % 2 == 0 then seen else folder
		Check.Equal(arguments[2], wanted, `the instance of frame {index}`)
		Check.Equal(marker.part, seen, `the part of frame {index}`)
	end
	disconnect()

	local calls = 0
	local stop = Edge.Holder.Handle(function(who: Player, held: BasePart?): Player?
		calls += 1
		return if held == seen and calls == 1 then who else nil
	end)
	local flushing = RunService.Heartbeat:Connect(Network.Flush)
	Check.Same(
		context.Main("call", "Edge.Edge.Holder", seen),
		{ Ok = true, Value = player },
		"a request that returns an instance"
	)
	Check.Same(
		context.Main("call", "Edge.Edge.Holder", seen),
		{ Ok = true },
		"a request that returns none"
	)
	flushing:Disconnect()
	stop()
end

local function references(context: Harness.Context)
	local seen = part("FritSeen", workspace)
	local folder = Instance.new("Folder")
	folder.Name = "FritFolder"
	folder.Parent = workspace
	Harness.WaitFor("the instances to replicate", function()
		return context.Main("has", "FritSeen") and context.Main("has", "FritFolder")
	end)
	referencesToClient(context, seen, folder)
	referencesToServer(context, seen, folder)
	seen:Destroy()
	folder:Destroy()
end

local function byteBudget(context: Harness.Context)
	local calls, disconnect = counter(Edge.Big)
	-- The budget holds two packets of the largest size. It refills at 32,768 bytes a second.
	task.wait(4)
	Check.Equal(context.Main("fireBig", 3, BIG_SEED), 3, "accepted on the client")
	for _ = 1, 4 do
		context.Main("flush", "Edge")
		task.wait(0.05)
	end
	task.wait(1)
	disconnect()
	Check.Equal(calls(), 2, "packets within the byte budget")
end

return function(context: Harness.Context)
	local function case(name: string, body: (Harness.Context) -> ())
		Harness.Case(name, function()
			body(context)
		end)
	end
	case("nothing is sent before Start", beforeStart)
	case("the handshake makes both sides ready", handshake)
	case("a client with another fingerprint is refused", refusal)
	case("a reliable event waits for Flush in manual mode", manualFlush)
	case("every type crosses in both directions", everyType)
	case("argument names that are also generated locals", awkwardNames)
	case("unreliable events are sent at once", unreliable)
	case("batched unreliable events wait for Flush and share packets", batched)
	case("messages arrive in order, batched by the frame limit", orderAndBatching)
	case("a refused value leaves the queue as it was", rollback)
	case("listeners are isolated from each other", listeners)
	case("a player's waiting listeners are bounded", overload)
	case("an event over its rate is dropped", rate)
	case("FireAll and FireList choose their recipients", recipients)
	case("instances cross beside the packet that refers to them", references)
	case("the queue is bounded and drains by the frame allowance", queueBounds)
	case("the byte budget drops what exceeds it", byteBudget)
end
