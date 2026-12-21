--!strict

local RunService = game:GetService("RunService")
local ScriptContext = game:GetService("ScriptContext")
local Stats = game:GetService("Stats")
local Workspace = game:GetService("Workspace")

local Control = require(script.Parent.Control)
local Junk = require(script.Parent.Junk)
local Messages = require(script.Parent.Messages)
local ReceiveTimer = require(script.Parent.ReceiveTimer)
local Samples = require(script.Parent.Samples)
local Subject = require(script.Parent.Subject)
local Workloads = require(script.Parent.Workloads)

-- One side of a run. It sends this side's streams, counts what arrives, and records how long
-- the subject spent sending and receiving in each tick. The server and each client own one.
--
-- Traffic is defined per tick, not per second: a stream sends the same messages in the same
-- ticks whatever the machine, and the measured period is a number of ticks. Two subjects that
-- ran the same workload were therefore offered exactly the same messages.

type MessageName = Messages.MessageName
type Counts = { [string]: number }
type Logs = { [string]: { number } }

type ActiveStream = {
	Message: MessageName,
	Reliable: boolean,
	PerTarget: boolean,
	PerSecond: number,
	Burst: number,
	WarmupOnly: boolean,
	-- Messages sent since the counters were last cleared. Also the index of the last one.
	Index: number,
	-- Messages sent at the stream's rate in the current phase.
	PhaseSent: number,
	Build: Messages.Builder,
	Fire: (...any) -> (),
}
type Sender = {
	-- Reliable messages delivered from this sender, by message.
	Delivered: Counts,
	Times: { number },
	Counts: Logs,
}
type Malformed = {
	Remote: RemoteEvent,
	PerSecond: number,
	PhaseSent: number,
	Index: number,
	Pool: { buffer },
}

export type SenderResult = {
	Delivered: Counts,
	Times: { number },
	Counts: Logs,
}
-- Offered, Sent and MalformedSent cover the measured ticks. Delivered, Digest, Packets,
-- BufferBytes, MaxPacketBytes and ScriptErrors cover everything from Armed to Idle, which is
-- when the measured traffic arrives.
export type Result = {
	Offered: Counts,
	Delivered: Counts,
	Digest: Counts,
	-- Messages sent per stream, by message.
	Sent: Counts,
	-- Seconds per tick.
	Send: Samples.Summary,
	Receive: Samples.Summary,
	-- Ticks that a frame longer than a tick left no time for.
	MissedTicks: number,
	HandlerOrder: ReceiveTimer.Order,
	ListenersOutside: number,
	Unmatched: number,
	Packets: number,
	BufferBytes: number,
	MaxPacketBytes: number,
	MalformedSent: number,
	ScriptErrors: number,
	MeasureSeconds: number,
	MemoryStartKb: number,
	MemoryEndKb: number,
	SendKbps: number,
	ReceiveKbps: number,
	SentTimes: { number },
	SentCounts: Logs,
	Senders: { [string]: SenderResult },
}
export type Endpoint = {
	Side: Messages.Side,
	Loaded: Subject.Loaded,
	LoadSeconds: number,
	Remotes: { Subject.Remote },
	Timer: ReceiveTimer.ReceiveTimer,
	Bracketed: boolean,
	Targets: { Player },
	Phase: Control.Phase,
	PhaseTicks: number,

	Streams: { ActiveStream },
	Malformed: Malformed?,
	-- Distinct valid packets seen during warmup, as strings. Kept only for a workload that
	-- truncates them.
	Capture: { string }?,
	Offered: Counts,
	Delivered: Counts,
	Digest: Counts,
	Senders: { [any]: Sender },
	ListenersOutside: number,
	MalformedSent: number,
	ScriptErrors: number,

	MeasureTicks: number,
	-- True once the measured ticks have run, or the next phase has cut them short.
	MeasureDone: boolean,
	OnMeasureDone: (() -> ())?,
	MeasureStartedAt: number,
	MeasureSeconds: number,
	MissedTicks: number,
	SendSamples: { number },
	ReceiveSamples: { number },
	SentTimes: { number },
	SentCounts: Logs,
	PacketsAtStart: number,
	BytesAtStart: number,
	MemoryStartKb: number,
	MemoryEndKb: number,
	RateSamples: number,
	SendKbpsTotal: number,
	ReceiveKbpsTotal: number,
}

