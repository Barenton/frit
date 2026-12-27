--!strict
-- The client's network instance: its remotes, its queue to the server and its listeners.

local Shared = game:GetService("ReplicatedStorage").Frit

local Batch = require(Shared.Runtime.Batch)
local Counters = require(Shared.Runtime.Counters)
local Dispatch = require(Shared.Runtime.Dispatch)
local Link = require(script.Parent.Link)
local Outbox = require(Shared.Runtime.Outbox)
local Pace = require(Shared.Runtime.Pace)
local Protocol = require(Shared.Protocol)
local Report = require(Shared.Runtime.Report)
local Routes = require(script.Parent.Routes)
local Wire = require(Shared.Runtime.Wire)

export type State = "Created" | "Starting" | "Ready" | "Closing" | "Closed"
export type StartError = "Timeout" | "RemoteInvalid" | "ProtocolMismatch" | "Closed"
export type ReadyError = "Timeout" | "Closed"
export type SendError = "NotReady" | "Closed" | "Disconnected" | "QueueFull" | "TooLarge"
export type RequestError =
	SendError
	| "Timeout"
	| "TooManyPending"
	| "NoHandler"
	| "HandlerError"
	| "RateLimited"
	| "Overloaded"
export type Failure = { Ok: false, Error: RequestError }
export type Result<T> = { Ok: true, Value: T } | Failure
export type Done = { Ok: true } | Failure

-- The tables with a string for a key are by the name of the message.
export type Counters = {
	SentPackets: number,
	SentBytes: number,
	SentMessages: number,
	ReceivedPackets: number,
	ReceivedBytes: number,
	ReceivedMessages: number,
	DroppedPackets: { MalformedPacket: number },
	DroppedMessages: {
		NoListener: { [string]: number },
		Overloaded: { [string]: number },
		QueueFull: { [string]: number },
		LateReply: { [string]: number },
	},
	FailedListeners: { [string]: number },
	QueuedBytes: number,
	QueuedMessages: number,
	PeakQueuedBytes: number,
	PeakQueuedMessages: number,
	WaitingListeners: number,
	PeakWaitingListeners: number,
	WaitingCalls: number,
	PeakWaitingCalls: number,
	Flushes: number,
	FlushSeconds: number,
	PeakFlushSeconds: number,
}

-- A request that is waiting for its reply.
type Call = {
	Id: number,
	Thread: thread,
	Timer: Link.Timer,
}

-- One call to `StartAsync`, from the call until it has a result.
type Startup = {
	Thread: thread,
	Waiting: boolean,
	Timer: Link.Timer?,
	AwaitingAnswer: boolean,
	Result: StartError?,
}

-- One call to `WaitUntilReadyAsync` that is still waiting.
type ReadyWaiter = {
	Thread: thread,
	Timer: Link.Timer,
}

local FRAME_HEADER = 4
-- What a reply's payload starts with, the call number and the status, and what the two cost
-- to decode.
local REPLY_HEADER = 5
local REPLY_HEADER_COST = 2
local CALL_NUMBERS = 4294967296
local PENDING_CALLS = Protocol.PendingRequests
-- What each status other than 0 tells the caller.
local STATUS_ERRORS: { RequestError } =
	table.freeze({ "NoHandler", "HandlerError", "RateLimited", "Overloaded" } :: { RequestError })
-- The reasons by name, for code that would rather not spell a string. Each is the string
-- itself, so comparing with either form works.
local ERROR = table.freeze({
	NotReady = "NotReady" :: "NotReady",
	Closed = "Closed" :: "Closed",
	Disconnected = "Disconnected" :: "Disconnected",
	QueueFull = "QueueFull" :: "QueueFull",
	TooLarge = "TooLarge" :: "TooLarge",
	Timeout = "Timeout" :: "Timeout",
	TooManyPending = "TooManyPending" :: "TooManyPending",
	NoHandler = "NoHandler" :: "NoHandler",
	HandlerError = "HandlerError" :: "HandlerError",
	RateLimited = "RateLimited" :: "RateLimited",
	Overloaded = "Overloaded" :: "Overloaded",
})
local FIRST_MESSAGE_ID = 16
local HELLO = 0
local WELCOME = 1
local REFUSE = 2
local READY = 3
local BYE = 4
local HELLO_PAYLOAD = 17

