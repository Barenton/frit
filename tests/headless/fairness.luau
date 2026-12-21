--!strict
-- Random messages, joins, departures and flushes, on a server whose allowances for a frame are
-- a few messages, so that they run out in most frames. Checks after each frame that neither
-- allowance is exceeded, that what is left of the shared one is little when somebody is left
-- out, and that before a player who was left out gets a turn, nobody else gets a second whole
-- one, and those who joined after get none. In the end every message has arrived, in order. `tests/headless.sh` sets the allowances.
-- Takes seeds. Each starts anew, and a failure names its own: `lune run fairness.luau 3`
-- repeats it.

local process = require("@lune/process")

local Memory = require("./net/Memory")
local Protocol = require("./net/shared/Protocol")
local Server = require("./net/server")

-- As set by `tests/headless.sh`: four stocks for a player, and as many for four players.
local RECIPIENT_BYTES = 212
local TOTAL_BYTES = 848

-- docs/spec/wire.md: a frame's header, the control messages and the hello's payload.
local FRAME_HEADER = 4
local FIRST_MESSAGE_ID = 16
local HELLO = 0
local READY = 3
local HELLO_PAYLOAD = 17

local STOCK_ENTRIES = 8
local STOCK_BYTES = FRAME_HEADER + 1 + STOCK_ENTRIES * 6
local REPLY_BYTES = FRAME_HEADER + 2

local FRAME_SECONDS = 1 / 60
local FRAMES = 1500
local LEAST_PLAYERS = 14
local MOST_PLAYERS = 26

type Queued = { Id: number, Size: number, Number: number }

type Recipient = {
	Joined: Memory.Joined,
	Player: Player,
	Left: boolean,
	ReadyFrame: number,
	-- The messages queued for the player that have not arrived, in order.
	Queue: { Queued },
	QueueBytes: number,
	-- How many were queued in all. Each message has its number in it.
	Count: number,
	-- The bytes that the frame sent, and what was queued when it began.
	FrameBytes: number,
	Demand: number,
	-- While the player waits after being left out, in which frame that was, and who has had a
	-- whole turn since.
	LeftOutFrame: number?,
	TurnsSince: { [Recipient]: boolean },
}

local ids: { [string]: number } = {}
for id, message in Protocol.Messages do
	ids[message.Name] = id
end

local STOCKED = ids["Shop.Stocked"]
local REPLIED = ids["Shop.FindReply"]

local seed = 0
local frameNumber = 0
local function check(condition: boolean, message: string)
	if not condition then
		error(`seed {seed}, frame {frameNumber}: {message}`, 2)
	end
end

local function chance(probability: number): boolean
	return math.random() < probability
end

local present: { Recipient } = {}
-- Those the current frame sent something, in the order of their first packet.
local served: { Recipient } = {}

local function receive(recipient: Recipient, packet: buffer)
	local name = recipient.Player.Name
	if recipient.FrameBytes == 0 then
		table.insert(served, recipient)
	end
	recipient.FrameBytes += buffer.len(packet)
	local offset = 0
	while offset < buffer.len(packet) do
		local id = buffer.readu16(packet, offset)
		local size = FRAME_HEADER + buffer.readu16(packet, offset + 2)
		local number = if id == REPLIED then buffer.readu16(packet, offset + FRAME_HEADER) else 0
		if id == STOCKED then
			for entry = 0, STOCK_ENTRIES - 1 do
				local at = offset + FRAME_HEADER + 1 + entry * 6
				if buffer.readu16(packet, at) == 0 then
					number = buffer.readu32(packet, at + 2)
				end
			end
		end
		local expected = table.remove(recipient.Queue, 1)
		check(expected ~= nil, `{name} got a message that was not queued`)
		check(
			id == expected.Id and size == expected.Size and number == expected.Number,
			`{name} got message {id} number {number} of {size} bytes, not `
				.. `{expected.Id} number {expected.Number} of {expected.Size}`
		)
		recipient.QueueBytes -= size
		offset += size
	end
end

local function join(): Recipient
	local recipient: Recipient
	local joined = Memory.AddPlayer(function(packet: buffer)
		if buffer.readu16(packet, 0) >= FIRST_MESSAGE_ID then
			receive(recipient, packet)
		end
	end)
	recipient = {
		Joined = joined,
		Player = joined.Player,
		Left = false,
		-- Its handshake arrives in the next frame.
		ReadyFrame = frameNumber + 1,
		Queue = {},
		QueueBytes = 0,
		Count = 0,
		FrameBytes = 0,
		Demand = 0,
		TurnsSince = {},
	}
	local hello = buffer.create(FRAME_HEADER + HELLO_PAYLOAD)
	buffer.writeu16(hello, 0, HELLO)
	buffer.writeu16(hello, 2, HELLO_PAYLOAD)
	buffer.writeu8(hello, FRAME_HEADER, Protocol.WireVersion)
	buffer.writestring(hello, FRAME_HEADER + 1, Protocol.Fingerprint, 16)
	joined.Send(hello)
	local ready = buffer.create(FRAME_HEADER)
	buffer.writeu16(ready, 0, READY)
	joined.Send(ready)
	return recipient
