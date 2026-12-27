--!strict
-- The game fixture's network: automatic flushing, several namespaces, and the ways an
-- instance closes.

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local ServerScriptService = game:GetService("ServerScriptService")

local Tests = ReplicatedStorage.Tests

local Check = require(Tests.Check)
local EdgeNetwork = require(ServerScriptService.EdgeServer.network)
local Harness = require(script.Parent.Parent.Harness)
local Network = require(ServerScriptService.Server.network)
local Protocol = require(ReplicatedStorage.Shared.network.Protocol)
local Samples = require(Tests.Samples)

local Combat = Network.Combat
local Inventory = Network.Inventory

local function hello(version: number, payloadLength: number): buffer
	local packet = buffer.create(4 + payloadLength)
	buffer.writeu16(packet, 2, payloadLength)
	buffer.writeu8(packet, 4, version)
	return packet
end

local function start(context: Harness.Context)
	local player = context.MainPlayer
	-- A namespace's module required on its own is the root's, with the same transport.
	Check.Equal(require(ServerScriptService.Server.network.Combat), Combat, "the Combat module")
	Check.Equal(Network.State(), "Created", "the state before Start")
	local ok, reason = Inventory.Dropped.Fire(player, 1, Vector3.zero)
	Check.Equal(ok, false, "Fire before Start")
	Check.Equal(reason, "NotReady", "its reason")

	local ready: { Player } = {}
	local refused: { { any } } = {}
	Network.OnPlayerReady(function(who: Player)
		table.insert(ready, who)
	end)
	Network.OnPlayerRefused(function(who: Player, why: string)
		table.insert(refused, Check.List(who, why))
	end)
	Network.Start()

	-- The right version with the wrong length is malformed, not a mismatch, and the
	-- session can still say Hello properly.
	context.Main("raw", "Game", "Reliable", { hello(Protocol.WireVersion, 5) })
	task.wait(0.3)
	Check.Equal(#refused, 0, "refusals for a malformed Hello")

	local other, otherPlayer = context.Other, context.OtherPlayer
	if other and otherPlayer then
		-- Another wire version is refused whatever else the payload holds.
		other("raw", "Game", "Reliable", { hello(Protocol.WireVersion + 1, 1) })
		Harness.WaitFor("OnPlayerRefused", function()
			return #refused == 1
		end)
		Check.Same(refused[1], Check.List(otherPlayer, "ProtocolMismatch"), "the refusal")
	end

	local started, startReason, state, waits = context.Main("start", "Game")
	Check.Equal(started, true, `StartAsync ({startReason})`)
	Check.Equal(state, "Ready", "the client's state")
	Check.Equal(waits, "Timeout true nil nil", "the waits for readiness")
	Harness.WaitFor("the server to see Ready", function()
		return Network.IsReady(player)
	end)
	Check.Same(ready, { player }, "OnPlayerReady calls")
end

local function automaticFlush(context: Harness.Context)
	local player = context.MainPlayer
	context.Main("watchPackets", "Game")
	task.wait(0.2)
	context.Main("packets")

	for slot = 1, 3 do
		Check.Equal(Inventory.Dropped.Fire(player, slot, Vector3.new(slot, 0.5, -2)), true, "Fire")
	end
	Harness.WaitFor("the messages, without a call to Flush", function()
		return context.Main("count", "Dropped") == 3
	end)
	Check.Same(context.Main("take", "Dropped"), {
		Check.List(1, Vector3.new(1, 0.5, -2)),
		Check.List(2, Vector3.new(2, 0.5, -2)),
		Check.List(3, Vector3.new(3, 0.5, -2)),
	}, "what the client received")
	Check.Equal((context.Main("packets")), 1, "packets for three messages fired in one frame")
end

local function namespaces(context: Harness.Context)
	local player = context.MainPlayer
	Check.Equal(Inventory.Updated.Fire(player, Samples.Items()), true, "Updated")
	Check.Equal(Combat.Applied.Fire(player, 77, Samples.Effects()), true, "Applied")
	Check.Equal(Combat.Moved.Fire(player, Samples.Snapshots()), true, "Moved")
	Harness.WaitFor("the messages on the client", function()
		return context.Main("count", "Updated") == 1
			and context.Main("count", "Applied") == 1
			and context.Main("count", "Moved") == 1
	end)
	context.Main("checkGame", "Updated", 1)
	context.Main("checkGame", "Applied", 1)
	context.Main("checkGame", "Moved", 1)

	local hits: { { any } } = {}
	local disconnect = Combat.Hit.On(function(who: Player, target: number, at: Vector3)
		table.insert(hits, Check.List(who, target, at))
	end)
	Check.Equal(context.Main("fire", "Game.Combat.Hit", 513, Vector3.new(1, 2, 3)), true, "Hit")
	Harness.WaitFor("the unreliable message", function()
		return #hits == 1
	end)
	disconnect()
	Check.Same(hits[1], Check.List(player, 513, Vector3.new(1, 2, 3)), "what the server received")
end

local function rate(context: Harness.Context)
	local slots: { number } = {}
	local disconnect = Inventory.Equip.On(function(_who: Player, slot: number)
		table.insert(slots, slot)
	end)
	Check.Equal(context.Main("fireMany", "Game.Inventory.Equip", 8, 3), 8, "accepted on the client")
	Harness.WaitFor("the messages within the rate", function()
		return #slots >= 5
	end)
	task.wait(0.5)
	disconnect()
	Check.Equal(#slots, 5, "calls for an event limited to 5 a second")
end

local function checkFlushes(counted: any, what: string)
	Check.Equal(counted.Flushes > 0, true, what)
	Check.Equal(counted.PeakFlushSeconds > 0, true, `the longest of {what}`)
	Check.Equal(counted.FlushSeconds >= counted.PeakFlushSeconds, true, `all of {what}`)
	Check.Equal(counted.FlushSeconds < 5, true, `{what} in seconds`)
end

-- What one side counts as sent is what the other counts as received. Only reliable messages,
-- because an unreliable one can be lost on the way.
local function counters(context: Harness.Context)
	local player = context.MainPlayer
	local name = "Inventory.Equip"
	local function read(): (any, any, any)
		return Network.Counters(), Network.PlayerCounters(player), context.Main("counters", "Game")
	end
	local serverBefore, playerBefore, clientBefore = read()
	local slots = 0
	local disconnect = Inventory.Equip.On(function()
		slots += 1
	end)
	context.Main("clear", "Dropped")
	for slot = 1, 20 do
		Inventory.Dropped.Fire(player, slot, Vector3.zero)
	end
	Check.Equal(context.Main("fireMany", "Game.Inventory.Equip", 8, 3), 8, "messages up")
	local server: any, from: any, client: any
	Harness.WaitFor("the messages of both sides", function()
		server, from, client = read()
		return client.ReceivedMessages - clientBefore.ReceivedMessages == 20
			and from.ReceivedMessages - playerBefore.ReceivedMessages == 8
	end)
	disconnect()

	for _, unit in { "Packets", "Bytes", "Messages" } do
		local sent, received = `Sent{unit}`, `Received{unit}`
		local down = client[received] - clientBefore[received]
		local up = client[sent] - clientBefore[sent]
		Check.Equal(server[sent] - serverBefore[sent], down, `{unit} to the client`)
		Check.Equal(server[received] - serverBefore[received], up, `{unit} to the server`)
		Check.Equal(from[received] - playerBefore[received], up, `{unit} from the player`)
	end
	-- The case before this one can have left the rate's bucket with less than it holds.
	local limited = from.DroppedMessages.RateLimited[name]
		- (playerBefore.DroppedMessages.RateLimited[name] or 0)
	Check.Equal(slots + limited, 8, "messages heard and messages over the rate")
	Check.Equal(limited >= 3, true, "more than the rate were sent")
	Check.Equal(client.QueuedMessages, 0, "messages waiting on the client")
	checkFlushes(server, "the server's flushes")
	checkFlushes(client, "the client's flushes")
end

local function fireAll(context: Harness.Context)
	-- The refused client never started, so what reaches it is seen on the remotes.
	local other = context.Other
	if other then
		other("watchPackets", "Game")
		task.wait(0.2)
		other("packets")
	end

	context.Main("clear", "Dropped")
	local ok, reason, failed = Inventory.Dropped.FireAll(9, Vector3.one)
	Check.Equal(ok, true, `FireAll ({reason})`)
	Check.Equal(failed, nil, "its failures")
	Harness.WaitFor("the message on the client", function()
		return context.Main("count", "Dropped") == 1
	end)

	context.Main("clear", "Moved")
	local movedOk, movedReason = Combat.Moved.FireAll(Samples.Snapshots())
	Check.Equal(movedOk, true, `an unreliable FireAll ({movedReason})`)
	Harness.WaitFor("the unreliable message on the client", function()
		return context.Main("count", "Moved") == 1
	end)
	context.Main("checkGame", "Moved", 1)

	if other then
		local reliablePackets, unreliablePackets = other("packets")
		Check.Equal(reliablePackets, 0, "reliable packets to the refused player")
		Check.Equal(unreliablePackets, 0, "unreliable packets to the refused player")
	end
end

local function clientCloses(context: Harness.Context)
	local player = context.MainPlayer
	context.Main("destroy", "Game")
	Check.Equal(context.Main("state", "Game"), "Closed", "the client's state")
	Harness.WaitFor("the server to see Bye", function()
		return not Network.IsReady(player)
	end)
	local ok, reason = Inventory.Dropped.Fire(player, 1, Vector3.zero)
	Check.Equal(ok, false, "Fire to a client that closed")
	Check.Equal(reason, "Disconnected", "its reason")
	local allOk = Inventory.Dropped.FireAll(1, Vector3.zero)
	Check.Equal(allOk, true, "FireAll with nobody ready")

	local clientOk, clientReason = context.Main("fire", "Game.Inventory.Equip", 1)
	Check.Equal(clientOk, false, "the client's Fire")
	Check.Equal(clientReason, "Closed", "its reason")
	context.Main("destroy", "Game")
	local problem = context.Main("startThrows", "Game")
	Check.Equal(
		string.find(problem, "StartAsync can be called once", 1, true) ~= nil,
		true,
		problem
	)
end

local function serverCloses(context: Harness.Context)
	local player = context.MainPlayer
	Network.Destroy()
	Check.Equal(Network.State(), "Closed", "the server's state")
	Check.Equal(ReplicatedStorage:FindFirstChild(Protocol.Scope), nil, "the scope folder")
	local ok, reason = Inventory.Dropped.Fire(player, 1, Vector3.zero)
	Check.Equal(ok, false, "Fire")
	Check.Equal(reason, "Closed", "its reason")
	local allOk, allReason = Inventory.Dropped.FireAll(1, Vector3.zero)
	Check.Equal(allOk, false, "FireAll")
	Check.Equal(allReason, "Closed", "its reason")

	-- Neither of these throws: shutdown order between systems is not a bug.
	Inventory.Equip.On(function() end)()
	Network.OnPlayerReady(function() end)()
	Network.Flush()
	Network.Destroy()
	Check.Throws("Start can be called once", Network.Start)
end

local function remotesGoAway(context: Harness.Context)
	Check.Equal(context.Main("state", "Edge"), "Ready", "the client's state before")
	-- A call is waiting on its handler when the server goes.
	local handling = false
	EdgeNetwork.Calls.Find.Handle(function()
		handling = true
		task.wait(2)
		return nil
	end)
	context.Main("callBegin", "Edge.Calls.Find", 1, 5)
	Harness.WaitFor("the handler to start", function()
		return handling
	end)
	EdgeNetwork.Destroy()
	Harness.WaitFor("the client to close", function()
		return context.Main("state", "Edge") == "Closed"
	end)
	local waiting = context.Main("callEnd")
	Check.Equal(waiting ~= nil, true, "whether the waiting call ended")
	Check.Equal(waiting[1].Ok, false, "the waiting call")
	Check.Equal(waiting[1].Error, "Closed", "its error")
	local after = context.Main("call", "Edge.Calls.Find", 5)
	Check.Equal(after.Ok, false, "a call after the close")
	Check.Equal(after.Error, "Closed", "its error")
	local ok, reason = context.Main("fire", "Edge.Edge.Counted", 1)
	Check.Equal(ok, false, "the client's Fire")
	Check.Equal(reason, "Closed", "its reason")
end

-- The second client has not started this network, and the server's instance is gone.
local function wrongRemote(context: Harness.Context)
	local other = context.Other :: Harness.Client
	local scope = Instance.new("Folder")
	scope.Name = Protocol.Scope
	local impostor = Instance.new("Folder")
	impostor.Name = "Reliable"
	impostor.Parent = scope
	scope.Parent = ReplicatedStorage

	local started, reason, state, waits = other("start", "Game")
	scope:Destroy()
	Check.Equal(started, false, "StartAsync")
	Check.Equal(reason, "RemoteInvalid", "its reason")
	Check.Equal(state, "Closed", "the client's state")
	Check.Equal(waits, "Timeout false Closed Closed", "the waits for readiness")
end

return function(context: Harness.Context)
	local function case(name: string, body: (Harness.Context) -> ())
		Harness.Case(name, function()
			body(context)
		end)
	end
	case("a second network starts beside the first", start)
	case("automatic flushing sends a frame's messages as one packet", automaticFlush)
	case("types and events from several namespaces", namespaces)
	case("a rate in events per second", rate)
	case("each side counts what the other sent", counters)
	case("FireAll skips a player who was refused", fireAll)
	case("a client that closes says so", clientCloses)
	case("Destroy closes the server's instance", serverCloses)
	case("a client closes when its remotes go away", remotesGoAway)
	if context.Other then
		case("a client refuses a remote of the wrong class", wrongRemote)
	end
end