local START_DEADLINE_SECONDS = 10
local LISTENERS_PER_EVENT = 32
local QUEUE_BYTES = 1048576
local QUEUE_MESSAGES = 8192
local FRAME_BYTES = 131072
local IN_FLIGHT_LISTENERS = 256

local LIMITS = Protocol.Limits
local MESSAGES = Protocol.Messages
local DECODERS = Routes.Decoders
local REFERENCES_ARRIVE = Protocol.ReferencesToClient
local SCRATCH = Wire.Scratch

-- What the frame headers of a packet are checked against, by message ID, for the messages
-- each remote carries to this side.
local RELIABLE_MIN: { [number]: number } = {}
local RELIABLE_MAX: { [number]: number } = {}
local UNRELIABLE_MIN: { [number]: number } = {}
local UNRELIABLE_MAX: { [number]: number } = {}
local MIN_COST: { [number]: number } = {}
local ARGUMENTS: { [number]: number } = {}
local IS_REPLY: { [number]: boolean } = {}
for id, message in MESSAGES do
	if message.ReplyMaxSize then
		-- The reply to a request comes back under the request's ID: the call number, the
		-- status and, with a status of 0, the value.
		RELIABLE_MIN[id] = REPLY_HEADER
		RELIABLE_MAX[id] = message.ReplyMaxSize
		MIN_COST[id] = REPLY_HEADER_COST
		ARGUMENTS[id] = 3
		IS_REPLY[id] = true
	elseif not message.FromClient then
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

local PACKET_LIMITS = table.freeze({
	Bytes = LIMITS.ReliablePacketToServer,
	Frames = LIMITS.FramesToServer,
	Cost = LIMITS.DecodeCostToServer,
}) :: Outbox.PacketLimits
local FRAMES_TO_CLIENT = LIMITS.FramesToClient
local BUDGETS = Protocol.Budgets :: Pace.Budgets
local BATCH_BYTES = LIMITS.UnreliablePacket
-- An unreliable packet has to leave the server's buckets what they keep for reliable ones.
local BATCH_FRAMES = math.min(LIMITS.FramesToServer, BUDGETS.Messages.Burst - BUDGETS.Messages.Kept)
local BATCH_COST =
	math.min(LIMITS.DecodeCostToServer, BUDGETS.DecodeCost.Burst - BUDGETS.DecodeCost.Kept)

local state: State = "Created"
local startup: Startup? = nil
local readyWaiters: { ReadyWaiter } = {}
local reliable: Link.Reliable? = nil
local unreliable: Link.Unreliable? = nil
local connections: { Link.Connection } = {}
local helloSent = false
local byeSent = false

local outbox = Outbox.new()
-- Batched unreliable messages.
local batch = Batch.new(BATCH_BYTES, false)
local flushing = false
local pace = Pace.new(BUDGETS, PACKET_LIMITS, Link.Clock())
local frameBytesLeft = FRAME_BYTES
local listenerSlots = Dispatch.NewSlots(IN_FLIGHT_LISTENERS, Link.Clock)
local listeners: { [number]: Dispatch.List } = {}
local calls: { [number]: Call } = {}
local callCount = 0
local peakCallCount = 0
local nextCall = 0

-- What `counters` returns, with what the queues hold.
local sent = Counters.NewTraffic()
local received = Counters.NewTraffic()
local malformedPackets = 0
local flushes = Counters.NewFlushes()
local peakQueue = { Bytes = 0, Messages = 0 }
local noListener: Counters.Counts = {}
local overloaded: Counters.Counts = {}
local queueFull: Counters.Counts = {}
local lateReply: Counters.Counts = {}
local failedListeners: Counters.Counts = {}

-- The frames of the packet being received. A message of up to three arguments has them in
-- the three lists. A longer one has them in `frameValues`, from the position after its
-- `frameStarts` entry, so that its values take no table of their own.
local frameIds: { number } = {}
-- Where each frame ends. A message that continues a run has no header in front of it, and
-- its end is stored negated to say so.
local frameEnds: { number } = {}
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
local deliverFrame = 0
local deliverList = Dispatch.Empty
local deliverEntry = 0
local deliveries = 0

