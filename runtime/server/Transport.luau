--!strict
-- The server's network instance: its remotes, sessions, queues and listeners.

local Shared = game:GetService("ReplicatedStorage").Frit

local Batch = require(Shared.Runtime.Batch)
local Bucket = require(Shared.Runtime.Bucket)
local Counters = require(Shared.Runtime.Counters)
local Dispatch = require(Shared.Runtime.Dispatch)
local Link = require(script.Parent.Link)
local Outbox = require(Shared.Runtime.Outbox)
local Protocol = require(Shared.Protocol)
local Report = require(Shared.Runtime.Report)
local Routes = require(script.Parent.Routes)
local Wire = require(Shared.Runtime.Wire)

export type State = "Created" | "Starting" | "Ready" | "Closing" | "Closed"
export type SendError = "NotReady" | "Closed" | "Disconnected" | "QueueFull" | "TooLarge"
export type MultiSendError = SendError | "Partial"
export type SendFailures = { [Player]: SendError }
-- What `FireList` takes: an array of players, or a table with players as its keys.
export type Recipients = { Player } | { [Player]: any }
export type RefuseReason = "ProtocolMismatch"

-- The packets that were dropped whole, by reason.
export type DroppedPackets = {
	MalformedPacket: number,
	EarlyUnreliable: number,
	PacketBudget: number,
	ByteBudget: number,
	MessageBudget: number,
	DecodeBudget: number,
	InstanceDecodeBudget: number,
}
-- The tables with a string for a key are by the name of the message.
export type Counters = {
	SentPackets: number,
	SentBytes: number,
	SentMessages: number,
	ReceivedPackets: number,
	ReceivedBytes: number,
	ReceivedMessages: number,
	DroppedPackets: DroppedPackets,
	DroppedMessages: {
		RateLimited: { [string]: number },
		NoListener: { [string]: number },
		Overloaded: { [string]: number },
		QueueFull: { [string]: number },
	},
	FailedListeners: { [string]: number },
	QueuedBytes: number,
	QueuedMessages: number,
	PeakQueuedBytes: number,
	PeakQueuedMessages: number,
	WaitingListeners: number,
	PeakWaitingListeners: number,
	Flushes: number,
	FlushSeconds: number,
	PeakFlushSeconds: number,
}
export type PlayerCounters = {
	ReceivedPackets: number,
	ReceivedBytes: number,
	ReceivedMessages: number,
	DroppedPackets: DroppedPackets,
	DroppedMessages: {
		RateLimited: { [string]: number },
		Overloaded: { [string]: number },
	},
	QueuedBytes: number,
	QueuedMessages: number,
	WaitingListeners: number,
}

type DropReason =
	"MalformedPacket"
	| "EarlyUnreliable"
	| "PacketBudget"
	| "ByteBudget"
	| "MessageBudget"
	| "DecodeBudget"
	| "InstanceDecodeBudget"

-- What came from one player.
type PlayerCounts = {
	Received: Counters.Traffic,
	DroppedPackets: Counters.Counts,
	RateLimited: Counters.Counts,
	Overloaded: Counters.Counts,
}

type SessionState = "AwaitingHello" | "Accepted" | "Ready" | "Refused" | "Closed"

type Session = {
	Player: Player,
	State: SessionState,
	Outbox: Outbox.Outbox?,
	-- Batched unreliable messages for this player alone, made on the first one.
	Batch: Batch.Batch?,
	FrameBytes: number,
	Slots: Dispatch.Slots,
	-- The four budgets are token buckets that refill together, so a packet reads the
	-- clock into them once.
	RefilledAt: number,
	PacketTokens: number,
	ByteTokens: number,
	MessageTokens: number,
	DecodeTokens: number,
	Rates: { [number]: Bucket.Bucket },
	Counts: PlayerCounts,
}

local FRAME_HEADER = 4
-- What a reply's payload starts with, the call number and the status, and what the two cost
-- to decode.
local REPLY_HEADER = 5
local REPLY_HEADER_COST = 2
-- The statuses of a reply that carries no value.
local NO_HANDLER = 1
local HANDLER_ERROR = 2
local RATE_LIMITED = 3
local OVERLOADED = 4
-- The reasons by name, for code that would rather not spell a string. Each is the string
-- itself, so comparing with either form works.
local ERROR = table.freeze({
	NotReady = "NotReady" :: "NotReady",
	Closed = "Closed" :: "Closed",
	Disconnected = "Disconnected" :: "Disconnected",
	QueueFull = "QueueFull" :: "QueueFull",
	TooLarge = "TooLarge" :: "TooLarge",
	Partial = "Partial" :: "Partial",
})
local FIRST_MESSAGE_ID = 16
local HELLO = 0
local WELCOME = 1
local REFUSE = 2
local READY = 3
local BYE = 4
local HELLO_PAYLOAD = 17
local REFUSE_PROTOCOL_MISMATCH = 1

local LISTENERS_PER_EVENT = 32
local QUEUE_BYTES = 1048576
local QUEUE_MESSAGES = 8192
local TOTAL_QUEUE_BYTES = 67108864
local TOTAL_QUEUE_MESSAGES = 262144
local FRAME_BYTES_PER_RECIPIENT = 131072
local FRAME_BYTES_TOTAL = 4194304
local IN_FLIGHT_PER_PLAYER = 64
local IN_FLIGHT_LISTENERS = 4096
local IN_FLIGHT_CALLBACKS = 1024

local LIMITS = Protocol.Limits
local MESSAGES = Protocol.Messages
local DECODERS = Routes.Decoders
local REFERENCES_ARRIVE = Protocol.ReferencesToServer
local RATES = Routes.Rates

-- What the frame headers of a packet are checked against, by message ID, for the messages
-- each remote carries to this side.
local RELIABLE_MIN: { [number]: number } = {}
local RELIABLE_MAX: { [number]: number } = {}
local UNRELIABLE_MIN: { [number]: number } = {}
local UNRELIABLE_MAX: { [number]: number } = {}
local MIN_COST: { [number]: number } = {}
local ARGUMENTS: { [number]: number } = {}
local IS_REQUEST: { [number]: boolean } = {}
for id, message in MESSAGES do
	if message.ReplyMaxSize then
		IS_REQUEST[id] = true
	end
	if message.FromClient then
		if message.Reliable then
			RELIABLE_MIN[id] = message.MinSize
			RELIABLE_MAX[id] = message.MaxSize
		else
			UNRELIABLE_MIN[id] = message.MinSize
			UNRELIABLE_MAX[id] = message.MaxSize
		end
		MIN_COST[id] = message.MinCost
		ARGUMENTS[id] = message.Arguments
	end
