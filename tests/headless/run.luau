--!strict
-- Runs the generated server and client against each other in one Luau VM, with the test
-- build's link in place of the engine. `tests/headless.sh` builds the modules this
-- requires and runs it.

local Client = require("./net/client")
local Memory = require("./net/Memory")
local Outbox = require("./net/shared/Runtime/Outbox")
local Server = require("./net/server")

local player = Memory.Player

local function expect(actual: any, expected: any, what: string)
	if actual ~= expected then
		error(`{what}: expected {expected}, got {actual}`, 2)
	end
end

-- A queue that never drains keeps the references of what it still holds, and no others.
-- They are only moved here, so anything can stand for an instance.
do
	local limits = { Bytes = 1000, Frames = 2, Cost = 1000 }
	local frame = buffer.create(4)
	local queue = Outbox.new()
	local pushed, taken = 0, 0
	local function push(count: number)
		local references = {}
		for _ = 1, count do
			pushed += 1
			table.insert(references, pushed)
		end
		Outbox.Push(queue, frame, 4, 1)
		Outbox.Attach(queue, references :: any)
	end
	push(1)
	for round = 1, 300 do
		push(round % 3)
		push((round + 1) % 4)
		local _, references = Outbox.Take(queue, limits, 1000)
		for _, reference in (references or {}) :: { any } do
			taken += 1
			expect(reference, taken, "the next reference")
		end
		local held = 0
		for _ in queue.References do
			held += 1
		end
		expect(held, pushed - taken, "the references a queue holds")
	end
	expect(queue.Messages, 1, "the frames left")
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

-- A thread that was closed while it waited does not keep the others waiting.
local abandoned = coroutine.create(function()
	Client.WaitUntilReadyAsync(10)
end)
coroutine.resume(abandoned)
coroutine.close(abandoned)
local closedEarly = coroutine.create(function()
	Client.WaitUntilReadyAsync(1)
end)
coroutine.resume(closedEarly)
coroutine.close(closedEarly)
Memory.Step(1)
local second = Memory.Spawn(Client.WaitUntilReadyAsync, 10)

-- The handshake.
Server.Start()
expect(Server.IsReady(player), false, "IsReady before the handshake")
local started = Memory.Spawn(Client.StartAsync)
expect(started.n, 0, "StartAsync yields until the server answers")
expect(patient.n, 0, "a wait during startup")
Memory.Settle()
expect(started[1], true, "StartAsync")
expect(patient[1], true, "the wait that was still open")
expect(second[1], true, "the wait behind a closed one")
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

-- A token is back after exactly its period, and not before.
local days: { number } = {}
Server.Shop.Daily.On(function(_who: Player, day: number)
	table.insert(days, day)
end)
Client.Shop.Daily.Fire(0)
Memory.Settle()
for day = 1, 5 do
	Memory.Step(48.99)
	Client.Shop.Daily.Fire(100)
	Memory.Settle()
	Memory.Step(0.01)
	Client.Shop.Daily.Fire(day)
	Memory.Settle()
end
expect(table.concat(days, " "), "0 1 2 3 4 5", "the days that were let through")

-- A list with a metatable is refused before anything of it runs.
local probed = 0
local function probe(): any
	probed += 1
	return nil
end
for _, list in { { player }, { [player] = true }, {} } :: { any } do
	setmetatable(list, { __index = probe, __iter = probe, __len = probe })
	expect(pcall(Server.Shop.Stocked.FireList :: any, list, {}), false, "such a list")
end
expect(probed, 0, "calls to its metatable")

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

-- A client with a high frame rate stays inside the server's packet budget: each event is
-- under its rate and all of them are under the message budget, but they share few frames.
do
	local FRAMES_PER_SECOND = 240
	local SENDS_PER_SECOND = 50
	local sent, received = 0, 0
	local removers: { () -> () } = {}
	local events = { "Aimed", "Walked", "Looked" }
	for _, name in events do
		local last = -1
		local remove = (Server.Shop :: any)[name].On(function(_who: Player, at: number)
			received += 1
			expect(at > last, true, `the order of {name}`)
			last = at
		end)
		table.insert(removers, remove)
	end
	local due = { 0, 1 / 180, 2 / 180 }
	for frame = 1, 20 * FRAMES_PER_SECOND do
		for index, name in events do
			if frame / FRAMES_PER_SECOND >= due[index] then
				due[index] += 1 / SENDS_PER_SECOND
				sent += 1
				expect((Client.Shop :: any)[name].Fire(frame), true, `a Fire of {name}`)
			end
		end
		Memory.Step(1 / FRAMES_PER_SECOND)
	end
	Memory.Step(1)
	Memory.Settle()
	expect(received, sent, "messages the server got at 240 frames a second")
	for _, remove in removers do
		remove()
	end
