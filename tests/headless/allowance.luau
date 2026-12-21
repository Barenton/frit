--!strict
-- Forty players with no client, more than one frame's shared byte allowance can serve, and
-- players leaving between frames: before the recipient the next frame starts with, that one
-- itself, after it, several at once, and every one from it to the end, which wraps the next
-- frame round to the first. Then the server's total queue limit, which shows that a player who
-- left gave back what was queued for them. Between the two, players whose messages use up
-- both allowances to the byte. `tests/headless.sh` runs it.

local Memory = require("./net/Memory")
local Protocol = require("./net/shared/Protocol")
local Server = require("./net/server")

-- docs/spec/runtime.md, "Limits".
local RECIPIENT_BYTES = 131072
local TOTAL_BYTES = 4194304
local RECIPIENT_MESSAGES = 8192
local TOTAL_MESSAGES = 262144

-- docs/spec/wire.md: a frame's header, the control messages and the hello's payload.
local FRAME_HEADER = 4
local FIRST_MESSAGE_ID = 16
local HELLO = 0
local READY = 3
local HELLO_PAYLOAD = 17

local FRAME_SECONDS = 1 / 60
local PLAYERS = 40
-- Messages kept queued for each player, more than a frame's allowance serves.
local QUEUED = 5000
-- A stock of eight entries, the most it holds, is the same size whatever its numbers.
local STOCK_ENTRIES = 8
local MESSAGE_BYTES = FRAME_HEADER + 1 + STOCK_ENTRIES * 6

type Recipient = {
	Joined: Memory.Joined,
	Player: Player,
	-- The number of the last message queued for the player, and those that have arrived.
	Sent: number,
	Received: { number },
	-- What arrived in the current frame.
	FrameBytes: number,
	Left: boolean,
}

local stockedId: number? = nil
for id, message in Protocol.Messages do
	if message.Name == "Shop.Stocked" then
		stockedId = id
	end
end
assert(stockedId, "the schema has Shop.Stocked")

local recipients: { Recipient } = {}
-- The recipients that something arrived for in the current frame, in the order it arrived.
local served: { Recipient } = {}

local function check(condition: boolean, message: string)
	if not condition then
		error(message, 2)
	end
end

local function nameOf(recipient: Recipient?): string
	return if recipient then recipient.Player.Name else "nobody"
end

-- Each stock holds the number of its message under key 0, and the rest are padding.
local function readNumbers(recipient: Recipient, packet: buffer)
	local size = buffer.len(packet)
	local offset = 0
	while offset < size do
		local id = buffer.readu16(packet, offset)
		local length = buffer.readu16(packet, offset + 2)
		local payload = offset + FRAME_HEADER
		if id == stockedId then
			local count = buffer.readu8(packet, payload)
			for entry = 0, count - 1 do
				local at = payload + 1 + entry * 6
				if buffer.readu16(packet, at) == 0 then
					table.insert(recipient.Received, buffer.readu32(packet, at + 2))
				end
			end
		end
		offset = payload + length
	end
end

local function join(): Recipient
	local recipient: Recipient
	local joined = Memory.AddPlayer(function(packet: buffer, reliable: boolean)
		check(not recipient.Left, `{nameOf(recipient)} was sent a packet after leaving`)
		if not reliable or buffer.readu16(packet, 0) < FIRST_MESSAGE_ID then
			return
		end
		if recipient.FrameBytes == 0 then
			table.insert(served, recipient)
		end
		recipient.FrameBytes += buffer.len(packet)
		readNumbers(recipient, packet)
	end)
	recipient = {
		Joined = joined,
		Player = joined.Player,
		Sent = 0,
		Received = {},
		FrameBytes = 0,
		Left = false,
	}
	table.insert(recipients, recipient)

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

local function present(): { Recipient }
	local found: { Recipient } = {}
	for _, recipient in recipients do
		if not recipient.Left then
			table.insert(found, recipient)
		end
	end
	return found
end

local function pending(recipient: Recipient): number
	return recipient.Sent - #recipient.Received
end

local function leave(recipient: Recipient)
	recipient.Joined.Leave()
	recipient.Left = true
	local ok, reason = Server.Shop.Stocked.Fire(recipient.Player, {})
	check(not ok and reason == "Disconnected", `a Fire to {nameOf(recipient)} after leaving`)
	check(not Server.IsReady(recipient.Player), `{nameOf(recipient)} is ready after leaving`)