end
local FRAMES_TO_SERVER = LIMITS.FramesToServer
-- Each player's budgets. `Kept` is what an unreliable packet has to leave in a bucket, so
-- that a client's streams cannot use up what its reliable messages need.
local BUDGETS = Protocol.Budgets
local PACKET_RATE = BUDGETS.Packets.PerSecond
local PACKET_BURST = BUDGETS.Packets.Burst
local PACKETS_KEPT = BUDGETS.Packets.Kept
local BYTE_RATE = BUDGETS.Bytes.PerSecond
local BYTE_BURST = BUDGETS.Bytes.Burst
local BYTES_KEPT = BUDGETS.Bytes.Kept
local MESSAGE_RATE = BUDGETS.Messages.PerSecond
local MESSAGE_BURST = BUDGETS.Messages.Burst
local MESSAGES_KEPT = BUDGETS.Messages.Kept
local DECODE_RATE = BUDGETS.DecodeCost.PerSecond
local DECODE_BURST = BUDGETS.DecodeCost.Burst
local DECODE_KEPT = BUDGETS.DecodeCost.Kept
local INSTANCE_DECODE_RATE = Routes.InstanceDecodeCostPerSecond
local INSTANCE_DECODE_BURST = math.max(INSTANCE_DECODE_RATE, LIMITS.DecodeCostToServer)
local SCRATCH = Wire.Scratch
local clock = Link.Clock
-- A reply that carries no value is built here, apart from a frame being encoded.
local REPLY = buffer.create(FRAME_HEADER + REPLY_HEADER)

local PACKET_LIMITS = table.freeze({
	Bytes = LIMITS.ReliablePacketToClient,
	Frames = LIMITS.FramesToClient,
	Cost = LIMITS.DecodeCostToClient,
}) :: Outbox.PacketLimits
local BATCH_BYTES = LIMITS.UnreliablePacket
local BATCH_FRAMES = LIMITS.FramesToClient
local BATCH_COST = LIMITS.DecodeCostToClient

local state: State = "Created"
local folder: Link.Scope? = nil
local reliable: Link.Reliable? = nil
local unreliable: Link.Unreliable? = nil
local connections: { Link.Connection } = {}

local sessions: { [Player]: Session } = {}
local sessionCount = 0
-- Sessions that are `Ready`, in the order they became ready.
local readySessions: { Session } = {}
-- The same sessions as a line that goes round, and whose turn is first in it. Its end is just
-- before that one.
local flushLine: { Session } = {}
local flushCursor = 1
local flushing = false
-- Batched unreliable messages for every player that is ready when they are sent.
local sharedBatch = Batch.new(BATCH_BYTES, false)
local totalQueueBytes = 0
local totalQueueMessages = 0
local frameBytesLeft = FRAME_BYTES_TOTAL

local instanceDecodeTokens = 0
local instanceRefilledAt = 0
local listenerSlots = Dispatch.NewSlots(IN_FLIGHT_LISTENERS, clock)
local callbackSlots = Dispatch.NewSlots(IN_FLIGHT_CALLBACKS, clock)
local listeners: { [number]: Dispatch.List } = {}
local readyCallbacks = Dispatch.Empty
local refusedCallbacks = Dispatch.Empty

-- What `counters` adds up, with what each session has counted.
local sent = Counters.NewTraffic()
local flushes = Counters.NewFlushes()
local peakQueue = { Bytes = 0, Messages = 0 }
local noListener: Counters.Counts = {}
local queueFull: Counters.Counts = {}
local failedListeners: Counters.Counts = {}

-- What `Begin`, `BeginAll` and `BeginList` leave for the commit that follows them.
local pendingSession: Session? = nil
local pendingTargets: { Player } = {}
local pendingSeen: { [Player]: boolean } = {}

-- The frames of the packet being received. A message of up to three arguments has them in
-- the three lists. A longer one has them in `frameValues`, from the position after its
-- `frameStarts` entry, so that its values take no table of their own.
local frameIds: { number } = {}
-- Where each frame ends. A message that continues a run has no header in front of it, and
-- its end is stored negated to say so.
local frameEnds: { number } = {}
local frameSkipped: { boolean } = {}
local frameFirst: { any } = {}
local frameSecond: { any } = {}
local frameThird: { any } = {}
local frameStarts: { number } = {}
local frameValues: { any } = {}
-- How far into `frameValues` this packet has written, so that clearing it stops there. A
-- list that grew past `VALUES_KEPT` is replaced rather than kept at that size.
local valuesUsed = 0
local frameCount = 0
-- Past this many values, clearing the whole list is cheaper than clearing them one by one.
local VALUES_CLEARED_EACH = 64
local VALUES_KEPT = 1024
-- Where delivery of those frames has got to: the frame, its listeners and the last one
-- called. `deliveries` counts the jobs started, so that a job whose listener yielded can
-- tell that another has taken over.
local deliverSession: Session? = nil
local deliverFrame = 0
local deliverList = Dispatch.Empty
local deliverEntry = 0
local deliveries = 0

local function newPlayerCounts(): PlayerCounts
	return {
		Received = Counters.NewTraffic(),
		DroppedPackets = {},
		RateLimited = {},
		Overloaded = {},
	}
end

-- What the sessions counted that are gone.
local departed = newPlayerCounts()

local function addPlayerCounts(into: PlayerCounts, from: PlayerCounts)
	into.Received.Packets += from.Received.Packets
	into.Received.Bytes += from.Received.Bytes
	into.Received.Messages += from.Received.Messages
	Counters.Merge(into.DroppedPackets, from.DroppedPackets)
	Counters.Merge(into.RateLimited, from.RateLimited)
	Counters.Merge(into.Overloaded, from.Overloaded)
end

-- Between two flushes the queues only grow, except when one is discarded, so looking before
-- either sees the most they held.
local function noteQueues()
	peakQueue.Bytes = math.max(peakQueue.Bytes, totalQueueBytes)
	peakQueue.Messages = math.max(peakQueue.Messages, totalQueueMessages)
end

-- Counts a packet that was dropped, by reason and sender.
local function reject(session: Session, reason: DropReason)
	Counters.Add(session.Counts.DroppedPackets, reason)
	Report.Count(`{reason} from {session.Player.UserId}`)
end

local function stateError(): SendError?
	if state == "Ready" then
		return nil
	elseif state == "Created" or state == "Starting" then
		return "NotReady"
	end
	return "Closed"
end

local function sessionError(session: Session?): SendError?
	if not session then
		return "Disconnected"
	elseif session.State == "Ready" then
		return nil
	elseif session.State == "Closed" then
		return "Disconnected"
	end
	return "NotReady"
end

local function sendControl(player: Player, id: number, reason: number?)
	local remote = reliable
	if not remote then
		return
	end
	local packet = buffer.create(if reason then FRAME_HEADER + 1 else FRAME_HEADER)
	buffer.writeu16(packet, 0, id)
	if reason then
		buffer.writeu16(packet, 2, 1)
		buffer.writeu8(packet, FRAME_HEADER, reason)
	end
	remote:FireClient(player, packet)
end

local function discardQueue(session: Session)
	local outbox = session.Outbox
	if outbox then
		noteQueues()
		totalQueueBytes -= Outbox.Bytes(outbox)
		totalQueueMessages -= outbox.Messages
		session.Outbox = nil
	end
	session.Batch = nil