end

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

-- A message named like the reply.
local announced = 0
Client.Shop.FindReply.On(function(id: number)
	announced = id
end)
expect(Server.Shop.FindReply.Fire(player, 77), true, "Fire FindReply")
Memory.Settle()
expect(announced, 77, "the event named like a reply")

-- A tuple has to be a plain table, whatever its fields allow.
local grades: any = { highest = "Rare" }
local stopGrading = Server.Shop.Grades.Handle(function()
	return grades
end)
local graded = Memory.Spawn(Client.Shop.Grades.CallAsync)
Memory.Settle()
expect(graded[1].Value.highest, "Rare", "a field of the tuple")
expect(graded[1].Value.lowest, nil, "one left out")
grades = setmetatable({}, { __index = probe })
local refused = Memory.Spawn(Client.Shop.Grades.CallAsync)
Memory.Settle()
expect(refused[1].Error, "HandlerError", "a tuple with a metatable")
expect(probed, 0, "reads through it")
stopGrading()

-- An error after a call returns is the test's, and reaches it from the frame. The calls
-- beside it finish, and each once.
local returned = 0
local function callAndFail()
	Client.Shop.Find.CallAsync(8)
	returned += 1
	error("after the call")
end
local failing = Memory.Spawn(callAndFail)
local beside = Memory.Spawn(Client.Shop.Find.CallAsync, 7)
local settled, problem = pcall(Memory.Settle :: any)
expect(settled, false, "Settle with an error in a caller")
expect(string.find(tostring(problem), "after the call", 1, true) ~= nil, true, "its message")
expect(failing.n, 0, "what the failed function returned")
expect(returned, 1, "times its call returned")
expect(beside[1].Ok, true, "the call beside it")
Memory.Settle()
expect(returned, 1, "times its call returned, a frame later")

-- Slots held by closed threads come back by the test's clock.
local listening: { thread } = {}
local stopListening = Server.Shop.Buy.On(function()
	table.insert(listening, coroutine.running())
	coroutine.yield()
end)
local function buy(count: number)
	for _ = 1, count do
		Memory.Step(2)
		Client.Shop.Buy.Fire(1, 1)
		Memory.Settle()
	end
end
buy(65)
expect(#listening, 64, "listeners waiting at once")
for _, thread in listening do
	coroutine.close(thread)
end
buy(1)
expect(#listening, 65, "listeners started, once the waiting ones were closed")
coroutine.close(listening[65])
stopListening()

hold = true
local late = Memory.Spawn(Client.Shop.Find.CallAsync, 7)
Memory.Settle()
expect(late.n, 0, "a call the handler has not answered")
Memory.Step(1.5)
expect(late.n, 0, "the call before its timeout")
Memory.Step(1)
expect(late[1].Error, "Timeout", "the call after two seconds")

-- Calls still waiting when the client closes end in the order they were made.
local ended: { number } = {}
for index = 1, 40 do
	-- The others are answered, so the numbers of the ones that wait are far apart.
	hold = index % 5 == 0
	Memory.Spawn(function()
		local result = Client.Shop.Find.CallAsync(index)
		if not result.Ok then
			expect(result.Error, "Closed", "a call when the client closes")
			table.insert(ended, index)
		end
	end)
	Memory.Settle()
end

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
expect(table.concat(ended, " "), "5 10 15 20 25 30 35 40", "the calls that ended, in order")
stopHandling()
expect(Memory.Spawn(Client.WaitUntilReadyAsync, 1)[2], "Closed", "a wait once closed")

print("headless: the generated server and client passed")