-- Between two flushes the queue only grows, so looking before one sees the most it held.
local function noteQueue()
	peakQueue.Bytes = math.max(peakQueue.Bytes, Outbox.Bytes(outbox))
	peakQueue.Messages = math.max(peakQueue.Messages, outbox.Messages)
end

local function reject()
	malformedPackets += 1
	Report.Count("MalformedPacket")
end

local function sendControl(id: number)
	local remote = reliable
	if not remote then
		return
	end
	local isHello = id == HELLO
	local packet = buffer.create(if isHello then FRAME_HEADER + HELLO_PAYLOAD else FRAME_HEADER)
	buffer.writeu16(packet, 0, id)
	if isHello then
		buffer.writeu16(packet, 2, HELLO_PAYLOAD)
		buffer.writeu8(packet, FRAME_HEADER, Protocol.WireVersion)
		buffer.writestring(packet, FRAME_HEADER + 1, Protocol.Fingerprint, 16)
	end
	remote:FireServer(packet)
end

local function failure(reason: RequestError): Failure
	return { Ok = false, Error = reason }
end

-- Resumes a caller that waits for the transport, unless its thread was closed meanwhile.
local function resumeCaller(thread: thread, ...: any)
	if coroutine.status(thread) == "suspended" then
		Link.Resume(thread, ...)
	end
end

-- Gives a waiting caller its result. A call is finished once: by its reply, by its timeout
-- or by the instance closing.
local function finishCall(call: number, result: Failure | { Ok: true, Value: any })
	local pending = calls[call]
	if not pending then
		return
	end
	calls[call] = nil
	callCount -= 1
	Link.Cancel(pending.Timer)
	resumeCaller(pending.Thread, result)
end

local function onCallTimeout(call: number)
	finishCall(call, failure("Timeout"))
end

local function finishReply(id: number, call: number, status: number, value: any)
	local pending = calls[call]
	if not pending or pending.Id ~= id then
		-- The caller stopped waiting before the reply came.
		Counters.Add(lateReply, MESSAGES[id].Name)
		return Report.Count("LateReply")
	end
	if status == 0 then
		finishCall(call, { Ok = true, Value = value })
	else
		finishCall(call, failure(STATUS_ERRORS[status]))
	end
end

-- Ends every wait for readiness, in the order the waits began.
local function finishReadyWaiters(reason: ReadyError?)
	local waiters = readyWaiters
	readyWaiters = {}
	for _, waiter in waiters do
		Link.Cancel(waiter.Timer)
		resumeCaller(waiter.Thread, reason == nil, reason)
	end
end

local function onReadyTimeout(waiter: ReadyWaiter)
	local index = table.find(readyWaiters, waiter)
	if index then
		table.remove(readyWaiters, index)
		resumeCaller(waiter.Thread, false, "Timeout")
	end
end

local function close()
	state = "Closing"
	batch.Open = false
	Batch.Discard(batch)
	if helloSent and not byeSent then
		byeSent = true
		sendControl(BYE)
	end
	for _, connection in connections do
		connection:Disconnect()
	end
	table.clear(connections)
	for _, list in listeners do
		for _, entry in list do
			entry.Connected = false
		end
	end
	table.clear(listeners)
	noteQueue()
	outbox = Outbox.new()
	Wire.ClearReferences()
	Link.Close()
	reliable = nil
	unreliable = nil
	Report.Finish()
	state = "Closed"
	-- A caller that goes on from here finds the instance closed.
	local waiting: { number } = {}
	for call in calls do
		table.insert(waiting, call)
	end
	table.sort(waiting)
	for _, call in waiting do
		finishCall(call, failure("Closed"))
	end
	finishReadyWaiters("Closed")
end

-- Every way startup can end comes through here, and the first one decides the result.
local function finishStartup(reason: StartError?)
	local current = startup
	if not current then
		return
	end
	startup = nil
	local timer = current.Timer
	if timer then
		Link.Cancel(timer)
	end
	Link.StopWaiting()

	if reason then
		close()
	else
		state = "Ready"
		batch.Open = true
	end
	if not reason then
		finishReadyWaiters(nil)
	end
	if current.Waiting then
		resumeCaller(current.Thread, reason == nil, reason)
	else
		current.Result = reason
	end
