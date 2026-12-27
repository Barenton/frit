--!strict
-- What a test client can be asked to do. A step returns plain values, or throws.

local Players = game:GetService("Players")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")
local Workspace = game:GetService("Workspace")

local Tests = ReplicatedStorage.Tests
local playerScripts = script.Parent.Parent
-- The scripts are copied into PlayerScripts one by one, and on a client that joins once the
-- test is under way this one can run before the networks are there.
local domainsClient = playerScripts:WaitForChild("DomainsClient")
local edgeClient = playerScripts:WaitForChild("EdgeClient")
local gameClient = playerScripts:WaitForChild("Client")
local scaleClient = playerScripts:WaitForChild("ScaleClient")

local Check = require(Tests.Check)
local DomainsNetwork = require(domainsClient.network)
local EdgeNetwork = require(edgeClient.network)
local GameNetwork = require(gameClient.network)
local Samples = require(Tests.Samples)
local ScaleModule = require(scaleClient.network.Scale)
local ScaleNetwork = require(scaleClient.network)

type Packed = { [number]: any, n: number }
type Step = (...any) -> ...any

local NETWORKS: { [string]: any } = {
	Domains = DomainsNetwork,
	Edge = EdgeNetwork,
	Game = GameNetwork,
	Scale = ScaleNetwork,
}
local SCOPES: { [string]: string } = {
	Domains = "FritDomains",
	Edge = "FritEdge",
	Game = "Frit",
	Scale = "FritScale",
}
local WAIT_SECONDS = 5

-- The events the server sends, by the name the tests use for them.
local received: { [string]: { Packed } } = {}
local reliablePackets = 0
local unreliablePackets = 0
local controlFrames: { { number } } = {}
-- The results of the calls `callBegin` started, and how many have one.
local callResults: { any } = {}
local callsStarted = 0
local callsEnded = 0

assert(EdgeNetwork.Error.Timeout == "Timeout", "the client names its reasons")

local function record(name: string): (...any) -> ()
	received[name] = {}
	return function(...: any)
		table.insert(received[name], table.pack(...))
	end
end

local function event(path: string): any
	local node: any = NETWORKS
	for _, name in string.split(path, ".") do
		node = node[name]
	end
	return node
end

-- What an instance is, in words that mean the same on the server.
local function describe(instance: Instance?): string
	if not instance then
		return "nil"
	end
	return if instance:IsA("Player") then "Player" else instance.Name
end

local function remote(network: string, name: string): any
	local scope = ReplicatedStorage:WaitForChild(SCOPES[network], WAIT_SECONDS) :: Instance
	return scope:WaitForChild(name, WAIT_SECONDS)
end

local function onReliablePacket(packet: unknown)
	reliablePackets += 1
	if type(packet) == "buffer" and buffer.len(packet) >= 4 and buffer.readu16(packet, 0) < 16 then
		local length = buffer.readu16(packet, 2)
		local first = if buffer.len(packet) > 4 then buffer.readu8(packet, 4) else -1
		table.insert(controlFrames, { buffer.readu16(packet, 0), length, first })
	end
end

local function onUnreliablePacket()
	unreliablePackets += 1
end

local steps: { [string]: Step } = {}

function steps.listen()
	EdgeNetwork.Edge.Echo.On(record("Echo"))
	EdgeNetwork.Edge.NothingBack.On(record("NothingBack"))
	EdgeNetwork.Edge.NamesBack.On(record("NamesBack"))
	EdgeNetwork.Edge.SparseBack.On(record("SparseBack"))
	EdgeNetwork.Edge.BigBack.On(record("BigBack"))
	EdgeNetwork.Edge.CountedBack.On(record("CountedBack"))
	EdgeNetwork.Batched.Down.On(record("Down"))
	EdgeNetwork.Batched.Wide.On(record("Wide"))
	EdgeNetwork.Batched.Named.On(record("Named"))
	GameNetwork.Inventory.Updated.On(record("Updated"))
	GameNetwork.Inventory.Dropped.On(record("Dropped"))
	GameNetwork.Combat.Applied.On(record("Applied"))
	GameNetwork.Combat.Moved.On(record("Moved"))
	ScaleNetwork.Scale.Down000.On(record("Down000"))
	ScaleNetwork.Scale.Down499.On(record("Down499"))
	ScaleNetwork.Scale.DownWide.On(record("DownWide"))
	ScaleNetwork.Scale.FetchReply.On(record("FetchReply"))