end

local function leaveReady(session: Session)
	local index = table.find(readySessions, session)
	if index then
		table.remove(readySessions, index)
		local place = table.find(flushLine, session) :: number
		table.remove(flushLine, place)
		if place < flushCursor then
			flushCursor -= 1
		end
		-- Past the last recipient is the first one's turn, not that of whoever joins next.
		if flushCursor > #flushLine then
			flushCursor = 1
		end
	end
	discardQueue(session)
end

local function createSession(player: Player)
	if sessions[player] then
		return
	end
	local now = clock()
	sessions[player] = {
		Player = player,
		State = "AwaitingHello",
		Outbox = nil,
		Batch = nil,
		FrameBytes = FRAME_BYTES_PER_RECIPIENT,
		Slots = Dispatch.NewSlots(IN_FLIGHT_PER_PLAYER, clock),
		RefilledAt = now,
		PacketTokens = PACKET_BURST,
		ByteTokens = BYTE_BURST,
		MessageTokens = MESSAGE_BURST,
		DecodeTokens = DECODE_BURST,
		Rates = {},
		Counts = newPlayerCounts(),
	}
	sessionCount += 1
end

local function retireSession(player: Player)
	local session = sessions[player]
	if not session then
		return
	end
	sessions[player] = nil
	sessionCount -= 1
	addPlayerCounts(departed, session.Counts)
	leaveReady(session)
	session.State = "Closed"
	table.clear(session.Rates)
	if pendingSession == session then
		pendingSession = nil
	end
	table.clear(pendingTargets)
	table.clear(pendingSeen)
end

local function runCallbacks(list: Dispatch.List, session: Session, expected: SessionState, ...: any)
	local player = session.Player
	for _, entry in list do
		if state ~= "Ready" or sessions[player] ~= session or session.State ~= expected then
			return
		end
		if entry.Connected and not Dispatch.Run(entry, callbackSlots, player, ...) then
			Counters.Add(session.Counts.Overloaded, entry.Source)
			Report.Count("Overloaded")
		end
	end
end

local function refuse(session: Session)
	session.State = "Refused"
	sendControl(session.Player, REFUSE, REFUSE_PROTOCOL_MISMATCH)
	runCallbacks(refusedCallbacks, session, "Refused", "ProtocolMismatch")
end

-- Handles a packet whose first frame has a control ID. Returns false when it is not a
-- control packet this session may send now.
local function receiveControl(session: Session, packet: buffer, size: number): boolean
	local id = buffer.readu16(packet, 0)
	local length = buffer.readu16(packet, 2)
	if size ~= FRAME_HEADER + length then
		return false
	end

	if id == HELLO then
		if session.State ~= "AwaitingHello" or length < 1 or length > 255 then
			return false
		end
		if buffer.readu8(packet, FRAME_HEADER) ~= Protocol.WireVersion then
			refuse(session)
			return true
		end
		if length ~= HELLO_PAYLOAD then
			return false
		end
		if buffer.readstring(packet, FRAME_HEADER + 1, 16) ~= Protocol.Fingerprint then
			refuse(session)
			return true
		end
		session.State = "Accepted"
		sendControl(session.Player, WELCOME)
		return true
	elseif id == READY then
		if session.State ~= "Accepted" or length ~= 0 then
			return false
		end
		session.State = "Ready"
		session.Outbox = Outbox.new()
		table.insert(readySessions, session)
		-- Behind everyone who waits for a turn.
		if flushCursor == 1 then
			table.insert(flushLine, session)
		else
			table.insert(flushLine, flushCursor, session)
			flushCursor += 1
		end
		runCallbacks(readyCallbacks, session, "Ready")
		return true
	elseif id == BYE then
		if (session.State ~= "Accepted" and session.State ~= "Ready") or length ~= 0 then
			return false
		end
		leaveReady(session)
		session.State = "Closed"
		table.clear(session.Rates)
		return true
	end
	return false
end

-- `minCost` is what the frames cost before any value in them is read. It is charged at
-- once, so a packet over a limit is refused before the first decoder runs.
local function decodeFrames(packet: buffer, count: number, minCost: number)
	Wire.Charge(minCost)
	local offset = 0
	local lastId = -1
	local decoder: any = nil
	local few = false
	local valuesStart = 0
	for index = 1, count do
		local id = frameIds[index]
		local frameEnd = frameEnds[index]
		local start = offset + FRAME_HEADER
		if frameEnd < 0 then
			frameEnd = -frameEnd
			start = offset
		end
		if id ~= lastId then
			lastId = id
			decoder = DECODERS[id]
			few = ARGUMENTS[id] <= 3
		end
		if few then
			local finish, first, second, third = decoder(packet, start, frameEnd)
			if finish ~= frameEnd then
				Wire.Fail()
			end
			frameFirst[index] = first
			frameSecond[index] = second
			frameThird[index] = third
		else
			frameStarts[index] = valuesStart
			valuesUsed = valuesStart + ARGUMENTS[id]
			local finish = decoder(packet, start, frameEnd, frameValues, valuesStart)
			if finish ~= frameEnd then
				Wire.Fail()
			end
			valuesStart = valuesUsed
		end
		offset = frameEnd
	end
end

local function decodeProblem(problem: unknown): unknown
	if problem == Wire.Malformed or problem == Wire.OverCost then
		return problem
	end
	return debug.traceback(tostring(problem), 2)
end

-- The call number of a request, which is the first value its decoder returns.
local function callOf(index: number): number
	if ARGUMENTS[frameIds[index]] <= 3 then
		return frameFirst[index]
	end
	return frameValues[frameStarts[index] + 1]
end

-- Queues a reply that carries a status and no value. A reply that finds the queue full is
-- dropped, and its caller stops waiting at its timeout.
local function replyFailure(session: Session, id: number, call: number, status: number)
	local outbox = session.Outbox
	if not outbox then
		-- A listener called before for the same packet ended the session.
		return
	end
	local size = FRAME_HEADER + REPLY_HEADER
	if
		outbox.Tail - outbox.Head + size > QUEUE_BYTES
		or outbox.Messages >= QUEUE_MESSAGES
		or totalQueueBytes + size > TOTAL_QUEUE_BYTES
		or totalQueueMessages >= TOTAL_QUEUE_MESSAGES
	then
		local name = MESSAGES[id].Name
		Counters.Add(queueFull, name)
		return Report.Count(`{name} found a full queue`)
	end
	buffer.writeu16(REPLY, 0, id)
	buffer.writeu16(REPLY, 2, REPLY_HEADER)
	buffer.writeu32(REPLY, 4, call)
	buffer.writeu8(REPLY, 8, status)
	Outbox.Push(outbox, REPLY, size, REPLY_HEADER_COST)
	totalQueueBytes += size
	totalQueueMessages += 1
end