end

local function destroy()
	if state == "Closing" or state == "Closed" then
		return
	end
	if startup then
		finishStartup("Closed")
	else
		close()
	end
end

-- The remotes this instance found are the only ones it uses. If one goes away, startup
-- fails and a ready instance closes.
local function onRemoteLost()
	if startup then
		finishStartup("RemoteInvalid")
	else
		destroy()
	end
end

-- `minCost` is what the frames cost before any value in them is read. It is charged at
-- once, so a packet over its limit is refused before the first decoder runs.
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

-- Calls the listeners of the frames that are left, in a thread of the dispatcher's. When a
-- listener yields, `receive` starts another job on the rest, and this one ends when that
-- listener returns.
local function deliver()
	local mine = deliveries
	local slots = listenerSlots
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
			list = listeners[id] or Dispatch.Empty
			if #list == 0 then
				if state ~= "Ready" then
					-- `Destroy` ends the calls and removes the listeners, and what is left of the
					-- packet was for them.
					break
				elseif IS_REPLY[id] then
					finishReply(id, frameFirst[index], frameSecond[index], frameThird[index])
				else
					Counters.Add(noListener, MESSAGES[id].Name)
					Report.Count(`{MESSAGES[id].Name} had no listener`)
				end
			end
			position = 0
			arguments = ARGUMENTS[id]
			continue
		end
		if state ~= "Ready" then
			break
		end
		if not entry.Connected then
			continue
		end
		if slots.Count >= slots.Limit and not Dispatch.Reclaim(slots) then
			Counters.Add(overloaded, entry.Source)
			Report.Count("Overloaded")
			continue
		end
		slots.Count += 1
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
				frameFirst[index],
				frameSecond[index],
				frameThird[index]
			)
		elseif arguments == 1 then
			ok, problem = xpcall(callback, traceback, frameFirst[index])
		elseif arguments == 2 then
			ok, problem = xpcall(callback, traceback, frameFirst[index], frameSecond[index])
		elseif arguments == 0 then
			ok, problem = xpcall(callback, traceback)
		else
			local first = frameStarts[index] + 1
			ok, problem =
				xpcall(callback, traceback, table.unpack(frameValues, first, first + arguments - 1))
		end
		slots.Count -= 1
		if not ok then
			Dispatch.Failed(entry, problem)
		end
		if deliveries ~= mine then
			slots.Waiting[coroutine.running()] = nil
			return
		end
	end
	deliverFrame = frameCount
	deliverList = Dispatch.Empty
end

local sendReady: () -> ()

-- Welcome and Refuse are accepted only while startup waits for the server's answer.
local function receiveControl(packet: buffer, size: number): boolean
	local current = startup
	if not current or not current.AwaitingAnswer then
		return false
	end
	local id = buffer.readu16(packet, 0)
	local length = buffer.readu16(packet, 2)
	if size ~= FRAME_HEADER + length then
		return false
	end
	if id == WELCOME and length == 0 then
		current.AwaitingAnswer = false
		sendReady()
		return true
	elseif id == REFUSE and length == 1 then
		finishStartup("ProtocolMismatch")
		return true
	end
	return false
end