local SERVER_KEY = "Server"
-- Studio runs Heartbeat at the display's rate, which can be several times a live server's 60.
-- Traffic is sent and flushed on a fixed tick instead, so that batch sizes and the samples per
-- tick mean the same thing on every machine. The margin lets a Heartbeat that arrives a little
-- early count as a tick. What it borrows is paid back, so the rate stays 60.
local TICKS_PER_SECOND = 60
local TICK_SECONDS = 1 / TICKS_PER_SECOND
local TICK_MARGIN_SECONDS = 0.002
local CAPTURE_LIMIT = 8

local function zeroCounts(): Counts
	local counts: Counts = {}
	for _, name in Messages.Order do
		counts[name] = 0
	end
	return counts
end

local function senderOf(self: Endpoint, key: any): Sender
	local sender = self.Senders[key]
	if sender == nil then
		local delivered: Counts = {}
		local counts: Logs = {}
		for _, name in Messages.Order do
			local message = Messages.ByName[name]
			if message.Reliable and message.From ~= self.Side then
				delivered[name] = 0
				counts[name] = {}
			end
		end
		sender = { Delivered = delivered, Times = {}, Counts = counts }
		self.Senders[key] = sender
	end
	return sender
end

local function logArrival(self: Endpoint, key: any)
	local sender = senderOf(self, key)
	table.insert(sender.Times, Workspace:GetServerTimeNow())
	for name, counts in sender.Counts do
		table.insert(counts, sender.Delivered[name])
	end
end

local function capture(self: Endpoint, payload: any)
	local captured = self.Capture
	if captured == nil or self.Phase ~= "Warmup" or type(payload) ~= "buffer" then
		return
	end
	local text = buffer.tostring(payload)
	if #captured < CAPTURE_LIMIT and table.find(captured, text) == nil then
		table.insert(captured, text)
	end
end

local function listen(self: Endpoint, name: string)
	local reliable = Messages.ByName[name].Reliable
	local digestOf = Messages.Digest[name]
	local timer = self.Timer
	local bracketed = self.Bracketed
	-- Without a bracket there is no packet to log, so each reliable message logs itself.
	local logsItself = reliable and not bracketed

	local function record(key: any, a: any, b: any, c: any)
		if bracketed and timer.OpenedAt == nil then
			self.ListenersOutside += 1
		end
		if logsItself then
			logArrival(self, key)
		end
		if reliable then
			senderOf(self, key).Delivered[name] += 1
		end
		self.Delivered[name] += 1
		self.Digest[name] += digestOf(a, b, c)
	end

	if self.Side == "Server" then
		self.Loaded.On[name](record)
	else
		self.Loaded.On[name](function(a: any, b: any, c: any)
			record(SERVER_KEY, a, b, c)
		end)
	end
end

local function loadAsync(side: Messages.Side, subject: Subject.Subject): Endpoint
	local remotes: { Subject.Remote }
	if side == "Client" then
		remotes = Subject.WaitForRemotesAsync(subject.Remotes)
	elseif subject.OwnsRemotes then
		remotes = Subject.CreateOwnedRemotes(subject.Remotes)
	else
		remotes = Subject.CreateRemotes(subject.Remotes)
	end
	local order: ReceiveTimer.Order = if #remotes > 0
		then ReceiveTimer.DetectOrderAsync()
		else "Unknown"

	local self: Endpoint
	local function onPacket(sender: Player?, reliable: boolean, payload: any)
		if reliable then
			logArrival(self, sender or SERVER_KEY)
			capture(self, payload)
		end
	end
	local timer = ReceiveTimer.new(side, order, onPacket)
	for _, remote in remotes do
		ReceiveTimer.ConnectBefore(timer, remote)
	end

	local startedAt = os.clock()
	local loaded = subject.Load()
	local loadSeconds = os.clock() - startedAt
	-- Starting is not part of the load time: on a client it waits for the server.
	if loaded.StartAsync then
		loaded.StartAsync()
	end

	for _, remote in remotes do
		ReceiveTimer.ConnectAfter(timer, remote)
	end

	local created: Endpoint = {
		Side = side,
		Loaded = loaded,
		LoadSeconds = loadSeconds,
		Remotes = remotes,
		Timer = timer,
		Bracketed = #remotes > 0,
		Targets = {},
		Phase = "Idle",
		PhaseTicks = 0,

		Streams = {},
		Malformed = nil,
		Capture = nil,
		Offered = zeroCounts(),
		Delivered = zeroCounts(),
		Digest = zeroCounts(),
		Senders = {},
		ListenersOutside = 0,
		MalformedSent = 0,
		ScriptErrors = 0,

		MeasureTicks = 0,
		MeasureDone = true,
		OnMeasureDone = nil,
		MeasureStartedAt = 0,
		MeasureSeconds = 0,
		MissedTicks = 0,
		SendSamples = {},
		ReceiveSamples = {},
		SentTimes = {},
		SentCounts = {},
		PacketsAtStart = 0,
		BytesAtStart = 0,
		MemoryStartKb = 0,
		MemoryEndKb = 0,
		RateSamples = 0,
		SendKbpsTotal = 0,
		ReceiveKbpsTotal = 0,
	}
	self = created

	for _, name in Messages.Order do
		if Messages.ByName[name].From ~= side then
			listen(self, name)
		end
	end
	return self
