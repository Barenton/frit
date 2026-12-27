--!strict
-- What `Network.Counters` and `Network.PlayerCounters` say, held against what this script
-- counts itself: the packets each side sends and takes over random traffic, every reason a
-- packet or a message is dropped for, what waits, and what is left once players and then
-- both sides are gone. `tests/headless.sh` runs it.

local Client = require("./net/client")
local Counters = require("./net/shared/Runtime/Counters")
local Memory = require("./net/Memory")
local Protocol = require("./net/shared/Protocol")
local Server = require("./net/server")

-- docs/spec/wire.md: a frame's header and the control messages.
local FRAME_HEADER = 4
local FIRST_MESSAGE_ID = 16
local HELLO = 0
local READY = 3
-- docs/spec/runtime.md, "Limits".
local QUEUE_MESSAGES = 8192
local IN_FLIGHT_PER_PLAYER = 64
local IN_FLIGHT_ON_CLIENT = 256
local IN_FLIGHT_CALLBACKS = 1024
local CALLBACKS = 32

type Peer = {
	Joined: Memory.Joined,
	Player: Player,
	-- What arrived apart from control packets.
	Packets: number,
	Bytes: number,
	Messages: number,
}

local player = Memory.Player
local ServerTally = Server.Tally
local ClientTally = Client.Tally

local function describe(value: any): string
	if type(value) ~= "table" then
		return tostring(value)
	end
	local parts: { string } = {}
	for key, part in value do
		table.insert(parts, `{key} = {describe(part)}`)
	end
	table.sort(parts)
	return `\{ {table.concat(parts, ", ")} \}`
end

-- Tables are equal when their contents are, so `{}` stands for a table that counted nothing.
local function expect(actual: any, expected: any, what: string)
	if describe(actual) ~= describe(expected) then
		error(`{what}: expected {describe(expected)}, got {describe(actual)}`, 2)
	end
end

local function idOf(name: string): number
	for id, message in Protocol.Messages do
		if message.Name == name then
			return id
		end
	end
	error(`no message named {name}`)
end