local function receive(isReliable: boolean, count: number, packet: unknown, references: unknown)
	if state ~= "Ready" and state ~= "Starting" then
		return
	end
	-- A reliable packet may bring the instances its frames refer to.
	if
		count ~= 1
		and not (count == 2 and isReliable and REFERENCES_ARRIVE and type(references) == "table")
	then
		return reject()
	end
	if type(packet) ~= "buffer" then
		return reject()
	end
	local size = buffer.len(packet)
	if size < FRAME_HEADER then
		return reject()
	end
	if isReliable and buffer.readu16(packet, 0) < FIRST_MESSAGE_ID then
		if not receiveControl(packet, size) then
			reject()
		end
		return
	end
	if
		state ~= "Ready"
		or size
			> (if isReliable then LIMITS.ReliablePacketToClient else LIMITS.UnreliablePacket)
	then
		return reject()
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
			return reject()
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
			return reject()
		end
		local payload = offset + FRAME_HEADER
		offset = payload + length
		if offset > size then
			return reject()
		end
		if length > maxSize then
			-- Only a run is longer than its message: several payloads of one size.
			if minSize ~= maxSize or length % minSize ~= 0 then
				return reject()
			end
			local joined = length / minSize
			if frames + joined > FRAMES_TO_CLIENT then
				return reject()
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
			if frames > FRAMES_TO_CLIENT then
				return reject()
			end
			frameIds[frames] = id
			frameEnds[frames] = offset
			minCost += frameCost
		end
	end
	Wire.ResetCost(LIMITS.DecodeCostToClient)
	if count == 2 then
		Wire.SetReferences(references :: { unknown })
	end
	local ok, problem = xpcall(decodeFrames :: any, decodeProblem, packet, frames, minCost)
	-- A listener may send, and an encoder's charges are not limited.
	Wire.ClearCost()
	if count == 2 then
		Wire.SetReferences(nil)
	end
	if ok then
		received.Packets += 1
		received.Bytes += size
		received.Messages += frames
		frameCount = frames
		deliverFrame = 0
		deliverList = Dispatch.Empty
		repeat
			deliveries += 1
		until Dispatch.Work(deliver, listenerSlots)
	else
		reject()
		if problem ~= Wire.Malformed and problem ~= Wire.OverCost then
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

local function onReliable(...: unknown)
	local packet, references = ...
	receive(true, select("#", ...), packet, references)
end

local function onUnreliable(...: unknown)
	receive(false, select("#", ...), (...), nil)
end

-- Sends what the batch of unreliable messages holds.
local function sendBatch()
	if batch.Messages > 0 then
		local remote = unreliable :: Link.Unreliable
		sent.Packets += 1
		sent.Bytes += batch.Size
		sent.Messages += batch.Messages
		remote:FireServer(Batch.Take(batch))
	end
end

-- A frame that generated code encoded in the batch, from `start` to `finish`, did not fit
-- beside the frames before it. They are sent and the frame starts the next packet.
local function overflow(start: number, finish: number, cost: number)
	sendBatch()
	Batch.KeepLast(batch, start, finish, cost)
end

-- Sends the batch and the queue. When it is `paced`, what the server might not take yet
-- stays queued.
local function send(paced: boolean)
	local remote = reliable
	if state ~= "Ready" or flushing or not remote then
		return
	end
	flushing = true
	local startedAt = Link.Clock()
	local packetsBefore = sent.Packets
	noteQueue()
	Pace.Refill(pace, startedAt)
	local batched = batch.Messages > 0
	sendBatch()
	while outbox.Messages > 0 do
		local limits = if paced then Pace.Next(pace) else PACKET_LIMITS
		if not limits then
			break
		end
		local before = outbox.Messages
		local cost = outbox.Cost
		local packet, references = Outbox.Take(outbox, limits, frameBytesLeft)
		if not packet then
			break
		end
		local size = buffer.len(packet)
		local messages = before - outbox.Messages
		frameBytesLeft -= size
		sent.Packets += 1
		sent.Bytes += size
		sent.Messages += messages
		Pace.Spend(pace, size, messages, cost - outbox.Cost)
		if references then
			remote:FireServer(packet, references)
		else
			remote:FireServer(packet)
		end
	end
	if batched then
		-- It takes a turn at sending, after the queue has had one. The rest of what it costs
		-- the server is not part of what is kept for the queue.
		Pace.Spend(pace, 0, 0, 0)
	end
	if sent.Packets > packetsBefore then
		Counters.Timed(flushes, Link.Clock() - startedAt)
	end
	flushing = false
end

local function flush()
	send(false)
end

-- The batch and the queue go together or wait together, so that neither keeps the other
-- from its turn at a high frame rate. A bucket that only holds one packet is enough for both.
local function pacedFlush()
	local packets = math.min(1, batch.Messages) + math.min(1, outbox.Messages)
	if packets > 0 then
		Pace.Refill(pace, Link.Clock())
		if pace.Packets >= math.min(packets, BUDGETS.Packets.Paced) then
			send(true)
		end
	end
