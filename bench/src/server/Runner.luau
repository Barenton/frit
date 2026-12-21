--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Control = require(ReplicatedStorage.Bench.Control)
local Endpoint = require(ReplicatedStorage.Bench.Endpoint)
local Latency = require(ReplicatedStorage.Bench.Latency)
local Messages = require(ReplicatedStorage.Bench.Messages)
local Samples = require(ReplicatedStorage.Bench.Samples)
local StudioTestService = require(ReplicatedStorage.Bench.TestService)
local Session = require(script.Parent.Session)
local Workloads = require(ReplicatedStorage.Bench.Workloads)

-- Takes the clients and the server through each workload, phase by phase, and joins what both
-- sides recorded into one result per run.

export type Settings = {
	Subject: string,
	Profile: string,
	Clients: number,
	-- Workload names separated by commas. Only these are run.
	Only: string?,
	-- Where the finished report is sent with an HTTP POST, if anywhere.
	ResultsUrl: string?,
	-- The data store the finished report is written to, if any.
	ResultsStore: string?,
	-- A name for the machine the session ran on, copied into the report.
	Machine: string?,
}
type Totals = { Offered: number, Delivered: number, Digest: number }
type Churn = {
	LeavesRequested: number,
	Left: number,
	JoinsRequested: number,
	JoinsRefused: number,
	Joined: number,
	ClientsAtEnd: number,
}
export type Run = {
	Workload: string,
	Repeat: number?,
	Skipped: string?,
	-- Why the run's numbers cannot be used. Empty for a sound run.
	Problems: { string }?,
	Clients: number?,
	-- Ticks each side was asked to send and time.
	Ticks: number?,
	Server: { [string]: any }?,
	ClientSides: { { [string]: any } }?,
	Totals: { [string]: Totals }?,
	-- Seconds from the start of the sending tick to the arrival of the packet, by message and
	-- over all messages.
	Latency: { [string]: Samples.Summary }?,
	LatencyAll: Samples.Summary?,
	Churn: Churn?,
}

local REPLY_TIMEOUT_SECONDS = 15
-- Long enough for what the warmup sent to arrive before anything is counted.
local SETTLE_SECONDS = 0.5
-- Long enough for every client to start counting before anyone sends.
local ARMED_SECONDS = 0.25
-- A loaded machine runs fewer than 60 ticks a second, so the measured ticks can take longer
-- than the profile's nominal time.
local MEASURE_TIMEOUT_FACTOR = 3

local function summaryOf(result: Endpoint.Result): { [string]: any }
	return {
		Offered = result.Offered,
		Delivered = result.Delivered,
		Digest = result.Digest,
		Send = result.Send,
		Receive = result.Receive,
		MissedTicks = result.MissedTicks,
		HandlerOrder = result.HandlerOrder,
		ListenersOutside = result.ListenersOutside,
		Unmatched = result.Unmatched,
		Packets = result.Packets,
		BufferBytes = result.BufferBytes,
		MaxPacketBytes = result.MaxPacketBytes,
		MalformedSent = result.MalformedSent,
		ScriptErrors = result.ScriptErrors,
		MeasureSeconds = result.MeasureSeconds,
		MemoryStartKb = result.MemoryStartKb,
		MemoryEndKb = result.MemoryEndKb,
		SendKbps = result.SendKbps,
		ReceiveKbps = result.ReceiveKbps,
	}
end