end

local function leave(recipient: Recipient)
	recipient.Left = true
	recipient.Joined.Leave()
	table.remove(present, table.find(present, recipient))
end

local function note(recipient: Recipient, id: number, size: number, ok: boolean, reason: string?)
	check(ok, `a Fire to {recipient.Player.Name}: {reason}`)
	table.insert(recipient.Queue, { Id = id, Size = size, Number = recipient.Count })
	recipient.QueueBytes += size
end

local function queueStock(recipient: Recipient)
	recipient.Count += 1
	local stock = { [0] = recipient.Count }
	for key = 1, STOCK_ENTRIES - 1 do
		stock[key] = 0
	end
	note(recipient, STOCKED, STOCK_BYTES, Server.Shop.Stocked.Fire(recipient.Player, stock))
end

local function queueReply(recipient: Recipient)
	recipient.Count += 1
	local ok, reason = Server.Shop.FindReply.Fire(recipient.Player, recipient.Count)
	note(recipient, REPLIED, REPLY_BYTES, ok, reason)
end

local function queueSome()
	-- Too much for the server to keep up with, and then little enough to catch up.
	local load = if frameNumber % 100 < 60 then 1 else 0.1
	for _, recipient in present do
		if recipient.QueueBytes > 2 * RECIPIENT_BYTES or not Server.IsReady(recipient.Player) then
			continue
		end
		if chance(0.15 * load) then
			-- A whole allowance, to the byte.
			for _ = 1, RECIPIENT_BYTES / STOCK_BYTES do
				queueStock(recipient)
			end
		elseif chance(0.6 * load) then
			-- Small ones among them can use what a stock leaves of the allowances.
			for _ = 1, math.random(4) do
				if chance(0.5) then
					queueStock(recipient)
				else
					queueReply(recipient)
				end
			end
		end
	end
end

-- What the frames of all seeds came to, to know that they had what they are for.
local seen = {
	LeftOut = 0,
	NobodyLeftOut = 0,
	BothUsedUp = 0,
	WentRound = 0,
	Departures = 0,
	DeparturesInTurn = 0,
	FlushesThatSentMore = 0,
}

-- Whether a message is queued that the player's own allowance would still have let through.
local function isLeftOut(recipient: Recipient): boolean
	local message = recipient.Queue[1]
	return recipient.Demand > recipient.FrameBytes
		and message ~= nil
		and message.Size <= RECIPIENT_BYTES - recipient.FrameBytes
end

-- Whose turn the shared allowance cut short in the last frame, which goes on with it.
local cutShort: Recipient? = nil