-- Calls the listeners of the frames that are left, in a thread of the dispatcher's. When a
-- listener yields, `receive` starts another job on the rest, and this one ends when that
-- listener returns.
local function deliver()
	local mine = deliveries
	local session = deliverSession :: Session
	local player = session.Player
	local slots = listenerSlots
	local playerSlots = session.Slots
	local index = deliverFrame
	local list = deliverList
	local position = deliverEntry
	local arguments = if #list > 0 then ARGUMENTS[frameIds[index]] else 0
	while true do
		position += 1
		local entry = list[position]
		if not entry then
			-- This frame has no listener left to call.
			index += 1
			if index > frameCount then
				break
			end
			local id = frameIds[index]
			if frameSkipped[index] then
				if IS_REQUEST[id] then
					replyFailure(session, id, callOf(index), RATE_LIMITED)
				end
				continue
			end
			list = listeners[id] or Dispatch.Empty
			if #list == 0 then
				if state ~= "Ready" or sessions[player] ~= session or session.State ~= "Ready" then
					-- `Destroy` removes the listeners, and what is left of the packet had some.
					break
				end
				local name = MESSAGES[id].Name
				Counters.Add(noListener, name)
				if IS_REQUEST[id] then
					Report.Count(`{name} had no handler`)
					replyFailure(session, id, callOf(index), NO_HANDLER)
				else
					Report.Count(`{name} had no listener`)
				end
			end
			position = 0
			arguments = ARGUMENTS[id]
			continue
		end
		if state ~= "Ready" or sessions[player] ~= session or session.State ~= "Ready" then
			break
		end
		if not entry.Connected then
			if IS_REQUEST[frameIds[index]] then
				replyFailure(session, frameIds[index], callOf(index), NO_HANDLER)
			end
			continue
		end
		if
			(slots.Count >= slots.Limit and not Dispatch.Reclaim(slots))
			or (playerSlots.Count >= playerSlots.Limit and not Dispatch.Reclaim(playerSlots))
		then
			Counters.Add(session.Counts.Overloaded, entry.Source)
			Report.Count("Overloaded")
			if IS_REQUEST[frameIds[index]] then
				replyFailure(session, frameIds[index], callOf(index), OVERLOADED)
			end
			continue
		end
		slots.Count += 1
		playerSlots.Count += 1
		deliverFrame = index
		deliverList = list
		deliverEntry = position
		local callback: any = entry.Callback
		local traceback: any = debug.traceback
		local ok, problem
		if arguments == 3 then
			ok, problem = xpcall(
				callback,
				traceback,
				player,
				frameFirst[index],
				frameSecond[index],
				frameThird[index]
			)
		elseif arguments == 1 then
			ok, problem = xpcall(callback, traceback, player, frameFirst[index])
		elseif arguments == 2 then
			ok, problem = xpcall(callback, traceback, player, frameFirst[index], frameSecond[index])
		elseif arguments == 0 then
			ok, problem = xpcall(callback, traceback, player)
		else
			local first = frameStarts[index] + 1
			ok, problem = xpcall(
				callback,
				traceback,
				player,
				table.unpack(frameValues, first, first + arguments - 1)
			)
		end
		slots.Count -= 1
		playerSlots.Count -= 1
		if not ok then
			Dispatch.Failed(entry, problem)
		end
		if deliveries ~= mine then
			local thread = coroutine.running()
			slots.Waiting[thread] = nil
			playerSlots.Waiting[thread] = nil
			return
		end
	end
	deliverFrame = frameCount
	deliverList = Dispatch.Empty
end

-- Counts the messages of an accepted packet that were over their rate. Before any listener
-- runs, because one can end the session, and nothing is counted for it after that.
local function countLimited(session: Session, frames: number)
	for index = 1, frames do
		if frameSkipped[index] then
			local name = MESSAGES[frameIds[index]].Name
			Counters.Add(session.Counts.RateLimited, name)
			Report.Count(`{name} was over its rate`)
		end
	end
end

local function spendDecode(session: Session, playerCost: number, instanceCost: number)
	session.DecodeTokens = math.max(0, session.DecodeTokens - playerCost)
	instanceDecodeTokens = math.max(0, instanceDecodeTokens - instanceCost)
end

