--!strict
-- What a client sends reliably arrives, whatever else it sends and however low the server's
-- budgets are set: unreliable streams that never stop, bursts far over a budget, and a
-- network that holds packets back and delivers them together. `tests/headless.sh` builds the
-- project once for each set of budgets and runs this with a name for the set and the seeds.

local Client = require("./net/client")
local Memory = require("./net/Memory")
local Pace = require("./net/shared/Runtime/Pace")
local Protocol = require("./net/shared/Protocol")
local Server = require("./net/server")

-- Lune's own library, which the type checker does not know.
local process = (require :: any)("@lune/process")

local BUDGETS = Protocol.Budgets
local FRAME_SECONDS = 1 / 60
-- docs/spec/runtime.md, "Batching and flushing": how long the network can hold packets back.
local HELD_SECONDS = 0.25
local HELD_FRAMES = math.floor(HELD_SECONDS / FRAME_SECONDS) - 1
local RANDOM_SECONDS = 20
local DRAIN_SECONDS = 2400

local settings = process.args[1]
local pacing = Client.Pacing
-- One of the sets has no unreliable events.
local streams = Client.Streams

local function expect(actual: any, expected: any, what: string)
	if actual ~= expected then
		error(`{settings}: {what}: expected {expected}, got {actual}`, 2)
	end
end

-- Every reliable message carries the next number, whichever event or request it is.
local sent, received = 0, 0
local answered = 0
local turned, swept = 0, 0

-- Frit reports what a listener throws and goes on, so the first mistake is kept for `drain`.
local mistake: string? = nil
local function arrive(number: number)
	if number ~= received + 1 then
		mistake = mistake or `message {number} arrived after {received}`
	end
	received = number
end

if Server.Streams then
	Server.Streams.Walked.On(function() end)
	Server.Streams.Painted.On(function() end)
	Server.Streams.Turned.On(function()
		turned += 1
	end)
	Server.Streams.Swept.On(function()
		swept += 1
	end)
end
Server.Pacing.Acted.On(function(_, number)
	arrive(number)
end)
Server.Pacing.Drew.On(function(_, number)
	arrive(number)
end)
Server.Pacing.Uploaded.On(function(_, number)
	arrive(number)
end)
Server.Pacing.Asked.Handle(function(_, number)
	arrive(number)
end)
Server.Start()
local started = Memory.Spawn(Client.StartAsync)
Memory.Settle()
expect(started[1], true, "StartAsync")

-- The network between the reliable remotes: while `holding`, packets wait here, and what
-- waited is delivered together.
local holding = false
local waiting: { () -> () } = {}
Memory.Client.AwaitReliable(Protocol.Scope, function(remote)
	local fireServer = remote.FireServer
	function remote.FireServer(self, packet, references)
		if holding then
			table.insert(waiting, function()
				fireServer(self, packet, references)
			end)
		else
			fireServer(self, packet, references)
		end
	end
end, function() end)

local function release()
	holding = false
	for _, deliver in waiting do
		deliver()
	end
	table.clear(waiting)
end

local function act()
	if pacing.Acted.Fire(sent + 1) then
		sent += 1
	end
end

local function draw(points: number)
	if pacing.Drew.Fire(sent + 1, table.create(points, 1)) then
		sent += 1
	end
end

local function upload(size: number)
	if pacing.Uploaded.Fire(sent + 1, buffer.create(size)) then
		sent += 1
	end
end

local function ask()
	sent += 1
	if pacing.Asked.CallAsync(sent).Ok then
		answered += 1
	end
end

-- Lets what is queued go, for as long as the budgets can make that take.
local function drain(what: string)
	local steps = 0
	while received < sent and steps < DRAIN_SECONDS / FRAME_SECONDS do
		steps += 1
		Memory.Step(FRAME_SECONDS)
	end
	expect(mistake, nil, what)
	expect(received, sent, `reliable messages after {what}`)
	-- The answers to calls.
	Memory.Settle()
	-- Full buckets again, on both sides.
	Memory.Step(DRAIN_SECONDS)
end

-- Unreliable traffic that is over every budget on its own, so that all the server has left is
-- what it keeps.
local STROKES = buffer.create(900)
local CELL = { depth = 1 }
local CELLS = table.create(200, CELL)
local function stream()
	if not streams then
		return
	end
	for number = 1, 3 do
		streams.Walked.Fire(number)
		streams.Painted.Fire(STROKES)
	end
	for number = 1, 8 do
		streams.Turned.Fire(number)
		streams.Swept.Fire(CELLS)
	end
end

local function besideStreams()
	local asked = answered
	for frame = 1, 1200 do
		stream()
		if frame % 60 == 0 then
			Memory.Spawn(ask)
		elseif frame % 240 == 1 then
			draw(900)
		elseif frame % 6 == 0 then
			act()
		end
		Memory.Step(FRAME_SECONDS)
		if settings == "defaults" then
			expect(received, sent, `reliable messages in frame {frame} of the streams`)
		end
	end
	drain("the streams")
	if settings == "defaults" then
		expect(answered - asked, 20, "calls answered during the streams")
	end
end