end

local function findReliableRemote(self: Endpoint): RemoteEvent?
	for _, remote in self.Remotes do
		if remote.Reliable then
			return remote.Instance :: RemoteEvent
		end
	end
	return nil
end

-- Whether this side can run the workload with the loaded subject.
local function supports(self: Endpoint, workload: Workloads.Workload): boolean
	return workload.Malformed == nil or self.Bracketed
end

-- Clears what the measured period is counted in. Nothing is in flight when this runs: the
-- senders went quiet a phase earlier.
local function clearCounts(self: Endpoint)
	self.Offered = zeroCounts()
	self.Delivered = zeroCounts()
	self.Digest = zeroCounts()
	self.Senders = {}
	self.MalformedSent = 0
	self.ScriptErrors = 0
	self.SentTimes = {}
	for _, stream in self.Streams do
		stream.Index = 0
		if stream.Reliable then
			self.SentCounts[stream.Message] = {}
		end
	end
	self.PacketsAtStart = self.Timer.Packets
	self.BytesAtStart = self.Timer.BufferBytes
	self.Timer.MaxPacketBytes = 0
end

local function addStream(self: Endpoint, stream: Workloads.Stream, warmupOnly: boolean)
	local message = Messages.ByName[stream.Message]
	if message.From ~= self.Side then
		return
	end

	local broadcast = stream.Broadcast == true
	local fire = if broadcast
		then self.Loaded.FireAll[stream.Message]
		else self.Loaded.Fire[stream.Message]
	table.insert(self.Streams, {
		Message = stream.Message,
		Reliable = message.Reliable,
		PerTarget = self.Side == "Server" and not broadcast,
		PerSecond = stream.PerSecond,
		Burst = stream.Burst or 0,
		WarmupOnly = warmupOnly,
		Index = 0,
		PhaseSent = 0,
		Build = Messages.Builder(stream.Message, stream.Variant),
		Fire = fire,
	})
end

local function prepare(self: Endpoint, workload: Workloads.Workload)
	self.Phase = "Idle"
	self.PhaseTicks = 0
	self.Streams = {}
	self.Malformed = nil
	self.Capture = nil
	self.ListenersOutside = 0
	self.MeasureTicks = 0
	self.MeasureDone = true
	self.OnMeasureDone = nil
	self.MeasureSeconds = 0
	self.MissedTicks = 0
	self.SendSamples = {}
	self.ReceiveSamples = {}
	self.SentCounts = {}
	self.MemoryStartKb = 0
	self.MemoryEndKb = 0
	self.RateSamples = 0
	self.SendKbpsTotal = 0
	self.ReceiveKbpsTotal = 0
	ReceiveTimer.TakeSeconds(self.Timer)
	self.Timer.Unmatched = 0

	for _, stream in workload.Streams do
		addStream(self, stream, false)
	end
	local seedStreams = workload.SeedStreams
	if seedStreams then
		for _, stream in seedStreams do
			addStream(self, stream, true)
		end
	end
	clearCounts(self)

	local kind = workload.Malformed
	if kind == nil then
		return
	end
	if self.Side == "Server" then
		if kind == "Truncated" then
			self.Capture = {}
		end
		return
	end
	local remote = findReliableRemote(self)
	if remote then
		self.Malformed = {
			Remote = remote,
			PerSecond = workload.MalformedPerSecond or 0,
			PhaseSent = 0,
			Index = 0,
			-- A truncating workload gets its pool from SetCorpus.
			Pool = if kind == "Random" then Junk.Random() else {},
		}
	end
end

