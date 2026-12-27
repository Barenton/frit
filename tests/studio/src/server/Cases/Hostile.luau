--!strict
-- Packets a modified client could send. None of them may reach a listener, raise an
-- error on the server or disturb the session that sent them.

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local ServerScriptService = game:GetService("ServerScriptService")

local Tests = ReplicatedStorage.Tests
local edge = ReplicatedStorage["Edge Shared"].network

local Check = require(Tests.Check)
local Harness = require(script.Parent.Parent.Harness)
local Messages = require(edge.Messages.Edge)
local Network = require(ServerScriptService.EdgeServer.network)
local Protocol = require(edge.Protocol)
local Samples = require(Tests.Samples)

local Edge = Network.Edge

local FRAME_HEADER = 4
local MARKER = 424242
-- Where these fields of `Everything` start in a payload.
local PRECISE_OFFSET = 8
local BOUNDED_OFFSET = 16
local RATIO_OFFSET = 24

local reliableSent = 0
local unreliableSent = 0

local function messageId(name: string): number
	for id, message in Protocol.Messages do
		if message.Name == name then
			return id
		end
	end
	error(`no message named {name}`)
end

local function frame(id: number, payload: string, declaredLength: number?): buffer
	local b = buffer.create(FRAME_HEADER + #payload)
	buffer.writeu16(b, 0, id)
	buffer.writeu16(b, 2, declaredLength or #payload)
	buffer.writestring(b, FRAME_HEADER, payload)
	return b
end

local function join(...: buffer): buffer
	local parts = table.create(select("#", ...))
	for _, part in { ... } do
		table.insert(parts, buffer.tostring(part))
	end
	return buffer.fromstring(table.concat(parts))
end

local function counted(index: number): buffer
	return frame(messageId("Edge.Counted"), string.pack("<I4", index))
end

-- A valid `Big` frame, which is as large as a reliable packet may be.
local function big(): buffer
	local scratch = buffer.create(65539)
	local frameEnd = Messages.EncodeBig(scratch, FRAME_HEADER, Samples.Pattern(60000, 1))
	buffer.writeu16(scratch, 0, messageId("Edge.Big"))
	buffer.writeu16(scratch, 2, frameEnd - FRAME_HEADER)
	local b = buffer.create(frameEnd)
	buffer.copy(b, 0, scratch, 0, frameEnd)
	return b
end

-- A valid `Send` frame with some of its payload overwritten.
local function damagedSend(offset: number, bytes: string): buffer
	local scratch = buffer.create(65539)
	local frameEnd = Messages.EncodeSend(scratch, FRAME_HEADER, Samples.Minimal())
	buffer.writeu16(scratch, 0, messageId("Edge.Send"))
	buffer.writeu16(scratch, 2, frameEnd - FRAME_HEADER)
	buffer.writestring(scratch, FRAME_HEADER + offset, bytes)
	local b = buffer.create(frameEnd)
	buffer.copy(b, 0, scratch, 0, frameEnd)
	return b
end

local function reliablePackets(): { buffer }
	local hello = buffer.create(21)
	buffer.writeu16(hello, 2, 17)
	buffer.writeu8(hello, 4, Protocol.WireVersion)
	buffer.writestring(hello, 5, Protocol.Fingerprint, 16)

	-- Two frames that are each valid, so that only the packet's size can refuse them.
	local oversized = join(counted(114), big())
	assert(buffer.len(oversized) > Protocol.Limits.ReliablePacketToServer, "the packet fits")
	return {
		buffer.create(0),
		buffer.create(3),
		frame(9999, ""),
		frame(messageId("Edge.CountedBack"), string.pack("<I4", 1)),
		frame(messageId("Edge.Sparse"), "\x07\x00\x00"),
		frame(messageId("Edge.Counted"), "\x01\x02\x03"),
		frame(messageId("Edge.Counted"), "\x01\x02\x03\x04\x05"),
		frame(messageId("Edge.Counted"), "\x01\x02", 4),
		join(counted(110), buffer.fromstring("\0\0")),
		-- A run must be whole payloads, of a message that has a payload, within the frame
		-- limit.
		frame(messageId("Edge.Counted"), string.rep(string.pack("<I4", 115), 2) .. "\x01\x02"),
		frame(messageId("Edge.Nothing"), "\x00"),
		frame(
			messageId("Edge.Counted"),
			string.rep(string.pack("<I4", 116), Protocol.Limits.FramesToServer + 1)
		),
		join(
			counted(117),
			frame(
				messageId("Edge.Counted"),
				string.rep(string.pack("<I4", 118), Protocol.Limits.FramesToServer)
			)
		),
		-- A packet is all or nothing: the good frame in front must not be dispatched.
		join(counted(111), frame(9999, "")),
		join(counted(112), damagedSend(PRECISE_OFFSET, string.pack("<d", 0 / 0))),
		damagedSend(PRECISE_OFFSET, string.pack("<d", math.huge)),
		damagedSend(BOUNDED_OFFSET, string.pack("<d", 2)),
		damagedSend(RATIO_OFFSET, string.pack("<f", math.huge)),
		damagedSend(0, "\2"),
		oversized,
		-- Control frames a ready session may not send.
		hello,
		frame(1, ""),
		frame(3, ""),
		frame(4, "\x00"),
		frame(9, ""),
	}
end

local function unreliablePackets(): { buffer }
	local sparse = messageId("Edge.Sparse")
	return {
		frame(messageId("Edge.Counted"), string.pack("<I4", 113)),
		frame(sparse, "\x07\x02\x00"),
		frame(sparse, "\x07\x00\x02"),
		frame(sparse, "\x07\x00\x01\x01\xff"),
		frame(sparse, "\x07\x00\x01\x11" .. string.rep("a", 17)),
		frame(sparse, "\x07\x01\x07\x06\x00\x00\x00\x01\x04" .. "abcd\x00"),
		frame(sparse, "\x07\x01\x07\x00\x00\x00\x00\x02\x04" .. "abcd\x00"),
		frame(sparse, "\x07\x01\x07\x00\x00\x00\x00\x01\x03" .. "abc\x00"),
		-- The payload is longer than the value in it.
		frame(sparse, "\x07\x00\x00\x00"),
		-- A batch is all or nothing too.
		join(frame(sparse, "\x07\x00\x00"), frame(sparse, "\x07\x02\x00")),
		frame(1, ""),
	}
end

local function rejection(context: Harness.Context)
	local player = context.MainPlayer
	local calls: { string } = {}
	local function listen(name: string, event: any): () -> ()
		return event.On(function(_who: Player, first: any)
			table.insert(calls, `{name} {first}`)
		end)
	end
	local disconnects: { () -> () } = {
		listen("Counted", Edge.Counted),
		listen("Send", Edge.Send),
		listen("Sparse", Edge.Sparse),
		listen("Names", Edge.Names),
		listen("Nothing", Edge.Nothing),
		listen("Big", Edge.Big),
		listen("Pointed", Edge.Pointed),
	}

	-- The cases before this one may have used up the byte budget.
	task.wait(2)
	local reliable = reliablePackets()
	local unreliable = unreliablePackets()
	context.Main("raw", "Edge", "Reliable", reliable)
	context.Main("raw", "Edge", "Unreliable", unreliable)
	local shapes = context.Main("rawShapes", "Edge")
	-- A frame that refers to a part, with something else where its instance goes.
	local pointed = frame(messageId("Edge.Pointed"), "\1\0\0")
	local beside: { any } = { { "text" }, { player }, "text", 5 }
	for _, value in beside do
		context.Main("rawBeside", "Edge", pointed, value)
	end
	reliableSent = #reliable + shapes / 2 + #beside
	unreliableSent = #unreliable + shapes / 2

	context.Main("fire", "Edge.Edge.Counted", MARKER)
	context.Main("flush", "Edge")
	Harness.WaitFor("a valid message after the bad ones", function()
		return table.find(calls, `Counted {MARKER}`) ~= nil
	end)
	task.wait(0.5)
	for _, disconnect in disconnects do
		disconnect()
	end
	Check.Same(calls, { `Counted {MARKER}` }, "listener calls")
	Check.Equal(Network.IsReady(player), true, "the session is still ready")
	Check.Equal(Network.State(), "Ready", "the server's state")
end

-- A frame that holds several payloads of a message with one size.
local function runs(context: Harness.Context)
	local seen: { number } = {}
	local disconnect = Edge.Counted.On(function(_who: Player, index: number)
		table.insert(seen, index)
	end)
	local id = messageId("Edge.Counted")
	local function run(first: number, last: number): buffer
		local payloads = table.create(last - first + 1)
		for index = first, last do
			table.insert(payloads, string.pack("<I4", index))
		end
		return frame(id, table.concat(payloads))
	end
	local full = Protocol.Limits.FramesToServer
	context.Main("raw", "Edge", "Reliable", {
		join(
			counted(1),
			run(2, 4),
			frame(messageId("Edge.Names"), string.rep("\1", 14)),
			run(5, 6),
			counted(7)
		),
		run(8, 7 + full),
	})
	Harness.WaitFor("the messages of every run", function()
		return #seen == 7 + full
	end)
	disconnect()
	for index, value in seen do
		if value ~= index then
			error(`message {index} of the runs was {value}`, 0)
		end
	end
	Check.Equal(Network.IsReady(context.MainPlayer), true, "the session is still ready")
end

local function add(counts: { [string]: number }, name: string?, count: number)
	if name then
		counts[name] = (counts[name] or 0) + count
	end
end

-- `Network.Counters` has what the log has and nothing else, though the network is closed.
local function checkCounters(totals: { [string]: number })
	local packets: { [string]: number } = {}
	local limited: { [string]: number } = {}
	local unheard: { [string]: number } = {}
	local replies: { [string]: number } = {}
	for key, count in totals do
		add(packets, string.match(key, "^(%a+) from %-?%d+$"), count)
		add(limited, string.match(key, "^(.+) was over its rate$"), count)
		add(unheard, string.match(key, "^(.+) had no %a+$"), count)
		add(replies, string.match(key, "^(.+) found a full queue$"), count)
	end

	local counters = Network.Counters()
	for reason, count in counters.DroppedPackets :: { [string]: number } do
		Check.Equal(count, packets[reason] or 0, `packets dropped as {reason}`)
		packets[reason] = nil
	end
	Check.Equal(next(packets), nil, "a reason that only the log has")
	local dropped = counters.DroppedMessages
	Check.Same(dropped.RateLimited, limited, "messages over their rate")
	Check.Same(dropped.NoListener, unheard, "messages without a listener")
	for name, count in replies do
		-- A send that is refused says so to its caller, and only a reply is logged.
		Check.Equal((dropped.QueueFull[name] or 0) >= count, true, `{name} to a full queue`)
	end
	local overloaded = 0
	for _, count in dropped.Overloaded do
		overloaded += count
	end
	Check.Equal(overloaded, totals.Overloaded, "callbacks skipped")
	Check.Equal(counters.QueuedMessages, 0, "messages queued once closed")
end

-- Runs last, once the network has been destroyed and has printed the rest of its counts.
local function summary(context: Harness.Context)
	local totals = Harness.ReportTotals(context.Logs, "FritEdge")
	local id = context.MainPlayer.UserId
	local malformed = totals[`MalformedPacket from {id}`] or 0
	-- An unreliable packet can be lost, so only the reliable ones are certain.
	if malformed < reliableSent or malformed > reliableSent + unreliableSent then
		error(
			`{malformed} malformed packets counted, {reliableSent} to {reliableSent + unreliableSent} sent`,
			0
		)
	end
	Check.Equal(totals[`ByteBudget from {id}`], 1, "packets over the byte budget")
	Check.Equal(totals["Edge.Nothing was over its rate"], 10, "messages over their rate")
	Check.Equal(totals["Edge.Counted had no listener"], 1, "messages without a listener")
	Check.Equal(totals["A listener for Edge.Counted failed again"], 1, "repeated listener errors")
	-- 6 listeners of an event and 16 handlers of a request.
	Check.Equal(totals.Overloaded, 22, "callbacks skipped for a player at its limit")
	Check.Equal(totals["Calls.Ping had no handler"], 2, "requests without a handler")
	Check.Equal(totals["Calls.Slow was over its rate"], 3, "requests over their rate")
	Check.Equal(totals.DecoderError, nil, "decoder errors")
	checkCounters(totals)

	for _, message in context.Logs do
		if string.find(message, "a decoder failed", 1, true) then
			error(`a decoder raised something other than its own failures: {message}`, 0)
		end
	end
end

return table.freeze({
	Rejection = function(context: Harness.Context)
		Harness.Case("malformed packets reach no listener and leave the session alone", function()
			rejection(context)
		end)
	end,
	Runs = function(context: Harness.Context)
		Harness.Case("a run is delivered as the messages it holds, in order", function()
			runs(context)
		end)
	end,
	Summary = function(context: Harness.Context)
		Harness.Case("what was dropped is counted by reason and sender", function()
			summary(context)
		end)
	end,
})