local function receive(
	player: Player,
	isReliable: boolean,
	count: number,
	packet: unknown,
	references: unknown
)
	local session = sessions[player]
	if not session then
		return
	end
	local sessionState = session.State
	if sessionState == "Refused" or sessionState == "Closed" then
		return
	end
	-- A reliable packet may bring the instances its frames refer to.
	if
		count ~= 1
		and not (count == 2 and isReliable and REFERENCES_ARRIVE and type(references) == "table")
	then
		return reject(session, "MalformedPacket")
	end
	if type(packet) ~= "buffer" then
		return reject(session, "MalformedPacket")
	end
	local size = buffer.len(packet)
	if size < FRAME_HEADER then
		return reject(session, "MalformedPacket")
	end

	local now = clock()
	local elapsed = now - session.RefilledAt
	if elapsed > 0 then
		session.RefilledAt = now
		session.PacketTokens = math.min(PACKET_BURST, session.PacketTokens + elapsed * PACKET_RATE)
		session.ByteTokens = math.min(BYTE_BURST, session.ByteTokens + elapsed * BYTE_RATE)
		session.MessageTokens =
			math.min(MESSAGE_BURST, session.MessageTokens + elapsed * MESSAGE_RATE)
		session.DecodeTokens = math.min(DECODE_BURST, session.DecodeTokens + elapsed * DECODE_RATE)
	end

	local packetTokens = session.PacketTokens
	if isReliable and buffer.readu16(packet, 0) < FIRST_MESSAGE_ID then
		if not receiveControl(session, packet, size) then
			if packetTokens < 1 then
				return reject(session, "PacketBudget")
			end
			session.PacketTokens = packetTokens - 1
			reject(session, "MalformedPacket")
		end
		return
	end

	if packetTokens < (if isReliable then 1 else PACKETS_KEPT + 1) then
		return reject(session, "PacketBudget")
	end
	session.PacketTokens = packetTokens - 1
	if size > (if isReliable then LIMITS.ReliablePacketToServer else LIMITS.UnreliablePacket) then
		return reject(session, "MalformedPacket")
	end
	local byteTokens = session.ByteTokens
	if byteTokens < (if isReliable then size else BYTES_KEPT + size) then
		return reject(session, "ByteBudget")
	end
	session.ByteTokens = byteTokens - size

	if sessionState ~= "Ready" then
		-- Unreliable packets are not ordered against the client's Ready.
		return reject(
			session,
			if not isReliable and sessionState == "Accepted"
				then "EarlyUnreliable"
				else "MalformedPacket"
		)
	end

	local minSizes = if isReliable then RELIABLE_MIN else UNRELIABLE_MIN
	local maxSizes = if isReliable then RELIABLE_MAX else UNRELIABLE_MAX
	local frames = 0
	local offset = 0
	local minCost = 0
	-- A packet is often a run of one message, so what was looked up for a frame is kept
	-- for the next.
	local lastId = -1
	local minSize: number? = nil
	local maxSize = 0
	local frameCost = 0
	while offset < size do
		if size - offset < FRAME_HEADER then
			return reject(session, "MalformedPacket")
		end
		local id = buffer.readu16(packet, offset)
		local length = buffer.readu16(packet, offset + 2)
		if id ~= lastId then
			lastId = id
			minSize = minSizes[id]
			maxSize = maxSizes[id]
			frameCost = MIN_COST[id]
		end
		if not minSize or length < minSize then
			return reject(session, "MalformedPacket")
		end
		local payload = offset + FRAME_HEADER
		offset = payload + length
		if offset > size then
			return reject(session, "MalformedPacket")
		end
		if length > maxSize then
			-- Only a run is longer than its message: several payloads of one size.
			if minSize ~= maxSize or length % minSize ~= 0 then
				return reject(session, "MalformedPacket")
			end
			local joined = length / minSize
			if frames + joined > FRAMES_TO_SERVER then
				return reject(session, "MalformedPacket")
			end
			frames += 1
			frameIds[frames] = id
			payload += minSize
			frameEnds[frames] = payload
			for _ = 2, joined do
				frames += 1
				frameIds[frames] = id
				payload += minSize
				frameEnds[frames] = -payload
			end
			minCost += frameCost * joined
		else
			frames += 1
			if frames > FRAMES_TO_SERVER then
				return reject(session, "MalformedPacket")
			end
			frameIds[frames] = id
			frameEnds[frames] = offset
			minCost += frameCost
		end
	end
	local messageTokens = session.MessageTokens
	if messageTokens < (if isReliable then frames else MESSAGES_KEPT + frames) then
		return reject(session, "MessageBudget")
	end
	session.MessageTokens = messageTokens - frames
	local isLimited = false
	for index = 1, frames do
		local id = frameIds[index]
		local bucket = session.Rates[id]
		if not bucket then
			local rate = RATES[id]
			bucket = Bucket.new(rate.PerSecond, rate.Burst, now)
			session.Rates[id] = bucket
		end
		local isOver = not Bucket.Take(bucket, 1, now)
		frameSkipped[index] = isOver
		isLimited = isLimited or isOver
	end

	local sinceInstance = now - instanceRefilledAt
	if sinceInstance > 0 then
		instanceRefilledAt = now
		instanceDecodeTokens = math.min(
			INSTANCE_DECODE_BURST,
			instanceDecodeTokens + sinceInstance * INSTANCE_DECODE_RATE
		)
	end
	local playerRoom = math.floor(session.DecodeTokens)
	if not isReliable then
		playerRoom = math.max(0, playerRoom - DECODE_KEPT)
	end
	local instanceRoom = math.floor(instanceDecodeTokens)
	Wire.ResetCost(math.min(LIMITS.DecodeCostToServer, playerRoom, instanceRoom))
	if count == 2 then
		Wire.SetReferences(references :: { unknown })
	end
	local ok, problem = xpcall(decodeFrames :: any, decodeProblem, packet, frames, minCost)
	local cost = Wire.TakeCost()
	if count == 2 then
		Wire.SetReferences(nil)
	end
	if ok then
		-- The limit given to the decoders kept the cost within both buckets.
		session.DecodeTokens -= cost
		instanceDecodeTokens -= cost
		local received = session.Counts.Received
		received.Packets += 1
		received.Bytes += size
		received.Messages += frames
		if isLimited then
			countLimited(session, frames)
		end
		frameCount = frames
		deliverSession = session
		deliverFrame = 0
		deliverList = Dispatch.Empty
		repeat
			deliveries += 1
		until Dispatch.Work(deliver, listenerSlots, session.Slots)
		deliverSession = nil
	elseif problem == Wire.OverCost then
		-- The charge that was refused takes nothing from the bucket that refused it.
		local accepted = cost - Wire.LastCharge()
		if cost > LIMITS.DecodeCostToServer then
			spendDecode(session, accepted, accepted)
			reject(session, "MalformedPacket")
		elseif cost > playerRoom then
			spendDecode(session, accepted, accepted)
			reject(session, "DecodeBudget")
		else
			spendDecode(session, cost, accepted)
			reject(session, "InstanceDecodeBudget")
		end
	else
		spendDecode(session, cost, cost)
		reject(session, "MalformedPacket")
		if problem ~= Wire.Malformed then
			Report.Count("DecoderError")
			Report.Log(`a decoder failed:\n{problem}`)
		end
	end
	-- The lists would otherwise keep what was decoded until a later packet replaced it.
	for index = 1, frames do
		frameFirst[index] = nil
		frameSecond[index] = nil
		frameThird[index] = nil
	end
	if valuesUsed > VALUES_KEPT then
		frameValues = {}
	elseif valuesUsed > VALUES_CLEARED_EACH then
		table.clear(frameValues)
	else
		for index = 1, valuesUsed do
			frameValues[index] = nil
		end
	end
	valuesUsed = 0
end

local function onReliable(player: Player, ...: unknown)
	local packet, references = ...
	receive(player, true, select("#", ...), packet, references)
end

local function onUnreliable(player: Player, ...: unknown)
	receive(player, false, select("#", ...), (...), nil)
end

-- Hands an unreliable packet of this many messages to the engine for each target.
local function fireUnreliable(targets: { Session }, packet: buffer, messages: number)
	local remote = unreliable :: Link.Unreliable
	sent.Packets += #targets
	sent.Bytes += #targets * buffer.len(packet)
	sent.Messages += #targets * messages
	if targets == readySessions and #targets > 1 and #targets == sessionCount then
		-- Every player is a target. One call costs about the same for any number of
		-- them, and a little more than `FireClient` does for one.
		remote:FireAllClients(packet)
	else
		for _, session in targets do
			remote:FireClient(session.Player, packet)
		end
	end
end

-- Sends what a batch holds, to its session or to every ready one.
local function sendBatch(batch: Batch.Batch, session: Session?)
	local messages = batch.Messages
	if messages == 0 then
		return
	end
	if session then
		local remote = unreliable :: Link.Unreliable
		sent.Packets += 1
		sent.Bytes += batch.Size
		sent.Messages += messages
		remote:FireClient(session.Player, Batch.Take(batch))
	elseif #readySessions > 0 then
		fireUnreliable(readySessions, Batch.Take(batch), messages)
	else
		Batch.Discard(batch)
	end
end

-- Adds the sealed frame to a batch. A batch never holds more than one packet: what it has
-- is sent first when the frame would not fit beside it.
local function addToBatch(batch: Batch.Batch, session: Session?, size: number, cost: number)
	if
		batch.Size + size > BATCH_BYTES
		or batch.Messages >= BATCH_FRAMES
		or batch.Cost + cost > BATCH_COST
	then
		sendBatch(batch, session)
	end
	Batch.Push(batch, SCRATCH, size, cost)