-- A batch waiting whenever the client may send, on a fast screen. Neither it nor the queue
-- keeps the other waiting, and the client sends no more batches than the server takes.
local function fastScreen()
	if not streams then
		return
	end
	turned = 0
	local most = 0
	for frame = 1, 2400 do
		streams.Turned.Fire(1)
		if frame % 24 == 0 then
			act()
		end
		Memory.Step(1 / 240)
		most = math.max(most, sent - received)
	end
	drain("a fast screen")
	if settings == "defaults" then
		expect(most <= 1, true, `that {most} is few to hold back`)
		expect(turned, 2400, "batched messages from a fast screen")
	end
end

local function bursts()
	for _ = 1, 10 do
		upload(12000)
	end
	drain("a burst of large messages")
	for _ = 1, 1000 do
		act()
	end
	drain("a burst of small messages")
	for _ = 1, 60 do
		draw(900)
	end
	drain("a burst of costly messages")
end

-- A flush by hand sends all of it at once, here as much as the server can take. The network
-- holds that back, but not what the next flushes send.
local function manualFlush()
	local count =
		math.min(BUDGETS.Messages.Burst, BUDGETS.Packets.Burst * Protocol.Limits.FramesToServer)
	for _ = 1, count do
		act()
	end
	Client.Flush()
	Memory.Step(0)
	expect(received, sent, "messages flushed by hand")
	Memory.Step(DRAIN_SECONDS)

	holding = true
	for _ = 1, count do
		act()
	end
	Client.Flush()
	for _ = 1, HELD_FRAMES do
		for _ = 1, 100 do
			act()
		end
		Memory.Step(FRAME_SECONDS)
	end
	release()
	drain("a flush by hand")
end

-- A batch over what the server lets unreliable traffic take would never arrive.
local function batches()
	if not streams then
		return
	end
	turned, swept = 0, 0
	for step = 0, 255 do
		streams.Turned.Fire(step)
	end
	Memory.Step(FRAME_SECONDS)
	expect(turned > 0, true, "that part of a large batch arrived")
	Memory.Step(DRAIN_SECONDS)
	for _ = 1, 40 do
		streams.Swept.Fire(CELLS)
	end
	Memory.Step(FRAME_SECONDS)
	expect(swept > 0, true, "that part of a costly batch arrived")
	Memory.Step(DRAIN_SECONDS)
end

-- As much as the client may send in the time that the network holds packets back, right
-- after it has sent nothing reliable for a while. The streams are not held back. Each round is
-- of the kind of message that uses up another budget.
local function held()
	local kinds = {
		function()
			for _ = 1, 100 do
				act()
			end
		end,
		function()
			upload(12000)
		end,
		function()
			draw(900)
		end,
	}
	for round = 1, 9 do
		local send = kinds[(round - 1) % #kinds + 1]
		for _ = 1, 120 do
			stream()
			Memory.Step(FRAME_SECONDS)
		end
		holding = true
		for _ = 1, HELD_FRAMES do
			send()
			stream()
			Memory.Step(FRAME_SECONDS)
		end
		release()
		for _ = 1, 120 do
			send()
			stream()
			Memory.Step(FRAME_SECONDS)
		end
		drain(`packets held back in round {round}`)
	end
end

-- A client whose clock is fast, sending all it may in every frame, against a server that has
-- no more than the client counts on.
local function clocks()
	local budget = { PerSecond = 1000, Burst = 1000, Kept = 1000, Paced = 1000 }
	local budgets = { Packets = budget, Bytes = budget, Messages = budget, DecodeCost = budget }
	local pace = Pace.new(budgets, { Bytes = 100, Frames = 100, Cost = 100 }, 0)
	local tokens = budget.Burst
	for frame = 1, 60000 do
		tokens = math.min(budget.Burst, tokens + budget.PerSecond / 60)
		Pace.Refill(pace, frame / 60 * 1.0005)
		local limits = Pace.Next(pace)
		if limits then
			Pace.Spend(pace, limits.Bytes, limits.Frames, limits.Cost)
			tokens -= limits.Bytes
		end
		expect(tokens >= 0, true, `that the server has the tokens in frame {frame}`)
	end
end

local function randomTraffic(seed: number)
	math.randomseed(seed)
	local frameSeconds = 1 / ({ 30, 60, 144, 240 })[math.random(1, 4)]
	local streaming = math.random() < 0.5
	local heldUntil = 0
	local clock = 0
	while clock < RANDOM_SECONDS do
		clock += frameSeconds
		if streaming then
			stream()
		end
		local choice = math.random(1, 400)
		if choice <= 20 then
			for _ = 1, math.random(1, 4) do
				act()
			end
		elseif choice == 21 then
			for _ = 1, math.random(1, 400) do
				act()
			end
		elseif choice <= 23 then
			upload(math.random(0, 12000))
		elseif choice <= 25 then
			draw(math.random(0, 900))
		elseif choice <= 27 then
			Memory.Spawn(ask)
		elseif choice == 28 and not holding then
			holding = true
			heldUntil = clock + math.random() * (HELD_SECONDS - frameSeconds)
		end
		if holding and clock >= heldUntil then
			release()
		end
		Memory.Step(frameSeconds)
	end
	release()
	drain(`seed {seed}`)
end

besideStreams()
fastScreen()
bursts()
manualFlush()
batches()
held()
clocks()
for index = 2, #process.args do
	local seed = assert(tonumber(process.args[index]), "a seed is a number")
	randomTraffic(seed)
end
Server.Destroy()
Memory.Settle()
print(`pass: {settings}: {sent} reliable messages all arrived in order`)