-- `isWhole` says that nobody left after a flush had sent them something, which is then not
-- known.
local function checkFrame(number: number, isWhole: boolean)
	local total = 0
	for _, recipient in served do
		total += recipient.FrameBytes
		check(
			recipient.FrameBytes <= RECIPIENT_BYTES,
			`{recipient.Player.Name} got {recipient.FrameBytes} bytes`
		)
	end
	check(total <= TOTAL_BYTES, `the frame sent {total} bytes`)

	if cutShort then
		local first = served[1]
		check(
			first == cutShort,
			`{cutShort.Player.Name}, cut short, does not go on before {first and first.Player.Name}`
		)
		cutShort = nil
	end

	local anyLeftOut = false
	for _, recipient in present do
		local since = recipient.LeftOutFrame
		if recipient.FrameBytes > 0 then
			recipient.LeftOutFrame = nil
			table.clear(recipient.TurnsSince)
			if isLeftOut(recipient) then
				check(cutShort == nil, "two players were cut short")
				cutShort = recipient
			end
		elseif since then
			local turns = recipient.TurnsSince
			for _, other in served do
				local names =
					`{other.Player.Name} and not {recipient.Player.Name}, left out in {since}`
				check(other.ReadyFrame < since, `served {names}, who was there before`)
				-- One that the shared allowance cut short goes on in the next frame.
				if not other.Left and not isLeftOut(other) then
					check(not turns[other], `served {names}, for the second time`)
					turns[other] = true
				end
			end
		elseif isLeftOut(recipient) then
			recipient.LeftOutFrame = number
		end
		anyLeftOut = anyLeftOut or isLeftOut(recipient)
	end
	if anyLeftOut then
		seen.LeftOut += 1
		local unused = TOTAL_BYTES - total
		check(
			not isWhole or unused < STOCK_BYTES,
			`somebody was left out with {unused} bytes unused`
		)
		local last = served[#served]
		if total == TOTAL_BYTES and last.FrameBytes == RECIPIENT_BYTES then
			seen.BothUsedUp += 1
		end
	else
		seen.NobodyLeftOut += 1
	end
	local previous = 0
	for _, recipient in served do
		local position = table.find(present, recipient)
		if position then
			if position < previous then
				seen.WentRound += 1
				break
			end
			previous = position
		end
	end
end

-- Who is next after the last one served, among those with something queued.
local function nextInTurn(): Recipient?
	local last = served[#served]
	local from = last and table.find(present, last)
	if not from then
		return nil
	end
	for step = 0, #present - 1 do
		local recipient = present[(from + step - 1) % #present + 1]
		if isLeftOut(recipient) then
			return recipient
		end
	end
	return nil
end

-- Players leave and the game flushes again. What that sends arrives in the next frame, before
-- what the next frame sends. Returns whether all of it will arrive.
local function flushAgain(): boolean
	local isWhole = true
	local hasFlushed = false
	for _ = 1, math.random(0, 3) do
		if chance(0.6) and #present > LEAST_PLAYERS then
			local inTurn = nextInTurn()
			local leaver = if inTurn and chance(0.7) then inTurn else present[math.random(#present)]
			seen.Departures += 1
			if leaver == inTurn then
				seen.DeparturesInTurn += 1
			end
			leave(leaver)
			isWhole = isWhole and not hasFlushed
		end
		Server.Flush()
		hasFlushed = true
	end
	return isWhole
end

local tick = buffer.create(FRAME_HEADER + 2)
buffer.writeu16(tick, 0, ids["Wide.Tick"])
buffer.writeu16(tick, 2, 2)
local wasWhole = true
local sentAtFirst = 0

local function sent(): number
	local bytes = 0
	for _, recipient in served do
		bytes += recipient.FrameBytes
	end
	return bytes
end

local function endFrame()
	if sent() > sentAtFirst then
		seen.FlushesThatSentMore += 1
	end
	checkFrame(frameNumber - 1, wasWhole)
	table.clear(served)
	for _, recipient in present do
		recipient.FrameBytes = 0
		recipient.Demand = recipient.QueueBytes
	end
end

-- A listener's error is reported and goes no further, so what the last frame's check came to is
-- kept for `frame` to look at.
local checked, problem = false, nil :: string?
Server.Start()
Server.Wide.Tick.On(function()
	local ok, thrown = pcall(endFrame)
	checked = true
	problem = if ok then nil else tostring(thrown)
end)

-- The marker is a player that is sent nothing. Its message arrives after what was sent before
-- the frame and before what the frame sends.
local function frame(marker: Recipient)
	frameNumber += 1
	marker.Joined.Send(tick)
	checked = false
	Memory.Step(FRAME_SECONDS)
	if problem then
		error(problem, 0)
	end
	check(checked, "the last frame was not checked")
	sentAtFirst = sent()
end

local function run(): number
	frameNumber = 0
	sentAtFirst = 0
	wasWhole = true
	local marker = join()
	Memory.Step(FRAME_SECONDS)
	for _ = 1, LEAST_PLAYERS do
		table.insert(present, join())
	end
	for _ = 1, FRAMES do
		queueSome()
		if #present < MOST_PLAYERS and chance(0.5) then
			table.insert(present, join())
		end
		frame(marker)
		wasWhole = flushAgain()
	end
	repeat
		local queued = 0
		frame(marker)
		wasWhole = true
		for _, recipient in present do
			queued += recipient.QueueBytes
		end
	until queued == 0 or frameNumber > 2 * FRAMES
	for _, recipient in present do
		local count = #recipient.Queue
		check(count == 0, `{count} messages for {recipient.Player.Name} never arrived`)
	end
	-- Checks the last frame, and leaves the server as it was for the next seed.
	frame(marker)
	for _, recipient in table.clone(present) do
		leave(recipient)
	end
	marker.Joined.Leave()
	table.clear(served)
	cutShort = nil
	return frameNumber
end

local frames = 0
for _, argument in process.args do
	local given = tonumber(argument)
	assert(given, `{argument} is not a seed`)
	seed = given
	math.randomseed(seed)
	frames += run()
end
for name, count in seen do
	assert(count >= #process.args, `{name} is {count} in all, too few to say anything`)
end
print(
	`pass: seeds {table.concat(process.args, ", ")} were fair in {frames} frames, {seen.LeftOut} with players left out`
)