-- The valid packets kept during warmup, for the clients to truncate.
local function takeCapture(self: Endpoint): { buffer }
	local packets: { buffer } = {}
	local captured = self.Capture
	if captured then
		for _, text in captured do
			table.insert(packets, buffer.fromstring(text))
		end
	end
	self.Capture = nil
	return packets
end

local function setCorpus(self: Endpoint, packets: { buffer })
	local malformed = self.Malformed
	if malformed then
		malformed.Pool = Junk.Truncated(packets)
	end
end

local function finishMeasure(self: Endpoint)
	if self.MeasureDone then
		return
	end
	self.MeasureDone = true
	self.MeasureSeconds = os.clock() - self.MeasureStartedAt
	self.MemoryEndKb = gcinfo()

	-- Handler time since the last tick still belongs to the measured period.
	local last = #self.ReceiveSamples
	if last > 0 then
		self.ReceiveSamples[last] += ReceiveTimer.TakeSeconds(self.Timer)
	end

	local onMeasureDone = self.OnMeasureDone
	self.OnMeasureDone = nil
	if onMeasureDone then
		onMeasureDone()
	end
end

-- For Measure, `measureTicks` is how many ticks to send and time, and `onMeasureDone` is
-- called once they have run or a later phase has cut them short.
local function setPhase(
	self: Endpoint,
	phase: Control.Phase,
	measureTicks: number?,
	onMeasureDone: (() -> ())?
)
	finishMeasure(self)

	self.Phase = phase
	self.PhaseTicks = 0
	for _, stream in self.Streams do
		stream.PhaseSent = 0
	end
	local malformed = self.Malformed
	if malformed then
		malformed.PhaseSent = 0
	end

	if phase == "Armed" then
		clearCounts(self)
	elseif phase == "Measure" then
		self.MeasureTicks = measureTicks or 0
		self.MeasureDone = false
		self.OnMeasureDone = onMeasureDone
		self.MissedTicks = 0
		self.SendSamples = {}
		self.ReceiveSamples = {}
		self.MemoryStartKb = gcinfo()
		self.MeasureStartedAt = os.clock()
		-- Handler time from before the measured period is not part of its first tick.
		ReceiveTimer.TakeSeconds(self.Timer)
	end
end

local function send(self: Endpoint, stream: ActiveStream, due: number)
	local build = stream.Build
	local fire = stream.Fire
	local index = stream.Index

	if stream.PerTarget then
		local targets = self.Targets
		for _ = 1, due do
			index += 1
			for _, player in targets do
				fire(player, build(index))
			end
		end
	else
		for _ = 1, due do
			index += 1
			fire(build(index))
		end
	end

	stream.Index = index
end

-- How many messages a rate owes by the end of a tick of the current phase. Whole numbers
-- throughout, so the schedule is the same on every machine.
local function owedBy(tick: number, perSecond: number): number
	return math.floor(tick * perSecond / TICKS_PER_SECOND)
end

local function sendStreams(self: Endpoint, tick: number, measuring: boolean): boolean
	local recipients = if self.Side == "Server" then #self.Targets else 1
	local sentReliable = false

	for _, stream in self.Streams do
		if stream.WarmupOnly and measuring then
			continue
		end
		local owed = owedBy(tick, stream.PerSecond)
		local due = owed - stream.PhaseSent
		stream.PhaseSent = owed
		if measuring and tick == 1 then
			due += stream.Burst
		end
		if due > 0 then
			send(self, stream, due)
			if measuring then
				self.Offered[stream.Message] += due * recipients
			end
			sentReliable = sentReliable or stream.Reliable
		end
	end
	return sentReliable
end