end

-- Records what the event at this path receives, under the given name.
function steps.listenAt(path: string, name: string)
	event(path).On(record(name))
end

-- Apart from `listen`, so that the second client can take part in the one case that sends
-- to both.
function steps.listenTick()
	ScaleNetwork.Fast.Tick.On(record("Tick"))
	ScaleNetwork.Fast.Held.On(record("Held"))
end

-- Also waits for readiness three times: before startup with a time that runs out, across
-- it, and after it. The last value says how each wait ended.
function steps.start(network: string): (boolean, string?, string, string)
	local subject = NETWORKS[network]
	local _, early = subject.WaitUntilReadyAsync(0.05)
	local across: { any } = {}
	task.spawn(function()
		across = { subject.WaitUntilReadyAsync(60) }
	end)
	local ok, reason = subject.StartAsync()
	local _, after = subject.WaitUntilReadyAsync(60)
	return ok, reason, subject.State(), `{early} {across[1]} {across[2]} {after}`
end

-- Starts the network without waiting for the handshake to finish.
function steps.startNoWait(network: string)
	task.spawn(NETWORKS[network].StartAsync)
end

function steps.startThrows(network: string): string
	local ok, problem = pcall(NETWORKS[network].StartAsync)
	Check.Equal(ok, false, "a second StartAsync")
	return tostring(problem)
end

function steps.state(network: string): string
	return NETWORKS[network].State()
end

function steps.destroy(network: string)
	NETWORKS[network].Destroy()
end

function steps.counters(network: string): any
	return NETWORKS[network].Counters()
end

function steps.flush(network: string)
	NETWORKS[network].Flush()
end

function steps.fire(path: string, ...: any): (boolean, string?)
	return event(path).Fire(...)
end

-- Fires the event `count` times and returns how many calls were accepted.
function steps.fireMany(path: string, count: number, ...: any): number
	local fire = event(path).Fire
	local accepted = 0
	for _ = 1, count do
		if fire(...) then
			accepted += 1
		end
	end
	return accepted
end