end

local function onHeartbeat()
	frameBytesLeft = FRAME_BYTES
	if not Protocol.ManualFlush then
		pacedFlush()
	end
	-- The last message encoded, or one that failed to encode, may have left its instances.
	Wire.ClearReferences()
	Report.Flush(Link.Clock())
end

-- A remote with the right name and another class ends startup.
local function onRemoteInvalid()
	finishStartup("RemoteInvalid")
end

function sendReady()
	if not startup then
		return
	end
	local function finish()
		-- A remote that left before anything watched it told nobody.
		if not Link.InPlace() then
			finishStartup("RemoteInvalid")
			return
		end
		sendControl(READY)
		table.insert(connections, Link.Heartbeat:Connect(onHeartbeat))
		finishStartup(nil)
	end
	if not Protocol.HasUnreliable then
		finish()
		return
	end
	Link.AwaitUnreliable(Protocol.Scope, function(remote: Link.Unreliable)
		unreliable = remote
		table.insert(connections, remote.OnClientEvent:Connect(onUnreliable))
		finish()
	end, onRemoteInvalid)
end

local function beginStartup(current: Startup)
	Link.OnLost(onRemoteLost)
	Link.AwaitReliable(Protocol.Scope, function(remote: Link.Reliable)
		reliable = remote
		table.insert(connections, remote.OnClientEvent:Connect(onReliable))
		current.AwaitingAnswer = true
		helloSent = true
		sendControl(HELLO)
	end, onRemoteInvalid)
end

local function onDeadline(current: Startup)
	if startup == current then
		finishStartup("Timeout")
	end
end

local function startAsync(): (boolean, StartError?)
	if state ~= "Created" then
		error("StartAsync can be called once, and not after Destroy", 2)
	end
	state = "Starting"
	local current: Startup = {
		Thread = coroutine.running(),
		Waiting = false,
		Timer = nil,
		AwaitingAnswer = false,
		Result = nil,
	}
	startup = current
	current.Timer = Link.Delay(START_DEADLINE_SECONDS, onDeadline, current)
	beginStartup(current)

	-- Startup can finish before this point, when a remote has the wrong class.
	if startup ~= current then
		return current.Result == nil, current.Result
	end
	current.Waiting = true
	return coroutine.yield()
end

-- Yields until the instance is ready, for at most `timeoutSeconds`. It starts nothing:
-- `StartAsync` is still called once, by whoever owns the network.
local function waitUntilReadyAsync(timeoutSeconds: number): (boolean, ReadyError?)
	if
		type(timeoutSeconds) ~= "number" or not (timeoutSeconds > 0 and timeoutSeconds < math.huge)
	then
		error("WaitUntilReadyAsync needs how long to wait, in seconds, as a positive number", 2)
	end
	if state == "Ready" then
		return true, nil
	elseif state == "Closing" or state == "Closed" then
		return false, "Closed"
	end
	local waiter: ReadyWaiter = {
		Thread = coroutine.running(),
		Timer = nil :: any,
	}
	waiter.Timer = Link.Delay(timeoutSeconds, onReadyTimeout, waiter)
	table.insert(readyWaiters, waiter)
	return coroutine.yield()
end

local function getState(): State
	return state
end

local function counters(): Counters
	noteQueue()
	-- A listener that calls this holds a slot and has not yielded with it.
	listenerSlots.Peak = math.max(listenerSlots.Peak, listenerSlots.Count)
	return {
		SentPackets = sent.Packets,
		SentBytes = sent.Bytes,
		SentMessages = sent.Messages,
		ReceivedPackets = received.Packets,
		ReceivedBytes = received.Bytes,
		ReceivedMessages = received.Messages,
		DroppedPackets = { MalformedPacket = malformedPackets },
		DroppedMessages = {
			NoListener = table.clone(noListener),
			Overloaded = table.clone(overloaded),
			QueueFull = table.clone(queueFull),
			LateReply = table.clone(lateReply),
		},
		FailedListeners = table.clone(failedListeners),
		QueuedBytes = Outbox.Bytes(outbox),
		QueuedMessages = outbox.Messages,
		PeakQueuedBytes = peakQueue.Bytes,
		PeakQueuedMessages = peakQueue.Messages,
		WaitingListeners = listenerSlots.Count,
		PeakWaitingListeners = listenerSlots.Peak,
		WaitingCalls = callCount,
		PeakWaitingCalls = peakCallCount,
		Flushes = flushes.Count,
		FlushSeconds = flushes.Seconds,
		PeakFlushSeconds = flushes.PeakSeconds,
	}