local function frame(id: number, payload: string): buffer
	local b = buffer.create(FRAME_HEADER + #payload)
	buffer.writeu16(b, 0, id)
	buffer.writeu16(b, 2, #payload)
	buffer.writestring(b, FRAME_HEADER, payload)
	return b
end

-- How many messages a packet holds, with a run counted as each of its payloads.
local function messagesIn(packet: buffer): number
	local count, offset = 0, 0
	while offset < buffer.len(packet) do
		local message = Protocol.Messages[buffer.readu16(packet, offset)]
		local length = buffer.readu16(packet, offset + 2)
		count += if length > message.MaxSize then length / message.MaxSize else 1
		offset += FRAME_HEADER + length
	end
	return count
end

local function join(): Peer
	local peer: Peer
	local joined = Memory.AddPlayer(function(packet: buffer)
		if buffer.readu16(packet, 0) >= FIRST_MESSAGE_ID then
			peer.Packets += 1
			peer.Bytes += buffer.len(packet)
			peer.Messages += messagesIn(packet)
		end
	end)
	peer = { Joined = joined, Player = joined.Player, Packets = 0, Bytes = 0, Messages = 0 }
	return peer
end

local function sendHello(peer: Peer)
	peer.Joined.Send(frame(HELLO, string.char(Protocol.WireVersion) .. Protocol.Fingerprint))
end

local function joinReady(): Peer
	local peer = join()
	sendHello(peer)
	peer.Joined.Send(frame(READY, ""))
	Memory.Settle()
	return peer
end

local function countersOf(who: Player)
	local counters = Server.PlayerCounters(who)
	assert(counters, `{who.Name} has no counters`)
	return counters
end

-- Lets what the client holds back go, and the budgets fill up again.
local function rest()
	for _ = 1, 4 do
		Memory.Step(2)
	end
	Memory.Settle()
end

local function expectZero(value: any, what: string)
	if type(value) == "table" then
		for key, part in value do
			expectZero(part, `{what}.{key}`)
		end
	else
		expect(value, 0, what)
	end
end

-- Nothing has happened yet, and the handshake is not traffic.
expectZero(Server.Counters(), "the server's counters before Start")
expectZero(Client.Counters(), "the client's counters before StartAsync")
expect(Server.PlayerCounters(player), nil, "a player's counters before Start")
Server.Start()
local started = Memory.Spawn(Client.StartAsync)
Memory.Settle()
expect(started[1], true, "StartAsync")
expectZero(Server.Counters(), "the server's counters after the handshake")
expectZero(Client.Counters(), "the client's counters after the handshake")
expectZero(Server.PlayerCounters(player), "the player's counters after the handshake")

-- What waits in the server's queues, all together and for one player, and the most there was.
local first, second = joinReady(), joinReady()
for index = 1, 10 do
	ServerTally.Down.Fire(player, index)
end
for index = 1, 4 do
	ServerTally.Down.Fire(first.Player, index)
end
local queued = Server.Counters()
expect(queued.QueuedMessages, 14, "messages queued")
expect(queued.QueuedBytes, 14 * 6, "bytes queued")
local mine = countersOf(player)
expect(mine.QueuedMessages, 10, "messages queued for one player")
expect(mine.QueuedBytes, 10 * 6, "bytes queued for one player")
expect(queued.SentMessages, 0, "messages sent before the flush")
Memory.Settle()
local drained = Server.Counters()
expect(drained.QueuedMessages, 0, "messages queued after the flush")
expect(drained.PeakQueuedMessages, 14, "the most messages queued")
expect(drained.PeakQueuedBytes, 14 * 6, "the most bytes queued")
expect(drained.SentPackets, 2, "packets sent")
expect(drained.SentMessages, 14, "messages sent")
expect(drained.Flushes, 1, "flushes that sent something")
expect(Client.Counters().DroppedMessages.NoListener, { ["Tally.Down"] = 10 }, "unheard messages")

-- The most is known without a look in between: when it was sent, and when it was not yet.
local function fire(event: any, times: number, ...: any)
	for _ = 1, times do
		event.Fire(...)
	end
end
fire(ServerTally.Down, 16, player, 1)
Memory.Settle()
expect(Server.Counters().PeakQueuedMessages, 16, "the most, once it was sent")
fire(ServerTally.Down, 18, player, 1)
expect(Server.Counters().PeakQueuedMessages, 18, "the most, while it waits")
Memory.Settle()
fire(ClientTally.Up, 5, 1)
Memory.Settle()
expect(Client.Counters().PeakQueuedMessages, 5, "the client's most, once it was sent")
fire(ClientTally.Up, 7, 1)
expect(Client.Counters().PeakQueuedMessages, 7, "the client's most, while it waits")
Memory.Settle()
expect(Server.Counters().DroppedMessages.NoListener, { ["Tally.Up"] = 12 }, "what it sent")

-- A queue that is discarded before its flush was seen too.
local leaver = joinReady()
fire(ServerTally.Down, 20, leaver.Player, 1)
leaver.Joined.Leave()
expect(Server.Counters().QueuedMessages, 0, "messages queued for a player who left")
expect(Server.Counters().PeakQueuedMessages, 20, "the most, with those that were discarded")
expect(Server.PlayerCounters(leaver.Player), nil, "the counters of a player who left")

-- Random traffic that stays inside every budget, the same in every run. Each way of sending is counted where it
-- arrives, by the other side or by the players this script speaks for.
do
	math.randomseed(1)
	local heard, unheard = 0, 0
	local function count()
		heard += 1
	end
	local disconnects = {
		ServerTally.Up.On(count),
		ServerTally.Drift.On(count),
		ServerTally.Drizzle.On(count),
		ClientTally.Down.On(count),
		ClientTally.Fall.On(count),
		-- `Rain` has no listener, and arrives all the same.
	}
	local server, client = Server.Counters(), Client.Counters()
	local peers = { first, second }
	for _, peer in peers do
		peer.Packets, peer.Bytes, peer.Messages = 0, 0, 0
	end
	local up, down = 0, 0
	for _ = 1, 400 do
		for _, event in { ClientTally.Up, ClientTally.Drift, ClientTally.Drizzle } do
			for _ = 1, math.random(0, 3) do
				expect(event.Fire(up % 1000), true, "Fire")
				up += 1
			end
		end
		for _, event in { ServerTally.Down, ServerTally.Fall, ServerTally.Rain } do
			local rain = if event == ServerTally.Rain then 1 else 0
			if math.random(2) == 1 then
				expect(event.Fire(player, 1), true, "Fire")
				down += 1
				unheard += rain
			end
			if math.random(2) == 1 then
				expect(event.FireAll(2), true, "FireAll")
				down += 3
				unheard += rain
			end
			if math.random(2) == 1 then
				expect(event.FireList({ player, second.Player }, 3), true, "FireList")
				down += 2
				unheard += rain
			end
			if math.random(4) == 1 then
				expect(event.FireList({}, 4), true, "FireList to nobody")
			end
		end
		Memory.Step(1 / 20)
	end
	Memory.Settle()
	for _, disconnect in disconnects do
		disconnect()
	end

	local serverAfter, clientAfter = Server.Counters(), Client.Counters()
	local received = countersOf(player)
	expect(clientAfter.SentMessages - client.SentMessages, up, "messages the client sent")
	expect(serverAfter.SentMessages - server.SentMessages, down, "messages the server sent")
	for _, unit in { "Packets", "Bytes", "Messages" } do
		local sent, arrived = `Sent{unit}`, `Received{unit}`
		local before: any, after: any = client, clientAfter
		local serverBefore: any, serverNow: any = server, serverAfter
		expect(serverNow[arrived] - serverBefore[arrived], after[sent] - before[sent], `{unit} up`)
		expect((received :: any)[arrived], serverNow[arrived], `{unit} from the one who sends`)
		local toPeers = (first :: any)[unit] + (second :: any)[unit]
		expect(
			serverNow[sent] - serverBefore[sent],
			after[arrived] - before[arrived] + toPeers,
			`{unit} down`
		)
	end
	expect(heard + unheard, up + down - first.Messages - second.Messages, "messages heard")
	expect(clientAfter.DroppedMessages.NoListener["Tally.Rain"], unheard, "messages unheard")
	expectZero(serverAfter.DroppedPackets, "packets the server dropped")
	expect(serverAfter.DroppedMessages, server.DroppedMessages, "messages the server dropped")
	expectZero(clientAfter.DroppedPackets, "packets the client dropped")
	expectZero(countersOf(first.Player).ReceivedPackets, "packets from a player who sent none")
end

-- What the client holds back for the server's budgets waits in its queue.
do
	rest()
	local paced = Protocol.Budgets.Messages.Paced
	local before = Client.Counters()
	for index = 1, paced + 300 do
		ClientTally.Up.Fire(index)
	end
	expect(Client.Counters().QueuedMessages, paced + 300, "messages the client queued")
	Memory.Step()
	local held = Client.Counters()
	expect(held.QueuedMessages, 300, "messages the client holds back")
	expect(held.QueuedBytes, 300 * 6, "bytes the client holds back")
	expect(held.PeakQueuedMessages, paced + 300, "the most the client had queued")
	expect(held.PeakQueuedBytes, (paced + 300) * 6, "the most bytes it had queued")
	expect(held.SentMessages - before.SentMessages, paced, "messages that left at once")
	expect(held.Flushes - before.Flushes, 1, "flushes that sent something")
	rest()
	expect(Client.Counters().QueuedMessages, 0, "messages left in the client's queue")
	expect(
		Server.Counters().DroppedMessages.NoListener["Tally.Up"],
		12 + paced + 300,
		"messages the server had no listener for"
	)
end

-- A message over its rate is dropped by itself, and the rest of its packet is not.
do
	rest()
	local before = Server.Counters().ReceivedMessages
	local seldom = 0
	local disconnect = ServerTally.Seldom.On(function()
		seldom += 1
	end)
	for index = 1, 5 do
		ClientTally.Seldom.Fire(index)
	end
	local calls: { Memory.Results } = {}
	for index = 1, 4 do
		table.insert(calls, Memory.Spawn(ClientTally.Ask.CallAsync, index))
	end
	Memory.Settle()
	disconnect()
	expect(seldom, 2, "messages within the rate")
	expect(calls[3][1].Error, "NoHandler", "a call within the rate")
	expect(calls[4][1].Error, "RateLimited", "a call over the rate")
	local limited = { ["Tally.Seldom"] = 3, ["Tally.Ask"] = 1 }
	expect(Server.Counters().DroppedMessages.RateLimited, limited, "messages over their rate")
	expect(
		countersOf(player).DroppedMessages.RateLimited,
		limited,
		"the same for the one who sent them"
	)
	expect(Server.Counters().DroppedMessages.NoListener["Tally.Ask"], 3, "calls nothing handles")
	expect(Server.Counters().ReceivedMessages - before, 9, "messages that arrived with them")
end

-- Errors, by the name of what was being called.
do
	rest()
	local function fail(): ()
		error("on purpose")
	end
	local disconnects = {
		ServerTally.Up.On(fail),
		ClientTally.Down.On(fail),
		Server.OnPlayerReady(fail),
	}
	local answer: any = nil
	local stop = ServerTally.Ask.Handle(function(): number
		if answer == nil then
			fail()
		end
		return answer
	end)
	for _ = 1, 3 do
		ClientTally.Up.Fire(1)
		ServerTally.Down.Fire(player, 1)
	end
	local thrown = Memory.Spawn(ClientTally.Ask.CallAsync, 1)
	Memory.Settle()
	expect(thrown[1].Error, "HandlerError", "a handler that throws")
	answer = "text"
	local wrong = Memory.Spawn(ClientTally.Ask.CallAsync, 1)
	Memory.Settle()
	expect(wrong[1].Error, "HandlerError", "a handler that returns something else")
	joinReady().Joined.Leave()
	expect(
		Server.Counters().FailedListeners,
		{ ["Tally.Up"] = 3, ["Tally.Ask"] = 2, OnPlayerReady = 1 },
		"the server's errors"
	)
	expect(Client.Counters().FailedListeners, { ["Tally.Down"] = 3 }, "the client's errors")
	stop()
	for _, disconnect in disconnects do
		disconnect()
	end
end

-- Listeners that wait, those that find no slot, and calls that wait or come back too late.
do
	rest()
	-- One that does not wait is seen only by itself.
	expect(Server.Counters().PeakWaitingListeners, 0, "the most before anything waited")
	expect(Client.Counters().PeakWaitingListeners, 0, "the same on the client")
	local stop = ServerTally.Up.On(function()
		expect(Server.Counters().WaitingListeners, 1, "listeners in flight, as one runs")
	end)
	local stopDown = ClientTally.Down.On(function()
		expect(Client.Counters().WaitingListeners, 1, "the client's, as one runs")
	end)
	ClientTally.Up.Fire(1)
	ServerTally.Down.Fire(player, 1)
	Memory.Settle()
	stop()
	stopDown()
	expect(Server.Counters().WaitingListeners, 0, "listeners in flight once it returned")
	expect(Client.Counters().WaitingListeners, 0, "the client's once it returned")
	expect(Server.Counters().PeakWaitingListeners, 1, "the most, with the one that looked")
	expect(Client.Counters().PeakWaitingListeners, 1, "the client's most with it")
	expect(Server.Counters().FailedListeners["Tally.Up"], 3, "the server's errors in all")
	expect(Client.Counters().FailedListeners["Tally.Down"], 3, "the client's errors in all")

	local waiting: { thread } = {}
	local function wait()
		table.insert(waiting, coroutine.running())
		coroutine.yield()
	end
	local function resumeAll()
		for _, thread in waiting do
			coroutine.resume(thread)
		end
		table.clear(waiting)
	end
	stop = ServerTally.Up.On(wait)
	stopDown = ClientTally.Down.On(wait)
	fire(ClientTally.Up, 2, 1)
	fire(ServerTally.Down, 3, player, 1)
	Memory.Settle()
	resumeAll()
	expect(Server.Counters().PeakWaitingListeners, 2, "the most, without a look at the time")
	expect(Client.Counters().PeakWaitingListeners, 3, "the client's most, without one")
	fire(ClientTally.Up, 3, 1)
	fire(ServerTally.Down, 4, player, 1)
	Memory.Settle()
	expect(countersOf(player).WaitingListeners, 3, "the player's listeners in flight")
	expect(countersOf(first.Player).WaitingListeners, 0, "another player's")
	expect(Server.Counters().WaitingListeners, 3, "the server's listeners in flight")
	expect(Client.Counters().WaitingListeners, 4, "the client's listeners in flight")
	resumeAll()
	expect(Server.Counters().WaitingListeners, 0, "the server's once they have returned")
	expect(Client.Counters().WaitingListeners, 0, "the client's once they have returned")
	expect(Server.Counters().PeakWaitingListeners, 3, "the most on the server")
	expect(Client.Counters().PeakWaitingListeners, 4, "the most on the client")
	fire(ServerTally.Down, IN_FLIGHT_ON_CLIENT + 2, player, 1)
	Memory.Settle()
	expect(
		Client.Counters().DroppedMessages.Overloaded,
		{ ["Tally.Down"] = 2 },
		"the client's listeners without a slot"
	)
	resumeAll()
	stopDown()

	rest()
	local stopAsk = ServerTally.Ask.Handle(function(_who: Player, n: number): number
		wait()
		return n
	end)
	fire(ClientTally.Up, IN_FLIGHT_PER_PLAYER + 5, 1)
	local refused = Memory.Spawn(ClientTally.Ask.CallAsync, 1)
	Memory.Settle()
	expect(refused[1].Error, "Overloaded", "a call when every slot is taken")
	local skipped = { ["Tally.Up"] = 5, ["Tally.Ask"] = 1 }
	expect(Server.Counters().DroppedMessages.Overloaded, skipped, "listeners without a slot")
	expect(
		countersOf(player).DroppedMessages.Overloaded,
		skipped,
		"the same for the one who sent them"
	)
	expect(Server.Counters().PeakWaitingListeners, IN_FLIGHT_PER_PLAYER, "the most by then")
	resumeAll()
	stop()

	rest()
	expect(Client.Counters().WaitingCalls, 0, "calls that wait")
	local calls = {
		Memory.Spawn(ClientTally.Ask.CallAsync, 1),
		Memory.Spawn(ClientTally.Ask.CallAsync, 2),
	}
	Memory.Settle()
	expect(Client.Counters().WaitingCalls, 2, "calls that wait for a slow handler")
	Memory.Step(3)
	expect(calls[2][1].Error, "Timeout", "a call past its timeout")
	expect(Client.Counters().WaitingCalls, 0, "calls that wait after their timeout")
	-- Four were made in one frame before.
	expect(Client.Counters().PeakWaitingCalls, 4, "the most calls that waited")
	expect(Client.Counters().DroppedMessages.LateReply, {}, "replies that came too late")
	resumeAll()
	Memory.Settle()
	expect(
		Client.Counters().DroppedMessages.LateReply,
		{ ["Tally.Ask"] = 2 },
		"replies that came too late, once the handlers returned"
	)
	stopAsk()

	-- Callbacks have slots of their own and are counted under the name of their function.
	local disconnects: { () -> () } = {}
	for _ = 1, CALLBACKS do
		table.insert(disconnects, Server.OnPlayerReady(wait))
	end
	local joined: { Peer } = {}
	for _ = 1, IN_FLIGHT_CALLBACKS / CALLBACKS + 1 do
		table.insert(joined, joinReady())
	end
	expect(
		Server.Counters().DroppedMessages.Overloaded,
		{ ["Tally.Up"] = 5, ["Tally.Ask"] = 1, OnPlayerReady = CALLBACKS },
		"callbacks without a slot"
	)
	expect(Server.Counters().WaitingListeners, 0, "listeners in flight beside them")
	resumeAll()
	for _, disconnect in disconnects do
		disconnect()
	end
	for _, peer in joined do
		peer.Joined.Leave()
	end
end

-- A full queue: sends that are refused, and replies nobody hears of.
do
	rest()
	local function fill(to: Player, more: number)
		for _ = 1, QUEUE_MESSAGES + more do
			ServerTally.Down.Fire(to, 1)
		end
	end
	fill(first.Player, 2)
	expect(
		Server.Counters().DroppedMessages.QueueFull,
		{ ["Tally.Down"] = 2 },
		"sends to a full queue"
	)
	local _, reason, failed = ServerTally.Down.FireAll(1)
	expect(reason, "Partial", "a FireAll with a full queue")
	expect(failed and failed[first.Player], "QueueFull", "whose queue it is")
	expect(Server.Counters().DroppedMessages.QueueFull["Tally.Down"], 3, "sends after it")
	expect(countersOf(first.Player).QueuedMessages, QUEUE_MESSAGES, "messages in the full queue")
	rest()

	-- Two answers are in the queue when the third call fills it, so two of the messages it
	-- sends are refused too. The fourth call is over its rate, and so is its refusal one the
	-- queue has no room for.
	local stop = ServerTally.Ask.Handle(function(who: Player, n: number): number
		if n == 3 then
			fill(who, 0)
		end
		return n
	end)
	local calls: { Memory.Results } = {}
	for index = 1, 4 do
		table.insert(calls, Memory.Spawn(ClientTally.Ask.CallAsync, index))
	end
	Memory.Step(0.1)
	Memory.Step(0.1)
	expect(calls[2][1].Value, 2, "a call answered before the queue was full")
	Memory.Step(3)
	expect(calls[3][1].Error, "Timeout", "a call whose reply was dropped")
	expect(calls[4][1].Error, "Timeout", "a call whose refusal was dropped")
	expect(
		Server.Counters().DroppedMessages.QueueFull,
		{ ["Tally.Down"] = 5, ["Tally.Ask"] = 2 },
		"replies to a full queue"
	)
	stop()
	rest()

	local before = Client.Counters().QueuedMessages
	expect(before, 0, "messages the client has queued")
	for _ = 1, QUEUE_MESSAGES do
		expect(ClientTally.Up.Fire(1), true, "Fire")
	end
	expect(select(2, ClientTally.Up.Fire(1)), "QueueFull", "a Fire past the client's limit")
	expect(
		Client.Counters().DroppedMessages.QueueFull,
		{ ["Tally.Up"] = 1 },
		"sends to the client's full queue"
	)
	Client.Flush()
	expect(Client.Counters().QueuedMessages, 0, "messages queued after a flush by hand")
	rest()
end

-- Every reason a packet is refused for, each from a player of its own.
do
	rest()
	local total = Server.Counters().DroppedPackets :: any
	-- Checks what these players had dropped, the last of them if they are several, and that
	-- the server's counts went up by the same.
	local function check(peers: { Peer }, expected: { [string]: number }, what: string)
		local last = peers[#peers]
		for _, peer in peers do
			for reason, count in countersOf(peer.Player).DroppedPackets :: any do
				local dropped = if peer == last then expected[reason] or 0 else 0
				expect(count, dropped, `{what}: {reason} from {peer.Player.Name}`)
			end
		end
		local after = Server.Counters().DroppedPackets :: any
		for reason, count in after do
			expect(count - total[reason], expected[reason] or 0, `{what}: {reason} in all`)
		end
		total = after
	end
	local up = frame(idOf("Tally.Up"), "\1\0")
	local marks = frame(idOf("Tally.Marks"), string.pack("<I2", 8000) .. string.rep("\1", 8000))

	local early = join()
	sendHello(early)
	Memory.Settle()
	early.Joined.SendUnreliable(frame(idOf("Tally.Drift"), "\1\0"))
	early.Joined.Send(up)
	Memory.Settle()
	check({ early }, { EarlyUnreliable = 1, MalformedPacket = 1 }, "before Ready")

	local garbled = joinReady()
	garbled.Joined.Send(buffer.create(0))
	garbled.Joined.Send(frame(9999, ""))
	garbled.Joined.Send(frame(READY, ""))
	garbled.Joined.SendUnreliable(up)
	Memory.Settle()
	check({ garbled }, { MalformedPacket = 4 }, "garbage")
	expect(countersOf(garbled.Player).ReceivedPackets, 0, "packets taken from it")

	local packets = joinReady()
	for _ = 1, Protocol.Budgets.Packets.Burst + 2 do
		packets.Joined.Send(up)
	end
	Memory.Settle()
	check({ packets }, { PacketBudget = 2 }, "too many packets")
	expect(
		countersOf(packets.Player).ReceivedPackets,
		Protocol.Budgets.Packets.Burst,
		"packets taken"
	)

	local bytes = joinReady()
	local full = buffer.create(Protocol.Limits.ReliablePacketToServer)
	local fits = Protocol.Budgets.Bytes.Burst // buffer.len(full)
	buffer.writeu16(full, 0, 9999)
	for _ = 1, fits + 1 do
		bytes.Joined.Send(full)
	end
	Memory.Settle()
	check({ bytes }, { MalformedPacket = fits, ByteBudget = 1 }, "too many bytes")

	local messages = joinReady()
	local run = frame(idOf("Tally.Up"), string.rep("\1\0", Protocol.Limits.FramesToServer))
	for _ = 1, 2 do
		messages.Joined.Send(run)
	end
	Memory.Settle()
	check({ messages }, { MessageBudget = 1 }, "too many messages")
	expect(
		countersOf(messages.Player).ReceivedMessages,
		Protocol.Limits.FramesToServer,
		"messages of the packet that was taken"
	)
	expect(countersOf(messages.Player).ReceivedPackets, 1, "and the packet")

	local costly = joinReady()
	for _ = 1, 5 do
		costly.Joined.Send(marks)
	end
	Memory.Settle()
	check({ costly }, { DecodeBudget = 1 }, "too much to decode")

	-- 65 of these packets use up what the server decodes in a second for everyone.
	rest()
	local crowd: { Peer } = {}
	for _ = 1, 17 do
		table.insert(crowd, joinReady())
	end
	rest()
	for _, peer in crowd do
		for _ = 1, 4 do
			peer.Joined.Send(marks)
		end
	end
	Memory.Settle()
	check(crowd, { InstanceDecodeBudget = 3 }, "too much for everyone")

	-- What players counted stays when they go.
	local before = Server.Counters()
	for _, peer in { early, garbled, packets, bytes, messages, costly, table.unpack(crowd) } do
		peer.Joined.Leave()
		expect(Server.PlayerCounters(peer.Player), nil, "the counters of who left")
	end
	expect(Server.Counters(), before, "the server's counters after they left")
end

-- What was returned is the caller's, and what the instances counted outlives them.
do
	local taken: any = Server.Counters()
	taken.SentPackets = -1
	taken.DroppedMessages.QueueFull["Tally.Down"] = -1
	taken.DroppedMessages.RateLimited["Tally.Seldom"] = -1
	taken.FailedListeners["Tally.Up"] = -1
	expect(Server.Counters().DroppedMessages.QueueFull["Tally.Down"], 5, "a table of its own")
	expect(Server.Counters().DroppedMessages.RateLimited["Tally.Seldom"], 3, "and another")
	expect(Server.Counters().FailedListeners["Tally.Up"], 3, "and the last")

	-- The rest of a packet is counted though a listener for its first message ends the session,
	-- or the server.
	rest()
	local packet = buffer.fromstring(
		buffer.tostring(frame(idOf("Tally.Up"), "\1\0"))
			.. buffer.tostring(frame(idOf("Tally.Seldom"), string.rep("\1\0", 5)))
			.. buffer.tostring(frame(idOf("Tally.Ask"), string.rep("\1\0\0\0\1\0", 5)))
	)
	for _, isHeard in { false, true } do
		local leaving = joinReady()
		local heard = 0
		local disconnects = {
			ServerTally.Up.On(function()
				leaving.Joined.Leave()
			end),
		}
		if isHeard then
			local disconnect = ServerTally.Seldom.On(function()
				heard += 1
			end)
			table.insert(disconnects, disconnect)
			local remove = ServerTally.Ask.Handle(function()
				heard += 1
				return 0
			end)
			table.insert(disconnects, remove)
		end
		local expected = Server.Counters().DroppedMessages
		expected.RateLimited["Tally.Seldom"] += 3
		expected.RateLimited["Tally.Ask"] += 2
		leaving.Joined.Send(packet)
		Memory.Settle()
		for _, disconnect in disconnects do
			disconnect()
		end
		expect(Server.PlayerCounters(leaving.Player), nil, "the counters of who left")
		expect(heard, 0, "messages heard after the session ended")
		expect(Server.Counters().DroppedMessages, expected, "messages dropped with it")
	end

	-- More is queued than either side has had, which nothing but closing looks at.
	local client = Client.Counters()
	local mark = { on = true }
	ClientTally.Down.On(function()
		fire(ClientTally.Marks, 10, table.create(8000, mark))
		Client.Destroy()
	end)
	fire(ServerTally.Down, 6, player, 1)
	Memory.Settle()
	client.ReceivedPackets += 1
	client.ReceivedBytes += 6 * 6
	client.ReceivedMessages += 6
	client.PeakQueuedBytes = 10 * (FRAME_HEADER + 2 + 8000)
	expect(Client.State(), "Closed", "the client's state")
	expect(Client.Counters(), client, "the client's counters once closed")

	local server = Server.Counters()
	ServerTally.Up.On(function()
		fire(ServerTally.Down, QUEUE_MESSAGES, first.Player, 1)
		fire(ServerTally.Down, QUEUE_MESSAGES, second.Player, 1)
		Server.Destroy()
	end)
	second.Joined.Send(packet)
	Memory.Settle()
	server.ReceivedPackets += 1
	server.ReceivedBytes += buffer.len(packet)
	server.ReceivedMessages += 11
	server.DroppedMessages.RateLimited["Tally.Seldom"] += 3
	server.DroppedMessages.RateLimited["Tally.Ask"] += 2
	server.PeakQueuedMessages = 2 * QUEUE_MESSAGES
	server.PeakQueuedBytes = 2 * QUEUE_MESSAGES * 6
	expect(Server.State(), "Closed", "the server's state")
	expect(Server.Counters(), server, "the server's counters once closed")
	expect(Server.PlayerCounters(player), nil, "a player's counters once closed")
	Memory.Settle()
end

-- The clock stands still while a frame runs, so how long a flush took is tested by itself.
do
	local flushes = Counters.NewFlushes()
	for _, seconds in { 0.25, 0.5, 0.125 } do
		Counters.Timed(flushes, seconds)
	end
	expect(flushes, { Count = 3, Seconds = 0.875, PeakSeconds = 0.5 }, "three flushes")
end

print("headless: the counters agree with what was sent, received and dropped")