end

-- A frame that generated code encoded in a batch, from `start` to `finish`, did not fit
-- beside the frames before it. They are sent and the frame starts the next packet.
local function sendBefore(
	batch: Batch.Batch,
	session: Session?,
	start: number,
	finish: number,
	cost: number
)
	sendBatch(batch, session)
	Batch.KeepLast(batch, start, finish, cost)
end

local function overflowAll(start: number, finish: number, cost: number)
	sendBefore(sharedBatch, nil, start, finish, cost)
end

local function overflow(player: Player, start: number, finish: number, cost: number)
	local session = sessions[player]
	local batch = session and session.Batch
	if batch then
		sendBefore(batch, session, start, finish, cost)
	end
end

local function flush()
	local remote = reliable
	if state ~= "Ready" or flushing or not remote then
		return
	end
	flushing = true
	local startedAt = clock()
	local packetsBefore = sent.Packets
	noteQueues()
	sendBatch(sharedBatch, nil)
	for _, session in readySessions do
		if session.Batch then
			sendBatch(session.Batch, session)
		end
	end
	local count = #flushLine
	local index = flushCursor
	flushCursor = 1
	for _ = 1, count do
		local session = flushLine[index]
		local outbox = session.Outbox
		if outbox and outbox.Messages > 0 then
			while outbox.Messages > 0 do
				local allowance = math.min(session.FrameBytes, frameBytesLeft)
				local before = outbox.Messages
				local packet, references = Outbox.Take(outbox, PACKET_LIMITS, allowance)
				if not packet then
					break
				end
				local size = buffer.len(packet)
				local messages = before - outbox.Messages
				session.FrameBytes -= size
				frameBytesLeft -= size
				totalQueueBytes -= size
				totalQueueMessages -= messages
				sent.Packets += 1
				sent.Bytes += size
				sent.Messages += messages
				if references then
					remote:FireClient(session.Player, packet, references)
				else
					remote:FireClient(session.Player, packet)
				end
			end
			-- A message that its recipient's own allowance still holds was stopped by the shared
			-- one: this recipient was left out, and the next flush starts with it. Another one in
			-- the same frame stops there again, unless the recipient has left.
			if outbox.Messages > 0 and Outbox.NextBytes(outbox) <= session.FrameBytes then
				flushCursor = index
				break
			end
		end
		index = if index == count then 1 else index + 1
	end
	if sent.Packets > packetsBefore then
		Counters.Timed(flushes, clock() - startedAt)
	end
	flushing = false
end

local function onHeartbeat()
	frameBytesLeft = FRAME_BYTES_TOTAL
	for _, session in readySessions do
		session.FrameBytes = FRAME_BYTES_PER_RECIPIENT
	end
	if not Protocol.ManualFlush then
		flush()
	end
	-- The last message encoded, or one that failed to encode, may have left its instances.
	Wire.ClearReferences()
	Report.Flush(clock())
end

local function close()
	state = "Closing"
	sharedBatch.Open = false
	Batch.Discard(sharedBatch)
	for _, connection in connections do
		connection:Disconnect()
	end
	table.clear(connections)
	noteQueues()
	for _, session in sessions do
		addPlayerCounts(departed, session.Counts)
		session.State = "Closed"
		session.Outbox = nil
		session.Batch = nil
		table.clear(session.Rates)
	end
	table.clear(sessions)
	sessionCount = 0
	table.clear(readySessions)
	table.clear(flushLine)
	flushCursor = 1
	totalQueueBytes = 0
	totalQueueMessages = 0
	pendingSession = nil
	table.clear(pendingTargets)
	table.clear(pendingSeen)
	Wire.ClearReferences()
	for _, list in listeners do
		for _, entry in list do
			entry.Connected = false
		end
	end
	table.clear(listeners)
	for _, entry in readyCallbacks do
		entry.Connected = false
	end
	for _, entry in refusedCallbacks do
		entry.Connected = false
	end
	readyCallbacks = Dispatch.Empty
	refusedCallbacks = Dispatch.Empty
	local scope = folder
	folder = nil
	reliable = nil
	unreliable = nil
	if scope then
		Link.Close(scope)
	end
	Report.Finish()
	state = "Closed"
end

local function startSteps()
	local scope, reliableRemote, unreliableRemote =
		Link.Open(Protocol.Scope, Protocol.HasUnreliable)
	folder = scope
	reliable = reliableRemote
	table.insert(connections, reliableRemote.OnServerEvent:Connect(onReliable))
	if unreliableRemote then
		unreliable = unreliableRemote
		table.insert(connections, unreliableRemote.OnServerEvent:Connect(onUnreliable))
	end

	instanceDecodeTokens = INSTANCE_DECODE_BURST
	instanceRefilledAt = clock()
	table.insert(connections, Link.PlayerAdded:Connect(createSession))
	table.insert(connections, Link.PlayerRemoving:Connect(retireSession))
	for _, player in Link.Players() do
		createSession(player)
	end

	Link.Publish(scope)
	-- Code that reacted to the scope appearing may have destroyed the instance.
	if state ~= "Starting" then
		return
	end
	table.insert(connections, Link.Heartbeat:Connect(onHeartbeat))
	state = "Ready"
	sharedBatch.Open = true
end

local function start()
	if state ~= "Created" then
		error("Start can be called once, and not after Destroy", 2)
	end
	state = "Starting"
	local ok, problem = xpcall(startSteps :: any, debug.traceback :: any)
	if not ok then
		close()
		error(problem, 0)
	end
end

local function destroy()
	if state == "Closing" or state == "Closed" then
		return
	end
	close()
end

local function getState(): State
	return state
end

local function isReady(player: Player): boolean
	local session = sessions[player]
	return session ~= nil and session.State == "Ready"
end

local function droppedPackets(counts: Counters.Counts): DroppedPackets
	return {
		MalformedPacket = counts.MalformedPacket or 0,
		EarlyUnreliable = counts.EarlyUnreliable or 0,
		PacketBudget = counts.PacketBudget or 0,
		ByteBudget = counts.ByteBudget or 0,
		MessageBudget = counts.MessageBudget or 0,
		DecodeBudget = counts.DecodeBudget or 0,
		InstanceDecodeBudget = counts.InstanceDecodeBudget or 0,
	}
end