end

local function queue(recipient: Recipient)
	recipient.Sent += 1
	local stock = { [0] = recipient.Sent }
	for key = 1, STOCK_ENTRIES - 1 do
		stock[key] = 0
	end
	local ok, reason = Server.Shop.Stocked.Fire(recipient.Player, stock)
	check(ok, `a Fire to {nameOf(recipient)}: {reason}`)
end

local function topUp()
	for _, recipient in present() do
		while pending(recipient) < QUEUED do
			queue(recipient)
		end
	end
end

-- The first recipient after `from` in line that has something queued, wrapping round: now, or
-- by the counts in `queued` when it is given.
local function nextWaiting(
	line: { Recipient },
	from: number,
	queued: { [Recipient]: number }?
): Recipient?
	for step = 1, #line do
		local recipient = line[(from + step - 1) % #line + 1]
		if (if queued then queued[recipient] else pending(recipient)) > 0 then
			return recipient
		end
	end
	return nil
end

-- Runs one frame and checks it against the rule: recipients are served in line from
-- `expectedFirst`, or from the front of the line when nobody was left out, each given its whole
-- allowance until the shared one runs out. Returns the recipient that was left out, which the
-- next frame has to start with.
local function frame(expectedFirst: Recipient?): Recipient?
	local line = present()
	local waiting: { [Recipient]: number } = {}
	for _, recipient in line do
		waiting[recipient] = pending(recipient)
		recipient.FrameBytes = 0
	end
	local first = expectedFirst or nextWaiting(line, 0)
	table.clear(served)
	Memory.Step(FRAME_SECONDS)

	check(served[1] == first, `the frame started with {nameOf(served[1])}, not {nameOf(first)}`)
	local total = 0
	for index, recipient in served do
		check(waiting[recipient] ~= nil, `{nameOf(recipient)} was served without being in line`)
		total += recipient.FrameBytes
		check(
			recipient.FrameBytes <= RECIPIENT_BYTES,
			`{nameOf(recipient)} got more than its allowance`
		)
		local after = served[index + 1]
		if after then
			-- Everyone but the last of the frame got all its allowance or all its queue.
			check(
				pending(recipient) == 0 or RECIPIENT_BYTES - recipient.FrameBytes < MESSAGE_BYTES,
				`{nameOf(recipient)} was cut short before the shared allowance ran out`
			)
			local position = table.find(line, recipient) :: number
			check(
				after == nextWaiting(line, position, waiting),
				`{nameOf(after)} was served after {nameOf(recipient)}, out of line`
			)
		end
	end
	check(total <= TOTAL_BYTES, "a frame sent more than the shared allowance")

	for _, recipient in line do
		local received = recipient.Received
		for index = 1, #received do
			check(
				received[index] == index,
				`{nameOf(recipient)} got message {received[index]} as {index}`
			)
		end
	end

	local last = served[#served]
	if not last then
		return nil
	end
	local leftOut = if pending(last) > 0
			and RECIPIENT_BYTES - last.FrameBytes >= MESSAGE_BYTES
		then last
		else nextWaiting(line, table.find(line, last) :: number)
	-- Whoever comes next in line was served in full already, so nobody was left out.
	if leftOut and leftOut.FrameBytes > 0 and leftOut ~= last then
		leftOut = nil
	end
	if leftOut then
		check(
			TOTAL_BYTES - total < MESSAGE_BYTES,
			`{nameOf(leftOut)} was left out with {TOTAL_BYTES - total} bytes of the frame unused`
		)
	end
	return leftOut
end

-- The recipient `offset` places after `of` in line.
local function beside(of: Recipient, offset: number): Recipient
	local line = present()
	local found = line[(table.find(line, of) :: number) + offset]
	assert(found, `there is no recipient {offset} from {nameOf(of)}`)
	return found
end

Server.Start()
for _ = 1, PLAYERS do
	join()
end
Memory.Step(FRAME_SECONDS)
for _, recipient in recipients do
	check(Server.IsReady(recipient.Player), `{nameOf(recipient)} is not ready`)
end

-- Each case leaves before a frame and says who that frame has to start with.
local cases: { { name: string, leave: (first: Recipient) -> Recipient } } = {
	{
		name = "one before the first",
		leave = function(first)
			leave(beside(first, -2))
			return first
		end,
	},
	{
		name = "the first",
		leave = function(first)
			local after = beside(first, 1)
			leave(first)
			return after
		end,
	},
	{
		name = "one after the first",
		leave = function(first)
			leave(beside(first, 2))
			return first
		end,
	},
	{
		name = "several around the first",
		leave = function(first)
			local before, after, later, next =
				beside(first, -1), beside(first, 1), beside(first, 3), beside(first, 2)
			leave(before)
			leave(after)
			leave(later)
			leave(first)
			return next
		end,
	},
	{
		name = "the first and everyone after it",
		leave = function(first)
			local line = present()
			for index = #line, table.find(line, first) :: number, -1 do
				leave(line[index])
			end
			return present()[1]
		end,
	},
}

topUp()
local first = frame(nil)
for _, case in cases do
	-- The first of the frame has to have recipients on both sides of it for the case to mean
	-- anything, so frames run until it has.
	local line = present()
	local tries = 0
	while true do
		local position = table.find(line, first :: Recipient)
		if position and position > 2 and position < #line - 3 then
			break
		end
		tries += 1
		check(tries < 20, `no frame started where {case.name} could leave`)
		topUp()
		first = frame(first)
	end
	local expected = case.leave(first :: Recipient)
	topUp()
	first = frame(expected)
	print(`pass: {case.name} leaving, and the next frame starts with {nameOf(expected)}`)
end

-- Everyone left is served the rest, in order and once.
local function drained(): boolean
	for _, recipient in present() do
		if pending(recipient) > 0 then
			return false
		end
	end
	return true
end
for _ = 1, 20 do
	first = frame(first)
	if drained() then
		break
	end
end
for _, recipient in present() do
	check(pending(recipient) == 0, `{nameOf(recipient)} is still waiting for {pending(recipient)}`)
end
print(`pass: {#present()} players received all they were sent, in order`)

-- Messages that come to a recipient's allowance to the byte, so that the thirty-two a frame
-- serves use up the shared allowance with the last one's own. That one was served in full, and
-- the frame after starts with the next.
local REPLY_BYTES = FRAME_HEADER + 2
local STOCKS = 2470
local REPLIES = 27
local SERVED = TOTAL_BYTES / RECIPIENT_BYTES
check(STOCKS * MESSAGE_BYTES + REPLIES * REPLY_BYTES == RECIPIENT_BYTES, "the messages fill it")

local function reply(recipient: Recipient, count: number)
	for _ = 1, count do
		local ok, reason = Server.Shop.FindReply.Fire(recipient.Player, 1)
		check(ok, `a Fire to {nameOf(recipient)}: {reason}`)
	end
end

-- Queues what fills `rounds` frames' allowance for the recipient.
local function queueExactly(recipient: Recipient, rounds: number)
	for _ = 1, rounds do
		reply(recipient, REPLIES)
		for _ = 1, STOCKS do
			queue(recipient)
		end
	end
end

local function replaceEveryone(count: number): { Recipient }
	for _, recipient in present() do
		leave(recipient)
	end
	local joined: { Recipient } = {}
	for _ = 1, count do
		table.insert(joined, join())
	end
	Memory.Step(FRAME_SECONDS)
	return joined
end

-- Runs a frame that uses up both allowances at once and queues again what it sent. Returns the
-- last recipient it served and the one the next frame has to start with.
local function exactFrame(expectedFirst: Recipient?): (Recipient, Recipient)
	local leftOut = frame(expectedFirst)
	check(#served == SERVED, `{#served} players were served in full, not {SERVED}`)
	for _, recipient in served do
		check(recipient.FrameBytes == RECIPIENT_BYTES, `{nameOf(recipient)} was cut short`)
	end
	local last = served[SERVED]
	local line = present()
	local after = line[(table.find(line, last) :: number) % #line + 1]
	check(leftOut == after, `{nameOf(leftOut)} is next after {nameOf(last)}`)
	for _, recipient in table.clone(served) do
		queueExactly(recipient, 1)
	end
	return last, after
end

local line = replaceEveryone(PLAYERS)
for _, recipient in line do
	queueExactly(recipient, 2)
end
-- Forty players in frames of thirty-two come round to the first one after five.
local turns: { [Recipient]: number } = {}
local last: Recipient, after: Recipient? = nil :: any, nil
for _ = 1, 5 do
	last, after = exactFrame(after)
	-- Nothing is left in this frame for another flush to send, and the turn stays where it is.
	Server.Flush()
	for _, recipient in served do
		turns[recipient] = (turns[recipient] or 0) + 1
	end
end
check(after == line[1], `after five frames {nameOf(after)} is next, not {nameOf(line[1])}`)
for _, recipient in line do
	check(turns[recipient] == 4, `{nameOf(recipient)} had {turns[recipient]} turns of 4`)
end
print("pass: both allowances used up at once in every frame, and everyone gets as many turns")

-- Each leaves after such a frame, and says who the next one has to start with.
local exactCases: { { name: string, leave: (last: Recipient, after: Recipient) -> Recipient } } = {
	{
		name = "the last one served",
		leave = function(lastServed, next)
			leave(lastServed)
			return next
		end,
	},
	{
		name = "the first one left out",
		leave = function(_lastServed, next)
			local following = beside(next, 1)
			leave(next)
			return following
		end,
	},
	{
		name = "both of them",
		leave = function(lastServed, next)
			local following = beside(next, 1)
			leave(lastServed)
			leave(next)
			return following
		end,
	},
}
for _, case in exactCases do
	last, after = exactFrame(after)
	while table.find(present(), last) :: number > #present() - 2 do
		last, after = exactFrame(after)
	end
	after = case.leave(last, after :: Recipient)
	exactFrame(after)
	-- Ran to check who it starts with, so the next case goes on from where it ended.
	after = nextWaiting(present(), table.find(present(), served[SERVED]) :: number)
	print(`pass: {case.name} leaving after both allowances were used up at once`)
end

-- The last in line is left out, and between that frame's flush and the next frame it leaves and
-- two others get ready. The turn goes round to the first in line, not to who took the place. If
-- the game flushes again in the frame, that leaves out the first who joined, and everyone before
-- it has been served in the frame, so the turn is its own.
local tickId: number? = nil
for id, message in Protocol.Messages do
	if message.Name == "Wide.Tick" then
		tickId = id
	end
end
local tick = buffer.create(FRAME_HEADER + 2)
buffer.writeu16(tick, 0, tickId :: number)
buffer.writeu16(tick, 2, 2)
for _, flushAgain in { false, true } do
	line = replaceEveryone(SERVED + 1)
	for _, recipient in line do
		queueExactly(recipient, 1)
		queue(recipient)
	end
	local leaving = line[SERVED + 1]
	local disconnect = Server.Wide.Tick.On(function()
		leave(leaving)
	end)
	line[1].Joined.Send(tick)
	local newcomers = { join(), join() }
	check(frame(line[1]) == leaving, `{nameOf(leaving)} was not left out`)
	disconnect()
	check(leaving.Left, `{nameOf(leaving)} did not leave`)
	for _, recipient in newcomers do
		check(Server.IsReady(recipient.Player), `{nameOf(recipient)} is not ready`)
		queueExactly(recipient, 1)
	end
	if flushAgain then
		Server.Flush()
	end
	for index = 1, SERVED do
		queueExactly(line[index], 1)
	end
	frame(if flushAgain then newcomers[1] else line[1])
end
print("pass: players who join do not take the turn that went round to the first")

-- In every frame everyone it serves but one leaves, and as many join as it can serve. They wait
-- behind that one, so it has its next turn when those who were there have had theirs.
line = replaceEveryone(SERVED + 1)
for _, recipient in line do
	queueExactly(recipient, 1)
end
local waiting = line[1]
queue(waiting)
for _ = 1, 3 do
	-- Their handshakes arrive after the frame's flush, so they are in line for the next one.
	local joining: { Recipient } = {}
	for index = 1, SERVED do
		joining[index] = join()
	end
	for _, recipient in recipients do
		recipient.FrameBytes = 0
	end
	table.clear(served)
	Memory.Step(FRAME_SECONDS)
	check(#served >= SERVED, `{#served} players were served, not {SERVED}`)
	for _, recipient in table.clone(served) do
		if recipient ~= waiting then
			leave(recipient)
		end
	end
	for _, recipient in joining do
		queueExactly(recipient, 1)
	end
end
check(pending(waiting) == 0, `{nameOf(waiting)} waits behind those who join`)
print("pass: players who join wait behind those who were there")

-- The turn is no other order. FireAll goes by who got ready first, which shows when the server's
-- queues have room for two more messages. The last one served has room of its own for one, the
-- one left out gets the other, and who joined after gets none.
line = replaceEveryone(SERVED + 1)
for index = 1, SERVED do
	queueExactly(line[index], 1)
end
local early = line[SERVED + 1]
reply(early, 1)
local late = join()
Memory.Step(FRAME_SECONDS)
check(Server.IsReady(late.Player), `{nameOf(late)} is not ready`)
for index = 1, SERVED do
	reply(line[index], if index == SERVED then RECIPIENT_MESSAGES - 3 else RECIPIENT_MESSAGES)
end
local _, _, refused = Server.Shop.FindReply.FireAll(1)
check(refused ~= nil and refused[early.Player] == nil, `FireAll skipped {nameOf(early)}`)
check(refused[late.Player] == "QueueFull", `FireAll had room for {nameOf(late)}`)
print("pass: FireAll goes by who got ready first")

-- What the shared allowance has left is little for the next in line, which leaves. A second flush
-- in the frame sends it to the one after. That settles the turn again: the next frame starts with
-- the last in line, which the rest was too little for, and not with those just before it.
line = replaceEveryone(2 * SERVED + 2)
for index = 1, SERVED do
	reply(line[index], if index == SERVED then REPLIES - 1 else REPLIES)
	for _ = 1, STOCKS do
		queue(line[index])
	end
end
local blocked, following, final = line[SERVED + 1], line[SERVED + 2], line[2 * SERVED + 2]
queue(blocked)
reply(following, 1)
queue(final)
Memory.Step(FRAME_SECONDS)
check(pending(blocked) == 1, `{nameOf(blocked)} was not left out`)
leave(blocked)
Server.Flush()
for index = SERVED + 2, 2 * SERVED + 1 do
	queueExactly(line[index], 1)
end
Memory.Step(FRAME_SECONDS)
check(pending(following) == 0, `the second flush sent {nameOf(following)} nothing`)
check(pending(final) == 0, `{nameOf(final)} was left out twice`)
print("pass: a second flush uses what is left when the one it was too little for leaves")

-- A small queue first leaves the last one served less of the shared allowance than its own, but
-- its next message is more than either.
line = replaceEveryone(SERVED + 2)
reply(line[1], 1)
for index = 2, #line do
	reply(line[index], if index == SERVED + 1 then REPLIES - 1 else REPLIES)
	for _ = 1, STOCKS + 1 do
		queue(line[index])
	end
end
first = frame(line[1])
check(first == line[SERVED + 2], `{nameOf(first)} was left out, not {nameOf(line[SERVED + 2])}`)
frame(first)
print("pass: a player whose next message is over both allowances was not left out")

-- The server's queues together hold at most TOTAL_MESSAGES. Thirty-two players fill them to
-- that exactly, which holds only if every player who left gave back what was queued for them.
for _, recipient in present() do
	leave(recipient)
end
local filling: { Recipient } = {}
for _ = 1, TOTAL_MESSAGES / RECIPIENT_MESSAGES + 1 do
	table.insert(filling, join())
end
Memory.Step(FRAME_SECONDS)
local function fill(recipient: Recipient, count: number)
	for _ = 1, count do
		local ok, reason = Server.Shop.FindReply.Fire(recipient.Player, 1)
		check(ok, `a Fire to {nameOf(recipient)}: {reason}`)
	end
end
local spare = table.remove(filling) :: Recipient
for _, recipient in filling do
	fill(recipient, RECIPIENT_MESSAGES)
end
local ok, reason = Server.Shop.FindReply.Fire(spare.Player, 1)
check(not ok and reason == "QueueFull", `a Fire past the total limit: {reason}`)
leave(filling[1])
fill(spare, RECIPIENT_MESSAGES)
ok, reason = Server.Shop.FindReply.Fire(spare.Player, 1)
check(not ok and reason == "QueueFull", `a Fire past one player's limit: {reason}`)
print("pass: the queues of players who left were given back to the total")