local function sendMalformed(malformed: Malformed, tick: number): number
	local pool = malformed.Pool
	if #pool == 0 then
		return 0
	end
	local owed = owedBy(tick, malformed.PerSecond)
	local due = owed - malformed.PhaseSent
	malformed.PhaseSent = owed

	for _ = 1, due do
		malformed.Index += 1
		malformed.Remote:FireServer(pool[malformed.Index % #pool + 1])
	end
	return due
end

local function sampleRates(self: Endpoint)
	self.RateSamples += 1
	self.SendKbpsTotal += Stats.DataSendKbps
	self.ReceiveKbpsTotal += Stats.DataReceiveKbps
end

local function step(self: Endpoint)
	local phase = self.Phase
	local measuring = phase == "Measure" and not self.MeasureDone
	if phase == "Idle" then
		ReceiveTimer.TakeSeconds(self.Timer)
		return
	end
	if phase ~= "Warmup" and not measuring then
		self.Loaded.Flush()
		ReceiveTimer.TakeSeconds(self.Timer)
		return
	end

	self.PhaseTicks += 1
	local tick = self.PhaseTicks
	local sentAt = Workspace:GetServerTimeNow()

	local startedAt = os.clock()
	local sentReliable = sendStreams(self, tick, measuring)
	self.Loaded.Flush()
	local sendSeconds = os.clock() - startedAt

	if sentReliable then
		table.insert(self.SentTimes, sentAt)
		for _, stream in self.Streams do
			if stream.Reliable then
				table.insert(self.SentCounts[stream.Message], stream.Index)
			end
		end
	end

	local malformed = self.Malformed
	if malformed and measuring then
		self.MalformedSent += sendMalformed(malformed, tick)
	end

	local receiveSeconds = ReceiveTimer.TakeSeconds(self.Timer)
	if measuring then
		table.insert(self.SendSamples, sendSeconds)
		table.insert(self.ReceiveSamples, receiveSeconds)
		if tick % TICKS_PER_SECOND == 0 then
			sampleRates(self)
		end
		if tick >= self.MeasureTicks then
			finishMeasure(self)
		end
	end
end

-- Starts the tick. Returns a function that stops it.
local function start(self: Endpoint): () -> ()
	local owedSeconds = 0
	local heartbeat = RunService.Heartbeat:Connect(function(deltaSeconds: number)
		owedSeconds += deltaSeconds
		if owedSeconds < TICK_SECONDS - TICK_MARGIN_SECONDS then
			return
		end
		owedSeconds -= TICK_SECONDS
		-- A frame longer than a tick cannot be made up for by sending two ticks' traffic at
		-- once, which would change the batch sizes. The ticks it covered are dropped.
		if owedSeconds >= TICK_SECONDS then
			local missed = math.floor(owedSeconds / TICK_SECONDS)
			owedSeconds -= missed * TICK_SECONDS
			if self.Phase == "Measure" and not self.MeasureDone then
				self.MissedTicks += missed
			end
		end
		step(self)
	end)
	local errors = ScriptContext.Error:Connect(function()
		self.ScriptErrors += 1
	end)

	return function()
		heartbeat:Disconnect()
		errors:Disconnect()
	end
end

local function senderKey(key: any): string
	if typeof(key) == "Instance" then
		return tostring((key :: Player).UserId)
	end
	return key
end

local function collect(self: Endpoint): Result
	local senders: { [string]: SenderResult } = {}
	for key, sender in self.Senders do
		senders[senderKey(key)] = {
			Delivered = sender.Delivered,
			Times = sender.Times,
			Counts = sender.Counts,
		}
	end
	local sent: Counts = {}
	for _, stream in self.Streams do
		sent[stream.Message] = stream.Index
	end

	local rateSamples = math.max(self.RateSamples, 1)
	return {
		Offered = self.Offered,
		Delivered = self.Delivered,
		Digest = self.Digest,
		Sent = sent,
		Send = Samples.Summarize(self.SendSamples),
		Receive = Samples.Summarize(self.ReceiveSamples),
		MissedTicks = self.MissedTicks,
		HandlerOrder = self.Timer.Order,
		ListenersOutside = self.ListenersOutside,
		Unmatched = self.Timer.Unmatched,
		Packets = self.Timer.Packets - self.PacketsAtStart,
		BufferBytes = self.Timer.BufferBytes - self.BytesAtStart,
		MaxPacketBytes = self.Timer.MaxPacketBytes,
		MalformedSent = self.MalformedSent,
		ScriptErrors = self.ScriptErrors,
		MeasureSeconds = self.MeasureSeconds,
		MemoryStartKb = self.MemoryStartKb,
		MemoryEndKb = self.MemoryEndKb,
		SendKbps = self.SendKbpsTotal / rateSamples,
		ReceiveKbps = self.ReceiveKbpsTotal / rateSamples,
		SentTimes = self.SentTimes,
		SentCounts = self.SentCounts,
		Senders = senders,
	}
end

return table.freeze({
	TicksPerSecond = TICKS_PER_SECOND,
	LoadAsync = loadAsync,
	Supports = supports,
	Prepare = prepare,
	TakeCapture = takeCapture,
	SetCorpus = setCorpus,
	SetPhase = setPhase,
	Start = start,
	Collect = collect,
})