local function counters(): Counters
	noteQueues()
	-- A listener that calls this holds a slot and has not yielded with it.
	listenerSlots.Peak = math.max(listenerSlots.Peak, listenerSlots.Count)
	local players = newPlayerCounts()
	addPlayerCounts(players, departed)
	for _, session in sessions do
		addPlayerCounts(players, session.Counts)
	end
	return {
		SentPackets = sent.Packets,
		SentBytes = sent.Bytes,
		SentMessages = sent.Messages,
		ReceivedPackets = players.Received.Packets,
		ReceivedBytes = players.Received.Bytes,
		ReceivedMessages = players.Received.Messages,
		DroppedPackets = droppedPackets(players.DroppedPackets),
		DroppedMessages = {
			RateLimited = players.RateLimited,
			NoListener = table.clone(noListener),
			Overloaded = players.Overloaded,
			QueueFull = table.clone(queueFull),
		},
		FailedListeners = table.clone(failedListeners),
		QueuedBytes = totalQueueBytes,
		QueuedMessages = totalQueueMessages,
		PeakQueuedBytes = peakQueue.Bytes,
		PeakQueuedMessages = peakQueue.Messages,
		WaitingListeners = listenerSlots.Count,
		PeakWaitingListeners = listenerSlots.Peak,
		Flushes = flushes.Count,
		FlushSeconds = flushes.Seconds,
		PeakFlushSeconds = flushes.PeakSeconds,
	}
end

local function playerCounters(player: Player): PlayerCounters?
	local session = sessions[player]
	if not session then
		return nil
	end
	local counts = session.Counts
	local outbox = session.Outbox
	return {
		ReceivedPackets = counts.Received.Packets,
		ReceivedBytes = counts.Received.Bytes,
		ReceivedMessages = counts.Received.Messages,
		DroppedPackets = droppedPackets(counts.DroppedPackets),
		DroppedMessages = {
			RateLimited = table.clone(counts.RateLimited),
			Overloaded = table.clone(counts.Overloaded),
		},
		QueuedBytes = if outbox then Outbox.Bytes(outbox) else 0,
		QueuedMessages = if outbox then outbox.Messages else 0,
		WaitingListeners = session.Slots.Count,
	}
end

local function noop() end

local function onPlayerReady(callback: (player: Player) -> ()): () -> ()
	if state == "Closing" or state == "Closed" then
		return noop
	end
	local list, entry = Dispatch.Add(
		readyCallbacks,
		callback,
		"An OnPlayerReady callback",
		"OnPlayerReady",
		failedListeners
	)
	readyCallbacks = list
	return function()
		entry.Connected = false
		readyCallbacks = Dispatch.Remove(readyCallbacks, entry)
	end
end

local function onPlayerRefused(callback: (player: Player, reason: RefuseReason) -> ()): () -> ()
	if state == "Closing" or state == "Closed" then
		return noop
	end
	local list, entry = Dispatch.Add(
		refusedCallbacks,
		callback,
		"An OnPlayerRefused callback",
		"OnPlayerRefused",
		failedListeners
	)
	refusedCallbacks = list
	return function()
		entry.Connected = false
		refusedCallbacks = Dispatch.Remove(refusedCallbacks, entry)
	end
end

-- Registers a listener for the message with this ID. Generated modules wrap this with the
-- event's own signature.
local function on(id: number, listener: (...any) -> ()): () -> ()
	if state == "Closing" or state == "Closed" then
		return noop
	end
	local current = listeners[id] or Dispatch.Empty
	local name = MESSAGES[id].Name
	if #current >= LISTENERS_PER_EVENT then
		error(`{name} already has {LISTENERS_PER_EVENT} listeners`, 3)
	end
	local list, entry =
		Dispatch.Add(current, listener, `A listener for {name}`, name, failedListeners)
	listeners[id] = list
	return function()
		entry.Connected = false
		local latest = listeners[id]
		if latest then
			listeners[id] = Dispatch.Remove(latest, entry)
		end
	end
end

-- Writes the frame header and returns the frame's size, or nil when it is over the limit
-- for its delivery mode.
local function sealFrame(id: number, frameEnd: number): number?
	local limit = if MESSAGES[id].Reliable
		then LIMITS.ReliablePacketToClient
		else LIMITS.UnreliablePacket
	if frameEnd > limit then
		return nil
	end
	buffer.writeu16(SCRATCH, 0, id)
	buffer.writeu16(SCRATCH, 2, frameEnd - FRAME_HEADER)
	return frameEnd
end

local function copyFrame(size: number): buffer
	local packet = buffer.create(size)
	buffer.copy(packet, 0, SCRATCH, 0, size)
	return packet
end

local function enqueue(session: Session, size: number, cost: number): SendError?
	local outbox = session.Outbox
	if not outbox then
		return "NotReady"
	end
	if
		outbox.Tail - outbox.Head + size > QUEUE_BYTES
		or outbox.Messages >= QUEUE_MESSAGES
		or totalQueueBytes + size > TOTAL_QUEUE_BYTES
		or totalQueueMessages >= TOTAL_QUEUE_MESSAGES
	then
		Counters.Add(queueFull, MESSAGES[buffer.readu16(SCRATCH, 0)].Name)
		return "QueueFull"
	end
	Outbox.Push(outbox, SCRATCH, size, cost)
	totalQueueBytes += size
	totalQueueMessages += 1
	return nil
end

-- Queues the instances that the frame just queued for the session refers to.
local function attachReferences(session: Session)
	Outbox.Attach(session.Outbox :: Outbox.Outbox, Wire.References)
end

-- Gives a request its handler. The handler runs as the request's one listener, and what it
-- returns is encoded and queued for the player as the reply.
local function handle(
	id: number,
	handler: (...any) -> ...any,
	encodeReply: (b: buffer, offset: number, ...any) -> number
): () -> ()
	if state == "Closing" or state == "Closed" then
		return noop
	end
	local message = MESSAGES[id]
	local current = listeners[id]
	if current and #current > 0 then
		error(`{message.Name} already has a handler`, 3)
	end
	local replyCost = message.ReplyCost :: number
	local entry: Dispatch.Entry

	local function answer(player: Player, call: number, ...: any)
		local session = sessions[player]
		local ok, value = xpcall(handler, debug.traceback :: any, player, ...)
		if not ok then
			Dispatch.Failed(entry, value)
		end
		-- The handler may have yielded, and the player or the instance may be gone.
		if state ~= "Ready" or not session or sessions[player] ~= session then
			return
		end
		if session.State ~= "Ready" then
			return
		end
		if not ok then
			return replyFailure(session, id, call, HANDLER_ERROR)
		end
		Wire.ClearCost()
		if message.References then
			Wire.ClearReferences()
		end
		local encoded, frameEnd = pcall(encodeReply, SCRATCH, FRAME_HEADER + REPLY_HEADER, value)
		if not encoded then
			-- What the handler returned is not what the schema says it returns.
			Dispatch.Failed(entry, frameEnd)
			return replyFailure(session, id, call, HANDLER_ERROR)
		end
		buffer.writeu16(SCRATCH, 0, id)
		buffer.writeu16(SCRATCH, 2, frameEnd - FRAME_HEADER)
		buffer.writeu32(SCRATCH, 4, call)
		buffer.writeu8(SCRATCH, 8, 0)
		if enqueue(session, frameEnd, replyCost + Wire.Cost()) then
			Report.Count(`{message.Name} found a full queue`)
		elseif message.References then
			attachReferences(session)
		end
	end

	local list, added = Dispatch.Add(
		Dispatch.Empty,
		answer,
		`The handler for {message.Name}`,
		message.Name,
		failedListeners
	)
	entry = added
	listeners[id] = list
	return function()
		entry.Connected = false
		if listeners[id] == list then
			listeners[id] = nil
		end
	end