end

local function noop() end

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

-- Why nothing can be sent, or nil. A generated `Fire` asks before it encodes, so a call on
-- an instance that is not ready never reaches validation.
local function stateError(): SendError?
	if state == "Ready" then
		return nil
	elseif state == "Created" or state == "Starting" then
		return "NotReady"
	end
	return "Closed"
end

-- Sends the frame that generated code encoded in the scratch buffer. `cost` is its decode
-- cost.
local function commit(id: number, frameEnd: number, cost: number): (boolean, SendError?)
	local message = MESSAGES[id]
	local limit = if message.Reliable
		then LIMITS.ReliablePacketToServer
		else LIMITS.UnreliablePacket
	if frameEnd > limit then
		return false, "TooLarge"
	end
	buffer.writeu16(SCRATCH, 0, id)
	buffer.writeu16(SCRATCH, 2, frameEnd - FRAME_HEADER)

	if message.Reliable then
		if
			outbox.Tail - outbox.Head + frameEnd > QUEUE_BYTES
			or outbox.Messages >= QUEUE_MESSAGES
		then
			Counters.Add(queueFull, message.Name)
			return false, "QueueFull"
		end
		Outbox.Push(outbox, SCRATCH, frameEnd, cost)
		if message.References then
			Outbox.Attach(outbox, Wire.References)
		end
	elseif message.Batched then
		-- The batch never holds more than one packet: what it has is sent first when
		-- this frame would not fit beside it.
		if
			batch.Size + frameEnd > BATCH_BYTES
			or batch.Messages >= BATCH_FRAMES
			or batch.Cost + cost > BATCH_COST
		then
			sendBatch()
		end
		Batch.Push(batch, SCRATCH, frameEnd, cost)
	else
		local packet = buffer.create(frameEnd)
		buffer.copy(packet, 0, SCRATCH, 0, frameEnd)
		local remote = unreliable :: Link.Unreliable
		sent.Packets += 1
		sent.Bytes += frameEnd
		sent.Messages += 1
		remote:FireServer(packet)
	end
	return true, nil
end

-- The first half of a request: a call number, or why there cannot be one.
local function beginCall(): (number?, Failure?)
	local reason: SendError? = stateError()
	if reason then
		return nil, failure(reason)
	end
	if callCount >= PENDING_CALLS then
		return nil, failure("TooManyPending")
	end
	-- Numbers count up and start again after the largest, past any that is still waiting.
	local call = nextCall
	while calls[call] do
		call = (call + 1) % CALL_NUMBERS
	end
	nextCall = (call + 1) % CALL_NUMBERS
	return call, nil
end

-- Sends the request that generated code encoded in the scratch buffer and waits for what
-- finishes it.
local function callAsync(
	id: number,
	call: number,
	frameEnd: number,
	cost: number,
	timeoutSeconds: number
): any
	local ok, reason = commit(id, frameEnd, cost)
	if not ok then
		return failure(reason :: SendError)
	end
	callCount += 1
	peakCallCount = math.max(peakCallCount, callCount)
	calls[call] = {
		Id = id,
		Thread = coroutine.running(),
		Timer = Link.Delay(timeoutSeconds, onCallTimeout, call),
	}
	return coroutine.yield()
end

return table.freeze({
	StartAsync = startAsync,
	WaitUntilReadyAsync = waitUntilReadyAsync,
	Destroy = destroy,
	Flush = flush,
	State = getState,
	Error = ERROR,
	Counters = counters,
	On = on,
	StateError = stateError,
	Batch = batch,
	Overflow = overflow,
	Commit = commit,
	BeginCall = beginCall,
	CallAsync = callAsync,
})