-- Fires the numbers from 1 to `count`, `perSecond` of them, taking the events in turn, and
-- the events in `streams` in every frame. With `destroy`, the last one and the network's end
-- are in the same frame. Returns how many were accepted and the frames it took.
function steps.firePaced(
	paths: { string },
	count: number,
	perSecond: number,
	destroy: string?,
	streams: { string }?
): (number, number)
	local accepted, frames = 0, 0
	local everyFrame: { string } = streams or {}
	local startedAt = os.clock()
	for index = 1, count do
		while os.clock() < startedAt + index / perSecond do
			RunService.Heartbeat:Wait()
			frames += 1
			for _, path in everyFrame do
				event(path).Fire(Vector3.zero, 0)
			end
		end
		if event(paths[index % #paths + 1]).Fire(index) then
			accepted += 1
		end
	end
	if destroy then
		NETWORKS[destroy].Destroy()
	end
	return accepted, frames
end

-- Starts `count` calls of a request without waiting for them. `argumentsOf` gives each
-- call its arguments.
local function beginCalls(path: string, count: number, argumentsOf: (index: number) -> ...any)
	local callAsync = event(path).CallAsync
	callResults = table.create(count)
	callsStarted = count
	callsEnded = 0
	local results = callResults
	for index = 1, count do
		task.spawn(function(...: any)
			results[index] = callAsync(...)
			if results == callResults then
				callsEnded += 1
			end
		end, argumentsOf(index))
	end
	NETWORKS[string.split(path, ".")[1]].Flush()
end

local function awaitCalls(): { any }
	local deadline = os.clock() + WAIT_SECONDS
	while callsEnded < callsStarted do
		if os.clock() > deadline then
			error(`{callsStarted - callsEnded} of {callsStarted} calls did not end`, 0)
		end
		task.wait()
	end
	return callResults
end

function steps.callBegin(path: string, count: number, ...: any)
	local arguments = table.pack(...)
	beginCalls(path, count, function()
		return table.unpack(arguments, 1, arguments.n)
	end)
end

-- The results of the calls `callBegin` started, once every one has ended.
function steps.callEnd(): { any }?
	return if callsEnded < callsStarted then nil else callResults
end

function steps.callMany(path: string, count: number, ...: any): { any }
	steps.callBegin(path, count, ...)
	return awaitCalls()
end

function steps.call(path: string, ...: any): any
	return steps.callMany(path, 1, ...)[1]
end

-- Calls a request of two numbers `count` times at once, each with its own index twice.
function steps.callEach(path: string, count: number): { any }
	beginCalls(path, count, function(index: number)
		return index, index
	end)
	return awaitCalls()
end

function steps.callThrows(path: string, ...: any): string
	local ok, problem = pcall(event(path).CallAsync, ...)
	Check.Equal(ok, false, "a call with a bad value")
	return tostring(problem)
end

function steps.fireCounted(first: number, last: number): number
	local accepted = 0
	for index = first, last do
		if EdgeNetwork.Edge.Counted.Fire(index) then
			accepted += 1
		end
	end
	return accepted
end

function steps.fireSend(sample: string): (boolean, string?)
	return EdgeNetwork.Edge.Send.Fire(Samples.ByName(sample))
end

function steps.fireSparse(first: number, withMiddle: boolean, last: string?): (boolean, string?)
	return EdgeNetwork.Edge.Sparse.Fire(first, if withMiddle then Samples.Inner() else nil, last)
end

function steps.fireBig(count: number, seed: number): number
	local accepted = 0
	for _ = 1, count do
		if EdgeNetwork.Edge.Big.Fire(Samples.Pattern(60000, seed)) then
			accepted += 1
		end
	end
	return accepted
end

-- A bad value between two good ones. Returns what the bad one threw.
function steps.fireAroundBadValue(first: number, second: number): string
	EdgeNetwork.Edge.Counted.Fire(first)
	local bad = Samples.Full() :: any
	bad.small = 200
	local ok, problem = pcall(EdgeNetwork.Edge.Send.Fire :: any, bad)
	Check.Equal(ok, false, "firing a value out of range")
	EdgeNetwork.Edge.Counted.Fire(second)
	EdgeNetwork.Flush()
	return tostring(problem)
end

function steps.has(name: string): boolean
	return Workspace:FindFirstChild(name) ~= nil
end

-- What each `PointedBack` brought: its target, its other instance and each marker's part.
function steps.pointed(): { string }
	local lines = {}
	for _, arguments in received.PointedBack do
		local parts = {}
		for _, marker in arguments[3] do
			table.insert(parts, `{marker.id}={describe(marker.part)}`)
		end
		local target, anything = describe(arguments[1]), describe(arguments[2])
		table.insert(lines, `{target} {anything} {table.concat(parts, ",")}`)
	end
	return lines
end

-- Fires `Pointed` with instances the server has and one it does not, around a frame that
-- refers to nothing and a value that is refused. Returns what the refused one threw.
function steps.firePointed(): string
	local seen = Workspace:FindFirstChild("FritSeen") :: BasePart
	local folder = Workspace:FindFirstChild("FritFolder")
	local mine = Instance.new("Part")
	mine.Parent = Workspace
	local pointed = EdgeNetwork.Edge.Pointed
	pointed.Fire(seen, folder, { { id = 1, part = seen }, { id = 2 }, { id = 3, part = mine } })
	EdgeNetwork.Edge.Counted.Fire(5)
	pointed.Fire(mine, Players.LocalPlayer, {})
	local ok, problem = pcall(pointed.Fire :: any, seen, "text", {})
	Check.Equal(ok, false, "firing something that is not an instance")
	pointed.Fire(nil, folder, {})
	EdgeNetwork.Flush()
	mine:Destroy()
	return tostring(problem)
end

-- Fires `Pointed` many times in one flush. The marker's ID says which instance goes with it.
function steps.firePointedRun(count: number)
	local seen = Workspace:FindFirstChild("FritSeen") :: BasePart
	local folder = Workspace:FindFirstChild("FritFolder")
	for index = 1, count do
		local anything = if index % 2 == 0 then seen else folder
		EdgeNetwork.Edge.Pointed.Fire(nil, anything, { { id = index % 256, part = seen } })
	end
	EdgeNetwork.Flush()
end

function steps.count(name: string): number
	return #received[name]
end

function steps.clear(name: string)
	table.clear(received[name])
end

-- The arguments of each call, for events whose arguments are never nil.
function steps.take(name: string): { { any } }
	local calls = table.create(#received[name]) :: { { any } }
	for _, packed in received[name] do
		table.insert(calls, { table.unpack(packed, 1, packed.n) })
	end
	table.clear(received[name])
	return calls
end

function steps.counted(): { number }
	local indexes = table.create(#received.CountedBack) :: { number }
	for _, packed in received.CountedBack do
		table.insert(indexes, packed[1])
	end
	table.clear(received.CountedBack)
	return indexes
end

function steps.checkEcho(index: number, sample: string)
	local packed = received.Echo[index]
	Check.Equal(packed.n, 1, "the number of arguments")
	Check.Same(packed[1], Samples.ByName(sample), sample)
end

-- Unreliable messages arrive in any order, so the one to check is found by its first value.
function steps.checkSparseBack(first: number, withMiddle: boolean, last: string?)
	local packed
	for _, candidate in received.SparseBack do
		if candidate[1] == first then
			packed = candidate
		end
	end
	assert(packed, `no SparseBack whose first value is {first}`)
	Check.Equal(packed.n, 3, "the number of arguments")
	Check.Equal(packed[1], first, "first")
	if withMiddle then
		Check.Same(packed[2], Samples.Inner(), "middle")
	else
		Check.Equal(packed[2], nil, "middle")
	end
	Check.Equal(packed[3], last, "last")
end

function steps.checkBig(seed: number): number
	local expected = buffer.tostring(Samples.Pattern(60000, seed))
	for index, packed in received.BigBack do
		if buffer.tostring(packed[1]) ~= expected then
			error(`payload {index} differs`, 0)
		end
	end
	return #received.BigBack
end

function steps.fetch(id: number): ScaleModule.FetchResult
	return ScaleNetwork.Scale.Fetch.CallAsync(id)
end

-- Compared here, because a CFrame loses precision in the remote that returns a step's
-- result.
function steps.checkFetchWide()
	local result = ScaleNetwork.Scale.FetchWide.CallAsync()
	Check.Same(result, { Ok = true, Value = Samples.Wide() }, "a tuple of 128 fields")
end

function steps.fireWide(): (boolean, string?)
	return ScaleNetwork.Scale.UpWide.Fire(Samples.Wide(), Samples.Many())
end

function steps.checkWide(index: number)
	local packed = received.DownWide[index]
	Check.Equal(packed.n, 2, "the number of arguments")
	Check.Same(packed[1], Samples.Wide(), "wide")
	Check.Same(packed[2], Samples.Many(), "many")
end

function steps.checkGame(name: string, index: number)
	local packed = received[name][index]
	if name == "Updated" then
		Check.Same(packed[1], Samples.Items(), "items")
	elseif name == "Applied" then
		Check.Equal(packed[1], 77, "target")
		Check.Same(packed[2], Samples.Effects(), "effects")
	elseif name == "Moved" then
		Check.Same(packed[1], Samples.Snapshots(), "snapshots")
	else
		error(`no check for {name}`)
	end
end

function steps.watchPackets(network: string)
	local reliable = remote(network, "Reliable")
	reliable.OnClientEvent:Connect(onReliablePacket)
	local second = reliable.Parent:FindFirstChild("Unreliable")
	if second then
		second.OnClientEvent:Connect(onUnreliablePacket)
	end
end

-- Packets seen since the last call: reliable, unreliable, and each control frame as its
-- ID, its length and its first payload byte.
function steps.packets(): (number, number, { { number } })
	local reliable, unreliable, frames = reliablePackets, unreliablePackets, controlFrames
	reliablePackets = 0
	unreliablePackets = 0
	controlFrames = {}
	return reliable, unreliable, frames
end

-- Fires each buffer as its own packet, without going through Frit.
function steps.raw(network: string, remoteName: string, packets: { buffer })
	local target = remote(network, remoteName)
	for _, packet in packets do
		target:FireServer(packet)
	end
end

-- Fires one packet with something beside it, without going through Frit.
function steps.rawBeside(network: string, packet: buffer, beside: any)
	remote(network, "Reliable"):FireServer(packet, beside)
end

-- Fires things that are not one buffer. Returns how many packets that was.
function steps.rawShapes(network: string): number
	local sent = 0
	for _, name in { "Reliable", "Unreliable" } do
		local target = remote(network, name)
		target:FireServer()
		target:FireServer("text")
		target:FireServer(5)
		target:FireServer({})
		target:FireServer(true)
		target:FireServer(buffer.create(8), buffer.create(8))
		target:FireServer(buffer.create(8), 1)
		sent += 7
	end
	return sent
end

return table.freeze(steps)