end

-- The first half of a send to one player. The generated `Fire` encodes between this and
-- `Commit`, so a call on an instance that is not ready never reaches validation.
local function begin(player: Player): SendError?
	local reason: SendError? = stateError()
	if reason then
		return reason
	end
	local session = sessions[player]
	reason = sessionError(session)
	if reason then
		return reason
	end
	pendingSession = session
	return nil
end

-- Sends the frame that generated code encoded in the scratch buffer. `cost` is its decode
-- cost.
local function commit(id: number, frameEnd: number, cost: number): (boolean, SendError?)
	local session = pendingSession
	pendingSession = nil
	if not session or session.State ~= "Ready" then
		return false, "Disconnected"
	end
	local size = sealFrame(id, frameEnd)
	if not size then
		return false, "TooLarge"
	end
	local message = MESSAGES[id]
	if message.Reliable then
		local reason: SendError? = enqueue(session, size, cost)
		if reason then
			return false, reason
		end
		if message.References then
			attachReferences(session)
		end
	elseif message.Batched then
		local batch = session.Batch or Batch.new(BATCH_BYTES, true)
		session.Batch = batch
		addToBatch(batch, session, size, cost)
	else
		local remote = unreliable :: Link.Unreliable
		sent.Packets += 1
		sent.Bytes += size
		sent.Messages += 1
		remote:FireClient(session.Player, copyFrame(size))
	end
	return true, nil
end

-- The batch a generated `Fire` encodes into, for a player that can be sent to.
local function batchFor(player: Player): (Batch.Batch?, SendError?)
	local reason: SendError? = stateError()
	if reason then
		return nil, reason
	end
	local session = sessions[player]
	reason = sessionError(session)
	if reason then
		return nil, reason
	end
	local batch = session.Batch
	if not batch then
		batch = Batch.new(BATCH_BYTES, true)
		session.Batch = batch
	end
	return batch, nil
end

-- Offers the sealed frame to each session in turn.
local function offer(
	targets: { Session },
	id: number,
	size: number,
	cost: number
): (boolean, MultiSendError?, SendFailures?)
	local message = MESSAGES[id]
	local failed: SendFailures? = nil
	if message.Reliable then
		for _, session in targets do
			local reason: SendError? = enqueue(session, size, cost)
			if reason then
				failed = failed or {}
				(failed :: SendFailures)[session.Player] = reason
			elseif message.References then
				attachReferences(session)
			end
		end
	elseif #targets == 0 then
		return true, nil, nil
	elseif not message.Batched then
		fireUnreliable(targets, copyFrame(size), 1)
	else
		for _, session in targets do
			local batch = session.Batch or Batch.new(BATCH_BYTES, true)
			session.Batch = batch
			addToBatch(batch, session, size, cost)
		end
	end
	if failed then
		return false, "Partial", failed
	end
	return true, nil, nil
end

local function commitAll(
	id: number,
	frameEnd: number,
	cost: number
): (boolean, MultiSendError?, SendFailures?)
	local message = MESSAGES[id]
	if message.Batched then
		-- One batch for everyone, which goes to the players that are ready when it is
		-- sent.
		local size = sealFrame(id, frameEnd)
		if not size then
			return false, "TooLarge", nil
		end
		addToBatch(sharedBatch, nil, size, cost)
		return true, nil, nil
	end

	local size = sealFrame(id, frameEnd)
	if not size then
		return false, "TooLarge", nil
	end
	return offer(readySessions, id, size, cost)
end

-- The players that are ready, without one of them.
local function except(excluded: Player): { Player }
	if not Link.IsPlayer(excluded) then
		Wire.Invalid("Except", "a Player", excluded)
	end
	local players = table.create(#readySessions) :: { Player }
	for _, session in readySessions do
		if session.Player ~= excluded then
			table.insert(players, session.Player)
		end
	end
	return players
end

local function beginList(players: Recipients): SendError?
	local reason: SendError? = stateError()
	if reason then
		return reason
	end
	table.clear(pendingTargets)
	table.clear(pendingSeen)
	local list: any = players
	-- Checked first, because a metatable's functions would run while the list is read.
	if type(list) == "table" and getmetatable(list) ~= nil then
		Wire.Invalid("FireList", "an array or a set without a metatable", list)
	end
	if type(list) == "table" and list[1] == nil and next(list) ~= nil then
		-- A set: its keys are the players, whatever their values.
		for player: Player in list do
			if not Link.IsPlayer(player) then
				table.clear(pendingTargets)
				Wire.Invalid("FireList key", "a Player", player)
			end
			table.insert(pendingTargets, player)
		end
		return nil
	end
	local count = Wire.ArrayLength("FireList", list, 0, math.huge, "an array of players")
	for index = 1, count do
		local player: Player = list[index]
		if not Link.IsPlayer(player) then
			table.clear(pendingTargets)
			table.clear(pendingSeen)
			Wire.Invalid(`FireList player {index}`, "a Player", player)
		end
		if not pendingSeen[player] then
			pendingSeen[player] = true
			table.insert(pendingTargets, player)
		end
	end
	table.clear(pendingSeen)
	return nil
end

local function commitList(
	id: number,
	frameEnd: number,
	cost: number
): (boolean, MultiSendError?, SendFailures?)
	local size = sealFrame(id, frameEnd)
	if not size then
		table.clear(pendingTargets)
		return false, "TooLarge", nil
	end
	local failed: SendFailures? = nil
	local targets = table.create(#pendingTargets) :: { Session }
	for _, player in pendingTargets do
		local session = sessions[player]
		local reason: SendError? = sessionError(session)
		if reason then
			failed = failed or {}
			(failed :: SendFailures)[player] = reason
		else
			table.insert(targets, session)
		end
	end
	table.clear(pendingTargets)

	local _, _, refused = offer(targets, id, size, cost)
	if refused then
		failed = failed or {}
		for player, reason: SendError in refused do
			(failed :: SendFailures)[player] = reason
		end
	end
	if failed then
		return false, "Partial", failed
	end
	return true, nil, nil
end

return table.freeze({
	Start = start,
	Destroy = destroy,
	Flush = flush,
	State = getState,
	IsReady = isReady,
	Except = except,
	Error = ERROR,
	Counters = counters,
	PlayerCounters = playerCounters,
	OnPlayerReady = onPlayerReady,
	OnPlayerRefused = onPlayerRefused,
	On = on,
	Handle = handle,
	StateError = stateError,
	SharedBatch = sharedBatch,
	BatchFor = batchFor,
	Overflow = overflow,
	OverflowAll = overflowAll,
	Begin = begin,
	Commit = commit,
	CommitAll = commitAll,
	BeginList = beginList,
	CommitList = commitList,
})
