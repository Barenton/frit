--!strict
-- A client that sends steadily at one frame rate, then goes away while its transport is
-- holding messages back. `tests/headless.sh` runs this once for each frame rate, each with
-- another way of going away.

local process = require("@lune/process")

local Client = require("./net/client")
local Memory = require("./net/Memory")
local Server = require("./net/server")

local SECONDS = 60
-- Each event is under its rate of 60 and all of them are under the message budget.
local SENDS_PER_SECOND = 50
local EVENTS = { "Aimed", "Walked", "Looked" }
local QUEUE_MESSAGES = 8192

local framesPerSecond = assert(tonumber(process.args[1]), "the first argument is a frame rate")
local ending = process.args[2]
local player = Memory.Player

local function expect(actual: any, expected: any, what: string)
	if actual ~= expected then
		error(`{what} at {framesPerSecond} frames a second: expected {expected}, got {actual}`, 2)
	end
end

-- Every reliable message carries the next number, whichever event or request it is.
local sent, received = 0, 0
local turnsSent, turnsReceived = 0, 0
local answered = 0

local function arrive(who: Player, number: number)
	expect(who, player, "the sender")
	received += 1
	expect(number, received, "the next reliable message")
end

local function nextNumber(): number
	sent += 1
	return sent
end

local function ask()
	local number = nextNumber()
	local result = Client.Shop.Find.CallAsync(number)
	if result.Ok then
		answered += 1
	else
		error(`call {number} failed: {result.Error}`)
	end
end

for _, name in EVENTS do
	(Server.Shop :: any)[name].On(arrive)
end
Server.Shop.Turned.On(function()
	turnsReceived += 1
end)
Server.Shop.Find.Handle(function(who: Player, number: number)
	arrive(who, number)
	return nil
end)
Server.Start()
local started = Memory.Spawn(Client.StartAsync)
Memory.Settle()
expect(started[1], true, "StartAsync")

-- Sends for a minute. What is held back goes within a few frames, in order, so the queue
-- is as short at the end as it was at the start.
local due = { 0, 1 / 180, 2 / 180 }
local turnDue = 1 / 240
local held = 0
local asked = 0
for frame = 1, SECONDS * framesPerSecond do
	local now = frame / framesPerSecond
	for index, name in EVENTS do
		if now >= due[index] then
			due[index] += 1 / SENDS_PER_SECOND
			expect((Client.Shop :: any)[name].Fire(nextNumber()), true, `a Fire of {name}`)
		end
	end
	if now >= turnDue then
		turnDue += 1 / SENDS_PER_SECOND
		turnsSent += 1
		expect(Client.Shop.Turned.Fire(frame), true, "a Fire of Turned")
	end
	if frame % framesPerSecond == 0 then
		asked += 1
		Memory.Spawn(ask)
	end
	Memory.Step(1 / framesPerSecond)
	held = math.max(held, sent - received)
end
if framesPerSecond <= 60 then
	expect(held, 0, "messages held back")
else
	expect(held > 0, true, "that messages were held back")
end
-- The sends of a fiftieth of a second, and one more frame's.
expect(held <= 8, true, `that {held} is few to hold back`)
Memory.Step(1)
Memory.Settle()
expect(received, sent, "reliable messages")
expect(turnsReceived, turnsSent, "batched messages")
expect(answered, asked, "calls answered")

-- A queue that cannot be sent stops at its limit. With the clock standing still, no packet
-- is added to the budget once it is spent. The events take turns to stay under their rates.
repeat
	local name = EVENTS[sent % #EVENTS + 1];
	(Client.Shop :: any)[name].Fire(nextNumber())
	Memory.Step(0)
until received < sent
local accepted = sent - received
while Client.Shop.Aimed.Fire(0) do
	accepted += 1
end
expect(accepted, QUEUE_MESSAGES, "messages in a full queue")
local _, full = Client.Shop.Aimed.Fire(0)
expect(full, "QueueFull", "the reason for a message over the limit")
local waiting = Memory.Spawn(Client.Shop.Find.CallAsync, 0)
expect(waiting[1].Error, "QueueFull", "a call over the limit")
expect(Client.Shop.Turned.Fire(0), true, "a batched message is not queued")
expect(Memory.Step(0), 0, "packets sent with the budget spent")

-- The client goes away with all of that still held. None of it arrives afterwards.
local before, turnsBefore = received, turnsReceived
if ending == "destroy" then
	Client.Destroy()
	Memory.Settle()
	expect(Server.IsReady(player), false, "IsReady once the client said Bye")
elseif ending == "leave" then
	Memory.Leave()
	expect(Server.IsReady(player), false, "IsReady once the player left")
elseif ending == "server" then
	Server.Destroy()
	Memory.Settle()
else
	error(`there is no ending named {ending}`)
end
for _ = 1, 5 * framesPerSecond do
	Memory.Step(1 / framesPerSecond)
end
expect(received, before, "reliable messages after the end")
expect(turnsReceived, turnsBefore, "batched messages after the end")
if ending == "leave" then
	expect(Server.State(), "Ready", "the server's state after a player left")
	Server.Destroy()
	Memory.Settle()
end
expect(Client.State(), "Closed", "the client's state")
local ok, reason = Client.Shop.Aimed.Fire(0)
expect(ok, false, "a Fire once closed")
expect(reason, "Closed", "its reason")

print(`headless: {framesPerSecond} frames a second passed, at most {held} messages held`)