local function appendLatencies(
	byMessage: { [string]: { number } },
	pooled: { number },
	sender: Endpoint.Result,
	receiver: Endpoint.SenderResult?
)
	if receiver == nil then
		return
	end
	for name, sentCounts in sender.SentCounts do
		local arrivalCounts = receiver.Counts[name]
		if arrivalCounts == nil then
			continue
		end

		local latencies = Latency.Match(
			{ Times = sender.SentTimes, Counts = sentCounts },
			{ Times = receiver.Times, Counts = arrivalCounts },
			receiver.Delivered[name],
			1,
			sender.Sent[name]
		)
		local all = byMessage[name]
		if all == nil then
			all = {}
			byMessage[name] = all
		end
		table.move(latencies, 1, #latencies, #all + 1, all)
		table.move(latencies, 1, #latencies, #pooled + 1, pooled)
	end
end

local function totalsOf(server: Endpoint.Result, clients: { Endpoint.Result }): { [string]: Totals }
	local totals: { [string]: Totals } = {}
	for _, name in Messages.Order do
		local fromServer = Messages.ByName[name].From == "Server"
		local offered = if fromServer then server.Offered[name] else 0
		local delivered = if fromServer then 0 else server.Delivered[name]
		local digest = if fromServer then 0 else server.Digest[name]
		for _, client in clients do
			if fromServer then
				delivered += client.Delivered[name]
				digest += client.Digest[name]
			else
				offered += client.Offered[name]
			end
		end
		totals[name] = { Offered = offered, Delivered = delivered, Digest = digest }
	end
	return totals
end

-- Every `churnSeconds`, asks the longest-standing client that has not been asked yet to leave
-- and requests a new one. Whether they left and joined is counted by the caller.
local function churnAsync(
	session: Session.Session,
	seconds: number,
	churnSeconds: number,
	churn: Churn
)
	local asked: { [Player]: boolean } = {}
	local deadline = os.clock() + seconds
	while os.clock() + churnSeconds < deadline do
		task.wait(churnSeconds)
		for _, member in session.Members do
			if not asked[member] then
				asked[member] = true
				churn.LeavesRequested += 1
				Session.Send(session, member, "Leave", nil)
				break
			end
		end
		churn.JoinsRequested += 1
		local service = StudioTestService
		local added = false
		if service then
			added = pcall(service.AddPlayers, service, 1)
		end
		if not added then
			churn.JoinsRefused += 1
		end
	end
	task.wait(math.max(0, deadline - os.clock()))
end

local function runOnceAsync(
	session: Session.Session,
	endpoint: Endpoint.Endpoint,
	index: number,
	profile: Workloads.Profile,
	repeatIndex: number
): Run
	local workload = Workloads.List[index]
	local churnSeconds = workload.ChurnSeconds
	local measureTicks = math.round(profile.MeasureSeconds * Endpoint.TicksPerSecond)
	local measureTimeoutSeconds = profile.MeasureSeconds * MEASURE_TIMEOUT_FACTOR
		+ REPLY_TIMEOUT_SECONDS
	local problems: { string } = {}
	local phase: Control.Phase = "Idle"
	local churn: Churn = {
		LeavesRequested = 0,
		Left = 0,
		JoinsRequested = 0,
		JoinsRefused = 0,
		Joined = 0,
		ClientsAtEnd = 0,
	}

	local function enter(nextPhase: Control.Phase)
		phase = nextPhase
		Session.Broadcast(session, "Phase", nextPhase)
		Endpoint.SetPhase(endpoint, nextPhase)
	end

	local function expectAll(missing: number, what: string)
		if missing > 0 then
			table.insert(problems, `{missing} clients did not {what}`)
		end
	end

	Endpoint.Prepare(endpoint, workload)
	-- Only join and leave follows the membership. Every other workload sends to the clients
	-- it started with, and is void if that set changes.
	endpoint.Targets = if churnSeconds then session.Members else table.clone(session.Members)
	local clientCount = #session.Members

	session.OnMember = function(player: Player)
		churn.Joined += 1
		if churnSeconds == nil then
			return
		end
		Session.Send(session, player, "Prepare", index)
		if phase == "Measure" then
			Session.Send(session, player, "Measure", measureTicks)
		else
			Session.Send(session, player, "Phase", phase)
		end
	end
	session.OnLeft = function()
		churn.Left += 1
	end

	local _, unprepared = Session.RequestAsync(session, "Prepare", REPLY_TIMEOUT_SECONDS, index)
	expectAll(unprepared, "prepare")

	enter("Warmup")
	task.wait(profile.WarmupSeconds)
	enter("Settle")
	task.wait(SETTLE_SECONDS)

	if workload.Malformed == "Truncated" then
		local packets = Endpoint.TakeCapture(endpoint)
		if #packets == 0 then
			table.insert(problems, "no valid packet was captured to truncate")
		end
		local _, without = Session.RequestAsync(session, "Corpus", REPLY_TIMEOUT_SECONDS, packets)
		expectAll(without, "take the packets to truncate")
	end

	enter("Armed")
	task.wait(ARMED_SECONDS)

	phase = "Measure"
	Endpoint.SetPhase(endpoint, "Measure", measureTicks)
	local churning = churnSeconds ~= nil
	if churnSeconds then
		task.spawn(function()
			churnAsync(session, profile.MeasureSeconds, churnSeconds, churn)
			churning = false
		end)
	end
	local _, unfinished =
		Session.RequestAsync(session, "Measure", measureTimeoutSeconds, measureTicks)
	expectAll(unfinished, "finish the measured ticks")

	local deadline = os.clock() + measureTimeoutSeconds
	while (churning or not endpoint.MeasureDone) and os.clock() < deadline do
		task.wait()
	end
	if not endpoint.MeasureDone then
		table.insert(problems, "the server did not finish the measured ticks")
	end

	enter("Drain")
	task.wait(profile.DrainSeconds)
	enter("Idle")
	session.OnMember = nil
	session.OnLeft = nil
	churn.ClientsAtEnd = #session.Members
	if churnSeconds == nil and churn.Joined + churn.Left > 0 then
		table.insert(problems, "a client joined or left during the run")
	end

	local replies, unreported = Session.RequestAsync(session, "Collect", REPLY_TIMEOUT_SECONDS, nil)
	expectAll(unreported, "report")
	local server = Endpoint.Collect(endpoint)

	local clients: { Endpoint.Result } = {}
	local clientSides: { { [string]: any } } = {}
	local latencies: { [string]: { number } } = {}
	local pooled: { number } = {}
	for player, reply in replies do
		local client = reply :: Endpoint.Result
		table.insert(clients, client)
		table.insert(clientSides, summaryOf(client))
		-- With clients coming and going, a message's position in the stream differs per client.
		if churnSeconds == nil then
			appendLatencies(latencies, pooled, client, server.Senders[tostring(player.UserId)])
			appendLatencies(latencies, pooled, server, client.Senders.Server)
		end
	end

	local latencySummaries: { [string]: Samples.Summary } = {}
	for name, values in latencies do
		latencySummaries[name] = Samples.Summarize(values)
	end

	return {
		Workload = workload.Name,
		Repeat = repeatIndex,
		Problems = problems,
		Clients = clientCount,
		Ticks = measureTicks,
		Server = summaryOf(server),
		ClientSides = clientSides,
		Totals = totalsOf(server, clients),
		Latency = latencySummaries,
		LatencyAll = Samples.Summarize(pooled),
		Churn = if churnSeconds then churn else nil,
	}
end

local function skipReason(
	session: Session.Session,
	endpoint: Endpoint.Endpoint,
	workload: Workloads.Workload
): string?
	if not Endpoint.Supports(endpoint, workload) then
		return "the subject has no decoder to send malformed buffers to"
	elseif workload.ChurnSeconds and #session.Members < 2 then
		return "needs at least two clients"
	end
	return nil
end

local function runAsync(
	settings: Settings,
	session: Session.Session,
	endpoint: Endpoint.Endpoint,
	onProgress: (status: string) -> ()
): { Run }
	local profile = Workloads.Profiles[settings.Profile]
	assert(profile, `unknown profile {settings.Profile}`)

	local only = if settings.Only then string.split(settings.Only, ",") else nil

	local runs: { Run } = {}
	for index, workload in Workloads.List do
		if only and table.find(only, workload.Name) == nil then
			continue
		end

		local reason = skipReason(session, endpoint, workload)
		if reason then
			table.insert(runs, { Workload = workload.Name, Skipped = reason })
			continue
		end

		for repeatIndex = 1, profile.Repeats do
			onProgress(`{workload.Name} {repeatIndex}/{profile.Repeats}`)
			table.insert(runs, runOnceAsync(session, endpoint, index, profile, repeatIndex))
		end
	end
	return runs
end

return table.freeze({
	RunAsync = runAsync,
})
